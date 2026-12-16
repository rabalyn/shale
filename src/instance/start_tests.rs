//! What each kind of start does when the lock is taken (CRASH-007, UPD-019, DATA-015, #1451).

use super::start::*;
use super::*;
use std::time::Duration;

fn new_dir() -> test_dir::TestDir {
    test_dir::TestDir::new("instance-start")
}

// spec: CRASH-007
#[test]
fn crash_007_every_kind_of_start_does_what_the_table_says() {
    let crash = Start::AfterCrash { started: Some(100) };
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
    // the run that crashed is not known (its report could not be read): nothing can be told from it, so nobody is asked and nothing is handed over
    let unknown = Start::AfterCrash { started: None };
    assert_eq!(decide(Found::AlreadyRunning, unknown, never), Step::StillRunning(None));
    assert_eq!(decide(Found::Owner, unknown, never), Step::Run);
    assert_eq!(unknown.wait(), GRACE);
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
    let step = decide(Found::from(&claim), Start::AfterCrash { started: Some(crashed_run) }, || who_holds(&dir, crashed_run));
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
    // without a process id the words do not claim for certain that the holder is the one that crashed
    let unknown = still_running_text(None);
    assert!(unknown.contains("restart the computer") && unknown.contains("perhaps") && !unknown.contains("process") && !unknown.contains("has not ended. It crashed"), "{unknown}");
    assert!(!known.contains("kill") && !unknown.contains("kill"), "Shale never ends the old process by itself and does not offer to");
}

fn answer(pid: Option<u32>, started: Option<u64>) -> Result<Running, CallError> {
    Ok(Running { protocol: PROTOCOL, version: "0.9.0".into(), vault: None, pid, started })
}

// spec: CRASH-007
#[test]
fn crash_007_the_run_that_holds_the_lock_is_told_by_its_start_and_an_answer_that_does_not_say_is_not_another_shale() {
    assert_eq!(who_of(answer(Some(42), Some(100)), 100), Who::Crashed(42), "the same start of the run");
    assert_eq!(who_of(answer(Some(43), Some(250)), 100), Who::Other, "a run that was started meanwhile");
    assert_eq!(who_of(answer(None, Some(250)), 100), Who::Other);
    // a Shale from before the start of the run was told: it may be the one that crashed
    assert_eq!(who_of(answer(Some(42), None), 100), Who::Unreachable);
    assert_eq!(who_of(answer(None, None), 100), Who::Unreachable);
    // the same start without a process id is the one that crashed, which cannot be named for certain: nothing is handed to it
    assert_eq!(who_of(answer(None, Some(100)), 100), Who::Unreachable);
    assert_eq!(who_of(Err(CallError::NotRunning), 100), Who::Unreachable);
    assert_eq!(who_of(Err(CallError::Failed("no".into())), 100), Who::Unreachable);
}

// spec: CRASH-007
#[test]
fn crash_007_the_window_of_the_wait_moves_by_what_happens_and_asks_the_holder_again_each_time() {
    use super::start::Event as E;
    use super::start::Phase as P;
    let timed = P::TimedOut { pid: Some(7) };
    // the lock is taken, in any phase that is not over
    assert_eq!(advance(P::Waiting, E::Got), P::Got);
    assert_eq!(advance(timed, E::Got), P::Got);
    // the wait ran out: the holder is the old one (its process id is known) or cannot be told
    assert_eq!(advance(P::Waiting, E::Answered(Who::Crashed(7))), timed);
    assert_eq!(advance(P::Waiting, E::Answered(Who::Unreachable)), P::TimedOut { pid: None });
    // the holder is another Shale now: the folders are handed to it, and nobody is blamed
    assert_eq!(advance(P::Waiting, E::Answered(Who::Other)), P::HandOver);
    assert_eq!(advance(timed, E::Answered(Who::Other)), P::HandOver);
    // an answer later changes what the window says of the holder
    assert_eq!(advance(timed, E::Answered(Who::Unreachable)), P::TimedOut { pid: None });
    assert_eq!(advance(P::TimedOut { pid: None }, E::Answered(Who::Crashed(9))), P::TimedOut { pid: Some(9) });
    // "Try again" waits again, from either place; "Quit" ends
    assert_eq!(advance(timed, E::TryAgain), P::Waiting);
    assert_eq!(advance(P::Waiting, E::TryAgain), P::Waiting);
    assert_eq!(advance(timed, E::Quit), P::Quit);
    assert_eq!(advance(P::Waiting, E::Quit), P::Quit);
    // what is over stays over
    for over in [P::Got, P::HandOver, P::Quit] {
        for event in [E::Got, E::Answered(Who::Other), E::Answered(Who::Unreachable), E::TryAgain, E::Quit] {
            assert_eq!(advance(over, event), over);
        }
    }
}

fn os(args: &[&str]) -> Vec<std::ffi::OsString> {
    args.iter().map(std::ffi::OsString::from).collect()
}

// spec: CRASH-007
#[test]
fn crash_007_the_start_that_goes_on_after_the_wait_is_a_normal_one_with_every_other_argument_in_order() {
    // what the crash window starts, with the options of the person's own start around it
    let started = os(&["--restarted", "--after-crash", "1765900000", "--without-tabs", "/notes/vault", "--dev"]);
    assert_eq!(args_after_wait(started), os(&["--without-tabs", "/notes/vault", "--dev"]));
    assert_eq!(args_after_wait(os(&["--after-crash", "unknown", "--vault", "/v", "--restarted"])), os(&["--vault", "/v"]));
    // the value of another option is a value, even when it reads like an option of ours
    assert_eq!(args_after_wait(os(&["--view", "--restarted", "--keys", "--after-crash", "--vault", "--after-crash"])), os(&["--view", "--restarted", "--keys", "--after-crash", "--vault", "--after-crash"]));
    // nothing to take away, nothing at all
    assert_eq!(args_after_wait(os(&["--without-tabs"])), os(&["--without-tabs"]));
    assert!(args_after_wait(os(&[])).is_empty());
    // an option at the very end without its value does not fail
    assert_eq!(args_after_wait(os(&["--without-tabs", "--after-crash"])), os(&["--without-tabs"]));
    // a name that is not text is kept as it is
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        let odd = std::ffi::OsString::from_vec(vec![b'/', 0xff, b'v']);
        assert_eq!(args_after_wait(vec![std::ffi::OsString::from("--restarted"), odd.clone()]), vec![odd]);
    }
}

// spec: CRASH-007
#[cfg(target_os = "linux")]
#[test]
fn crash_007_a_program_that_cannot_be_started_gives_an_error_and_the_process_goes_on() {
    let dir = new_dir();
    let error = exec_again(&dir.join("no-such-program"), &os(&["--without-tabs"]));
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "{error}");
    // (this line is run: the process was not replaced)
    let file = dir.join("a-file-that-is-not-a-program");
    crate::fsutil::write_atomic(&file, b"text").unwrap();
    assert!(exec_again(&file, &[]).raw_os_error().is_some(), "a file that cannot be run is an error too");
}
