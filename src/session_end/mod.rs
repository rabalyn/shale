//! The system ends the session (DATA-038, DATA-027, #1456): a logout, a shutdown, `kill`, a closed terminal.
//!
//! Linux and macOS tell the program with a signal (SIGTERM, SIGHUP, SIGINT, [`unix`]); Windows sends `WM_QUERYENDSESSION` and
//! `WM_ENDSESSION` to every top-level window ([`windows`]). Neither is handled by the window toolkit, so without this module
//! `on_exit` never ran and the text that was typed last was lost.
//!
//! This module only **hears** the request: it sets a flag that any thread may read ([`requested`]) and wakes the window
//! (`jobs::wake_window`). The window's `logic` sees the flag and does the saving (`app/program_end.rs`), then says [`finished`]. A
//! signal handler cannot save anything: it may only do what is safe in a handler (store an atomic, write a byte to a pipe).
//!
//! Only a start with a window calls [`install`]: a command line job, a helper program and a test of something else keep the
//! default behaviour of their signals.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
pub mod x11;
#[cfg(all(test, target_os = "linux"))]
mod x11_tests;

#[cfg(test)]
mod tests;
#[cfg(all(test, windows))]
mod windows_tests;

/// How long in all the work after the system's request may take, from the moment the window's `logic` sees it. Windows shows its "this app
/// is preventing shutdown" screen after about 5 seconds (`HungAppTimeout`) and ends a program that has not answered `WM_ENDSESSION` by
/// then; systemd and launchd give a program longer, so the shortest of them counts. The saving of text comes first in that time
/// (`ShaleApp::end_program`), what may be missing (the history snapshot) last.
pub const DEADLINE: Duration = Duration::from_secs(4);

/// How long the Windows thread waits for [`State::finish`] before it lets `WM_ENDSESSION` go: the deadline of the work, and a moment for
/// the window's `logic` to start it, since that may be busy when the message comes.
#[cfg(windows)]
pub const END_SESSION_WAIT: Duration = Duration::from_secs(5);

/// What the system has asked, and whether the window has done what it can about it.
pub struct State {
    requested: AtomicBool,
    finished: Mutex<bool>,
    changed: Condvar,
    /// When [`request`](Self::request) was first called: a normal close that the system's request overtakes counts its deadline from here.
    asked: OnceLock<Instant>,
    /// The X server went away (DATA-029): nothing may call the display any more, so the program ends itself when the work is done.
    #[cfg(target_os = "linux")]
    display_lost: AtomicBool,
}

impl State {
    pub const fn new() -> State {
        State {
            requested: AtomicBool::new(false),
            finished: Mutex::new(false),
            changed: Condvar::new(),
            asked: OnceLock::new(),
            #[cfg(target_os = "linux")]
            display_lost: AtomicBool::new(false),
        }
    }

    /// Has the system asked the program to end?
    pub fn requested(&self) -> bool {
        self.requested.load(Ordering::SeqCst)
    }

    /// Only the flag: all a signal handler may do.
    #[cfg(unix)]
    fn mark(&self) {
        self.requested.store(true, Ordering::SeqCst);
    }

    /// The system asks the program to end: the flag is set and the window is woken, so that its `logic` runs (a minimised window gets no frame).
    pub fn request(&self) {
        let _ = self.asked.set(Instant::now());
        self.requested.store(true, Ordering::SeqCst);
        // A logout or a shutdown is never a crash: the system may end this process while it saves, so the mark of the run goes the moment the end is heard (CRASH-010).
        // The flag is set FIRST and the mark taken away after it, on purpose: `run_mark::start` writes the mark and then looks at the flag. A request that comes before the
        // mark is held finds nothing to take away, and the start then sees the flag and takes it away; one that comes after finds it. With the order the other way round, a
        // request between the two steps would be missed by both and the next start would report a crash after a logout.
        if std::ptr::eq(self, &PROCESS) {
            crate::run_mark::settle();
        }
        crate::jobs::wake_window();
    }

    /// The connection to the X server broke: this is a request to end like any other, and the display is dead from now on.
    #[cfg(target_os = "linux")]
    pub(crate) fn lose_display(&self) {
        self.display_lost.store(true, Ordering::SeqCst);
        self.request();
    }

    /// Did the connection to the display break (X11)?
    #[cfg(target_os = "linux")]
    pub fn display_lost(&self) -> bool {
        self.display_lost.load(Ordering::SeqCst)
    }

    /// Only X11 on Linux loses its display this way.
    #[cfg(not(target_os = "linux"))]
    pub fn display_lost(&self) -> bool {
        false
    }

    /// When the request was heard (by [`request`](Self::request)); none before it, or when only the signal handler's flag is set.
    pub fn asked_at(&self) -> Option<Instant> {
        self.asked.get().copied()
    }

    /// The window has done what it can: everything it could save is saved and it is about to close.
    pub fn finish(&self) {
        *self.finished.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.changed.notify_all();
    }

    /// Wait until [`finish`](Self::finish) was called, for `limit` at most. True when it was.
    #[cfg(any(windows, test))]
    pub fn wait_finished(&self, limit: Duration) -> bool {
        let guard = self.finished.lock().unwrap_or_else(PoisonError::into_inner);
        *self.changed.wait_timeout_while(guard, limit, |done| !*done).unwrap_or_else(PoisonError::into_inner).0
    }
}

/// Is the X server gone (DATA-029)? A panic of a callback then belongs to the session end and makes no crash report (`crash::border`). Only X11 on Linux loses its
/// display this way; the answer looks at the flag of Xlib's handler and at the connection itself.
pub fn display_gone() -> bool {
    #[cfg(target_os = "linux")]
    {
        x11::display_gone()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// The state of this process: what the signals and the Windows thread set.
static PROCESS: State = State::new();

/// The state of this process, for the window to look at.
pub fn process() -> &'static State {
    &PROCESS
}

/// Listen for the system's request to end the session. Only for a start with a window; a failure is told on stderr and the program goes on
/// without (it then ends as before, with no saving, when the system asks).
pub fn install() {
    #[cfg(unix)]
    unix::install();
    #[cfg(windows)]
    if windows::start(&PROCESS, END_SESSION_WAIT).is_none() {
        eprintln!("shale: the end of a Windows session cannot be heard: the hidden window could not be made");
    }
}
