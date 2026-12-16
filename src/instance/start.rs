//! Which kind of start asks for the lock of the single instance, and what each does when the lock is taken (DATA-015, UPD-019, CRASH-007, #1451).
//!
//! * a normal start: a second Shale hands its folders to the one that runs and ends (DATA-015);
//! * the start after an update (`--restarted`): it waits up to [`RESTART_WAIT`] for the old Shale to let go, then does what a normal start does;
//! * the start from the crash window (`--after-crash <start of the crashed run>` or `--after-crash unknown`): it waits the same, but **never hands anything to the
//!   process that crashed** (it may hang and still answer on its socket, and then the hand-over would end the new Shale with exit code 0 and show the person nothing).
//!   When the run that crashed is not known (its report could not be read), nothing that holds the lock can be told from it, so nothing is handed over at all. When the
//!   lock is not let go, [`wait_for_old`] shows a window in plain words with "Try again". Shale never ends the old process by itself and never starts without the lock.
//!
//! The decision is [`decide`], a pure function; what the window of the wait does is [`advance`], another one.

use super::{acquire, hello, CallError, Claim, Running, GRACE, RESTART_WAIT};
use crate::fsutil::FileLock;
use crate::i18n::{tr, tr_args};
use eframe::egui;
#[cfg(any(target_os = "linux", test))]
use std::ffi::OsString;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

/// How this start came about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Normal,
    /// `--restarted`: the restart of an update (UPD-019)
    AfterUpdate,
    /// `--after-crash <started>`: "Start again" of the crash window; `started` is the start of the run that crashed (seconds since 1970, the `started` of its report),
    /// `None` (`--after-crash unknown`) when its report could not be read
    AfterCrash {
        started: Option<u64>,
    },
}

impl Start {
    /// How long the first try for the lock lasts. A start from the crash window tries briefly and then waits in a window of its own ([`wait_for_old`]).
    pub fn wait(self) -> Duration {
        match self {
            Start::Normal | Start::AfterCrash { .. } => GRACE,
            Start::AfterUpdate => RESTART_WAIT,
        }
    }
}

/// What the claim found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    Owner,
    AlreadyRunning,
    Unchecked,
}

impl From<&Claim> for Found {
    fn from(claim: &Claim) -> Found {
        match claim {
            Claim::Owner(_) => Found::Owner,
            Claim::AlreadyRunning => Found::AlreadyRunning,
            Claim::Unchecked(_) => Found::Unchecked,
        }
    }
}

/// Who answers on the socket of the Shale that holds the lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    /// the run that crashed (the same start of the run); its process id, as it told it
    Crashed(u32),
    /// another Shale: one that was started meanwhile
    Other,
    /// nobody answers, or the answer does not say which run it is
    Unreachable,
}

/// The run that crashed, from what a Shale that holds the lock answered to `shale/hello` (`answer`): the same start of the run is the crashed one; an answer without a start
/// of the run (a Shale from before it was told) or no answer does not say which run it is.
pub fn who_of(answer: Result<Running, CallError>, crashed_started: u64) -> Who {
    match answer {
        Ok(running) => match (running.started, running.pid) {
            (Some(started), pid) if started == crashed_started => pid.map_or(Who::Unreachable, Who::Crashed),
            (Some(_), _) => Who::Other,
            (None, _) => Who::Unreachable,
        },
        Err(_) => Who::Unreachable,
    }
}

/// What a start does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// the lock is ours: run
    Run,
    /// the lock could not be checked (a broken data folder): run without it, as always
    RunUnlocked,
    /// hand the folders to the Shale that runs and end (DATA-015)
    HandOver,
    /// the old Shale does not let go and is the one that crashed (or cannot be told from it): hand over nothing, wait in a window, with the process id when it is known
    StillRunning(Option<u32>),
}

/// What to do for this `start` when the claim found `found`. `who` is asked only when it matters: a start from the crash window that finds the lock taken.
pub fn decide(found: Found, start: Start, who: impl FnOnce() -> Who) -> Step {
    match (found, start) {
        (Found::Owner, _) => Step::Run,
        (Found::Unchecked, _) => Step::RunUnlocked,
        // the run that crashed is not known: nothing that holds the lock can be told from it, so nothing is handed over
        (Found::AlreadyRunning, Start::AfterCrash { started: None }) => Step::StillRunning(None),
        (Found::AlreadyRunning, Start::AfterCrash { started: Some(_) }) => match who() {
            Who::Other => Step::HandOver,
            Who::Crashed(pid) => Step::StillRunning(Some(pid)),
            Who::Unreachable => Step::StillRunning(None),
        },
        (Found::AlreadyRunning, _) => Step::HandOver,
    }
}

/// Ask the Shale of `dir` which run it is: the one that crashed (its `started` is `crashed_started`) or another ([`who_of`]).
pub fn who_holds(dir: &Path, crashed_started: u64) -> Who {
    who_of(hello(dir), crashed_started)
}

static RUN_STARTED: OnceLock<u64> = OnceLock::new();

/// When this run started, seconds since 1970: the first call fixes it, and `main` calls it before anything else of the start. The crash report holds it
/// (`started`), and `shale/hello` tells it, so that the start from the crash window can tell the Shale that crashed from another one.
pub fn run_started() -> u64 {
    *RUN_STARTED.get_or_init(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()))
}

/// How the wait for the old Shale ended.
pub enum Waited {
    /// the old one let go: the lock
    Got(FileLock),
    /// a Shale of another run holds the lock now (the old one ended and the person started another): hand the folders to it, as a normal start does
    HandOver,
    /// the person quit
    Quit,
}

/// Where the window of the wait is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// waiting for the lock
    Waiting,
    /// the wait ran out and the holder is still there: `pid` when it is known for certain to be the old one
    TimedOut { pid: Option<u32> },
    /// the lock is ours
    Got,
    /// another Shale holds it
    HandOver,
    /// the person ended it
    Quit,
}

/// What happened to the window of the wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// the lock was taken
    Got,
    /// the thread of the wait asked who holds the lock: when a wait began and when it ran out
    Answered(Who),
    /// "Try again"
    TryAgain,
    /// "Quit", or the window was closed
    Quit,
}

/// What the window of the wait does when `event` happens in `phase`: a pure function, the window only draws its result. The holder is asked again each time (when a
/// wait begins and when it runs out), so a Shale that the person started meanwhile is not blamed for the old one: it gets the folders as usual.
pub fn advance(phase: Phase, event: Event) -> Phase {
    match (phase, event) {
        (Phase::Got | Phase::HandOver | Phase::Quit, _) => phase,
        (_, Event::Got) => Phase::Got,
        (_, Event::Quit) => Phase::Quit,
        (_, Event::TryAgain) => Phase::Waiting,
        (_, Event::Answered(Who::Other)) => Phase::HandOver,
        (_, Event::Answered(Who::Crashed(pid))) => Phase::TimedOut { pid: Some(pid) },
        (_, Event::Answered(Who::Unreachable)) => Phase::TimedOut { pid: None },
    }
}

/// Who holds the lock now, for a crashed run that may not be known: when it is not known nothing can be told, so no Shale is "another".
fn ask(dir: &Path, crashed_started: Option<u64>) -> Who {
    crashed_started.map_or(Who::Unreachable, |started| who_holds(dir, started))
}

/// A wait on a thread of its own: it tries for the lock, asks who holds it (at "Try again" another Shale may have taken it), then tries for it up to [`RESTART_WAIT`], and
/// when that runs out it asks again. The lock, when it got it, is in `got`.
fn watch(dir: &Path, crashed_started: Option<u64>, got: &Arc<Mutex<Option<FileLock>>>) -> Receiver<Event> {
    let (tx, rx) = channel();
    let (dir, got) = (dir.to_path_buf(), got.clone());
    std::thread::spawn(move || {
        let take = |wait: Duration| match acquire(&dir, wait).ok().flatten() {
            Some(lock) => {
                *got.lock().unwrap_or_else(PoisonError::into_inner) = Some(lock);
                true
            }
            None => false,
        };
        let event = if take(Duration::ZERO) {
            Event::Got
        } else if let who @ Who::Other = ask(&dir, crashed_started) {
            Event::Answered(who)
        } else if take(RESTART_WAIT) {
            Event::Got
        } else {
            Event::Answered(ask(&dir, crashed_started))
        };
        let _ = tx.send(event);
    });
    rx
}

/// The line on stderr when the window of the wait opens.
pub const WAITING_LINE: &str = "shale: waiting for the old Shale to end";

/// The words of the window when the old Shale has not ended. With a `pid` the holder is known for certain to be the Shale that crashed; without it the words say only that
/// a Shale still holds the notes, perhaps the one that crashed, and name no process.
pub fn still_running_text(pid: Option<u32>) -> String {
    match pid {
        Some(pid) => format!("{} {}", tr("crash-old-running"), tr_args("crash-old-running-pid", &[("pid", &pid.to_string())])),
        None => tr("crash-old-running-maybe"),
    }
}

/// Wait for the old Shale to let go of the lock, in a small window: "Waiting for the old Shale to end…", and when [`RESTART_WAIT`] is over, plain words (the old Shale has
/// not ended, end it or restart the computer) with "Try again", which waits again, and "Quit". What the window does is [`advance`]; this only draws it. The person is never
/// left with nothing: when no window can be opened the words go to stderr and the start ends. Shale never ends the old process by itself.
pub fn wait_for_old(dir: &Path, crashed_started: Option<u64>) -> Waited {
    crate::i18n::select(crate::i18n::SYSTEM);
    // (for a start from a terminal, and for the scenario that waits for it: the window of the wait is about to open)
    eprintln!("{WAITING_LINE}");
    let got: Arc<Mutex<Option<FileLock>>> = Arc::new(Mutex::new(None));
    let phase = Arc::new(Mutex::new(Phase::Waiting));
    let mut rx = Some(watch(dir, crashed_started, &got));
    let (again_dir, again_got, shared) = (dir.to_path_buf(), got.clone(), phase.clone());
    let viewport = super::already_running_window();
    let ran = eframe::run_ui_native("Shale", eframe::NativeOptions { viewport, ..Default::default() }, move |ui, _frame| {
        let mut now = *shared.lock().unwrap_or_else(PoisonError::into_inner);
        let mut event = match rx.as_ref().map(Receiver::try_recv) {
            Some(Ok(event)) => Some(event),
            Some(Err(TryRecvError::Disconnected)) => Some(Event::Answered(Who::Unreachable)),
            Some(Err(TryRecvError::Empty)) | None => None,
        };
        ui.add_space(8.0);
        if let Phase::TimedOut { pid } = now {
            ui.label(still_running_text(pid));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button(tr("crash-try-again")).clicked() {
                    event = Some(Event::TryAgain);
                }
                if ui.button(tr("crash-quit")).clicked() {
                    event = Some(Event::Quit);
                }
            });
        } else {
            ui.label(tr("crash-waiting-for-old"));
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        if let Some(event) = event {
            let next = advance(now, event);
            // the thread that reported is done; "Try again" begins a new wait, which asks again
            rx = match (event, next) {
                (Event::TryAgain, Phase::Waiting) => Some(watch(&again_dir, crashed_started, &again_got)),
                (Event::TryAgain, _) => rx.take(),
                _ => None,
            };
            now = next;
            *shared.lock().unwrap_or_else(PoisonError::into_inner) = now;
        }
        if matches!(now, Phase::Got | Phase::HandOver | Phase::Quit) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    });
    let end = *phase.lock().unwrap_or_else(PoisonError::into_inner);
    if ran.is_err() {
        eprintln!(
            "{}",
            still_running_text(match end {
                Phase::TimedOut { pid } => pid,
                _ => None,
            })
        );
    }
    let lock = got.lock().unwrap_or_else(PoisonError::into_inner).take();
    // (a window that was closed in the middle of a wait is a quit, whatever a thread got meanwhile)
    match (end, lock) {
        (Phase::Got, Some(lock)) => Waited::Got(lock),
        (Phase::HandOver, _) => Waited::HandOver,
        _ => Waited::Quit,
    }
}

/// The options that take the next argument as their value: what [`args_after_wait`] must not mistake for options (`--view --restarted` names a view). The same as the parser
/// of `main.rs` reads (a test there parses the result of [`args_after_wait`] with it).
#[cfg(any(target_os = "linux", test))]
const WITH_VALUE: [&str; 12] = ["--screenshot", "--record", "--record-limit", "--view", "--keys", "--result", "--events", "--replay", "--overlay", "--size", "--vault", "--after-crash"];

/// The arguments of the start that goes on after the wait: those of this start, in order, without `--restarted` and without `--after-crash` and its value. The lock is
/// free by then, so the new start is a normal one: if another Shale takes the lock in between, it hands over at once and does not wait again in a window, so it cannot
/// go round in a circle. `--without-tabs`, the folders and everything else stay.
#[cfg(any(target_os = "linux", test))]
pub fn args_after_wait(args: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    let mut kept = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--restarted") => {}
            Some("--after-crash") => {
                args.next();
            }
            Some(option) if WITH_VALUE.contains(&option) => {
                kept.push(arg);
                kept.extend(args.next());
            }
            _ => kept.push(arg),
        }
    }
    kept
}

/// Replace this process by `program` with `args` (the same process id, the environment and the standard streams as they are). Only an error comes back: the program could
/// not be started, and this process is as it was.
#[cfg(target_os = "linux")]
pub fn exec_again(program: &Path, args: &[OsString]) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    crate::program::relaunch_command(program).args(args).exec()
}

/// The wait got the lock. On Linux Shale goes on as the same program, started again: winit allows **one event loop per process** (`EventLoop can't be recreated`), and
/// the window of the wait made it, so the window of the app of this process could not. The lock is let go first, and the new start claims it as a normal start. On macOS
/// and Windows eframe reuses the loop of its thread and the start goes on in this process with the lock. The program is the running executable (the file that was
/// replaced by an update in between gives an error here) and its arguments are [`args_after_wait`]. When the new start cannot be made, the person gets a window
/// and stderr say so, and the process ends with exit code 1.
#[cfg(target_os = "linux")]
pub fn go_on_after_wait(lock: FileLock) -> ! {
    drop(lock);
    let args = args_after_wait(std::env::args_os().skip(1));
    let error = match std::env::current_exe() {
        Ok(program) => exec_again(&program, &args),
        Err(e) => e,
    };
    let words = tr_args("crash-exec-failed", &[("why", &error.to_string())]);
    eprintln!("shale: {words}");
    super::show_message(&words, &tr("crash-quit"));
    std::process::exit(1)
}
