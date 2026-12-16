//! A helper that does not list `sink-held-back` is not asked to push while a file is held back (EXT-200): it would ignore `held_back` and delete the copy it sent earlier.
use super::run::{push, Push, RunDirs};
use super::testkit::{decl, launcher as sink, plan_of, values, Script, Seen, ADDON};
use crate::busy::Cancel;
use shale_source_protocol::{feature, SinkHeld, SinkMode, SinkOutcome};
use std::sync::Arc;
use std::time::Duration;
use test_dir::TestDir;

fn no_progress(_: &shale_source_protocol::TaskProgress) {}

/// A job of the notes A and B with `held` held back.
fn job(dir: &TestDir, held: Vec<SinkHeld>) -> Push {
    let (vault, data) = (dir.join("vault"), dir.join("data"));
    std::fs::create_dir_all(&vault).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    let mut job = Push::new(ADDON, decl(), values("https://wiki.example"), vault, plan_of(dir, &[("A.md", "# A"), ("B.md", "# B")]), RunDirs::new(&data, ADDON, "push"));
    job.cancel_grace = Duration::from_millis(300);
    job.plan.held = held;
    job
}

fn held(note: &str, files: &[&str]) -> SinkHeld {
    SinkHeld { note: note.into(), files: files.iter().map(|f| (*f).to_string()).collect() }
}

fn new_helper() -> Script {
    Script { features: vec![feature::SINKS, feature::SINK_HELD_BACK], ..Script::default() }
}

fn asked(seen: &Arc<Seen>) -> bool {
    seen.params.lock().unwrap().is_some()
}

// spec: EXT-200
#[test]
fn ext_200_an_old_helper_is_not_asked_to_push_while_a_file_is_held_back_and_not_for_a_dry_run_either() {
    for dry_run in [false, true] {
        let dir = TestDir::new("held-old-refused");
        let (launcher, seen) = sink(Script::default());
        let mut j = job(&dir, vec![held("A.md", &["z_media/plan.pdf"]), held("B.md", &["z_media/plan.pdf", "z_media/other.pdf"])]);
        j.dry_run = dry_run;
        j.warnings = vec!["A.md: a line of the plan".to_string()];
        let report = push(launcher, j, &Cancel::default(), &no_progress).unwrap();
        assert_eq!(report.result.outcome, SinkOutcome::Failed, "dry run {dry_run}");
        let s = &report.result.summary;
        // the break: take the `Some(refused) => (refused, false)` arm out of `run::push` and the helper gets `sink/push` and deletes the copy
        assert!(!asked(&seen), "the helper never gets sink/push (dry run {dry_run})");
        assert!(s.starts_with("Nothing was sent: this add-on is too old.") && s.contains("2 file(s) must stay on the target"), "the files are counted once each: {s}");
        assert!(s.contains("Update the add-on, then push again."), "{s}");
        // the ordinary end of the run: the warning is a line and the folders are gone
        assert!(report.result.lines.iter().any(|l| l.text == "A.md: a line of the plan"), "{:?}", report.result.lines);
        assert_eq!(std::fs::read_dir(dir.join("data").join("shale").join("sinks").join(ADDON)).unwrap().count(), 0, "the run's folders are removed");
    }
}

// spec: EXT-200
#[test]
fn ext_200_an_old_helper_is_asked_as_before_when_nothing_is_held_and_a_new_one_when_something_is() {
    let dir = TestDir::new("held-old-nothing");
    let (launcher, seen) = sink(Script::default());
    let report = push(launcher, job(&dir, Vec::new()), &Cancel::default(), &no_progress).unwrap();
    // the break: refuse when `n` is zero (take `(n > 0)` out of `old_helper_refusal`) and an old helper is refused with nothing held
    assert!(asked(&seen) && report.result.outcome == SinkOutcome::Done, "{:?}", report.result);
    let dir = TestDir::new("held-new-held");
    let (launcher, seen) = sink(new_helper());
    let report = push(launcher, job(&dir, vec![held("A.md", &["z_media/plan.pdf"])]), &Cancel::default(), &no_progress).unwrap();
    // the break: take `n.has(feature::SINK_HELD_BACK)` out of `old_helper_refusal` and a helper that knows the list is refused too
    assert!(asked(&seen) && report.result.outcome == SinkOutcome::Done, "{:?}", report.result);
    assert_eq!(seen.params.lock().unwrap().clone().unwrap().held_back, vec![held("A.md", &["z_media/plan.pdf"])]);
}

// spec: EXT-200, EXT-151
#[test]
fn ext_200_a_push_of_only_some_notes_counts_the_held_files_of_those_notes() {
    let held_of_a = vec![held("A.md", &["z_media/plan.pdf"])];
    // only B is pushed: the file of A is not touched by the clean-up, so an old helper may go on
    let dir = TestDir::new("held-only-other");
    let (launcher, seen) = sink(Script::default());
    let mut j = job(&dir, held_of_a.clone());
    j.only = Some(vec!["B.md".to_string()]);
    let report = push(launcher, j, &Cancel::default(), &no_progress).unwrap();
    // the break: count the files of every note (drop the `chosen` filter of `held_files`) and this push is refused
    assert!(asked(&seen) && report.result.outcome == SinkOutcome::Done, "{:?}", report.result);
    // only A is pushed: refused, with its file
    let dir = TestDir::new("held-only-same");
    let (launcher, seen) = sink(Script::default());
    let mut j = job(&dir, held_of_a);
    j.only = Some(vec!["A.md".to_string()]);
    let report = push(launcher, j, &Cancel::default(), &no_progress).unwrap();
    // the break: return 0 from `held_files` for a push with `only` and the old helper is asked
    assert!(!asked(&seen) && report.result.outcome == SinkOutcome::Failed && report.result.summary.contains("1 file(s)"), "{:?}", report.result);
}

// spec: EXT-200
#[test]
fn ext_200_the_mode_files_is_not_refused_because_nothing_is_deleted_on_a_server() {
    let dir = TestDir::new("held-mode-files");
    let (launcher, seen) = sink(Script::default());
    let mut j = job(&dir, vec![held("A.md", &["z_media/plan.pdf"])]);
    j.mode = SinkMode::Files;
    let report = push(launcher, j, &Cancel::default(), &no_progress).unwrap();
    // the break: take `*mode == SinkMode::Files ||` out of `old_helper_refusal` and an export to a folder is refused
    assert!(asked(&seen) && report.result.outcome == SinkOutcome::Done, "{:?}", report.result);
}
