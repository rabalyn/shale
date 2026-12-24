//! The run of `diagram/index` end to end in process with the test helper `testboxes` (EXT-363, #1439): batches and their bounds, the copy that the helper reads, a file that crashes or hangs the
//! helper, hostile answers, Cancel, and the order of an open diagram's calls. Time is counted by a clock the helper arms when it hangs (DEV-130), never waited for.

use super::formats::Formats;
use super::index_run::{IndexEvent, IndexFile, IndexJob, IndexOutcome, BATCH_BYTES, BATCH_FILES};
use super::service::{Diagrams, Source};
use super::testkit::{clock, format, make, Fault, IndexOut, Plan, Script, Seen};
use crate::fsutil;
use crate::ui_test_support::poll_until;
use crate::vault::FileStamp;
use shale_source_protocol::DIAGRAM_INDEX;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use test_dir::TestDir;

struct Rig {
    dir: TestDir,
    diagrams: Diagrams,
    seen: Arc<Seen>,
    plan: Arc<Plan>,
    formats: Formats,
    vault: PathBuf,
}

fn rig(tag: &str, script: Script, faults: &[(&'static str, Fault)]) -> Rig {
    let dir = TestDir::new(tag);
    let (seen, plan) = (Arc::new(Seen::default()), Plan::new(faults));
    let (maker, rules) = clock(&seen);
    let diagrams = Diagrams::new(dir.join("data"), make(script, &plan, &seen), Arc::new(|| {})).with_clock(maker, rules);
    let vault = dir.join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    Rig { dir, diagrams, seen, plan, formats: Formats::from_formats(vec![format(&[])]), vault }
}

impl Rig {
    /// A file of the vault, as a run is asked for it (its key is its name).
    fn file(&self, name: &str, bytes: &[u8]) -> IndexFile {
        let path = self.vault.join(name);
        fsutil::write_atomic(&path, bytes).unwrap();
        IndexFile { key: name.to_string(), source: Source::Path(path), suffix: ".boxes".to_string(), len: bytes.len() as u64, digest: crate::digest::sha256_hex(bytes) }
    }

    fn run(&self, files: Vec<IndexFile>) -> IndexJob {
        let found = self.formats.format_for(&self.vault.join("a.boxes")).expect("the format");
        self.diagrams.index(found.format, files)
    }

    /// The vault is as the test made it: every file byte for byte and stamp for stamp (the run reads copies).
    fn stamps(&self) -> Vec<(String, Vec<u8>, Option<FileStamp>)> {
        let mut out: Vec<_> = std::fs::read_dir(&self.vault).unwrap().flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap(), FileStamp::of(&e.path()))).collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }
}

/// Every event of a run until it is over: the batches (the keys of each) and the outcomes by key.
fn finish(job: &mut IndexJob) -> (Vec<Vec<String>>, Vec<(String, IndexOutcome)>) {
    let (mut batches, mut all, mut done) = (Vec::new(), Vec::new(), false);
    poll_until("the run is over", || {
        while let Some(event) = job.poll() {
            match event {
                IndexEvent::Files(list) => {
                    batches.push(list.iter().map(|(k, _)| k.clone()).collect());
                    all.extend(list);
                }
                IndexEvent::Done => done = true,
            }
        }
        done
    });
    (batches, all)
}

fn outcome<'a>(all: &'a [(String, IndexOutcome)], key: &str) -> &'a IndexOutcome {
    &all.iter().find(|(k, _)| k == key).unwrap_or_else(|| panic!("no outcome for {key}")).1
}

fn failed(o: &IndexOutcome) -> &str {
    match o {
        IndexOutcome::Failed(why) => why,
        other => panic!("expected a failure, got {other:?}"),
    }
}

// spec: EXT-363, EXT-471
#[test]
fn ext_363_the_files_of_a_run_go_in_batches_of_at_most_sixteen_files_and_eight_mebibytes_in_the_order_asked() {
    let rig = rig("diagram-index-batches", Script::default(), &[]);
    let files: Vec<IndexFile> = (0..40).map(|i| rig.file(&format!("f{i:02}.boxes"), format!("text {i}").as_bytes())).collect();
    let keys: Vec<String> = files.iter().map(|f| f.key.clone()).collect();
    let (batches, all) = finish(&mut rig.run(files));
    assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [BATCH_FILES, BATCH_FILES, 8]);
    assert_eq!(all.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>(), keys, "in the order they were asked for: the open diagrams first");
    assert!(all.iter().all(|(_, o)| matches!(o, IndexOutcome::Indexed(_))));
    let asked: Vec<usize> = rig.seen.indexes.lock().unwrap().iter().map(|s| s.files.len()).collect();
    assert_eq!(asked, [BATCH_FILES, BATCH_FILES, 8], "the helper was asked once for each batch");
    // the bytes: a file of its own that is large makes a batch of its own, and files together may not pass the limit
    let big = BATCH_BYTES / 2 + 1;
    let files: Vec<IndexFile> = (0..3).map(|i| IndexFile { len: big, ..rig.file(&format!("big{i}.boxes"), b"b") }).collect();
    let (batches, _) = finish(&mut rig.run(files));
    assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1, 1]);
    let files = vec![IndexFile { len: BATCH_BYTES * 2, ..rig.file("huge.boxes", b"h") }, rig.file("small.boxes", b"s")];
    let (batches, _) = finish(&mut rig.run(files));
    assert_eq!(batches.len(), 2, "a file over the limit is alone in its batch");
}

// spec: EXT-363, EXT-471
#[test]
fn ext_363_the_helper_reads_a_copy_in_a_folder_of_the_run_never_the_vault_and_it_is_removed_and_the_helper_ends() {
    let rig = rig("diagram-index-copy", Script::default(), &[]);
    let files = vec![rig.file("a.boxes", b"alpha\nlink:Plan\npage:Second\nbeta"), rig.file("b.boxes", b"BAD")];
    let before = rig.stamps();
    let (_, all) = finish(&mut rig.run(files));
    let seen = rig.seen.indexes.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].format, "boxes");
    assert!(!seen[0].in_dir.starts_with(&rig.vault) && seen[0].in_dir.starts_with(rig.dir.join("data").join("shale").join("diagrams")), "{}", seen[0].in_dir.display());
    assert_eq!(seen[0].files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect::<Vec<_>>(), [("f0.boxes", b"alpha\nlink:Plan\npage:Second\nbeta".as_slice()), ("f1.boxes", b"BAD".as_slice())], "plain names, the bytes of the files");
    let IndexOutcome::Indexed(first) = outcome(&all, "a.boxes") else { panic!("indexed") };
    assert_eq!(first.pages.iter().map(|p| (p.name.as_str(), p.texts.clone(), p.links.clone())).collect::<Vec<_>>(), [("Page 1", vec!["alpha".to_string()], vec!["Plan".to_string()]), ("Second", vec!["beta".to_string()], vec![])]);
    assert!(failed(outcome(&all, "b.boxes")).contains("damaged"), "the error of one file is its own outcome");
    poll_until("the copies are gone and the helper ended", || !seen[0].in_dir.exists() && rig.seen.ended.load(Ordering::SeqCst) == rig.seen.launches.load(Ordering::SeqCst));
    assert_eq!(rig.seen.launches.load(Ordering::SeqCst), 1);
    assert_eq!(rig.stamps(), before, "no file of the vault was written, moved or removed");
}

// spec: EXT-363, EXT-471
#[test]
fn ext_363_a_file_that_crashes_the_helper_is_tried_alone_once_then_failed_and_the_others_go_on() {
    let rig = rig("diagram-index-crash", Script::default(), &[]);
    let files = vec![rig.file("a.boxes", b"a"), rig.file("bad.boxes", b"CRASH"), rig.file("c.boxes", b"c"), rig.file("d.boxes", b"d")];
    let (_, all) = finish(&mut rig.run(files));
    assert!(matches!(outcome(&all, "a.boxes"), IndexOutcome::Indexed(_)) && matches!(outcome(&all, "c.boxes"), IndexOutcome::Indexed(_)) && matches!(outcome(&all, "d.boxes"), IndexOutcome::Indexed(_)));
    assert!(failed(outcome(&all, "bad.boxes")).contains("ended"), "{:?}", outcome(&all, "bad.boxes"));
    let asked: Vec<Vec<String>> = rig.seen.indexes.lock().unwrap().iter().map(|s| s.files.iter().map(|(_, b)| String::from_utf8_lossy(b).into_owned()).collect()).collect();
    assert_eq!(asked, [vec!["a", "CRASH", "c", "d"], vec!["a"], vec!["CRASH"], vec!["c"], vec!["d"]], "the batch, then every file alone once");
    assert_eq!(all.len(), 4);
}

// spec: EXT-363, EXT-471
#[test]
fn ext_363_a_call_that_does_not_answer_ends_the_helper_and_its_files_are_tried_alone() {
    let rig = rig("diagram-index-hang", Script::default(), &[(DIAGRAM_INDEX, Fault::Hang)]);
    let files = vec![rig.file("a.boxes", b"a"), rig.file("b.boxes", b"b")];
    let (batches, all) = finish(&mut rig.run(files));
    assert_eq!(batches, vec![vec!["a.boxes".to_string()], vec!["b.boxes".to_string()]], "the files of a batch that failed are tried one for each step");
    assert!(all.iter().all(|(_, o)| matches!(o, IndexOutcome::Indexed(_))), "{all:?}");
    assert_eq!(rig.plan.left(), 0);
    assert_eq!(rig.seen.indexes.lock().unwrap().len(), 2, "the hung call was never answered, then one call for each file");
    assert!(rig.seen.launches.load(Ordering::SeqCst) >= 2, "a helper that was ended is started again");
}

// spec: EXT-363, EXT-471
#[test]
fn ext_363_an_answer_for_a_file_that_was_not_asked_or_with_a_text_too_long_is_refused_and_each_file_fails_alone() {
    let other = serde_json::json!({"files": [{"file": "intruder.boxes", "pages": []}]});
    let long = serde_json::json!({"files": [{"file": "f0.boxes", "pages": [{"id": "p1", "name": "P", "texts": ["x".repeat(shale_source_protocol::MAX_TEXT_CHARS + 1)], "links": []}]}]});
    let twice = serde_json::json!({"files": [{"file": "f0.boxes", "pages": []}, {"file": "f0.boxes", "pages": []}]});
    let ids = serde_json::json!({"files": [{"file": "f0.boxes", "pages": [{"id": "bad id\n", "name": "P", "texts": [], "links": []}]}]});
    for (name, answer) in [("other", other), ("long", long), ("twice", twice), ("ids", ids)] {
        let rig = rig(&format!("diagram-index-hostile-{name}"), Script { index: IndexOut::Fixed(answer), ..Script::default() }, &[]);
        let files = vec![rig.file("a.boxes", b"a"), rig.file("b.boxes", b"b")];
        let (_, all) = finish(&mut rig.run(files));
        assert_eq!(all.len(), 2, "{name}");
        for (key, o) in &all {
            assert!(failed(o).contains("not one"), "{name} {key}: {o:?}");
        }
        assert_eq!(rig.seen.indexes.lock().unwrap().len(), 3, "{name}: the batch, then one call for each file");
    }
}

// spec: EXT-363, EXT-471
#[test]
fn ext_363_a_file_that_is_too_large_is_failed_without_the_helper_and_one_that_changed_is_not_indexed_under_old_bytes() {
    let rig = rig("diagram-index-read", Script::default(), &[]);
    let huge = IndexFile { source: Source::Bytes(vec![0; (1 << 20) + 1]), len: (1 << 20) + 1, ..rig.file("huge.boxes", b"x") };
    let changed = IndexFile { digest: crate::digest::sha256_hex(b"old bytes"), ..rig.file("changed.boxes", b"new bytes") };
    let (_, all) = finish(&mut rig.run(vec![huge, changed]));
    assert!(failed(outcome(&all, "huge.boxes")).contains("limit"));
    assert!(matches!(outcome(&all, "changed.boxes"), IndexOutcome::Unavailable(why) if why.contains("changed")), "a file that changed meanwhile is not the file's doing: it is not kept");
    assert!(rig.seen.indexes.lock().unwrap().is_empty(), "nothing was left for the helper to read");
    assert_eq!(rig.seen.made.load(Ordering::SeqCst), 0, "no helper was started for files that cannot be read");
}

// spec: EXT-363, EXT-471
#[test]
fn ext_363_dropping_the_job_cancels_the_run_and_the_helper_ends() {
    let rig = rig("diagram-index-cancel", Script::default(), &[(DIAGRAM_INDEX, Fault::Hang)]);
    let files = (0..40).map(|i| rig.file(&format!("f{i}.boxes"), b"x")).collect();
    let job = rig.run(files);
    poll_until("the first call hangs", || rig.seen.armed.load(Ordering::SeqCst));
    drop(job);
    poll_until("the helper ended", || rig.seen.ended.load(Ordering::SeqCst) == rig.seen.launches.load(Ordering::SeqCst) && rig.seen.launches.load(Ordering::SeqCst) >= 1);
    assert_eq!(rig.plan.left(), 0);
    assert!(rig.seen.indexes.lock().unwrap().len() <= 1, "no batch after the cancel");
}

// spec: EXT-363, EXT-471
#[test]
fn ext_363_a_call_of_an_open_diagram_waits_for_one_batch_at_most() {
    let rig = rig("diagram-index-fair", Script::default(), &[]);
    let path = rig.vault.join("open.boxes");
    fsutil::write_atomic(&path, b"open").unwrap();
    let found = rig.formats.format_for(&path).unwrap();
    let crate::extension::diagram::Opening { session, mut reply } = rig.diagrams.open(found, Source::Path(path));
    poll_until("the diagram is open", || reply.poll().is_some());
    let files: Vec<IndexFile> = (0..(BATCH_FILES * 4)).map(|i| rig.file(&format!("f{i:02}.boxes"), b"x")).collect();
    let mut job = rig.run(files);
    let mut page = session.page("p1");
    poll_until("the page", || page.poll().is_some());
    let (batches, _) = finish(&mut job);
    assert_eq!(batches.len(), 4);
    let order = rig.seen.order.lock().unwrap().clone();
    let at = order.iter().position(|c| *c == "page").expect("the page was asked");
    assert!(at <= 1, "{order:?}: the page came after at most one batch of the run");
    assert!(order.iter().filter(|c| **c == "index").count() == 4 && order.iter().rposition(|c| *c == "index").unwrap() > at, "{order:?}: the run went on afterwards");
}

// spec: EXT-363, EXT-471
#[test]
fn ext_363_a_helper_that_lacks_the_feature_ends_the_run_at_once_and_every_file_is_unavailable_with_one_start() {
    let script = Script { features: Vec::new(), ..Script::default() };
    let rig = rig("diagram-index-feature", script, &[]);
    let files: Vec<IndexFile> = (0..40).map(|i| rig.file(&format!("f{i:02}.boxes"), b"x")).collect();
    let (batches, all) = finish(&mut rig.run(files));
    assert_eq!(all.len(), 40, "{batches:?}");
    assert!(all.iter().all(|(_, o)| matches!(o, IndexOutcome::Unavailable(why) if why.contains("diagrams"))), "not the files' doing, so none is Failed");
    assert_eq!(rig.seen.made.load(Ordering::SeqCst), 1, "one start, not one for each batch or file");
    assert!(rig.seen.indexes.lock().unwrap().is_empty());
    assert!(rig.diagrams.disabled().get(super::testkit::ADDON, "1.0.0").is_some(), "the window learns it from the service");
}

// spec: EXT-363, EXT-471
#[test]
fn ext_363_a_batch_that_failed_is_tried_one_file_for_each_step_and_a_file_that_timed_out_alone_is_unavailable() {
    let rig = rig("diagram-index-steps", Script::default(), &[(DIAGRAM_INDEX, Fault::Hang), (DIAGRAM_INDEX, Fault::Hang)]);
    let files = vec![rig.file("a.boxes", b"a"), rig.file("b.boxes", b"b"), rig.file("c.boxes", b"c")];
    let (batches, all) = finish(&mut rig.run(files));
    assert_eq!(batches, [["a.boxes"], ["b.boxes"], ["c.boxes"]], "the batch told nothing, then one file for each step");
    assert!(matches!(outcome(&all, "a.boxes"), IndexOutcome::Unavailable(_)), "no answer in time is not the file's doing: {all:?}");
    assert!(matches!(outcome(&all, "b.boxes"), IndexOutcome::Indexed(_)) && matches!(outcome(&all, "c.boxes"), IndexOutcome::Indexed(_)));
}

// spec: EXT-363
#[test]
fn ext_363_a_file_that_got_no_answer_in_time_alone_is_asked_last_from_then_on() {
    let rig = rig("diagram-index-slow", Script::default(), &[(DIAGRAM_INDEX, Fault::Hang), (DIAGRAM_INDEX, Fault::Hang)]);
    let files = || vec![rig.file("a.boxes", b"a"), rig.file("b.boxes", b"b"), rig.file("c.boxes", b"c")];
    let (_, all) = finish(&mut rig.run(files()));
    assert!(matches!(outcome(&all, "a.boxes"), IndexOutcome::Unavailable(_)), "{all:?}");
    let (batches, all) = finish(&mut rig.run(files()));
    assert_eq!(batches, [vec!["b.boxes", "c.boxes"], vec!["a.boxes"]], "the others first, in a batch of their own");
    assert!(all.iter().all(|(_, o)| matches!(o, IndexOutcome::Indexed(_))), "it is still asked: {all:?}");
}
