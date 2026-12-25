//! The run of a sink end to end in process with the test sink (EXT-133 to EXT-139): a helper that speaks the protocol reads the plan in pages,
//! asks for copies, reports progress, stops on Cancel and leaves its output, and the host takes it all, whatever the outcome.

use super::run::{check, push, Push, RunDirs};
use super::testkit::{decl, launcher as sink, plan_of, values, Script, ADDON};
use crate::busy::Cancel;
use crate::sinks::writeback::{state_path, status_path};
use crate::ui_test_support::poll_until;
use shale_source_protocol::framing::INTERNAL_ERROR;
use shale_source_protocol::{feature, LineLevel, SinkLine, SinkMode, SinkOutcome, SinkOverwrite};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::Duration;
use test_dir::TestDir;

struct Rig {
    dir: TestDir,
    vault: PathBuf,
    data: PathBuf,
}

fn rig(tag: &str) -> Rig {
    let dir = TestDir::new(tag);
    let (vault, data) = (dir.join("vault"), dir.join("data"));
    std::fs::create_dir_all(&vault).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    Rig { dir, vault, data }
}

impl Rig {
    fn job(&self, notes: &[(&str, &str)]) -> Push {
        let plan = plan_of(&self.dir, notes);
        let mut push = Push::new(ADDON, decl(), values("https://wiki.example"), self.vault.clone(), plan, RunDirs::new(&self.data, ADDON, "push"));
        push.cancel_grace = Duration::from_millis(300);
        push
    }
}

fn hash(c: char) -> String {
    c.to_string().repeat(64)
}

fn no_progress(_: &shale_source_protocol::TaskProgress) {}

// spec: EXT-133
#[test]
fn ext_133_the_helper_reads_the_plan_in_pages_asks_for_copies_and_the_run_takes_its_state_and_status() {
    let r = rig("sink-run-basic");
    let status = serde_json::json!({"at": 1_700_000_000, "entries": [{"entry": "A.md", "state": "in_sync", "sent": hash('a'), "text": "ok"}, {"entry": "Elsewhere.md", "state": "failed"}]}).to_string();
    let (launcher, seen) = sink(Script { state: Some(r#"{"A": {"version": "1.1"}}"#.into()), status: Some(status), ..Script::default() });
    let job = r.job(&[("A.md", "# A"), ("Folder/B.md", "# B"), ("C.md", "# C")]);
    let (input, output) = (job.dirs.input(), job.dirs.output());
    let heard = Mutex::new(Vec::new());
    let report = push(launcher, job, &Cancel::default(), &|p| heard.lock().unwrap().push(p.step.clone().unwrap_or_default())).unwrap();
    assert_eq!(report.result.outcome, SinkOutcome::Done, "{:?}", report.result);
    assert_eq!(report.result.outcome.exit_code(), 0);
    assert_eq!(report.result.counts[0].n, 3);
    assert!(!report.cancelled);
    // the helper got the plan in a page and the content of the three notes, each copied when it asked, nothing else
    assert_eq!(seen.pages.load(Ordering::SeqCst), 1);
    let mut got = seen.contents.lock().unwrap().clone();
    got.sort();
    assert_eq!(got, [("A.md".to_string(), b"# A".to_vec()), ("C.md".to_string(), b"# C".to_vec()), ("Folder/B.md".to_string(), b"# B".to_vec())]);
    assert!(seen.errors.lock().unwrap().is_empty());
    // the params carried the run, the sink's id, folders outside the vault and no secret
    let p = seen.params.lock().unwrap().clone().unwrap();
    assert_eq!((p.sink.as_str(), p.total, p.dry_run), ("push", 3, false));
    assert!(p.state.is_empty(), "no state of an earlier run");
    assert!(!p.input.starts_with(&*r.vault.to_string_lossy()), "the input folder is not in the vault");
    assert_eq!(p.settings["password"], serde_json::json!({"stored": false}));
    assert!(p.settings.get("enabled").is_none());
    // the progress of the helper reached the caller
    assert_eq!(heard.lock().unwrap().as_slice(), ["1 of 3", "2 of 3", "3 of 3"]);
    // what it left was taken (a key outside the plan is dropped, and said), and the folders of the run are gone
    assert_eq!(std::fs::read_to_string(state_path(&r.vault, ADDON, "push")).unwrap(), r#"{"A": {"version": "1.1"}}"#);
    let (st, _) = crate::push_status::model::read(&status_path(&r.vault, ADDON, "push")).unwrap().unwrap();
    assert_eq!(st.entries.iter().map(|e| e.entry.as_str()).collect::<Vec<_>>(), ["A.md"]);
    assert!(report.result.lines.iter().any(|l| l.level == LineLevel::Warn && l.text.contains("not in the plan")), "{:?}", report.result.lines);
    assert!(!input.exists() && !output.exists(), "the copies and the output are removed when the run ends");
    // the next run is given the state back
    let (launcher2, seen2) = sink(Script::default());
    push(launcher2, r.job(&[("A.md", "# A")]), &Cancel::default(), &no_progress).unwrap();
    assert_eq!(seen2.params.lock().unwrap().clone().unwrap().state, state_path(&r.vault, ADDON, "push").to_string_lossy());
}

// spec: EXT-139
#[test]
fn ext_139_a_helper_without_the_sinks_feature_is_not_asked_to_push_and_the_reason_says_to_update_together() {
    let r = rig("sink-run-no-feature");
    let (launcher, seen) = sink(Script { features: vec![], ..Script::default() });
    let report = push(launcher, r.job(&[("A.md", "# A")]), &Cancel::default(), &no_progress).unwrap();
    assert_eq!(report.result.outcome, SinkOutcome::Failed);
    assert!(report.result.summary.contains("update the add-on and Shale together"), "{}", report.result.summary);
    assert!(seen.params.lock().unwrap().is_none(), "sink/push was never sent");
    assert_eq!(shale_source_protocol::SinkOutcome::Failed.exit_code(), 1);
    // the feature is the one of the sink point
    assert_eq!(feature::SINKS, "sinks");
}

// spec: EXT-134
#[test]
fn ext_134_a_request_for_another_run_is_refused_and_an_entry_that_is_not_opened_is_never_copied() {
    let r = rig("sink-run-wrong");
    let (launcher, seen) = sink(Script { wrong_run: true, ..Script::default() });
    let report = push(launcher, r.job(&[("A.md", "# A")]), &Cancel::default(), &no_progress).unwrap();
    assert_eq!(report.result.outcome, SinkOutcome::Failed);
    assert!(seen.errors.lock().unwrap()[0].contains("not the run of this push"), "{:?}", seen.errors.lock().unwrap());
    // a helper that opens one of three entries has one copy made
    let (launcher, seen) = launcher_open(vec!["B.md".into()]);
    let report = push(launcher, r.job(&[("A.md", "a"), ("B.md", "b"), ("C.md", "c")]), &Cancel::default(), &no_progress).unwrap();
    assert_eq!(report.result.counts[0].n, 1);
    assert_eq!(seen.contents.lock().unwrap().len(), 1);
}

fn launcher_open(keys: Vec<String>) -> (Box<dyn crate::extension::launch::Launcher>, std::sync::Arc<super::testkit::Seen>) {
    sink(Script { open: Some(keys), ..Script::default() })
}

// spec: EXT-137
#[test]
fn ext_137_cancel_sends_tasks_cancel_the_helper_stops_between_two_units_and_what_it_wrote_is_taken() {
    let r = rig("sink-run-cancel");
    let (launcher, seen) = sink(Script { wait_for_cancel_after: Some(1), state: Some("{\"partial\": true}".into()), ..Script::default() });
    let cancel = Cancel::default();
    let job = r.job(&[("A.md", "a"), ("B.md", "b"), ("C.md", "c")]);
    let report = std::thread::scope(|s| {
        let running = s.spawn(|| push(launcher, job, &cancel, &no_progress));
        poll_until("the helper has sent progress of the first note", || seen.progress.load(Ordering::SeqCst) >= 1);
        cancel.cancel();
        running.join().unwrap().unwrap()
    });
    assert!(report.cancelled);
    assert_eq!(report.result.outcome, SinkOutcome::Partly);
    assert_eq!(report.result.outcome.exit_code(), 3);
    assert_eq!(seen.got_cancel.load(Ordering::SeqCst), 1);
    assert_eq!(seen.contents.lock().unwrap().len(), 1, "it stopped after the first unit");
    assert_eq!(std::fs::read_to_string(state_path(&r.vault, ADDON, "push")).unwrap(), "{\"partial\": true}", "the state of a cancelled run is taken");
}

// spec: EXT-137
#[test]
fn ext_137_a_helper_that_ignores_cancel_is_ended_after_the_grace_and_its_output_is_still_taken() {
    let r = rig("sink-run-ignore");
    let (launcher, seen) = sink(Script { wait_for_cancel_after: Some(1), ignore_cancel: true, state: Some("{\"kept\": 1}".into()), ..Script::default() });
    let cancel = Cancel::default();
    let report = std::thread::scope(|s| {
        let job = r.job(&[("A.md", "a"), ("B.md", "b")]);
        let running = s.spawn(|| push(launcher, job, &cancel, &no_progress));
        poll_until("progress", || seen.progress.load(Ordering::SeqCst) >= 1);
        cancel.cancel();
        running.join().unwrap().unwrap()
    });
    assert!(report.cancelled);
    assert_eq!(report.result.outcome, SinkOutcome::Partly);
    assert!(report.result.summary.contains("did not answer in time"), "{}", report.result.summary);
    assert_eq!(std::fs::read_to_string(state_path(&r.vault, ADDON, "push")).unwrap(), "{\"kept\": 1}");
}

// spec: SYNC-167
#[test]
fn sync_167_a_push_says_that_it_waits_for_the_files_and_goes_on_when_they_are_free() {
    let r = rig("sink-run-waits");
    let (launcher, _seen) = sink(Script { state: Some("{}".into()), ..Script::default() });
    let lock = Mutex::new(Some(crate::git::TreeLock::for_vault(&r.vault).try_hold().unwrap()));
    let said = Mutex::new(0);
    let report = push(launcher, r.job(&[("A.md", "a")]), &Cancel::default(), &|p| {
        if p.label == super::run::WAITING {
            *said.lock().unwrap() += 1;
            lock.lock().unwrap().take();
        }
    })
    .unwrap();
    assert_eq!(*said.lock().unwrap(), 1);
    assert_eq!(report.result.outcome, SinkOutcome::Done, "{:?}", report.result);
}

// spec: SYNC-167
#[test]
fn sync_167_cancel_ends_the_wait_for_the_files_before_anything_is_sent() {
    let r = rig("sink-run-wait-cancel");
    let (launcher, seen) = sink(Script::default());
    let _lock = crate::git::TreeLock::for_vault(&r.vault).try_hold().unwrap();
    let cancel = Cancel::default();
    let why = push(launcher, r.job(&[("A.md", "a")]), &cancel, &|_| cancel.cancel()).err().unwrap();
    assert!(why.contains("nothing was sent"), "{why}");
    assert!(seen.contents.lock().unwrap().is_empty());
}

// spec: SYNC-167
#[test]
fn sync_167_cancel_ends_the_wait_to_write_back_and_the_result_says_what_was_not_kept() {
    let r = rig("sink-run-wait-take");
    let (launcher, _seen) = sink(Script { wait_for_cancel_after: Some(1), state: Some("{}".into()), ..Script::default() });
    let lock = Mutex::new(None);
    let cancel = Cancel::default();
    let report = push(launcher, r.job(&[("A.md", "a"), ("B.md", "b")]), &cancel, &|p| {
        if p.label != super::run::WAITING && lock.lock().unwrap().is_none() {
            *lock.lock().unwrap() = crate::git::TreeLock::for_vault(&r.vault).try_hold();
            cancel.cancel();
        }
    })
    .unwrap();
    assert_eq!(report.result.outcome, SinkOutcome::Partly);
    assert!(report.result.lines.iter().any(|l| l.text.contains("was not kept")), "{:?}", report.result.lines);
    assert!(!state_path(&r.vault, ADDON, "push").exists());
}

// spec: EXT-138
#[test]
fn ext_138_the_output_of_a_failed_run_is_taken_and_the_result_keeps_the_helpers_lines() {
    let r = rig("sink-run-failed");
    let status = serde_json::json!({"at": 5, "entries": [{"entry": "A.md", "state": "refused", "sent": hash('a'), "text": "edited remotely"}]}).to_string();
    let (launcher, _) = sink(Script { outcome: SinkOutcome::Failed, status: Some(status), ..Script::default() });
    let report = push(launcher, r.job(&[("A.md", "a")]), &Cancel::default(), &no_progress).unwrap();
    assert_eq!(report.result.outcome, SinkOutcome::Failed);
    assert_eq!(report.result.outcome.exit_code(), 1);
    assert!(report.result.lines.iter().any(|l| l.text == "the server said no"));
    let (st, _) = crate::push_status::model::read(&status_path(&r.vault, ADDON, "push")).unwrap().unwrap();
    assert_eq!(st.entries[0].entry, "A.md");
    // a state with a key named like a secret field is dropped, said, and the vault gets no file for it
    let (launcher, _) = sink(Script { state: Some(r#"{"password": "x"}"#.into()), ..Script::default() });
    let report = push(launcher, r.job(&[("A.md", "a")]), &Cancel::default(), &no_progress).unwrap();
    assert!(report.result.lines.iter().any(|l| l.text.contains("state of the sink was not kept")), "{:?}", report.result.lines);
    assert!(!state_path(&r.vault, ADDON, "push").exists());
}

// spec: EXT-134
#[test]
fn ext_134_an_entry_over_its_limit_is_reported_in_the_result_and_the_others_go_on() {
    let r = rig("sink-run-left-out");
    let mut job = r.job(&[("A.md", "a"), ("Big.md", "b")]);
    // the limit of the sink is lower than the host's: the plan is built again with it
    let limits = shale_source_protocol::SinkLimits { note_bytes: Some(1), file_bytes: None };
    let items = vec![
        crate::sinks::plan::PlanEntry { entry: job.plan.page(0).entries[0].clone(), content: crate::sinks::plan::Content::Memory(b"a".to_vec()) },
        crate::sinks::plan::PlanEntry { entry: shale_source_protocol::SinkEntry { size: 2, key: "Big.md".into(), ..job.plan.page(0).entries[1].clone() }, content: crate::sinks::plan::Content::Memory(b"bb".to_vec()) },
    ];
    job.plan = crate::sinks::plan::Plan::build(items, &limits).unwrap();
    let (launcher, _) = sink(Script::default());
    let report = push(launcher, job, &Cancel::default(), &no_progress).unwrap();
    assert_eq!(report.left_out, 1);
    assert!(report.result.lines.iter().any(|l| l.text.starts_with("Big.md is not sent: too big")), "{:?}", report.result.lines);
}

// spec: EXT-530
#[test]
fn ext_530_a_run_whose_output_is_over_a_limit_has_failed_with_the_reason_and_exports_nothing() {
    let r = rig("sink-run-export-limit");
    for (depth, outcome) in [(32, SinkOutcome::Done), (33, SinkOutcome::Failed)] {
        let (launcher, _) = sink(Script { output_depth: depth, ..Script::default() });
        let to = r.dir.join(format!("export-{depth}"));
        let mut job = r.job(&[("A.md", "# A")]);
        (job.mode, job.export_to) = (SinkMode::Files, Some(to.clone()));
        let report = push(launcher, job, &Cancel::default(), &no_progress).unwrap();
        assert_eq!(report.result.outcome, outcome, "{:?}", report.result.lines);
        assert_eq!(to.exists(), outcome == SinkOutcome::Done);
        assert_eq!(report.result.lines.iter().any(|l| l.level == LineLevel::Error && l.text.contains("folders inside one another")), outcome == SinkOutcome::Failed, "{:?}", report.result.lines);
    }
}

// spec: EXT-134
#[test]
fn ext_134_the_helper_is_told_the_name_of_the_vault_folder_and_no_path() {
    let r = rig("sink-run-vault-name");
    let (launcher, seen) = sink(Script::default());
    let job = r.job(&[("A.md", "# A")]);
    push(launcher, job, &Cancel::default(), &no_progress).unwrap();
    let told = seen.params.lock().unwrap().clone().unwrap();
    assert_eq!(told.vault_name, "vault", "the last part of the vault's path");
    assert!(!serde_json::to_string(&told).unwrap().contains(&r.vault.to_string_lossy().into_owned()), "no path of the vault is in what the helper got");
}

// spec: EXT-140
#[test]
fn ext_140_check_the_connection_asks_the_helper_for_one_line_and_cancel_stops_it() {
    let (launcher, _) = sink(Script { check_line: "Test 1.0 answers\nat the address\u{7}".into(), ..Script::default() });
    let answer = check(launcher, ADDON, &decl(), &values("https://wiki.example"), std::path::Path::new("Office"), &Cancel::default()).unwrap();
    assert!(answer.ok);
    assert_eq!(answer.text, "Test 1.0 answers at the address", "one line of plain text");
    // a helper without the feature is not asked
    let (launcher, _) = sink(Script { features: vec![], ..Script::default() });
    let why = check(launcher, ADDON, &decl(), &values("https://wiki.example"), std::path::Path::new("Office"), &Cancel::default()).unwrap_err();
    assert!(why.contains("update the add-on and Shale together"), "{why}");
}

// spec: EXT-151
#[test]
fn ext_151_an_unknown_key_twice_and_1001_keys_are_refused_before_the_helper_starts() {
    let r = rig("sink-run-only-refused");
    let many: Vec<String> = (0..=shale_source_protocol::MAX_ONLY).map(|i| format!("n{i}.md")).collect();
    for only in [vec!["Nowhere.md".to_string()], vec!["A.md".to_string(), "A.md".to_string()], many] {
        let (launcher, seen) = sink(Script::default());
        let mut job = r.job(&[("A.md", "# A"), ("B.md", "# B")]);
        job.only = Some(only);
        let (input, base) = (job.dirs.input(), job.dirs.base.clone());
        let why = push(launcher, job, &Cancel::default(), &no_progress).unwrap_err();
        assert!(why.starts_with("only: "), "{why}");
        assert!(seen.params.lock().unwrap().is_none(), "the helper was not asked");
        assert!(!input.exists() && !base.exists(), "no folder of the run was made");
    }
}

// spec: EXT-151
#[test]
fn ext_151_the_helper_gets_the_whole_plan_and_only_the_chosen_notes_are_opened_and_the_status_keeps_the_other_marks() {
    let r = rig("sink-run-only");
    // an earlier full run left B in sync
    let kept = serde_json::json!({"at": 1, "entries": [{"entry": "B.md", "state": "in_sync", "sent": hash('b')}]}).to_string();
    crate::push_status::model::write(&status_path(&r.vault, ADDON, "push"), &crate::push_status::model::Status::parse(kept.as_bytes()).unwrap().0).unwrap();
    // the helper asks for both notes, and says A is in sync and B too
    let status = serde_json::json!({"at": 2, "entries": [{"entry": "A.md", "state": "in_sync", "sent": hash('a')}, {"entry": "B.md", "state": "failed"}]}).to_string();
    let (launcher, seen) = sink(Script { open: Some(vec!["A.md".into(), "B.md".into()]), status: Some(status), ..Script::default() });
    let mut job = r.job(&[("A.md", "# A"), ("B.md", "# B")]);
    job.only = Some(vec!["A.md".to_string()]);
    let report = push(launcher, job, &Cancel::default(), &no_progress).unwrap();
    assert_eq!(report.result.outcome, SinkOutcome::Done, "{:?}", report.result);
    let p = seen.params.lock().unwrap().clone().unwrap();
    assert_eq!((p.total, p.only.as_deref()), (2, Some(&["A.md".to_string()][..])), "the plan is the whole one and `only` is told");
    assert_eq!(seen.pages.load(Ordering::SeqCst), 1);
    let opened: Vec<String> = seen.contents.lock().unwrap().iter().map(|(k, _)| k.clone()).collect();
    assert_eq!(opened, ["A.md"], "only the chosen note was copied");
    let errors = seen.errors.lock().unwrap().clone();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("B.md") && errors[0].contains("not one of the notes of this push"), "{errors:?}");
    let (st, _) = crate::push_status::model::read(&status_path(&r.vault, ADDON, "push")).unwrap().unwrap();
    let marks: Vec<(String, Option<String>)> = st.entries.iter().map(|e| (e.entry.clone(), e.sent.clone())).collect();
    assert_eq!(marks, [("B.md".to_string(), Some(hash('b'))), ("A.md".to_string(), Some(hash('a')))], "B keeps its mark, A's is new");
}

// spec: EXT-156, XWIKI-159
#[test]
fn ext_156_the_push_and_its_dry_run_carry_outside_whatever_only_says() {
    use shale_source_protocol::{SinkMode, SinkOutside};
    let r = rig("sink-run-outside");
    let outside = vec![SinkOutside { key: "Left/B.md".into(), sha256: hash('b') }];
    // the export to a folder carries the list as well (XWIKI-159, #1208)
    for (dry_run, mode) in [(false, SinkMode::Push), (true, SinkMode::Push), (false, SinkMode::Files), (true, SinkMode::Files)] {
        let (launcher, seen) = sink(Script::default());
        let mut job = r.job(&[("A.md", "# A")]);
        job.mode = mode.clone();
        job.plan.outside = outside.clone();
        job.plan.outside_truncated = true;
        job.dry_run = dry_run;
        // `only` does not narrow the list
        job.only = Some(vec!["A.md".to_string()]);
        push(launcher, job, &Cancel::default(), &no_progress).unwrap();
        let p = seen.params.lock().unwrap().clone().unwrap();
        assert!(p.mode == mode, "the mode of the run");
        assert_eq!((p.dry_run, p.total, p.outside, p.outside_truncated), (dry_run, 1, outside.clone(), true), "the whole list in the run and in the dry run");
        let opened: Vec<String> = seen.contents.lock().unwrap().iter().map(|(k, _)| k.clone()).collect();
        assert_eq!(opened, ["A.md"], "the note outside is no entry: the helper is never offered it, nothing of it is copied");
    }
}

// spec: EXT-329, XWIKI-186
#[test]
fn ext_329_a_helper_without_sink_review_is_never_sent_an_overwrite_and_the_run_does_not_start() {
    let r = rig("sink-run-no-review");
    let (launcher, seen) = sink(Script { features: vec![feature::SINKS], ..Script::default() });
    let mut job = r.job(&[("A.md", "# A")]);
    job.only = Some(vec!["A.md".into()]);
    job.overwrite = vec![SinkOverwrite { key: "A.md".into(), version: "1.2".into(), modified: "m".into(), remote_sha256: hash('a'), new_sha256: hash('b'), files: vec![] }];
    let report = push(launcher, job, &Cancel::default(), &no_progress).unwrap();
    assert_eq!(report.result.outcome, SinkOutcome::Failed);
    assert!(report.result.summary.contains("cannot overwrite a page") && report.result.summary.contains("nothing was written"), "{}", report.result.summary);
    assert!(seen.params.lock().unwrap().is_none(), "sink/push was never sent: nothing is overwritten and nothing silently left out");
    // a helper that lists the review gets the confirmation as it is
    let (launcher, seen) = sink(Script { features: vec![feature::SINKS, feature::SINK_REVIEW], ..Script::default() });
    let mut job = r.job(&[("A.md", "# A")]);
    job.only = Some(vec!["A.md".into()]);
    job.overwrite = vec![SinkOverwrite { key: "A.md".into(), version: "1.2".into(), modified: "m".into(), remote_sha256: hash('a'), new_sha256: hash('b'), files: vec![] }];
    push(launcher, job, &Cancel::default(), &no_progress).unwrap();
    assert_eq!(seen.params.lock().unwrap().clone().unwrap().overwrite.len(), 1);
}

// spec: EXT-200
#[test]
fn ext_200_the_push_and_its_dry_run_carry_the_files_held_back_and_never_open_them() {
    use shale_source_protocol::SinkHeld;
    let r = rig("sink-run-held");
    let held = vec![SinkHeld { note: "A.md".into(), files: vec!["z_media/plan.pdf".into()] }];
    // (a helper that lists `sink-held-back`: an older one is refused, EXT-200)
    let knows = || Script { features: vec![feature::SINKS, feature::SINK_HELD_BACK], ..Script::default() };
    for dry_run in [false, true] {
        let (launcher, seen) = sink(knows());
        let mut job = r.job(&[("A.md", "# A")]);
        job.plan.held = held.clone();
        job.dry_run = dry_run;
        push(launcher, job, &Cancel::default(), &no_progress).unwrap();
        // the break: leave `held_back` out of the params in `run::push` and the helper is not told, so it deletes the file it sent earlier
        let p = seen.params.lock().unwrap().clone().unwrap();
        assert_eq!(p.held_back, held, "in the run and in the dry run (dry_run {dry_run})");
        let opened: Vec<String> = seen.contents.lock().unwrap().iter().map(|(k, _)| k.clone()).collect();
        assert_eq!(opened, ["A.md"], "a held-back file is no entry: nothing of it is copied");
    }
    // none held: the field is empty
    let (launcher, seen) = sink(Script::default());
    push(launcher, r.job(&[("A.md", "# A")]), &Cancel::default(), &no_progress).unwrap();
    assert!(seen.params.lock().unwrap().clone().unwrap().held_back.is_empty());
}

// spec: EXT-201
#[test]
fn ext_201_a_push_whose_line_is_too_long_says_so_in_its_own_words_and_the_helper_is_never_asked() {
    let r = rig("sink-run-too-long");
    let (launcher, seen) = sink(Script::default());
    let mut job = r.job(&[("A.md", "# A")]);
    job.values.insert("note".to_string(), serde_json::Value::String("x".repeat(shale_source_protocol::framing::MAX_LINE)));
    let report = push(launcher, job, &Cancel::default(), &no_progress).unwrap();
    let s = &report.result.summary;
    // the break: take the `MESSAGE_TOO_LONG` arm out of `ask_push` and the result blames the add-on: "the add-on stopped the push"
    assert!(s.starts_with("Nothing was sent: what Shale has to tell the add-on about this push is too long (") && s.contains("bytes, at most 1048576"), "{s}");
    assert!(!s.contains("stopped"), "{s}");
    assert!(!s.contains("xxxx"), "no content: {s}");
    assert_eq!(report.result.outcome, SinkOutcome::Failed);
    assert!(seen.params.lock().unwrap().is_none(), "the helper never got sink/push");
}

// spec: EXT-201
#[test]
fn ext_201_the_hosts_own_code_in_an_answer_of_the_add_on_is_the_add_ons_error_and_not_nothing_was_sent() {
    let r = rig("sink-run-own-code");
    let (launcher, _) = sink(Script { push_error: Some(shale_source_protocol::framing::MESSAGE_TOO_LONG), ..Script::default() });
    let report = push(launcher, r.job(&[("A.md", "# A")]), &Cancel::default(), &no_progress).unwrap();
    // the break: take the `MESSAGE_TOO_LONG` test out of the answer arm of `on_message` (host.rs) and `ask_push` says "Nothing was sent" although the add-on may have sent pages
    // (nothing was written, so it is not known whether anything was sent, EXT-203)
    assert!(report.result.summary.starts_with("the add-on stopped the push: an error of the add-on."), "{}", report.result.summary);
    assert!(!report.result.summary.contains("Nothing was sent"), "{}", report.result.summary);
}

// spec: EXT-159
#[test]
fn ext_159_the_warnings_of_the_plan_are_in_the_result_of_the_window_and_the_command_line_leaves_the_field_empty() {
    let r = rig("sink-run-plan-warnings");
    let (launcher, _) = sink(Script::default());
    let mut job = r.job(&[("A.md", "# A")]);
    assert!(job.warnings.is_empty(), "the command line prints the warnings of the plan itself and leaves it empty");
    job.warnings = vec!["A.md: the mermaid block 1 cannot be drawn and stays as its source".to_string()];
    let report = push(launcher, job, &Cancel::default(), &no_progress).unwrap();
    let told: Vec<&str> = report.result.lines.iter().filter(|l| l.level == LineLevel::Warn).map(|l| l.text.as_str()).collect();
    assert_eq!(told, ["A.md: the mermaid block 1 cannot be drawn and stays as its source"], "once, as a warning");
    // without the field the result has no such line
    let (launcher, _) = sink(Script::default());
    let report = push(launcher, r.job(&[("A.md", "# A")]), &Cancel::default(), &no_progress).unwrap();
    assert!(report.result.lines.iter().all(|l| !l.text.contains("cannot be drawn")), "{:?}", report.result.lines);
}

// spec: EXT-159
#[test]
fn ext_159_a_note_the_gate_refused_is_said_once_as_not_sent_and_a_push_of_only_that_note_is_refused_with_the_reason() {
    use crate::sinks::plan::LeftOut;
    let r = rig("sink-run-refused-note");
    let refused = || LeftOut { key: "Open.md".into(), reason: "the comment that starts with %% in line 3 is never closed".into(), note: true };
    let (launcher, _) = sink(Script::default());
    let mut job = r.job(&[("A.md", "# A")]);
    job.plan.left_out.push(refused());
    let report = push(launcher, job, &Cancel::default(), &no_progress).unwrap();
    let told: Vec<&str> = report.result.lines.iter().filter(|l| l.text.contains("Open.md")).map(|l| l.text.as_str()).collect();
    assert_eq!(told, ["Open.md is not sent: the comment that starts with %% in line 3 is never closed"], "once");
    assert_eq!(report.left_out, 1);
    // only that note: no helper is started, and the reason is the answer
    let (launcher, seen) = sink(Script::default());
    let mut job = r.job(&[("A.md", "# A")]);
    job.plan.left_out.push(refused());
    job.only = Some(vec!["Open.md".to_string()]);
    let why = push(launcher, job, &Cancel::default(), &no_progress).unwrap_err();
    assert_eq!(why, "only: Open.md is not sent: the comment that starts with %% in line 3 is never closed");
    assert!(seen.params.lock().unwrap().is_none(), "the helper was never asked");
}

fn status_of_a_refusal() -> String {
    serde_json::json!({"at": 5, "entries": [{"entry": "A.md", "state": "refused", "sent": hash('a'), "text": "edited remotely"}]}).to_string()
}

// spec: EXT-203, EXT-202
#[test]
fn ext_203_a_push_whose_add_on_gave_no_result_after_it_wrote_its_state_or_status_is_partly_and_not_failed() {
    for (tag, state, status) in [("state", Some(r#"{"A": {"version": "1.1"}}"#.to_string()), None), ("status", None, Some(status_of_a_refusal()))] {
        // an add-on that answers with an error (the SDK's answer for a result over one line) and one that ends without a word
        for ends in [false, true] {
            let r = rig(&format!("sink-run-no-result-{tag}-{ends}"));
            let script = Script { state: state.clone(), status: status.clone(), error_after_work: (!ends).then_some(INTERNAL_ERROR), end_after_work: ends, ..Script::default() };
            let (launcher, _) = sink(script);
            let report = push(launcher, r.job(&[("A.md", "# A")]), &Cancel::default(), &no_progress).unwrap();
            let s = &report.result.summary;
            // the break: make `say_no_result` test `false` instead of `taken.state || taken.status`: the push is then Failed
            assert_eq!(report.result.outcome, SinkOutcome::Partly, "{tag} {ends}: {s}");
            assert_eq!(report.result.outcome.exit_code(), 3);
            assert!(s.starts_with("Some notes may have been sent: the add-on gave no result ("), "{s}");
            // the break: say both sentences whatever was taken: a state alone then claims that the file list shows what was sent
            let (said_state, said_status, late) = (s.contains("the next push leaves those notes alone"), s.contains("the file list shows what was sent"), s.contains("A note sent just before the end may be refused at the next push."));
            assert_eq!((said_state, said_status, late), (state.is_some(), status.is_some(), state.is_some()), "{s}");
            assert!(s.chars().count() < 500, "{}", s.chars().count());
            assert!(!s.to_lowercase().contains("failed") && !s.contains("Nothing was sent"), "{s}");
            if !ends {
                assert!(s.contains("the answer was not sent"), "the add-on's own reason stays readable: {s}");
            }
            assert_eq!(state_path(&r.vault, ADDON, "push").is_file(), state.is_some(), "what the add-on recorded is kept");
            assert_eq!(status_path(&r.vault, ADDON, "push").is_file(), status.is_some());
        }
    }
}

// spec: EXT-203
#[test]
fn ext_203_a_push_whose_add_on_gave_no_result_and_left_nothing_stays_failed_and_says_it_is_not_known_what_was_sent() {
    for ends in [false, true] {
        let r = rig(&format!("sink-run-no-result-nothing-{ends}"));
        let (launcher, _) = sink(Script { error_after_work: (!ends).then_some(INTERNAL_ERROR), end_after_work: ends, ..Script::default() });
        let report = push(launcher, r.job(&[("A.md", "# A")]), &Cancel::default(), &no_progress).unwrap();
        let s = &report.result.summary;
        assert_eq!(report.result.outcome, SinkOutcome::Failed, "{s}");
        assert_eq!(report.result.outcome.exit_code(), 1);
        // the break: leave the `else` branch of `say_no_result` empty: the summary is then the bare error and says nothing of what was sent
        assert!(s.ends_with("It is not known whether any note was sent: do a dry run before you push again."), "{s}");
        assert!(!s.contains("Nothing was sent") && !s.contains("nothing was sent"), "{s}");
        assert!(s.starts_with("the add-on stopped the push: "), "the reason stays readable: {s}");
    }
}

// spec: EXT-203
#[test]
fn ext_203_a_dry_run_and_the_mode_files_keep_their_words_and_their_outcome_whatever_the_add_on_wrote() {
    let state = Some(r#"{"A": {"version": "1.1"}}"#.to_string());
    let r = rig("sink-run-no-result-dry");
    let (launcher, _) = sink(Script { state: state.clone(), error_after_work: Some(INTERNAL_ERROR), ..Script::default() });
    let mut job = r.job(&[("A.md", "# A")]);
    job.dry_run = true;
    let report = push(launcher, job, &Cancel::default(), &no_progress).unwrap();
    // the break: leave `!job.dry_run` out of the test before `say_no_result`: a dry run then reads Partly with the words of a real push
    assert_eq!((report.result.outcome.clone(), report.result.summary.as_str()), (SinkOutcome::Failed, "the add-on stopped the push: the answer was not sent"));
    let r = rig("sink-run-no-result-files");
    let (launcher, _) = sink(Script { state, error_after_work: Some(INTERNAL_ERROR), ..Script::default() });
    let mut job = r.job(&[("A.md", "# A")]);
    job.mode = SinkMode::Files;
    let report = push(launcher, job, &Cancel::default(), &no_progress).unwrap();
    assert_eq!((report.result.outcome.clone(), report.result.summary.as_str()), (SinkOutcome::Failed, "the add-on stopped the push: the answer was not sent"));
}

// spec: EXT-203, EXT-137
#[test]
fn ext_203_an_older_add_on_with_more_than_2000_lines_that_still_fit_the_wire_keeps_its_errors_and_the_hosts_warnings_and_says_what_is_left_out() {
    let r = rig("sink-run-many-lines");
    let line = |level, text: String| SinkLine { level, entry: None, text, url: None };
    let mut extra: Vec<SinkLine> = (0..2400).map(|i| line(LineLevel::Info, format!("created page {i}"))).collect();
    extra.extend((0..7).map(|i| line(LineLevel::Error, format!("refused page {i}: edited in the wiki"))));
    let (launcher, _) = sink(Script { extra_lines: extra, ..Script::default() });
    let mut job = r.job(&[("A.md", "# A")]);
    job.warnings = vec!["B.md is left out by Shale".to_string()];
    let report = push(launcher, job, &Cancel::default(), &no_progress).unwrap();
    let lines = &report.result.lines;
    // the break: cut the lines in list order again (`truncate(MAX_LINES)` in `SinkResult::cleaned`): the seven refused notes at the end are gone
    assert_eq!(lines.iter().filter(|l| l.level == LineLevel::Error && l.text.starts_with("refused page")).count(), 7);
    assert!(lines.iter().any(|l| l.text == "B.md is left out by Shale"), "the host's own warning is kept");
    assert_eq!(lines.len(), shale_source_protocol::MAX_LINES);
    // the helper's result was cut once and the host's lines made a second cut: each says how many are left out, the first of them first
    let said: Vec<&str> = lines.iter().map(|l| l.text.as_str()).filter(|t| t.contains("not shown")).collect();
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[0].ends_with("others") && said[1].ends_with("others"), "{said:?}");
    assert_eq!(lines[0].text, said[0]);
}

// spec: EXT-203
#[test]
fn ext_203_the_words_of_a_push_with_no_result_stay_under_the_500_characters_of_a_summary_with_the_longest_reason() {
    use crate::sinks::writeback::Taken;
    for (state, status) in [(true, false), (false, true), (true, true)] {
        let mut result = super::run::failed("x", SinkOutcome::Failed);
        // the break: raise the 260 in `say_no_result` to 600: the summary is then cut by `cleaned` in the middle of the sentence that follows the reason
        super::run::say_no_result(&mut result, &"y".repeat(900), &Taken { state, status, lines: Vec::new() });
        assert!(result.summary.chars().count() < 500, "{}", result.summary.chars().count());
        assert!(result.summary.ends_with('.') && result.summary.contains("What it had recorded was kept: "), "{}", result.summary);
    }
}

// spec: EXT-204
#[test]
fn ext_204_the_push_and_its_dry_run_tell_the_notes_left_out_bounded_and_an_orphan_that_an_older_helper_made_of_one_is_dropped_from_the_status() {
    use crate::sinks::plan::LeftOut;
    let r = rig("sink-run-left-out");
    let left = |key: &str| LeftOut { key: key.into(), reason: "the comment that starts with %% in line 3 is never closed".into(), note: true };
    // an older helper calls the note that was left out gone: it writes an orphan entry for it, and for a note that is really gone
    let status = serde_json::json!({"at": 1_700_000_000, "entries": [{"entry": "A.md", "state": "in_sync", "sent": hash('a'), "text": "ok"}, {"entry": "Open.md", "state": "orphan", "text": "Main.Open"}, {"entry": "Gone.md", "state": "orphan", "text": "Main.Gone"}]}).to_string();
    for dry_run in [false, true] {
        let (launcher, seen) = sink(Script { status: Some(status.clone()), ..Script::default() });
        let mut job = r.job(&[("A.md", "# A")]);
        job.plan.left_out = vec![left("Open.md"), LeftOut { key: "pic.png".into(), reason: "too big".into(), note: false }];
        job.plan.outside_refused = vec!["Other/Bad.md".to_string()];
        job.dry_run = dry_run;
        push(launcher, job, &Cancel::default(), &no_progress).unwrap();
        // the break: leave `left_out` out of the params in `run::push` and the helper calls the note gone
        let p = seen.params.lock().unwrap().clone().unwrap();
        assert_eq!((p.left_out, p.left_out_truncated), (vec!["Open.md".to_string(), "Other/Bad.md".to_string()], false), "notes only, by key (dry run {dry_run})");
    }
    // the status: the orphan of the note that was left out is dropped, the one of the note that is gone stays
    let (st, _) = crate::push_status::model::read(&status_path(&r.vault, ADDON, "push")).unwrap().unwrap();
    // the break: take the `scope.left_out` test out of `take_status` and Open.md is an orphan in the file list
    assert_eq!(st.entries.iter().map(|e| e.entry.as_str()).collect::<Vec<_>>(), ["A.md", "Gone.md"]);
    // too many: the first ones by key, and the list says it is cut
    let (launcher, seen) = sink(Script::default());
    let mut job = r.job(&[("A.md", "# A")]);
    job.plan.left_out = (0..shale_source_protocol::MAX_LEFT_OUT + 5).map(|i| left(&format!("n{i:05}.md"))).collect();
    push(launcher, job, &Cancel::default(), &no_progress).unwrap();
    let p = seen.params.lock().unwrap().clone().unwrap();
    assert!(p.left_out_truncated && p.left_out.len() == shale_source_protocol::MAX_LEFT_OUT && p.left_out[0] == "n00000.md", "{} {}", p.left_out.len(), p.left_out_truncated);
}
