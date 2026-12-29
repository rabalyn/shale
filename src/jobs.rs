//! Background jobs that always end: with a result, or with an error message if the job panicked.
//!
//! A bare `thread::spawn` that panics never reports back, so its spinner would run forever
//! (a malformed PDF can make the renderer panic, for example). Every slow job in Shale starts
//! through this module instead. A panic that is an error in Shale, not an expected result, is also told to the person once
//! ([`catch_job`], `job_failure`).

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{channel, Receiver};

/// Run `f` on a new thread and hand its outcome to `deliver`: `Ok(value)`, or `Err(message)`
/// if `f` panicked. `deliver` is called exactly once, also after a panic.
pub fn run<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static, deliver: impl FnOnce(Result<T, String>) + Send + 'static) {
    std::thread::spawn(move || deliver(catch(f)));
}

/// Run `f` on a new thread; the receiver gets `Ok(value)`, or `Err(message)` if it panicked.
/// `notify` is called after the result is sent (for example to repaint the window).
pub fn spawn<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static, notify: impl FnOnce() + Send + 'static) -> Receiver<Result<T, String>> {
    let (tx, rx) = channel();
    run(f, move |r| {
        let _ = tx.send(r);
        notify();
    });
    rx
}

/// How the window is woken from a thread that has no `Context` of its own (PERF-024).
static WINDOW: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

/// The window says how it is woken; only the first window of the process counts.
pub fn wake_window_with(wake: impl Fn() + Send + Sync + 'static) {
    let _ = WINDOW.set(Box::new(wake));
}

/// Something is waiting for the window that no job result carries (a notice of the keyring, a renewed sign-in that could not be
/// saved, the first program that ran unconfined): it draws a frame to tell it.
pub fn wake_window() {
    if let Some(wake) = WINDOW.get() {
        wake();
    }
}

/// Run `f` here, turning a panic into an error message.
pub fn catch<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|p| format!("the background job crashed: {}", panic_text(&*p)))
}

/// Run `f` here, turning a panic into an error message **and telling that a job of Shale failed** (CRASH-012): the report of the place (one for each place and run) and, for
/// a job that does not say its failure itself, the notice of the window ([`crate::job_failure`]). Use it where a panic is an error in Shale. A panic that is an
/// expected result (a damaged file, a picture a library cannot read) stays with [`catch`], which says nothing of its own.
pub fn catch_job<T>(job: crate::job_failure::Job, f: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|p| {
        let text = panic_text(&*p);
        crate::job_failure::failed(job, &text);
        wake_window();
        format!("the background job crashed: {text}")
    })
}

/// What a panic said.
fn panic_text(p: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown error".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    // spec: JOB-002
    #[test]
    fn a_panicking_job_arrives_as_an_error() {
        let rx = spawn(|| -> u32 { panic!("bad pdf {}", 7) }, || {});
        let r = rx.recv_timeout(Duration::from_secs(5)).expect("the job must report back");
        let e = r.unwrap_err();
        assert!(e.contains("bad pdf 7"), "{e}");
        let rx = spawn(|| -> u32 { std::panic::panic_any(42u8) }, || {});
        assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap_err().contains("unknown error"));
    }

    // spec: JOB-002
    #[test]
    fn a_normal_job_returns_its_value_and_notifies() {
        let (ntx, nrx) = channel();
        let rx = spawn(|| 40 + 2, move || ntx.send(()).unwrap());
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Ok(42));
        nrx.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    // spec: JOB-002
    #[test]
    fn deliver_is_called_once_after_a_panic() {
        let (tx, rx) = channel();
        run(|| -> () { panic!("boom") }, move |r| tx.send(r).unwrap());
        assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap().is_err());
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err(), "only one result");
    }

    // spec: CRASH-012
    #[test]
    fn a_panic_caught_as_a_job_is_an_error_and_a_job_that_works_is_not_touched() {
        use crate::job_failure::Job;
        let told = std::thread::spawn(|| catch_job(Job::Search, || -> u8 { panic!("bad search {}", 1) })).join().expect("the thread ends");
        assert!(told.unwrap_err().contains("bad search 1"));
        assert_eq!(catch_job(Job::Search, || 5), Ok(5));
    }
}
