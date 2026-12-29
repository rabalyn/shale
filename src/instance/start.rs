//! Which kind of start asks for the lock of the single instance, and what each does when the lock is taken (DATA-015, UPD-019, CRASH-007, #1451).
//!
//! * a normal start: a second Shale hands its folders to the one that runs and ends (DATA-015);
//! * the start after an update (`--restarted --after-update <start of the run that updated>`): it waits up to [`RESTART_WAIT`] for the old Shale to let go; when it does
//!   not, it asks who holds the lock and **never hands anything to the old Shale** (a hung one may still answer on its socket: the hand-over would end the new Shale with
//!   exit code 0 and show the person nothing, #1494), and opens the window of the wait in its timed-out state. Without the start of the old run (`--restarted` alone, from
//!   an older Shale) the old one is told by its version: the same version as ours is a Shale the person started meanwhile;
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
    /// `--restarted`, with `--after-update <started>`: the restart of an update (UPD-019); `started` is the start of the run that updated (seconds since 1970),
    /// `None` for a bare `--restarted` (an older Shale started this one)
    AfterUpdate {
        started: Option<u64>,
    },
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
            Start::AfterUpdate { .. } => RESTART_WAIT,
        }
    }

    /// The old run that this start waits for, `None` for a normal start.
    pub fn old(self) -> Option<Old> {
        match self {
            Start::Normal => None,
            Start::AfterUpdate { started } => Some(Old::Updated(started)),
            Start::AfterCrash { started } => Some(Old::Crashed(started)),
        }
    }
}

/// The old run that a start waits for, and how it is told from another Shale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Old {
    /// the run that crashed; its start (the `started` of its report), `None` when the report could not be read: then nothing that holds the lock can be told from it
    Crashed(Option<u64>),
    /// the run that updated and started this one; its start, `None` when an older Shale started this one: then it is told by its version
    Updated(Option<u64>),
}

impl Old {
    /// Whether it is the run of an update (the words of the window say so; nothing crashed).
    pub fn is_update(self) -> bool {
        matches!(self, Old::Updated(_))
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
    /// the old run (the same start of the run, or for a bare `--restarted` another version than ours); its process id, as it told it
    Old(u32),
    /// another Shale: one that was started meanwhile
    Other,
    /// nobody answers, or the answer does not say which run it is
    Unreachable,
}

/// The old run, from what a Shale that holds the lock answered to `shale/hello` (`answer`); `ours` is the version of this Shale. With the start of the old run, the same start
/// is the old one and another start is another Shale; an answer without a start of the run (a Shale from before it was told) or no answer does not say which run it is.
/// Without it (a bare `--restarted`) the version tells: ours is a Shale the person started meanwhile, another one is the old one. A crash whose start is not known cannot
/// be told at all.
pub fn who_of(answer: Result<Running, CallError>, old: Old, ours: &str) -> Who {
    let Ok(running) = answer else { return Who::Unreachable };
    let named = |same: bool| if same { running.pid.map_or(Who::Unreachable, Who::Old) } else { Who::Other };
    match old {
        Old::Crashed(None) => Who::Unreachable,
        Old::Crashed(Some(started)) | Old::Updated(Some(started)) => running.started.map_or(Who::Unreachable, |s| named(s == started)),
        Old::Updated(None) => named(running.version != ours),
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
    /// the old Shale does not let go and is the old run (or cannot be told from it): hand over nothing, wait in a window, with the process id when it is known
    StillRunning(Old, Option<u32>),
}

/// What to do for this `start` when the claim found `found`. `who` is asked only when it matters: a start after an update or from the crash window that finds the lock
/// taken (for the update, the first wait of [`RESTART_WAIT`] is over by then).
pub fn decide(found: Found, start: Start, who: impl FnOnce() -> Who) -> Step {
    match (found, start.old()) {
        (Found::Owner, _) => Step::Run,
        (Found::Unchecked, _) => Step::RunUnlocked,
        (Found::AlreadyRunning, None) => Step::HandOver,
        // the run that crashed is not known: nothing that holds the lock can be told from it, so nothing is handed over
        (Found::AlreadyRunning, Some(old @ Old::Crashed(None))) => Step::StillRunning(old, None),
        (Found::AlreadyRunning, Some(old)) => match who() {
            Who::Other => Step::HandOver,
            Who::Old(pid) => Step::StillRunning(old, Some(pid)),
            Who::Unreachable => Step::StillRunning(old, None),
        },
    }
}

/// Ask the Shale of `dir` which run it is: the old one or another ([`who_of`]). A crash whose start is not known is not asked.
pub fn who_holds(dir: &Path, old: Old) -> Who {
    if old == Old::Crashed(None) {
        return Who::Unreachable;
    }
    who_of(hello(dir), old, crate::update::CURRENT)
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
        (_, Event::Answered(Who::Old(pid))) => Phase::TimedOut { pid: Some(pid) },
        (_, Event::Answered(Who::Unreachable)) => Phase::TimedOut { pid: None },
    }
}

/// A wait on a thread of its own: it tries for the lock, asks who holds it (at "Try again" another Shale may have taken it), then tries for it up to [`RESTART_WAIT`], and
/// when that runs out it asks again. The lock, when it got it, is in `got`.
fn watch(dir: &Path, old: Old, got: &Arc<Mutex<Option<FileLock>>>) -> Receiver<Event> {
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
        } else if let who @ Who::Other = who_holds(&dir, old) {
            Event::Answered(who)
        } else if take(RESTART_WAIT) {
            Event::Got
        } else {
            Event::Answered(who_holds(&dir, old))
        };
        let _ = tx.send(event);
    });
    rx
}

/// The line on stderr when the window of the wait opens.
pub const WAITING_LINE: &str = "shale: waiting for the old Shale to end";

/// The words of the window when the old Shale has not ended. With a `pid` the holder is known for certain to be the old Shale; without it the words say only that a
/// Shale still holds the notes, perhaps the old one, and name no process. After an update nothing crashed, and the words do not say so.
pub fn still_running_text(old: Old, pid: Option<u32>) -> String {
    // (each key is a literal of its call, so the check of the keys sees it, LANG-002)
    match (pid, old.is_update()) {
        (Some(pid), update) => {
            let known = if update { tr("update-old-running") } else { tr("crash-old-running") };
            format!("{known} {}", tr_args("crash-old-running-pid", &[("pid", &pid.to_string())]))
        }
        (None, true) => tr("update-old-running-maybe"),
        (None, false) => tr("crash-old-running-maybe"),
    }
}

/// Where the window of the wait begins. After a crash the first short try came before it, so it waits ([`RESTART_WAIT`]); after an update the first wait of
/// [`RESTART_WAIT`] is over already, so it begins timed out, with its words and "Try again" (which waits again).
pub fn first_phase(old: Old, pid: Option<u32>) -> Phase {
    if old.is_update() {
        Phase::TimedOut { pid }
    } else {
        Phase::Waiting
    }
}

/// Wait for the old Shale to let go of the lock, in a small window: "Waiting for the old Shale to end…" (after an update it begins with the plain words, [`first_phase`],
/// and `pid` is what the holder told), and when [`RESTART_WAIT`] is over, plain words (the old Shale has
/// not ended, end it or restart the computer) with "Try again", which waits again, and "Quit". What the window does is [`advance`]; this only draws it. The person is never
/// left with nothing: when no window can be opened the words go to stderr and the start ends. Shale never ends the old process by itself.
pub fn wait_for_old(dir: &Path, old: Old, pid: Option<u32>) -> Waited {
    crate::i18n::select(crate::i18n::SYSTEM);
    // (for a start from a terminal, and for the scenario that waits for it: the window of the wait is about to open)
    eprintln!("{WAITING_LINE}");
    let got: Arc<Mutex<Option<FileLock>>> = Arc::new(Mutex::new(None));
    let first = first_phase(old, pid);
    let phase = Arc::new(Mutex::new(first));
    let mut rx = (first == Phase::Waiting).then(|| watch(dir, old, &got));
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
            ui.label(still_running_text(old, pid));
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
                (Event::TryAgain, Phase::Waiting) => Some(watch(&again_dir, old, &again_got)),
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
            still_running_text(
                old,
                match end {
                    Phase::TimedOut { pid } => pid,
                    _ => None,
                }
            )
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
const WITH_VALUE: [&str; 14] = ["--screenshot", "--record", "--record-limit", "--frame-log", "--view", "--keys", "--result", "--events", "--replay", "--overlay", "--size", "--vault", "--after-crash", "--after-update"];

/// The arguments of the start that goes on after the wait: those of this start, in order, without `--restarted` and without `--after-crash` or `--after-update` and its value. The lock is
/// free by then, so the new start is a normal one: if another Shale takes the lock in between, it hands over at once and does not wait again in a window, so it cannot
/// go round in a circle. `--without-tabs`, the folders and everything else stay.
#[cfg(any(target_os = "linux", test))]
pub fn args_after_wait(args: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    let mut kept = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--restarted") => {}
            Some("--after-crash" | "--after-update") => {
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
/// not be started, and this process is as it was. The standard library sets SIGPIPE back to its default (end the process) in this process right before the exec, and a
/// failed exec leaves it so: it is ignored again here, as Rust starts every program, so a later write to a closed pipe is an error and not the end of Shale.
#[cfg(target_os = "linux")]
pub fn exec_again(program: &Path, args: &[OsString]) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    let error = crate::program::relaunch_command(program).args(args).exec();
    // SAFETY: setting the action of one signal to "ignore" has no preconditions and installs no handler
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
    error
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
