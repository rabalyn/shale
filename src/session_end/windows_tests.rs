//! The hidden window of the end of a Windows session, through the messages of the system (DATA-027, #1456). Each test makes a window of its own with a state of
//! its own. Not covered: the messages that Windows itself sends at a real logout or shutdown (a person has to try that), and a second window of Shale
//! getting the messages first.

use super::*;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use windows_sys::Win32::UI::WindowsAndMessaging::{WM_ENDSESSION, WM_QUERYENDSESSION};

fn window(wait: Duration) -> (&'static State, isize) {
    let state: &'static State = Box::leak(Box::new(State::new()));
    let hwnd = windows::start(state, wait).expect("the hidden window is made");
    (state, hwnd)
}

// spec: DATA-027
#[test]
fn data_027_the_question_whether_the_session_may_end_is_answered_yes_and_changes_nothing() {
    let (state, hwnd) = window(Duration::from_secs(60));
    assert_eq!(windows::send(hwnd, WM_QUERYENDSESSION, 0), 1, "TRUE: another program may still say no");
    assert!(!state.requested(), "nothing is done yet");
}

// spec: DATA-027
#[test]
fn data_027_a_session_that_goes_on_after_all_is_not_a_request() {
    let (state, hwnd) = window(Duration::from_secs(60));
    assert_eq!(windows::send(hwnd, WM_ENDSESSION, 0), 0);
    assert!(!state.requested(), "wParam FALSE: the end was cancelled");
}

// spec: DATA-027
#[test]
fn data_027_the_end_of_the_session_does_not_return_until_the_work_says_it_is_done() {
    let (state, hwnd) = window(Duration::from_secs(60));
    let returned = Arc::new(AtomicBool::new(false));
    let flag = returned.clone();
    let sender = std::thread::spawn(move || {
        windows::send(hwnd, WM_ENDSESSION, 1);
        flag.store(true, Ordering::SeqCst);
    });
    // the request is there, and the message has not returned: it waits (a minute at the most, a guard)
    while !state.requested() {
        std::thread::yield_now();
    }
    assert!(!returned.load(Ordering::SeqCst), "the message waits for the work");
    state.finish();
    sender.join().unwrap();
    assert!(returned.load(Ordering::SeqCst));
}

// spec: DATA-027
#[test]
fn data_027_the_wait_is_bounded_when_the_work_never_says_it_is_done() {
    let (state, hwnd) = window(Duration::ZERO);
    windows::send(hwnd, WM_ENDSESSION, 1);
    assert!(state.requested(), "the request was made, and the message returned without the work");
}
