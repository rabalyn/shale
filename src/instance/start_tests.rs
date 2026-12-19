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
    let crashed = Old::Crashed(Some(100));
    let update = Start::AfterUpdate { started: Some(100) };
    let never = || -> Who { panic!("nobody is asked when the lock is ours or the start is not from the crash window") };
    // the lock is ours: run, whatever the start
    for start in [Start::Normal, update, Start::AfterUpdate { started: None }, crash] {
        assert_eq!(decide(Found::Owner, start, never), Step::Run, "{start:?}");
        assert_eq!(decide(Found::Unchecked, start, never), Step::RunUnlocked, "{start:?}");
    }
    // the lock is taken: a normal start hands over (DATA-015); the restart of an update has its own test (UPD-019)
    assert_eq!(decide(Found::AlreadyRunning, Start::Normal, never), Step::HandOver);
    // the start from the crash window hands over to a Shale that was started meanwhile, and to none that crashed or that cannot be told
    assert_eq!(decide(Found::AlreadyRunning, crash, || Who::Other), Step::HandOver);
    assert_eq!(decide(Found::AlreadyRunning, crash, || Who::Old(4242)), Step::StillRunning(crashed, Some(4242)));
    assert_eq!(decide(Found::AlreadyRunning, crash, || Who::Unreachable), Step::StillRunning(crashed, None));
    // the run that crashed is not known (its report could not be read): nothing can be told from it, so nobody is asked and nothing is handed over
    let unknown = Start::AfterCrash { started: None };
    assert_eq!(decide(Found::AlreadyRunning, unknown, never), Step::StillRunning(Old::Crashed(None), None));
    assert_eq!(decide(Found::Owner, unknown, never), Step::Run);
    assert_eq!(unknown.wait(), GRACE);
    // how long the first try lasts
    assert_eq!(Start::Normal.wait(), GRACE);
    assert_eq!(update.wait(), RESTART_WAIT);
    assert_eq!(Start::AfterUpdate { started: None }.wait(), RESTART_WAIT);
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
    assert_eq!(who_holds(&dir, Old::Crashed(Some(crashed_run))), Who::Old(std::process::id()));
    assert_eq!(who_holds(&dir, Old::Crashed(Some(crashed_run + 1))), Who::Other, "a Shale of another run is not the one that crashed");
    // the start from the crash window finds the lock taken, and nothing is passed on
    let claim = claim(&dir, GRACE);
    assert!(matches!(claim, Claim::AlreadyRunning));
    let step = decide(Found::from(&claim), Start::AfterCrash { started: Some(crashed_run) }, || who_holds(&dir, Old::Crashed(Some(crashed_run))));
    assert_eq!(step, Step::StillRunning(Old::Crashed(Some(crashed_run)), Some(std::process::id())));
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
    assert_eq!(who_holds(&dir, Old::Crashed(Some(crashed_run))), Who::Unreachable);
}

fn claim_after_release(dir: &Path) -> Found {
    Found::from(&claim(dir, Duration::from_secs(5)))
}

// spec: CRASH-007
#[test]
fn crash_007_the_window_that_waits_says_it_in_plain_words_and_names_the_process_only_when_it_is_known() {
    let known = still_running_text(Old::Crashed(Some(1)), Some(4242));
    assert!(known.contains("The old Shale has not ended") && known.contains("restart the computer") && known.contains("The old Shale is the process 4242"), "{known}");
    // without a process id the words do not claim for certain that the holder is the one that crashed
    let unknown = still_running_text(Old::Crashed(Some(1)), None);
    assert!(unknown.contains("restart the computer") && unknown.contains("perhaps") && !unknown.contains("process") && !unknown.contains("has not ended. It crashed"), "{unknown}");
    assert!(!known.contains("kill") && !unknown.contains("kill"), "Shale never ends the old process by itself and does not offer to");
}

fn who_of_crashed(answer: Result<Running, CallError>, started: u64) -> Who {
    who_of(answer, Old::Crashed(Some(started)), "0.9.0")
}

fn answer(pid: Option<u32>, started: Option<u64>) -> Result<Running, CallError> {
    answer_of("0.9.0", pid, started)
}

fn answer_of(version: &str, pid: Option<u32>, started: Option<u64>) -> Result<Running, CallError> {
    Ok(Running { protocol: PROTOCOL, version: version.into(), vault: None, pid, started })
}

// spec: CRASH-007
#[test]
fn crash_007_the_run_that_holds_the_lock_is_told_by_its_start_and_an_answer_that_does_not_say_is_not_another_shale() {
    assert_eq!(who_of_crashed(answer(Some(42), Some(100)), 100), Who::Old(42), "the same start of the run");
    assert_eq!(who_of_crashed(answer(Some(43), Some(250)), 100), Who::Other, "a run that was started meanwhile");
    assert_eq!(who_of_crashed(answer(None, Some(250)), 100), Who::Other);
    // a Shale from before the start of the run was told: it may be the one that crashed
    assert_eq!(who_of_crashed(answer(Some(42), None), 100), Who::Unreachable);
    assert_eq!(who_of_crashed(answer(None, None), 100), Who::Unreachable);
    // the same start without a process id is the one that crashed, which cannot be named for certain: nothing is handed to it
    assert_eq!(who_of_crashed(answer(None, Some(100)), 100), Who::Unreachable);
    assert_eq!(who_of_crashed(Err(CallError::NotRunning), 100), Who::Unreachable);
    // a crash whose start is not known cannot be told, whatever the answer says
    assert_eq!(who_of(answer(Some(42), Some(100)), Old::Crashed(None), "0.9.0"), Who::Unreachable);
    assert_eq!(who_of(answer(Some(42), Some(100)), Old::Crashed(None), "0.8.0"), Who::Unreachable);
    assert_eq!(who_of_crashed(Err(CallError::Failed("no".into())), 100), Who::Unreachable);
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
    assert_eq!(advance(P::Waiting, E::Answered(Who::Old(7))), timed);
    assert_eq!(advance(P::Waiting, E::Answered(Who::Unreachable)), P::TimedOut { pid: None });
    // the holder is another Shale now: the folders are handed to it, and nobody is blamed
    assert_eq!(advance(P::Waiting, E::Answered(Who::Other)), P::HandOver);
    assert_eq!(advance(timed, E::Answered(Who::Other)), P::HandOver);
    // an answer later changes what the window says of the holder
    assert_eq!(advance(timed, E::Answered(Who::Unreachable)), P::TimedOut { pid: None });
    assert_eq!(advance(P::TimedOut { pid: None }, E::Answered(Who::Old(9))), P::TimedOut { pid: Some(9) });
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
    // SAFETY: a zeroed sigaction is valid; the call only reads the current action
    let pipe = unsafe {
        let mut now: libc::sigaction = std::mem::zeroed();
        assert_eq!(libc::sigaction(libc::SIGPIPE, std::ptr::null(), &mut now), 0);
        now.sa_sigaction
    };
    assert_eq!(pipe, libc::SIG_IGN, "a failed start leaves SIGPIPE ignored, so a closed pipe is an error and not the end of the process");
}

// ---------------------------------------------------------------- the start after an update (UPD-019, #1494)

// spec: UPD-019
#[test]
fn upd_019_a_restart_after_an_update_never_hands_its_folders_to_the_old_shale_and_every_row_of_decide_says_so() {
    let never = || -> Who { panic!("nobody is asked when the lock is ours") };
    // with the start of the old run, and without it (a bare `--restarted`: an older Shale started this one)
    for started in [Some(100), None] {
        let start = Start::AfterUpdate { started };
        let old = Old::Updated(started);
        assert_eq!(start.old(), Some(old));
        assert_eq!(decide(Found::Owner, start, never), Step::Run);
        assert_eq!(decide(Found::Unchecked, start, never), Step::RunUnlocked);
        // a Shale that the person started meanwhile gets the folders (DATA-015)
        assert_eq!(decide(Found::AlreadyRunning, start, || Who::Other), Step::HandOver, "{start:?}");
        // the old one answers: nothing is handed to it, the window of the wait opens with its process id
        assert_eq!(decide(Found::AlreadyRunning, start, || Who::Old(4242)), Step::StillRunning(old, Some(4242)), "{start:?}");
        // nobody answers, or the answer does not say: it cannot be told from the old one
        assert_eq!(decide(Found::AlreadyRunning, start, || Who::Unreachable), Step::StillRunning(old, None), "{start:?}");
    }
    // the holder is asked (a start after an update asks, a normal start does not)
    let mut asked = false;
    decide(Found::AlreadyRunning, Start::AfterUpdate { started: Some(1) }, || {
        asked = true;
        Who::Other
    });
    assert!(asked);
    assert_eq!(Start::Normal.old(), None);
}

// spec: UPD-019
#[test]
fn upd_019_the_old_shale_is_told_by_its_start_when_it_is_known_and_by_its_version_when_it_is_not() {
    let by_start = |answer, started| who_of(answer, Old::Updated(Some(started)), "0.9.0");
    assert_eq!(by_start(answer(Some(42), Some(100)), 100), Who::Old(42), "the same start of the run is the old one");
    assert_eq!(by_start(answer(Some(43), Some(250)), 100), Who::Other, "another start: a Shale the person started meanwhile");
    assert_eq!(by_start(answer(None, Some(250)), 100), Who::Other);
    // the version does not decide when the start is known
    assert_eq!(by_start(answer_of("0.8.0", Some(43), Some(250)), 100), Who::Other);
    assert_eq!(by_start(answer_of("0.9.0", Some(42), Some(100)), 100), Who::Old(42));
    // an answer without a start of the run, without a process id for the old one, or no answer: it cannot be told
    assert_eq!(by_start(answer(Some(42), None), 100), Who::Unreachable);
    assert_eq!(by_start(answer(None, Some(100)), 100), Who::Unreachable);
    assert_eq!(by_start(Err(CallError::NotRunning), 100), Who::Unreachable);
    assert_eq!(by_start(Err(CallError::Failed("no".into())), 100), Who::Unreachable);
    // a bare `--restarted`: the version of ours is a Shale started meanwhile, another version is the old one
    let by_version = |answer| who_of(answer, Old::Updated(None), "0.9.1");
    assert_eq!(by_version(answer_of("0.9.1", Some(43), Some(250))), Who::Other);
    assert_eq!(by_version(answer_of("0.9.1", None, None)), Who::Other, "the same version, whatever else it says");
    assert_eq!(by_version(answer_of("0.9.0", Some(42), None)), Who::Old(42));
    assert_eq!(by_version(answer_of("0.9.0", Some(42), Some(7))), Who::Old(42));
    assert_eq!(by_version(answer_of("0.9.0", None, None)), Who::Unreachable, "another version without a process id cannot be named");
    assert_eq!(by_version(Err(CallError::NotRunning)), Who::Unreachable);
    assert_eq!(by_version(Err(CallError::Failed("no".into()))), Who::Unreachable);
}

// spec: UPD-019
#[test]
fn upd_019_an_old_shale_that_still_answers_on_its_socket_is_handed_nothing() {
    let dir = new_dir();
    let held = acquire(&dir, Duration::ZERO).unwrap().expect("the lock is free");
    let answering = listen(&dir).unwrap();
    let old_run = run_started();
    let start = Start::AfterUpdate { started: Some(old_run) };
    let claim = claim(&dir, GRACE);
    assert!(matches!(claim, Claim::AlreadyRunning));
    // it hangs but answers, and it is the run that updated: the window of the wait, nothing handed over
    let step = decide(Found::from(&claim), start, || who_holds(&dir, Old::Updated(Some(old_run))));
    assert_eq!(step, Step::StillRunning(Old::Updated(Some(old_run)), Some(std::process::id())));
    assert!(answering.take().is_empty(), "nothing was handed to the old Shale");
    // a bare `--restarted`: the answer of this very program has our version, so it is a Shale started meanwhile
    assert_eq!(who_holds(&dir, Old::Updated(None)), Who::Other);
    // a Shale of another run gets the folders
    let start = Start::AfterUpdate { started: Some(old_run + 1) };
    assert_eq!(decide(Found::from(&claim), start, || who_holds(&dir, Old::Updated(Some(old_run + 1)))), Step::HandOver);
    // the old one lets go: the lock is ours
    drop(held);
    assert!(matches!(claim_after_release(&dir), Found::Owner));
}

// spec: UPD-019
#[test]
fn upd_019_the_window_of_the_wait_after_an_update_begins_timed_out_and_after_a_crash_it_waits() {
    use super::start::Event;
    use super::start::Phase;
    // the first wait of 20 seconds is over already: the words and "Try again" at once, with the process id as it was told
    assert_eq!(first_phase(Old::Updated(Some(1)), Some(7)), Phase::TimedOut { pid: Some(7) });
    assert_eq!(first_phase(Old::Updated(None), None), Phase::TimedOut { pid: None });
    // after a crash only a short first try came before it
    assert_eq!(first_phase(Old::Crashed(Some(1)), Some(7)), Phase::Waiting);
    assert_eq!(first_phase(Old::Crashed(None), None), Phase::Waiting);
    // "Try again" waits again, and the holder is asked again at its end (the same moves as for a crash)
    let timed = first_phase(Old::Updated(None), Some(7));
    assert_eq!(advance(timed, Event::TryAgain), Phase::Waiting);
    assert_eq!(advance(timed, Event::Answered(Who::Other)), Phase::HandOver);
    assert_eq!(advance(timed, Event::Quit), Phase::Quit);
}

// spec: UPD-019
#[test]
fn upd_019_the_words_after_an_update_say_nothing_crashed_in_both_languages() {
    for language in ["en", "de"] {
        crate::i18n::select(language);
        let known = still_running_text(Old::Updated(Some(1)), Some(4242));
        let maybe = still_running_text(Old::Updated(None), None);
        let crash = still_running_text(Old::Crashed(Some(1)), Some(4242));
        crate::i18n::select("en");
        for words in [&known, &maybe] {
            let lower = words.to_lowercase();
            assert!(!lower.contains("crash") && !lower.contains("abgestürzt") && !lower.contains("absturz"), "{language}: {words}");
            assert!(!lower.contains("kill"), "{language}: Shale never ends the old process by itself and does not offer to");
        }
        assert!(known.contains("4242") && !maybe.contains("4242"), "{language}: the process id only when it is known: {known} / {maybe}");
        assert_ne!(known, crash, "{language}: the words of a crash are another ones");
        assert!(crash.to_lowercase().contains("crash") || crash.contains("abgestürzt"), "{language}: {crash}");
        // the same help as for a crash: end the old one or restart the computer, and the reason a second one does not start
        let help = if language == "en" { ["task manager", "restart the computer", "update"] } else { ["Task-Manager", "starte den Computer neu", "Update"] };
        for part in help {
            assert!(known.contains(part) && maybe.contains(part), "{language}: {part} in {known} / {maybe}");
        }
    }
    let maybe = still_running_text(Old::Updated(None), None);
    assert!(maybe.contains("perhaps") && !maybe.contains("process"), "{maybe}");
}

// spec: UPD-019
#[test]
fn upd_019_the_start_that_goes_on_after_the_wait_of_an_update_is_a_normal_one() {
    let started = os(&["--restarted", "--after-update", "1765900000", "--without-tabs", "/notes/vault"]);
    assert_eq!(args_after_wait(started), os(&["--without-tabs", "/notes/vault"]));
    // both options are taken away, with their values, wherever they are
    assert_eq!(args_after_wait(os(&["--after-update", "5", "--after-crash", "unknown", "--restarted", "--dev"])), os(&["--dev"]));
    // the value of another option is a value, even when it reads like `--after-update`
    assert_eq!(args_after_wait(os(&["--view", "--after-update", "--vault", "--after-update"])), os(&["--view", "--after-update", "--vault", "--after-update"]));
    // an option at the very end without its value does not fail
    assert_eq!(args_after_wait(os(&["--dev", "--after-update"])), os(&["--dev"]));
}
