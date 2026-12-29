//! The update of the groups in closed notes while another program saves a note (PPL-046, DATA-003, #1430): the job replaces a note only if it still holds the
//! bytes that were read; when it does not, the note is read again and the change applied to the new text, at most `NOTE_TRIES` times, then the note is reported. The
//! other program acts in the moment between the read and the replace (the fault hooks of `shale-fsio`, per thread: `run_batch` is called on the test thread).

use super::*;
use crate::vault::race_tests::{hidden_in, saves, their_moments, Theirs};
use crate::vault::NOTE_TRIES;
use shale_fsio::fault::{self, Fault, Step};
use std::collections::HashMap;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};

const BOOK: &str = "Adressbuch";
const MEETING: &str = "# Meeting\n\n> [!group] [[Team A]]\n> - [[Ben]]\n> - [[Anna]]\n\nEnd\n";
const REMOVED_ANNA: &str = "> - ~~[[Anna]]~~ (removed 2026-12-14)";

fn person(name: &str) -> PathBuf {
    Path::new(BOOK).join(format!("{name}.md"))
}

/// The batch that takes Anna out of the block of Team A in `Meeting.md` of the vault `root`.
fn batch(root: &Path) -> Batch {
    let change = Change { group: person("Team A"), removed: vec![person("Anna")], ..Change::default() };
    let resolve: HashMap<String, PathBuf> = ["Team A", "Anna", "Ben"].iter().map(|n| (n.to_string(), person(n))).collect();
    let plan = update::NotePlan { rel: PathBuf::from("Meeting.md"), changes: vec![change], resolve, links: HashMap::new() };
    Batch { root: root.to_path_buf(), failed: Default::default(), plans: vec![plan], date: "2026-12-14".into(), run: 0, words: Words { removed: "removed".into(), added: "added".into(), changed: "changed".into() } }
}

fn dir(tag: &str) -> test_dir::TestDir {
    let d = test_dir::TestDir::new(&format!("group-race-{tag}"));
    fs::write(d.join("Meeting.md"), MEETING).unwrap();
    d
}

/// Run the job with the other program's moments armed.
fn run_with(d: &Path, theirs: &[Theirs], plain: bool) -> update::Done {
    let armed = their_moments(&d.join("Meeting.md"), theirs, plain, 0);
    let done = run_batch(&TreeLock::default(), TREE_WAIT, &batch(d), &Gate::default(), None).unwrap();
    drop(armed);
    done
}

// spec: PPL-046, DATA-003
#[test]
fn ppl_046_a_closed_note_that_another_program_saved_meanwhile_gets_the_change_applied_to_their_text_and_both_stay() {
    for plain in [false, true] {
        let d = dir(&format!("both-{plain}"));
        if !plain && !shale_fsio::exchange_supported(&d) {
            continue;
        }
        let theirs = MEETING.replace("End\n", "End\n\nTheir line\n");
        // the break: in `run_batch` write with `fsutil::write_atomic_in(root, &abs, text.as_bytes())` (the unchecked write): their line is gone and `read` is 1
        let done = run_with(&d, &[saves(&theirs)], plain);
        let now = fs::read_to_string(d.join("Meeting.md")).unwrap();
        assert!(now.contains("Their line") && now.contains(REMOVED_ANNA), "both, plain {plain}: {now}");
        assert_eq!((done.read, done.written.len(), done.failed.len()), (2, 1, 0), "read again, written once, plain {plain}");
        assert_eq!(done.written[0].1, now, "what is reported as written is what is on disk");
        assert!(hidden_in(&d).is_empty());
    }
}

// spec: PPL-046, DATA-003
#[test]
fn ppl_046_a_note_that_another_program_overtakes_at_every_try_is_reported_and_their_last_text_stays_whole() {
    for plain in [false, true] {
        let d = dir(&format!("every-{plain}"));
        if !plain && !shale_fsio::exchange_supported(&d) {
            continue;
        }
        let texts: Vec<String> = (0..NOTE_TRIES).map(|i| MEETING.replace("End\n", &format!("End {i}\n"))).collect();
        let theirs: Vec<Theirs> = texts.iter().map(|t| saves(t)).collect();
        // the break: in `update::update_note` read `for _ in 0..1` instead of `0..NOTE_TRIES` (one read), or let the loop end with `Ok(None)` (no failure is reported)
        let done = run_with(&d, &theirs, plain);
        assert_eq!(done.read, NOTE_TRIES, "the number of tries is the constant, plain {plain}");
        assert!(done.written.is_empty());
        assert_eq!(done.failed.len(), 1, "{:?}", done.failed);
        assert_eq!(done.failed[0].0, PathBuf::from("Meeting.md"));
        assert!(done.failed[0].1.contains("another program"), "{:?}", done.failed);
        assert_eq!(fs::read_to_string(d.join("Meeting.md")).unwrap(), texts[NOTE_TRIES - 1], "their last text stays, whole");
        assert!(hidden_in(&d).is_empty());
    }
}

// spec: PPL-046, DATA-003
#[test]
fn ppl_046_a_note_that_is_deleted_between_the_read_and_the_replace_is_reported_and_not_made_again() {
    for plain in [false, true] {
        let d = dir(&format!("gone-{plain}"));
        if !plain && !shale_fsio::exchange_supported(&d) {
            continue;
        }
        // the break: in `replace_note_file` call `fsutil::replace_if_unchanged_in(root, &abs, Some(read), &bytes)` (which writes a deleted file anew)
        let done = run_with(&d, &[None], plain);
        assert!(done.written.is_empty(), "plain {plain}");
        assert_eq!(done.failed.len(), 1, "{:?}", done.failed);
        assert!(!d.join("Meeting.md").exists(), "the deleted note was made again");
        assert!(hidden_in(&d).is_empty());
    }
}

// spec: PPL-057
#[test]
fn ppl_057_a_write_that_began_holds_the_gate_so_a_stop_waits_for_it_and_knows_the_note() {
    let d = dir("gate");
    let (gate, held) = (Arc::new(Gate::default()), Arc::new(AtomicBool::new(false)));
    let (seen, at_the_write) = (held.clone(), gate.clone());
    // in the middle of the replace: is the lock that `Gate::stop` takes held by the write
    let armed = fault::arm(Step::ProbeExchange, 0, Fault::Unsupported);
    fault::also(Step::ReadBack, 0, Fault::Run(Box::new(move || seen.store(at_the_write.0.try_lock().is_err(), Ordering::SeqCst))));
    let done = run_batch(&TreeLock::default(), TREE_WAIT, &batch(&d), &gate, None).unwrap();
    drop(armed);
    // the break: in the `write` of `run_batch` call `drop(state)` before `replace_note_file` (and lock again to record the note)
    assert!(held.load(Ordering::SeqCst), "a stop could return while the note is being replaced");
    assert_eq!(done.written.len(), 1);
    // the break: in `run_batch` take out `state.written.push(..)`: a note that is written would be named as not done
    assert_eq!(gate.stop(), [PathBuf::from("Meeting.md")]);
}

// spec: PPL-057
#[test]
fn ppl_057_no_note_is_begun_after_the_bound_and_each_is_reported_as_not_done() {
    let d = dir("bound");
    // the break: in the `read` of `run_batch` take out the test of `until`
    let done = run_batch(&TreeLock::default(), TREE_WAIT, &batch(&d), &Gate::default(), Some(Instant::now())).unwrap();
    assert_eq!((done.read, done.written.len(), done.failed.len()), (0, 0, 1));
    assert_eq!(fs::read_to_string(d.join("Meeting.md")).unwrap(), MEETING);
}
