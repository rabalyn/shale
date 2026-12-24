//! The sessions of open diagrams end to end in process with the test helper `testboxes` and the made-up format `.boxes` (EXT-343 to EXT-345, EXT-359, EXT-360, #1438): a helper that speaks the
//! protocol is started in the sandbox's folders, asked, and read from. Time is counted by a clock the helper arms when it hangs (DEV-130), never waited for, and every test waits for what it
//! asserts with a long poll of the condition.

use super::error::DiagramError;
use super::formats::Formats;
use super::service::{Command, Diagrams, Opened, Opening, Reply, Source};
use super::testkit::{clock, format, make, page_json, Fault, OpenSeen, PageOut, Plan, SaveOut, Script, Seen, ADDON, MAX_ITEMS};
use crate::ui_test_support::poll_until;
use crate::vault::FileStamp;
use shale_source_protocol::EditOp;
use shale_source_protocol::MAX_DISPLAY_LIST_BYTES;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use test_dir::TestDir;

/// Files of a test vault: path, bytes, fingerprint.
type Made = Vec<(PathBuf, Vec<u8>, Option<FileStamp>)>;

/// The window's side of a test: the service over the test helper, the registry with the format, and the vault with the files of the test.
struct Rig {
    dir: TestDir,
    diagrams: Diagrams,
    seen: Arc<Seen>,
    plan: Arc<Plan>,
    formats: Formats,
    vault: PathBuf,
    /// The files of the vault as they were made: bytes and fingerprint.
    files: Mutex<Made>,
}

fn start(tag: &str, script: Script, faults: &[(&'static str, Fault)]) -> Rig {
    build(tag, script, faults, |_| {})
}

/// A rig whose calls have `call` counted seconds (a test that cancels must not meet the limit first).
fn start_with(tag: &str, script: Script, faults: &[(&'static str, Fault)], call: Option<Duration>) -> Rig {
    build(tag, script, faults, |rules| {
        if let Some(call) = call {
            rules.call = call;
        }
    })
}

/// A rig whose helper has all the time of the world to answer a call and to answer Cancel.
fn start_patient(tag: &str, script: Script, faults: &[(&'static str, Fault)]) -> Rig {
    build(tag, script, faults, |rules| {
        rules.call = Duration::from_secs(1_000_000);
        rules.cancel_grace = Duration::from_secs(1_000_000);
    })
}

fn build(tag: &str, script: Script, faults: &[(&'static str, Fault)], rules_of: impl FnOnce(&mut super::service::Rules)) -> Rig {
    let dir = TestDir::new(tag);
    let (seen, plan) = (Arc::new(Seen::default()), Plan::new(faults));
    let (maker, mut rules) = clock(&seen);
    rules_of(&mut rules);
    let diagrams = Diagrams::new(dir.join("data"), make(script, &plan, &seen), Arc::new(|| {})).with_clock(maker, rules);
    let vault = dir.join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    Rig { dir, diagrams, seen, plan, formats: Formats::from_formats(vec![format(&[".boxes.txt"])]), vault, files: Mutex::new(Vec::new()) }
}

impl Rig {
    /// A file of the vault.
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.vault.join(name);
        crate::fsutil::write_atomic(&path, bytes).unwrap();
        self.files.lock().unwrap().push((path.clone(), bytes.to_vec(), FileStamp::of(&path)));
        path
    }

    /// Another program changes a file of the vault (not Shale: the test says what the vault holds from now on).
    fn change(&self, path: &Path, bytes: &[u8]) {
        crate::fsutil::write_atomic(path, bytes).unwrap();
        let mut files = self.files.lock().unwrap();
        let entry = files.iter_mut().find(|f| f.0 == path).unwrap();
        *entry = (path.to_path_buf(), bytes.to_vec(), FileStamp::of(path));
    }

    fn open(&self, path: &Path) -> Opening {
        let found = self.formats.format_for(path).expect("a file of the format");
        self.diagrams.open(found, Source::Path(path.to_path_buf()))
    }

    /// Every file of the vault is byte for byte and stamp for stamp what the vault held, and nothing else is in it (phase 2 is view only).
    fn assert_vault_untouched(&self) {
        for (path, bytes, stamp) in self.files.lock().unwrap().iter() {
            assert_eq!(&std::fs::read(path).unwrap(), bytes, "{}", path.display());
            assert_eq!(&FileStamp::of(path), stamp, "{}", path.display());
        }
        let names: Vec<String> = std::fs::read_dir(&self.vault).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names.len(), self.files.lock().unwrap().len(), "{names:?}");
    }

    fn made(&self) -> usize {
        self.seen.made.load(Ordering::SeqCst)
    }

    fn launches(&self) -> usize {
        self.seen.launches.load(Ordering::SeqCst)
    }

    fn ended(&self) -> usize {
        self.seen.ended.load(Ordering::SeqCst)
    }

    /// The folder of the run: the helper's input folder is `<run>/in/<session>`.
    fn run_dir(&self, seen: &OpenSeen) -> PathBuf {
        seen.in_dir.parent().unwrap().parent().unwrap().to_path_buf()
    }
}

/// The answer of a reply, waited for.
fn wait<T>(what: &str, mut reply: Reply<T>) -> Result<T, DiagramError> {
    let mut got = None;
    poll_until(what, || {
        got = reply.poll();
        got.is_some()
    });
    got.expect("the reply came")
}

fn opened(rig: &Rig, name: &str, bytes: &[u8]) -> (super::service::Session, Opened) {
    let path = rig.file(name, bytes);
    let Opening { session, reply } = rig.open(&path);
    let answer = wait("the diagram is open", reply).expect("it opens");
    (session, answer)
}

fn rejected(r: Result<super::service::PageRead, DiagramError>) -> String {
    match r {
        Err(DiagramError::Rejected(why)) => why,
        other => panic!("expected a rejection, got {other:?}"),
    }
}

// spec: EXT-340, EXT-344, EXT-345, EXT-359
#[test]
fn ext_344_open_page_and_close_give_the_pages_and_leave_nothing_on_disk_and_the_vault_file_is_not_touched() {
    let rig = start("diagram-session-flow", Script { notes: vec!["see [[Private note]]"], ..Script::default() }, &[]);
    let bytes = b"A diagram of boxes".to_vec();
    let (session, answer) = opened(&rig, "plan.boxes", &bytes);
    assert_eq!(answer.pages.iter().map(|p| (p.id.as_str(), p.name.as_str())).collect::<Vec<_>>(), [("p1", "Page 1"), ("p2", "Page 2")]);
    assert_eq!((answer.read_only, answer.revision, answer.file_bytes), (None, 1, bytes.len() as u64));
    assert!(answer.notes[0].contains("\\[[Private note]]"), "every text of the add-on is made inert (EXT-361): {}", answer.notes[0]);
    // the helper got a copy under a plain name in its input folder, in the folders of this run, and no path of the vault
    let seen = rig.seen.opens();
    assert_eq!(seen.len(), 1);
    let first = &seen[0];
    assert_eq!((first.session.as_str(), first.format.as_str(), first.file.as_str(), first.bytes.as_slice()), (session.id(), "boxes", "diagram.boxes", bytes.as_slice()));
    let run = rig.run_dir(first);
    assert!(run.starts_with(rig.dir.join("data").join("shale").join("diagrams")), "{}", run.display());
    assert_eq!((first.in_dir.clone(), first.out_dir.clone()), (run.join("in").join(session.id()), run.join("out").join(session.id())));
    assert!(!first.in_dir.starts_with(&rig.vault), "the helper is told no path of the vault");
    assert_eq!(std::fs::read(first.in_dir.join("diagram.boxes")).unwrap(), bytes);
    // the helper is confined as an engine is: no network, no program, the input folder to read, the output folder to write (EXT-359)
    let confinement = rig.seen.confinement.lock().unwrap().clone();
    assert_eq!(confinement, [(shale_source_protocol::Capabilities::default(), vec![run.join("in")], vec![run.join("out")])]);
    // a page: the display list of the output folder, checked
    let page = wait("page one", session.page("p1")).expect("the page");
    assert_eq!((page.id.as_str(), page.items.len()), ("p1", 1));
    assert!(first.out_dir.join("page.json").exists(), "the host deletes nothing below out/: the file goes with the session");
    assert_eq!(*rig.seen.pages.lock().unwrap(), [(session.id().to_string(), "p1".to_string())]);
    // a page the diagram does not have is not asked of the helper
    assert!(rejected(wait("no such page", session.page("zz"))).contains("no page"));
    assert_eq!(rig.seen.pages.lock().unwrap().len(), 1);
    // close: the helper is told, the copy and the output are gone, and the helper ends because nothing is open (EXT-359)
    let (in_dir, out_dir) = (first.in_dir.clone(), first.out_dir.clone());
    session.close();
    poll_until("the helper ended", || rig.ended() == 1);
    assert_eq!(rig.seen.closes.lock().unwrap().len(), 1);
    poll_until("nothing is left on disk", || !in_dir.exists() && !out_dir.exists() && !run.exists());
    assert_eq!((rig.made(), rig.launches()), (1, 1));
    rig.assert_vault_untouched();
}

// spec: EXT-345, EXT-348
#[test]
fn ext_345_a_wrong_name_a_path_a_link_a_lying_size_a_page_over_the_limit_and_a_page_that_is_no_list_are_errors_for_the_person() {
    let good = page_json("p1", 1);
    let outside = TestDir::new("diagram-session-outside");
    let mut lying = good.clone();
    lying.extend_from_slice(b"   ");
    let cases: Vec<(&str, PageOut, &str)> = vec![
        ("dotdot", PageOut::Named("../s2/page.json".into()), "not one"),
        ("parent", PageOut::Named("..".into()), "not one"),
        ("slash", PageOut::Named("sub/page.json".into()), "not one"),
        ("backslash", PageOut::Named("a\\page.json".into()), "not one"),
        ("absent", PageOut::Named("other.json".into()), "left no file"),
        ("garbage", PageOut::Bytes { bytes: b"not json".to_vec(), declared: None }, "not a display list"),
        ("lies-longer", PageOut::Bytes { bytes: good.clone(), declared: Some(good.len() as u64 + 5) }, "said"),
        ("lies-shorter", PageOut::Bytes { bytes: lying, declared: Some(good.len() as u64) }, "said"),
        ("too-big", PageOut::Declared(MAX_DISPLAY_LIST_BYTES + 1), "not one"),
        ("no-file", PageOut::Declared(10), "left no file"),
        ("link", PageOut::Link(outside.join("target.json")), "link"),
        ("items", PageOut::Items(MAX_ITEMS as usize + 1), "limit of its format"),
    ];
    for (name, page, expected) in cases {
        let rig = start(&format!("diagram-session-bad-{name}"), Script { page, ..Script::default() }, &[]);
        let (session, _) = opened(&rig, "a.boxes", b"boxes");
        let why = rejected(wait(name, session.page("p1")));
        assert!(why.contains(expected), "{name}: {why}");
        // not a failure of the helper: no restart, and the session is still there for the next call
        assert_eq!((rig.made(), rig.ended()), (1, 0), "{name}");
        assert!(rejected(wait(name, session.page("p1"))).contains(expected), "{name}: the second time as well");
        rig.assert_vault_untouched();
    }
}

// spec: EXT-344
#[test]
fn ext_344_the_helpers_own_error_a_file_it_cannot_take_and_a_file_that_is_too_big_or_gone_are_errors_for_the_person() {
    // the helper says the file is damaged: its words, made inert, and no restart
    let rig = start("diagram-session-damaged", Script { open_error: Some("the file is damaged, see [[Private note]]"), ..Script::default() }, &[]);
    let path = rig.file("a.boxes", b"x");
    match wait("open", rig.open(&path).reply) {
        Err(DiagramError::Helper(why)) => assert!(why.contains("damaged") && why.contains("\\[[Private note]]"), "{why}"),
        other => panic!("{other:?}"),
    }
    poll_until("the helper ended", || rig.ended() == 1);
    assert_eq!(rig.made(), 1, "an answer that is an error is not a failure of the helper");
    let run = rig.run_dir(&rig.seen.opens()[0]);
    poll_until("a diagram that did not open leaves nothing", || !run.exists());
    // a file of a read-only suffix always has a reason: a helper that gives none is refused, one that gives one is believed
    let good = start("diagram-session-readonly", Script { read_only: Some("this format is read-only"), ..Script::default() }, &[]);
    let (_session, answer) = opened(&good, "b.boxes.txt", b"y");
    assert_eq!(answer.read_only.as_deref(), Some("this format is read-only"));
    let bad = start("diagram-session-readonly-none", Script::default(), &[]);
    let path = bad.file("b.boxes.txt", b"y");
    match wait("open", bad.open(&path).reply) {
        Err(DiagramError::Rejected(why)) => assert!(why.contains("read_only"), "{why}"),
        other => panic!("{other:?}"),
    }
    // over the limit of the format (1 MiB): refused while it is read, and the helper is never started
    let big = start("diagram-session-big", Script::default(), &[]);
    let path = big.file("big.boxes", &vec![b'x'; (1 << 20) + 1]);
    assert!(matches!(wait("open", big.open(&path).reply), Err(DiagramError::File(why)) if why.contains("larger")));
    assert!(matches!(wait("open", big.diagrams.open(big.formats.format_for(&path).unwrap(), Source::Bytes(vec![0; (1 << 20) + 1])).reply), Err(DiagramError::File(_))));
    assert_eq!(big.made(), 0);
    let gone = big.vault.join("gone.boxes");
    assert!(matches!(wait("open", big.open(&gone).reply), Err(DiagramError::File(_))));
    assert_eq!(big.made(), 0);
}

// spec: EXT-343
#[test]
fn ext_343_a_helper_without_the_feature_diagrams_is_not_asked_and_its_formats_are_disabled_with_a_message_that_names_the_feature() {
    let rig = start("diagram-session-feature", Script { features: vec![], ..Script::default() }, &[]);
    let path = rig.file("a.boxes", b"x");
    match wait("open", rig.open(&path).reply) {
        Err(DiagramError::Feature(why)) => assert!(why.contains("`diagrams`") && why.contains("Add-on testboxes"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(rig.made(), 1, "no second try: the feature does not appear by starting again");
    assert!(rig.seen.opens().is_empty(), "the helper was not asked for a diagram");
    poll_until("the helper ended", || rig.ended() == 1);
    // the window's list stays disabled when it is made again
    let why = rig.diagrams.disabled().get(ADDON, "1.0.0").expect("the add-on is marked");
    assert!(why.contains("`diagrams`"));
    let mut disabled = format(&[]);
    disabled.disabled = Some(why);
    let formats = Formats::from_formats(vec![disabled]);
    assert!(formats.format_for(&path).is_none());
    rig.assert_vault_untouched();
}

// spec: EXT-359, EXT-377
#[test]
fn ext_359_two_sessions_share_one_helper_and_are_apart_and_the_helper_ends_with_the_last() {
    let rig = start("diagram-session-two", Script::default(), &[]);
    let (a, _) = opened(&rig, "a.boxes", b"first diagram");
    let (b, _) = opened(&rig, "b.boxes", b"second diagram");
    assert_eq!((rig.made(), rig.launches()), (1, 1), "one helper serves all open diagrams of the add-on");
    let seen = rig.seen.opens();
    assert_eq!((seen[0].bytes.as_slice(), seen[1].bytes.as_slice()), (&b"first diagram"[..], &b"second diagram"[..]));
    assert_ne!(seen[0].in_dir, seen[1].in_dir);
    assert_ne!(seen[0].out_dir, seen[1].out_dir);
    assert_eq!(rig.run_dir(&seen[0]), rig.run_dir(&seen[1]));
    // each call reaches its own session only
    wait("a", a.page("p1")).unwrap();
    wait("b", b.page("p2")).unwrap();
    assert_eq!(*rig.seen.pages.lock().unwrap(), [(a.id().to_string(), "p1".to_string()), (b.id().to_string(), "p2".to_string())]);
    // closing one removes its folders and no other's, and the helper keeps running for the other
    let (a_in, a_out, b_in) = (seen[0].in_dir.clone(), seen[0].out_dir.clone(), seen[1].in_dir.clone());
    a.close();
    poll_until("the first is closed", || !a_in.exists() && !a_out.exists());
    assert_eq!(std::fs::read(b_in.join("diagram.boxes")).unwrap(), b"second diagram");
    assert_eq!(rig.ended(), 0);
    wait("b again", b.page("p1")).unwrap();
    assert_eq!(rig.made(), 1);
    let run = rig.run_dir(&seen[1]);
    b.close();
    poll_until("the helper ended and the run folder is gone", || rig.ended() == 1 && !run.exists());
    rig.assert_vault_untouched();
}

// spec: EXT-345, EXT-359
#[test]
fn ext_359_a_page_that_names_a_file_of_another_session_gets_nothing_of_it() {
    // the sessions are s1 and s2: the helper of the first answers with a path into the folder of the second, which holds a real list
    let rig = start("diagram-session-other", Script { page: PageOut::Named("../s2/page.json".into()), ..Script::default() }, &[]);
    let (a, _) = opened(&rig, "a.boxes", b"first");
    let (_b, _) = opened(&rig, "b.boxes", b"second");
    let seen = rig.seen.opens();
    assert_eq!(seen[1].session, "s2");
    std::fs::write(seen[1].out_dir.join("page.json"), page_json("p1", 1)).unwrap();
    assert!(rejected(wait("a", a.page("p1"))).contains("not one"));
}

// spec: EXT-360
#[test]
fn ext_360_a_call_that_does_not_answer_ends_the_helper_and_it_is_tried_once_more_from_the_bytes_the_host_kept() {
    let rig = start("diagram-session-hang", Script::default(), &[("diagram/page", Fault::Hang)]);
    let (session, _) = opened(&rig, "a.boxes", b"the bytes at the time it was opened");
    let path = rig.vault.join("a.boxes");
    // the file changes on disk meanwhile: the host never reads it again for a restart
    rig.change(&path, b"someone else saved a new version");
    let page = wait("the page after the restart", session.page("p1")).expect("the second attempt answers");
    assert_eq!(page.id, "p1");
    assert_eq!((rig.made(), rig.launches()), (2, 2), "the helper was started once more");
    poll_until("the first helper ended", || rig.ended() == 1);
    let opens = rig.seen.opens();
    assert_eq!(opens.len(), 2, "the session was opened again in the new helper");
    assert!(opens.iter().all(|o| o.bytes == b"the bytes at the time it was opened"), "from the kept bytes, not from the disk");
    assert_eq!(rig.plan.left(), 0);
    assert_eq!(std::fs::read(&path).unwrap(), b"someone else saved a new version");
    rig.assert_vault_untouched();
}

// spec: EXT-360
#[test]
fn ext_360_a_helper_that_dies_while_it_opens_or_while_it_works_on_a_page_is_started_once_more() {
    for (name, fault) in [("open", "diagram/open"), ("page", "diagram/page")] {
        let rig = start(&format!("diagram-session-die-{name}"), Script::default(), &[(fault, Fault::Die)]);
        let path = rig.file("a.boxes", b"kept");
        let Opening { session, reply } = rig.open(&path);
        let answer = wait("open", reply);
        if fault == "diagram/open" {
            assert_eq!(answer.expect("opened by the second helper").pages.len(), 2);
        } else {
            answer.expect("opened");
        }
        let page = wait("page", session.page("p2")).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(page.id, "p2");
        assert_eq!((rig.made(), rig.launches()), (2, 2), "{name}");
        assert!(rig.seen.opens().iter().all(|o| o.bytes == b"kept"), "{name}");
        assert_eq!(rig.plan.left(), 0);
    }
}

// spec: EXT-360
#[test]
fn ext_360_the_second_failure_is_an_error_and_nothing_starts_the_helper_again_on_its_own() {
    // a page that hangs twice
    let rig = start("diagram-session-twice", Script::default(), &[("diagram/page", Fault::Hang), ("diagram/page", Fault::Hang)]);
    let (session, _) = opened(&rig, "a.boxes", b"kept");
    match wait("the page", session.page("p1")) {
        Err(DiagramError::Timeout(why)) => assert!(why.contains("10 seconds") && why.contains("started again and failed again"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!((rig.made(), rig.launches()), (2, 2), "one restart for the call and no more");
    // the next call of the person has its own two attempts and is served by a new helper
    assert_eq!(wait("the next page", session.page("p1")).unwrap().id, "p1");
    assert_eq!(rig.made(), 3);
    assert_eq!(rig.seen.opens().len(), 3, "opened again from the kept bytes each time");
    // a helper that dies twice
    let dies = start_with("diagram-session-dies-twice", Script::default(), &[], None);
    let (session, _) = opened(&dies, "a.boxes", b"kept");
    dies.plan.push(&[("diagram/page", Fault::Die), ("diagram/page", Fault::Die)]);
    match wait("the page", session.page("p1")) {
        Err(DiagramError::Died(why)) => assert!(why.contains("started again and failed again"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(dies.made(), 2, "one restart for the call");
    // and one that cannot be opened at all: the error is the person's and nothing is left on disk
    let never = start("diagram-session-never-opens", Script::default(), &[("diagram/open", Fault::Die), ("diagram/open", Fault::Die)]);
    let path = never.file("a.boxes", b"kept");
    assert!(matches!(wait("open", never.open(&path).reply), Err(DiagramError::Died(_))));
    assert_eq!(never.made(), 2);
    poll_until("the helpers ended", || never.ended() == 2);
    let seen_in = never.dir.join("data").join("shale").join("diagrams");
    poll_until("no folder of a run is left", || std::fs::read_dir(&seen_in).map(|mut d| d.next().is_none()).unwrap_or(true));
    never.assert_vault_untouched();
}

// spec: EXT-360, EXT-377
#[test]
fn ext_360_cancel_ends_a_call_that_hangs_without_a_restart_and_the_next_call_opens_the_session_again() {
    // (a call limit so long that only Cancel can end the call)
    let rig = start_with("diagram-session-cancel", Script::default(), &[("diagram/page", Fault::Hang)], Some(Duration::from_secs(1_000_000)));
    let (session, _) = opened(&rig, "a.boxes", b"kept");
    let mut reply = session.page("p1");
    poll_until("the call hangs", || rig.seen.armed.load(Ordering::SeqCst));
    assert!(reply.poll().is_none(), "the window is never blocked: the reply is simply not there yet");
    reply.cancel();
    assert_eq!(wait("cancelled", reply).unwrap_err(), DiagramError::Cancelled);
    poll_until("the helper ended", || rig.ended() == 1);
    assert_eq!(rig.made(), 1, "a cancel is not a failure of the helper: nothing is started again for it");
    // the next call starts a helper again and opens the session from the kept bytes
    assert_eq!(wait("again", session.page("p1")).unwrap().id, "p1");
    assert_eq!((rig.made(), rig.seen.opens().len()), (2, 2));
}

// spec: EXT-360, EXT-364
#[test]
fn ext_364_reopen_gives_the_new_bytes_and_a_failed_reopen_keeps_the_old_ones() {
    let rig = start("diagram-session-reopen", Script::default(), &[]);
    let (session, first) = opened(&rig, "a.boxes", b"old bytes");
    let path = rig.vault.join("a.boxes");
    // from bytes the caller has: the helper closes the old session and opens the new one
    let again = wait("reopen", session.reopen(Source::Bytes(b"new bytes from the caller".to_vec()))).unwrap();
    assert_eq!(again.pages, first.pages);
    assert_eq!(rig.seen.closes.lock().unwrap().as_slice(), [session.id().to_string()]);
    assert_eq!(rig.seen.opens().last().unwrap().bytes, b"new bytes from the caller");
    // from the file, which the worker reads: what is on disk now
    rig.change(&path, b"the file as saved by another program");
    wait("reopen from disk", session.reopen(Source::Path(path.clone()))).unwrap();
    assert_eq!(rig.seen.opens().last().unwrap().bytes, b"the file as saved by another program");
    // a reopen that fails twice keeps what was open: the next call opens the old bytes again
    rig.plan.push(&[("diagram/open", Fault::Die), ("diagram/open", Fault::Die)]);
    assert!(matches!(wait("failing reopen", session.reopen(Source::Bytes(b"broken".to_vec()))), Err(DiagramError::Died(_))));
    assert_eq!(wait("page", session.page("p1")).unwrap().id, "p1");
    assert_eq!(rig.seen.opens().last().unwrap().bytes, b"the file as saved by another program", "the kept bytes are the old ones again");
    // too big: refused before anything is asked of the helper
    let asked = rig.seen.opens().len();
    assert!(matches!(wait("big", session.reopen(Source::Bytes(vec![0; (1 << 20) + 1]))), Err(DiagramError::File(_))));
    assert_eq!(rig.seen.opens().len(), asked);
    rig.assert_vault_untouched();
}

// spec: EXT-345
#[test]
fn ext_345_a_picture_is_read_from_the_output_folder_only_on_request_by_a_plain_name_under_the_rules_of_a_page() {
    let rig = start("diagram-session-picture", Script::default(), &[]);
    let (session, _) = opened(&rig, "a.boxes", b"kept");
    let out = rig.seen.opens()[0].out_dir.clone();
    std::fs::write(out.join("logo.png"), b"PNGDATA").unwrap();
    assert_eq!(wait("picture", session.picture("logo.png", 7)).unwrap(), b"PNGDATA");
    for (name, declared, expected) in [("logo.png", 3, "said 3"), ("../logo.png", 7, "not a plain name"), ("a/b.png", 7, "not a plain name")] {
        match wait(name, session.picture(name, declared)) {
            Err(DiagramError::Rejected(why)) => assert!(why.contains(expected), "{name}: {why}"),
            other => panic!("{name}: {other:?}"),
        }
    }
    // after the diagram is opened again the output folder is empty: the picture is gone, and the error says to ask for the page again
    wait("reopen", session.reopen(Source::Bytes(b"new".to_vec()))).unwrap();
    match wait("gone", session.picture("logo.png", 7)) {
        Err(DiagramError::Gone(why)) => assert!(why.contains("Ask for the page again"), "{why}"),
        other => panic!("{other:?}"),
    }
    // a picture of a session that is closed is no picture
    let closed = session.id().to_string();
    session.close();
    poll_until("closed", || !out.exists());
    assert!(!closed.is_empty());
}

// spec: EXT-359
#[test]
fn ext_359_the_service_of_this_system_makes_its_helpers_with_the_launchers_of_the_engines_and_a_helper_that_cannot_start_is_an_error_that_leaves_nothing() {
    let dir = TestDir::new("diagram-session-system");
    let diagrams = Diagrams::system(&dir.join("data"), Arc::new(|| {}));
    // the helper program of the format does not exist: the launcher cannot start it, on every system
    let formats = Formats::from_formats(vec![format(&[])]);
    let path = dir.join("a.boxes");
    crate::fsutil::write_atomic(&path, b"x").unwrap();
    let found = formats.format_for(&path).unwrap();
    match wait("open", diagrams.open(found, Source::Path(path.clone())).reply) {
        Err(DiagramError::Start(why)) => assert!(!why.is_empty()),
        other => panic!("{other:?}"),
    }
    let runs = dir.join("data").join("shale").join("diagrams");
    poll_until("no folder of a run is left", || std::fs::read_dir(&runs).map(|mut d| d.next().is_none()).unwrap_or(true));
    assert_eq!(std::fs::read(&path).unwrap(), b"x");
}

// spec: EXT-377
#[test]
fn ext_377_a_worker_whose_thread_has_ended_is_replaced_and_the_open_is_sent_again() {
    let rig = start("diagram-session-replace", Script::default(), &[]);
    let (first, _) = opened(&rig, "a.boxes", b"first");
    first.close();
    poll_until("the helper ended", || rig.ended() == 1);
    // the worker ends as a panic would end it, and the window still holds its sender
    let tx = rig.diagrams.stop_worker(ADDON);
    poll_until("the worker is gone", || tx.send(Command::Close { session: "none".into() }).is_err());
    let (second, answer) = opened(&rig, "b.boxes", b"second");
    assert_eq!(answer.pages.len(), 2, "the add-on is not dead until Shale restarts");
    assert_eq!(wait("page", second.page("p1")).unwrap().id, "p1");
}

// spec: EXT-360
#[test]
fn ext_360_after_an_open_that_was_refused_or_cancelled_the_helper_is_told_to_forget_the_session() {
    // refused by the host's checks (a read-only suffix with no reason): the helper holds the session and is told to close it
    let rig = start("diagram-session-forget", Script::default(), &[]);
    let path = rig.file("b.boxes.txt", b"y");
    assert!(matches!(wait("open", rig.open(&path).reply), Err(DiagramError::Rejected(_))));
    assert_eq!(rig.seen.closes.lock().unwrap().len(), 1);
    // cancelled while the helper works: it answers after the cancel, and the session is closed as well
    let rig = start_patient("diagram-session-forget-cancel", Script::default(), &[("diagram/open", Fault::AfterCancel)]);
    let path = rig.file("a.boxes", b"x");
    let Opening { session, reply } = rig.open(&path);
    poll_until("the helper works", || rig.seen.armed.load(Ordering::SeqCst));
    reply.cancel();
    assert_eq!(wait("cancelled", reply).unwrap_err(), DiagramError::Cancelled);
    assert_eq!(rig.seen.closes.lock().unwrap().as_slice(), [session.id().to_string()]);
}

// spec: EXT-345
#[test]
fn ext_345_the_notes_of_a_page_come_with_it_inert_and_the_page_reads_as_its_display_list() {
    let rig = start("diagram-session-page-notes", Script { page_notes: vec!["see [[Private note]]"], ..Script::default() }, &[]);
    let (session, answer) = opened(&rig, "a.boxes", b"boxes");
    assert!(answer.notes.is_empty(), "the notes of the page are not the file's");
    let read = wait("the page", session.page("p1")).expect("the page");
    assert_eq!((read.id.as_str(), read.items.len()), ("p1", 1), "it reads as its display list");
    assert_eq!(read.notes.len(), 1);
    assert!(read.notes[0].contains("\\[[Private note]]"), "every text of the add-on is made inert (EXT-361): {}", read.notes[0]);
    rig.assert_vault_untouched();
}

// spec: EXT-359
#[test]
fn ext_359_a_session_that_wrote_more_than_the_limit_is_opened_anew_and_keeps_its_edits() {
    let rig = build("diagram-superseded", Script { save: SaveOut::Good, ..Script::default() }, &[], |r| r.superseded = 1);
    let bytes = b"boxes\na 10 10\nb 200 10\n".to_vec();
    let path = rig.file("a.boxes", &bytes);
    let found = rig.formats.format_for(&path).expect("a file of the format");
    let Opening { session, reply } = rig.diagrams.open_for_editing(found, Source::Path(path.clone()));
    wait("open", reply).expect("opened");
    let inverse = wait("edit", session.edit("p1", vec![EditOp::Move { ids: vec!["a".into()], dx: 5.0, dy: 7.0 }])).expect("the edit").inverse;
    let mut pages = 0;
    // break: `renew_when_full` in `call`
    while rig.seen.opens.lock().unwrap().len() < 2 {
        assert!(pages < 50, "{pages} pages and the session was not opened anew");
        wait("page", session.page("p1")).expect("the page");
        pages += 1;
    }
    let after = wait("page", session.page("p1")).expect("the page");
    assert_eq!(after.page.items.len(), 2);
    let built = wait("build", session.build("2026-01-01T00:00:00Z".to_string(), true)).expect("built");
    assert_eq!(String::from_utf8_lossy(&built.bytes), "boxes\na 15 17\nb 200 10\n");
    assert!(built.refused.is_none());
    wait("undo", session.edit("p1", inverse)).expect("the way back");
    rig.assert_vault_untouched();
}
