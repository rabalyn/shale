//! What each kind of start does when the lock is taken (CRASH-007, UPD-019, DATA-015, #1451).

use super::*;
use std::time::Duration;

fn new_dir() -> test_dir::TestDir {
    test_dir::TestDir::new("instance-start")
}

// spec: CRASH-007
#[test]
fn crash_007_every_kind_of_start_does_what_the_table_says() {
    let crash = Start::AfterCrash { started: 100 };
    let never = || -> Who { panic!("nobody is asked when the lock is ours or the start is not from the crash window") };
    // the lock is ours: run, whatever the start
    for start in [Start::Normal, Start::AfterUpdate, crash] {
        assert_eq!(decide(Found::Owner, start, never), Step::Run, "{start:?}");
        assert_eq!(decide(Found::Unchecked, start, never), Step::RunUnlocked, "{start:?}");
    }
    // the lock is taken: a normal start and the restart of an update hand over (DATA-015, UPD-019: its behaviour is unchanged)
    assert_eq!(decide(Found::AlreadyRunning, Start::Normal, never), Step::HandOver);
    assert_eq!(decide(Found::AlreadyRunning, Start::AfterUpdate, never), Step::HandOver);
    // the start from the crash window hands over to a Shale that was started meanwhile, and to none that crashed or that cannot be told
    assert_eq!(decide(Found::AlreadyRunning, crash, || Who::Other), Step::HandOver);
    assert_eq!(decide(Found::AlreadyRunning, crash, || Who::Crashed(4242)), Step::StillRunning(Some(4242)));
    assert_eq!(decide(Found::AlreadyRunning, crash, || Who::Unreachable), Step::StillRunning(None));
    // how long the first try lasts
    assert_eq!(Start::Normal.wait(), GRACE);
    assert_eq!(Start::AfterUpdate.wait(), RESTART_WAIT);
    assert_eq!(crash.wait(), GRACE, "the start from the crash window waits in a window of its own after a short first try");
}

// spec: CRASH-007
#[test]
fn crash_007_a_lock_that_is_held_by_a_crashed_shale_that_still_answers_is_never_handed_anything() {
    let dir = new_dir();
    let held = acquire(&dir, Duration::ZERO).unwrap().expect("the lock is free");
    let answering = listen(&dir).unwrap();
    let crashed_run = run_started();
    // the old Shale answers, and it is the run that crashed
    assert_eq!(who_holds(&dir, crashed_run), Who::Crashed(std::process::id()));
    assert_eq!(who_holds(&dir, crashed_run + 1), Who::Other, "a Shale of another run is not the one that crashed");
    // the start from the crash window finds the lock taken, and nothing is passed on
    let claim = claim(&dir, GRACE);
    assert!(matches!(claim, Claim::AlreadyRunning));
    let step = decide(Found::from(&claim), Start::AfterCrash { started: crashed_run }, || who_holds(&dir, crashed_run));
    assert_eq!(step, Step::StillRunning(Some(std::process::id())));
    assert!(answering.take().is_empty(), "nothing was handed to the process that crashed");
    // (the same lock for a normal start hands its folder over, and the Shale that runs gets it)
    assert_eq!(decide(Found::from(&claim), Start::Normal, || Who::Other), Step::HandOver);
    assert!(hand_over(&dir, &[PathBuf::from("notes/x.md")]));
    assert_eq!(answering.take().len(), 1);
    // when the old one lets go, the wait is over: the lock is ours
    drop(held);
    assert!(matches!(claim_after_release(&dir), Found::Owner));
    // and when nobody answers it cannot be told from the crashed one: the window waits too
    drop(answering);
    assert_eq!(who_holds(&dir, crashed_run), Who::Unreachable);
}

fn claim_after_release(dir: &Path) -> Found {
    Found::from(&claim(dir, Duration::from_secs(5)))
}

// spec: CRASH-007
#[test]
fn crash_007_the_window_that_waits_says_it_in_plain_words_and_names_the_process_only_when_it_is_known() {
    let known = still_running_text(Some(4242));
    assert!(known.contains("The old Shale has not ended") && known.contains("restart the computer") && known.contains("The old Shale is the process 4242"), "{known}");
    let unknown = still_running_text(None);
    assert!(unknown.contains("The old Shale has not ended") && !unknown.contains("process"), "{unknown}");
    assert!(!known.contains("kill") && !unknown.contains("kill"), "Shale never ends the old process by itself and does not offer to");
}
