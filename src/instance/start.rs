//! Which kind of start asks for the lock of the single instance, and what each does when the lock is taken (DATA-015, UPD-019, CRASH-007, #1451).
//!
//! * a normal start: a second Shale hands its folders to the one that runs and ends (DATA-015);
//! * the start after an update (`--restarted`): it waits up to [`RESTART_WAIT`] for the old Shale to let go, then does what a normal start does;
//! * the start from the crash window (`--after-crash <start of the crashed run>`): it waits the same, but **never hands anything to the process that crashed**
//!   (it may hang and still answer on its socket, and then the hand-over would end the new Shale with exit code 0 and show the person nothing). When the lock is not let
//!   go, [`wait_for_old`] shows a window in plain words with "Try again". Shale never ends the old process by itself and never starts without the lock.
//!
//! The decision is [`decide`], a pure function.

use super::{acquire, hello, Claim, GRACE, RESTART_WAIT};
use crate::fsutil::FileLock;
use crate::i18n::{tr, tr_args};
use eframe::egui;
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
    /// `--after-crash <started>`: "Start again" of the crash window; `started` is the start of the run that crashed (seconds since 1970, the `started` of its report)
    AfterCrash {
        started: u64,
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
        (Found::AlreadyRunning, Start::AfterCrash { .. }) => match who() {
            Who::Other => Step::HandOver,
            Who::Crashed(pid) => Step::StillRunning(Some(pid)),
            Who::Unreachable => Step::StillRunning(None),
        },
        (Found::AlreadyRunning, _) => Step::HandOver,
    }
}

/// Ask the Shale of `dir` which run it is: the one that crashed (its `started` is `crashed_started`) or another.
pub fn who_holds(dir: &Path, crashed_started: u64) -> Who {
    match hello(dir) {
        Ok(running) if running.started == Some(crashed_started) => running.pid.map_or(Who::Unreachable, Who::Crashed),
        Ok(_) => Who::Other,
        Err(_) => Who::Unreachable,
    }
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
    /// the person quit
    Quit,
}

/// A try for the lock on a thread of its own: it says whether it got it (the lock is in `got`), after [`RESTART_WAIT`] at the most.
fn poll(dir: &Path, got: &Arc<Mutex<Option<FileLock>>>) -> Receiver<bool> {
    let (tx, rx) = channel();
    let (dir, got) = (dir.to_path_buf(), got.clone());
    std::thread::spawn(move || {
        let lock = acquire(&dir, RESTART_WAIT).ok().flatten();
        let ok = lock.is_some();
        *got.lock().unwrap_or_else(PoisonError::into_inner) = lock;
        let _ = tx.send(ok);
    });
    rx
}

/// The words of the window when the old Shale has not ended; `pid` when it is known for certain.
pub fn still_running_text(pid: Option<u32>) -> String {
    match pid {
        Some(pid) => format!("{} {}", tr("crash-old-running"), tr_args("crash-old-running-pid", &[("pid", &pid.to_string())])),
        None => tr("crash-old-running"),
    }
}

/// Wait for the old Shale to let go of the lock, in a small window: "Waiting for the old Shale to end…", and when [`RESTART_WAIT`] is over, plain words (the old one has
/// not ended, end it or restart the computer) with "Try again", which waits again, and "Quit". The person is never left with nothing: when no window can be opened the
/// words go to stderr and the start ends. Shale never ends the old process by itself.
pub fn wait_for_old(dir: &Path, pid: Option<u32>) -> Waited {
    crate::i18n::select(crate::i18n::SYSTEM);
    let got: Arc<Mutex<Option<FileLock>>> = Arc::new(Mutex::new(None));
    let (mut rx, mut timed_out) = (Some(poll(dir, &got)), false);
    let (again_dir, again_got) = (dir.to_path_buf(), got.clone());
    let viewport = super::already_running_window();
    let ran = eframe::run_ui_native("Shale", eframe::NativeOptions { viewport, ..Default::default() }, move |ui, _frame| {
        match rx.as_ref().map(Receiver::try_recv) {
            Some(Ok(true)) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
            Some(Ok(false)) | Some(Err(TryRecvError::Disconnected)) => {
                rx = None;
                timed_out = true;
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        ui.add_space(8.0);
        if timed_out {
            ui.label(still_running_text(pid));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button(tr("crash-try-again")).clicked() {
                    rx = Some(poll(&again_dir, &again_got));
                    timed_out = false;
                }
                if ui.button(tr("crash-quit")).clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        } else {
            ui.label(tr("crash-waiting-for-old"));
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
    });
    if ran.is_err() {
        eprintln!("{}", still_running_text(pid));
    }
    match got.lock().unwrap_or_else(PoisonError::into_inner).take() {
        Some(lock) => Waited::Got(lock),
        None => Waited::Quit,
    }
}
