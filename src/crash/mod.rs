//! A crash of the window: the report and the window that shows it (CRASH-001 to CRASH-008, CRASH-011, #1451).
//!
//! **Telling a fatal panic from one that Shale goes on from.** A panic hook runs before anything unwinds and cannot know where the panic will end, so the hook
//! here only notes the place of a panic of the window's thread (the thread that called [`install`]) and prints what the hook before it printed. The report is
//! written by [`guard`], which wraps the run of the event loop in one `catch_unwind` in `main.rs`: a panic that a `catch_unwind` further in catches (`jobs::catch`,
//! the places that catch on this thread) never gets there, and the place that was noted is overwritten by the next panic. A panic of another thread never touches
//! the note. A panic of a callback of the window reaches `guard` on every system: on Linux the event loop is run by `main.rs` on this thread; winit catches a panic
//! of a callback of Windows and macOS where the system's own code must not unwind and resumes it from `run_app` on this thread (`runner.catch_unwind`,
//! `stop_app_on_panic`). The window toolkit saves through `App::on_exit`, which it calls from winit's `exiting`, and a panic skips that: nothing is saved on the way
//! (CRASH-001). A panic while the program is already unwinding (a destructor that panics) aborts the process at once and writes no report.
//!
//! Only the normal window takes part ([`takes_part`], CRASH-011): `main.rs` installs the hook and calls [`guard`] for it alone.
//!
//! [`window`] is the other program: `shale --crash-window <report>`, started by [`Crashed::end`] through [`launch`]. It never installs the hook and never calls
//! [`guard`], and its only way to start Shale is the button "Start again" (CRASH-006).

pub mod launch;
pub mod tabs;
pub mod window;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod window_tests;

use crate::crash_report::{self, Parts, Report};
use std::any::Any;
use std::panic::{self, AssertUnwindSafe, PanicHookInfo};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread::ThreadId;

/// The exit code of a program that ended by a panic.
pub const EXIT_CODE: i32 = 101;

/// The thread of the window: the one that called [`install`].
static WINDOW_THREAD: OnceLock<ThreadId> = OnceLock::new();
/// When this run started, seconds since 1970.
static STARTED: AtomicU64 = AtomicU64::new(0);
/// The place of the last panic of the window's thread, which may have been caught since.
static PLACE: Mutex<Option<String>> = Mutex::new(None);
/// What the window noted of itself at its last frame.
static FACTS: Mutex<Facts> = Mutex::new(Facts::empty());

/// The facts the window keeps for a report: the kind of the open view, the size class of the vault and the line of facts of DEV-131.
struct Facts {
    view: String,
    vault: &'static str,
    json: String,
}

impl Facts {
    const fn empty() -> Facts {
        Facts { view: String::new(), vault: "", json: String::new() }
    }
}

/// Which runs take part (CRASH-011): the normal window; not a run of the testing aids (`--screenshot`, `--record`, `--keys`). A command of `shale` never gets this far.
pub fn takes_part(screenshot: bool, keys: bool) -> bool {
    !screenshot && !keys
}

/// Seconds since 1970.
fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Install the panic hook and name the calling thread as the window's thread. Once per process; a second call does nothing. The hook keeps the output of the hook
/// that was there (the message on stderr).
pub fn install() {
    if WINDOW_THREAD.set(std::thread::current().id()).is_err() {
        return;
    }
    STARTED.store(now_secs(), Ordering::SeqCst);
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        note_place(info);
        previous(info);
    }));
}

/// Was [`install`] called?
pub fn installed() -> bool {
    WINDOW_THREAD.get().is_some()
}

/// Note where a panic of the window's thread happened. A panic of any other thread is none of the report's business. Nothing here may block or fail.
fn note_place(info: &PanicHookInfo<'_>) {
    if WINDOW_THREAD.get() != Some(&std::thread::current().id()) {
        return;
    }
    let place = info.location().map_or_else(|| "unknown".to_string(), |l| crash_report::clean_place(l.file(), l.line(), l.column()));
    if let Ok(mut slot) = PLACE.try_lock() {
        *slot = Some(place);
    }
}

/// The window says what it shows: the kind of the open view and the size class of the vault. `json` builds the line of facts of DEV-131 and is called only when
/// one of the two changed, so a frame costs two comparisons. Does nothing when the hook is not installed.
pub fn note_facts(view: &str, vault: &'static str, json: impl FnOnce() -> String) {
    if !installed() {
        return;
    }
    let mut facts = FACTS.lock().unwrap_or_else(PoisonError::into_inner);
    if facts.view == view && facts.vault == vault {
        return;
    }
    facts.view = view.to_string();
    facts.vault = vault;
    facts.json = json();
}

/// What a panic said: its message, for the two kinds of payload `panic!` makes.
pub(crate) fn payload_text(payload: &(dyn Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "the program panicked without a message".to_string()
    }
}

/// How a guarded run ended.
pub enum Guarded<R> {
    /// it returned
    Done(R),
    /// a panic of the window's thread ended it, and the report is written (or could not be)
    Crashed(Crashed),
}

/// A crash whose report is written: what is left is to show it and end the program.
pub struct Crashed {
    report: Option<PathBuf>,
}

impl Crashed {
    /// The file of the report, when it could be written.
    #[cfg(test)]
    pub fn report(&self) -> Option<&Path> {
        self.report.as_deref()
    }

    /// Show the report with `show` (it starts the crash window) and end the program with the exit code of a panic. When `show` fails the report gets the mark that
    /// makes the next start of the normal window show it (CRASH-006), and the reason goes to stderr. The caller has let go of the instance lock before this, so
    /// "Start again" finds it free.
    pub fn end(self, show: &dyn Fn(&Path) -> Result<(), String>) -> ! {
        if let Some(path) = &self.report {
            if let Err(why) = show(path) {
                eprintln!("shale: the window with the reason could not be started ({why}); the report is {}", path.display());
                let _ = crash_report::mark_unseen(path);
            }
        }
        std::process::exit(EXIT_CODE)
    }
}

/// Run `run`. When `enabled` and it ends by a panic that nothing caught, write the report into the folder of reports and return [`Guarded::Crashed`]; any other
/// panic is none of this function's: with `enabled` false the run is not wrapped at all.
pub fn guard<R>(enabled: bool, run: impl FnOnce() -> R) -> Guarded<R> {
    guard_in(&crash_report::default_dir(), enabled, run)
}

/// [`guard`] with the folder of reports named.
pub fn guard_in<R>(dir: &Path, enabled: bool, run: impl FnOnce() -> R) -> Guarded<R> {
    if !enabled {
        return Guarded::Done(run());
    }
    match panic::catch_unwind(AssertUnwindSafe(run)) {
        Ok(done) => Guarded::Done(done),
        Err(payload) => Guarded::Crashed(write_report(dir, &payload_text(&*payload))),
    }
}

/// Write the report of a crash with this `message`. Nothing here touches a vault, the settings or the window (CRASH-001). A report that cannot be written is
/// told on stderr and the crash goes on as it did.
fn write_report(dir: &Path, message: &str) -> Crashed {
    let place = PLACE.lock().unwrap_or_else(PoisonError::into_inner).take().unwrap_or_else(|| "unknown".to_string());
    let (view, facts) = {
        let facts = FACTS.lock().unwrap_or_else(PoisonError::into_inner);
        (facts.view.clone(), facts.json.clone())
    };
    let build = crate::config::build_stamp();
    let parts = Parts { version: env!("CARGO_PKG_VERSION"), build: &build, started: STARTED.load(Ordering::SeqCst), crashed: now_secs(), place: &place, view: &view, facts: &facts, message };
    let report = Report::new(&parts, crate::userdirs::home_dir().as_deref());
    match crash_report::write(dir, &report) {
        Ok(path) => Crashed { report: Some(path) },
        Err(e) => {
            eprintln!("shale: the report of the crash could not be written ({e}). It would have said:\n{}", report.render(false));
            Crashed { report: None }
        }
    }
}
