//! The one-time notices of SEC-061: the first program of a session that was meant to be confined and was not, and the first
//! that was not started at all. The start
//! (`program::confined`, possibly on a worker thread) leaves the text here; the window takes it once per frame and
//! shows it as a toast. Small state of its own, not a field of the app.

use std::ffi::OsStr;
use std::sync::Mutex;

/// What a run of Shale has said and still has to say.
pub struct Notice {
    /// the text waiting for the window; `None` once taken
    pending: Mutex<Option<String>>,
    /// whether a notice was raised in this run (it is raised once)
    raised: Mutex<bool>,
    /// the same for the notice of a refused start, which has its own: an earlier notice does not hide why nothing runs
    refused: Mutex<bool>,
}

impl Notice {
    pub const fn new() -> Notice {
        Notice { pending: Mutex::new(None), raised: Mutex::new(false), refused: Mutex::new(false) }
    }

    /// A program that should be confined starts without: raises the notice the first time, names the program and the reason.
    pub fn unconfined_start(&self, program: &OsStr, why: &str) {
        let mut raised = self.raised.lock().unwrap_or_else(|e| e.into_inner());
        if std::mem::replace(&mut *raised, true) {
            return;
        }
        let name = std::path::Path::new(program).file_name().unwrap_or(program).to_string_lossy();
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!("{name} runs without confinement: {why}. A program that reads documents and templates could reach files outside its work folder."));
        crate::jobs::wake_window();
    }

    /// A program that may use unix sockets starts with all the unix sockets of the desktop in reach, because this system gives
    /// it no namespace to hide them in (SEC-B13 I-14): raised once, like [`Notice::unconfined_start`], and by the same flag.
    pub fn sockets_reachable_start(&self, program: &OsStr, why: &str) {
        let mut raised = self.raised.lock().unwrap_or_else(|e| e.into_inner());
        if std::mem::replace(&mut *raised, true) {
            return;
        }
        let name = std::path::Path::new(program).file_name().unwrap_or(program).to_string_lossy();
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!("{name} runs with the unix sockets of the desktop in reach: {why}. A program that is taken over could use the session's services."));
        crate::jobs::wake_window();
    }

    /// A program that is not started because its sandbox cannot be written: raised the first time, names the program and the reason.
    pub fn refused_start(&self, program: &OsStr, why: &str) {
        let mut refused = self.refused.lock().unwrap_or_else(|e| e.into_inner());
        if std::mem::replace(&mut *refused, true) {
            return;
        }
        let name = shown(std::path::Path::new(program).file_name().unwrap_or(program));
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!("{name} was not started: {why}"));
        crate::jobs::wake_window();
    }

    /// The text to show, once.
    pub fn take(&self) -> Option<String> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

impl Default for Notice {
    fn default() -> Self {
        Notice::new()
    }
}

/// `name` for a message: a control character, which would break the line, is shown as the replacement character.
pub fn shown(name: &OsStr) -> String {
    name.to_string_lossy().chars().map(|c| if c.is_control() { char::REPLACEMENT_CHARACTER } else { c }).collect()
}

static SESSION: Notice = Notice::new();

/// The notice of this run of Shale.
pub fn session() -> &'static Notice {
    &SESSION
}
