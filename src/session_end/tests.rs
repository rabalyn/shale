//! The state that the system's request and the window share (DATA-038, DATA-027, #1456). No test here touches the process's own state or sets a signal.

use super::*;

// spec: DATA-038
#[test]
fn data_038_a_request_is_remembered_and_the_work_says_it_is_done_once() {
    let state = State::new();
    assert!(!state.requested() && state.asked_at().is_none());
    assert!(!state.wait_finished(Duration::ZERO), "nothing is done before the request");
    state.request();
    assert!(state.requested() && state.asked_at().is_some());
    let first = state.asked_at();
    state.request();
    assert_eq!(state.asked_at(), first, "the moment of the first request counts");
    assert!(!state.wait_finished(Duration::ZERO));
    state.finish();
    assert!(state.wait_finished(Duration::ZERO), "done");
}

// spec: DATA-038, DATA-027
#[test]
fn data_027_a_thread_that_waits_for_the_work_is_let_go_when_the_work_says_it_is_done() {
    let state: &'static State = Box::leak(Box::new(State::new()));
    let (tx, rx) = std::sync::mpsc::channel();
    let waiter = std::thread::spawn(move || {
        // the hang guard of a minute: the wait ends by `finish`, not by this limit
        tx.send(()).unwrap();
        state.wait_finished(Duration::from_secs(60))
    });
    rx.recv().unwrap();
    state.finish();
    assert!(waiter.join().unwrap(), "the wait ended because the work was done");
}

// spec: DATA-038
#[test]
fn data_038_the_deadline_is_below_the_five_seconds_after_which_windows_shows_its_screen() {
    assert!(DEADLINE < Duration::from_secs(5));
    assert!(DEADLINE >= Duration::from_secs(2), "the lock of the files is waited for up to two seconds, and the rest needs time");
}
