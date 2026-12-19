//! A crash of the window: the report and the window that shows it (CRASH-001 to CRASH-008, CRASH-011, #1451).
//!
//! **Telling a fatal panic from one that Shale goes on from.** A panic hook runs before anything unwinds and cannot know where the panic will end, so the hook
//! here only notes the place of a panic of the window's thread (the thread that called [`install`]) and prints what the hook before it printed.
//!
//! The report is written where the window's thread has really failed, and **before anything is dropped**: [`border`] wraps each callback of the window
//! ([`Reported`] around the app: its creation, `raw_input_hook`, `logic` and `ui`) in a `catch_unwind`. A panic that a `catch_unwind` further in catches
//! (`jobs::catch` and the other places that catch on this thread) never gets there, and the place that was noted is overwritten by the next panic. A panic that gets
//! there writes the one report, starts the crash window and **ends the process at once**: nothing is unwound further, so no destructor can block (`extension::host`
//! joins a thread, the writer of the add-on services too, the reaper of `proc_run` waits for a child, the hand-over socket of `instance` waits for its thread) or panic
//! (which aborts the process before a report exists), and nothing is saved on the way (CRASH-001). On every system the callbacks are Shale's own frames inside
//! winit's, so the border is reached before winit's own handling of a panic (Windows: `runner.catch_unwind`, macOS: `stop_app_on_panic`).
//!
//! The one exception is a lost X server (DATA-029): a panic of a callback when the display is gone is a session end and leaves no report, so [`border`] asks
//! `session_end::display_gone` and lets the panic go on to the X11 watch.
//!
//! [`guard`] in `main.rs` is the net under it: a panic that is not in a callback of ours (winit itself, the creation of the window) unwinds to it and gets the same
//! report there. That path drops what is dropped on the way; a destructor that panics then aborts the process without a report (documented in the tests).
//!
//! Only the normal window takes part ([`takes_part`], CRASH-011): `main.rs` installs the hook and calls [`guard`] for it alone; without the hook [`border`]
//! lets everything through.
//!
//! [`window`] is the other program: `shale --crash-window <report>`, started through [`launch`]. It never installs the hook and never calls
//! [`guard`] or [`border`], and its only way to start Shale is the button "Start again" (CRASH-006).

pub mod launch;
pub mod tabs;
pub mod window;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod window_tests;

use crate::crash_report::{self, Parts, Report};
use eframe::egui;
use std::any::Any;
use std::panic::{self, AssertUnwindSafe, PanicHookInfo};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread::ThreadId;

/// What starts the crash window for a report.
type LaunchFn = fn(&Path) -> Result<(), String>;

/// The exit code of a program that ended by a panic.
pub const EXIT_CODE: i32 = 101;

/// The thread of the window: the one that called [`install`].
static WINDOW_THREAD: OnceLock<ThreadId> = OnceLock::new();
/// When this run started, seconds since 1970.
static STARTED: AtomicU64 = AtomicU64::new(0);
/// How the crash window is started (`launch::start_window`; a test gives its own).
static LAUNCH: OnceLock<LaunchFn> = OnceLock::new();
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

/// Install the panic hook and name the calling thread as the window's thread; `launch` starts the crash window for a report. Once per process; a second call does
/// nothing. The hook keeps the output of the hook that was there (the message on stderr).
pub fn install(launch: fn(&Path) -> Result<(), String>) {
    if WINDOW_THREAD.set(std::thread::current().id()).is_err() {
        return;
    }
    let _ = LAUNCH.set(launch);
    STARTED.store(crate::instance::run_started(), Ordering::SeqCst);
    // a job in the background that fails is told and reported in this run too (CRASH-012); only the normal window gets here (CRASH-011)
    crate::job_failure::enable(crate::job_failure::Setup {
        dir: crash_report::default_dir(),
        version: env!("CARGO_PKG_VERSION"),
        build: crate::config::build_stamp(),
        started: STARTED.load(Ordering::SeqCst),
        home: crate::userdirs::home_dir(),
        facts: facts_now,
    });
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

/// The view and the line of facts the window last noted, for the report of a job that failed (CRASH-012). It runs on the thread of the job and never waits for the
/// window: a lock that is taken gives empty values.
fn facts_now() -> (String, String) {
    match FACTS.try_lock() {
        Ok(facts) => (facts.view.clone(), facts.json.clone()),
        Err(_) => (String::new(), String::new()),
    }
}

/// Note where a panic happened: in the thread that panicked, for a job that catches it ([`crate::job_failure`]); and, for a panic of the window's thread, for the report of
/// a crash. The place that the window noted of itself is touched by its own thread only. Nothing here may block or fail.
fn note_place(info: &PanicHookInfo<'_>) {
    let place = info.location().map_or_else(|| "unknown".to_string(), |l| crash_report::clean_place(l.file(), l.line(), l.column()));
    if WINDOW_THREAD.get() != Some(&std::thread::current().id()) {
        crate::job_failure::note_place(place);
        return;
    }
    crate::job_failure::note_place(place.clone());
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

    /// Show the report with `show` (it starts the crash window) and end the program with the exit code of a panic. The report was written as one that was not
    /// shown, and the crash window removes that mark when it has drawn (CRASH-006), so a window that cannot be started or never draws leaves it for the next start;
    /// a start that fails also tells why on stderr. The caller has let go of the instance lock before this where it can.
    pub fn end(self, show: &dyn Fn(&Path) -> Result<(), String>) -> ! {
        if let Some(path) = &self.report {
            if let Err(why) = show(path) {
                eprintln!("shale: the window with the reason could not be started ({why}); the report is {}", path.display());
            }
        }
        end_now(EXIT_CODE)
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
    match crash_report::write_unseen(dir, &report) {
        Ok(path) => Crashed { report: Some(path) },
        Err(e) => {
            eprintln!("shale: the report of the crash could not be written ({e}). It would have said:\n{}", report.render(false));
            Crashed { report: None }
        }
    }
}

/// End the process **now**, with the exit code `code` and no exit handlers: stdout and stderr are flushed, then the system call that ends the process (`_exit` on Unix,
/// `TerminateProcess` of the own process on Windows). `std::process::exit` would run the exit handlers of the C library and of every library that registered
/// one (the graphics driver, C++ statics) in the middle of a callback of the window, while other threads still run, and those can hang or crash after the crash
/// window is open. Shale registers no handler of its own (no `atexit`, no `Drop` of ours runs on `exit`), the lock of the single instance is the system's and goes
/// with the process, and a socket file or a temporary folder is left behind with `exit` too: nothing is lost by ending this way.
pub fn end_now(code: i32) -> ! {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    #[cfg(unix)]
    // SAFETY: `_exit` only ends the process; it takes no pointer and returns never
    unsafe {
        libc::_exit(code)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        // SAFETY: the pseudo handle of this process, ended with the code; the call does not return
        unsafe {
            TerminateProcess(GetCurrentProcess(), code as u32);
        }
        std::process::abort()
    }
}

/// Run `run`, a callback of the window (or the making of the app). A panic that reaches here, on the window's thread, is a crash: the report is written, the crash
/// window is started and the process ends at once, before anything is dropped (see the module). Except when the display is gone: that panic goes on (DATA-029).
/// Without the hook (a run of the testing aids, a command) and on any other thread `run` is simply called.
pub fn border<R>(run: impl FnOnce() -> R) -> R {
    if WINDOW_THREAD.get() != Some(&std::thread::current().id()) {
        return run();
    }
    match panic::catch_unwind(AssertUnwindSafe(run)) {
        Ok(done) => done,
        Err(payload) if crate::session_end::display_gone() => panic::resume_unwind(payload),
        Err(payload) => leave(&crash_report::default_dir(), &payload_text(&*payload)),
    }
}

/// The crash at a border: the one report, the crash window, the end.
fn leave(dir: &Path, message: &str) -> ! {
    write_report(dir, message).end(&|report| match LAUNCH.get() {
        Some(launch) => launch(report),
        None => Err("no way to start the window".to_string()),
    })
}

/// The app of the window with a [`border`] around the callbacks that run Shale's code every frame. `on_exit` is not one of them: it ends a window that was closed.
pub struct Reported<A> {
    inner: A,
}

impl<A> Reported<A> {
    pub fn new(inner: A) -> Reported<A> {
        Reported { inner }
    }
}

impl<A: eframe::App> eframe::App for Reported<A> {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        border(|| self.inner.raw_input_hook(ctx, raw_input));
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        border(|| self.inner.logic(ctx, frame));
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        border(|| self.inner.ui(ui, frame));
    }

    fn on_exit(&mut self) {
        self.inner.on_exit();
    }
}
