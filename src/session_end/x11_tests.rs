//! The watch of the X11 display (DATA-029, #1456), without a display: the decision of what to do with a callback, and the poll of the connection on a
//! socket pair whose other end is closed. `ActiveEventLoop` cannot be made outside a running loop, so the decision is the plain `Watch::call`. Not covered here: the
//! real `Watched` in a real event loop, and Xlib's handler (the podman scenario `tests/ui-env/session-end-x11.sh`).

use super::x11::{connection_gone, Phase, Watch};
use super::State;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;

fn state() -> &'static State {
    Box::leak(Box::new(State::new()))
}

/// What the callbacks that `watch.call` was asked for did: `F` for a forward, `L` for a leave.
fn run(watch: &mut Watch, work: &mut dyn FnMut(Phase) -> bool) -> Vec<char> {
    let mut seen = Vec::new();
    watch.call(&mut |phase| {
        seen.push(if phase == Phase::Forward { 'F' } else { 'L' });
        if work(phase) {
            panic!("the callback fails");
        }
    });
    seen
}

// spec: DATA-029
#[test]
fn data_029_the_poll_sees_a_connection_whose_other_end_is_closed_and_not_one_with_input_waiting() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    assert!(!connection_gone(ours.as_raw_fd()), "an open connection");
    std::io::Write::write_all(&mut &theirs, b"x").unwrap();
    assert!(!connection_gone(ours.as_raw_fd()), "input waiting is no sign");
    drop(theirs);
    assert!(connection_gone(ours.as_raw_fd()), "the server closed it");
}

// spec: DATA-029
#[test]
fn data_029_a_callback_is_forwarded_while_the_display_is_there_and_a_run_without_watching_forwards_everything() {
    let (ours, _theirs) = UnixStream::pair().unwrap();
    let mut watch = Watch::new(state(), true, Some(ours.as_raw_fd()));
    assert_eq!(run(&mut watch, &mut |_| false), ['F']);
    let mut plain = Watch::new(state(), false, None);
    assert_eq!(run(&mut plain, &mut |_| false), ['F']);
}

// spec: DATA-029
#[test]
fn data_029_when_the_connection_is_gone_exiting_runs_once_and_nothing_is_forwarded_before_or_after_and_the_request_is_made() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let st = state();
    let mut watch = Watch::new(st, true, Some(ours.as_raw_fd()));
    drop(theirs);
    assert_eq!(run(&mut watch, &mut |_| false), ['L']);
    assert!(st.display_lost() && st.requested(), "on_exit finds the lost display and does the work of a session end");
    assert!(run(&mut watch, &mut |_| false).is_empty(), "nothing is forwarded after exiting");
}

// spec: DATA-029
#[test]
fn data_029_the_flag_of_the_xlib_handler_is_enough_without_a_file_descriptor() {
    let st = state();
    let mut watch = Watch::new(st, true, None);
    st.lose_display();
    assert_eq!(run(&mut watch, &mut |_| false), ['L']);
}

// spec: DATA-029
#[test]
fn data_029_a_panic_while_the_display_goes_is_caught_and_leaves_and_a_panic_with_the_display_there_goes_on() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let mut watch = Watch::new(state(), true, Some(ours.as_raw_fd()));
    // the server dies in the middle of the callback, which then panics
    let mut theirs = Some(theirs);
    let mut seen = Vec::new();
    watch.call(&mut |phase| {
        seen.push(phase);
        if phase == Phase::Forward {
            theirs.take();
            panic!("a request to a dead server");
        }
    });
    assert_eq!(seen, [Phase::Forward, Phase::Leave]);
    // the display is there: the panic is not ours
    let (ours, _theirs) = UnixStream::pair().unwrap();
    let mut watch = Watch::new(state(), true, Some(ours.as_raw_fd()));
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&mut watch, &mut |_| true)));
    assert!(caught.is_err(), "the panic goes on (#1451)");
}

// spec: DATA-029
#[test]
fn data_029_the_io_error_handler_of_the_process_returns_so_that_xlib_reaches_the_exit_handler_of_the_display() {
    // SAFETY: the handler does not look at its argument
    assert_eq!(unsafe { super::x11::returning_io_handler(std::ptr::null_mut()) }, 0);
}
