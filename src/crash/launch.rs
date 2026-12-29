//! Shale starts itself: the crash window after a crash, and "Start again" (CRASH-005, CRASH-007, CRASH-008).
//!
//! Both are the program of this install, started by the way the restart after an update is (`update::install::Relaunch`, UPD-019): `program::relaunch_command`, no
//! shell, the arguments one by one. The crash window is started with `--crash-window <report>`; "Start again" with `--restarted`, which waits until the old program
//! has let go of the instance lock, and with `--without-tabs` for "Start without the open tabs". Run from an AppImage the program is the AppImage file (`$APPIMAGE`):
//! the path of the running executable is inside a mount that goes away with the crashed program.

use crate::update::install::{relaunch_for, Relaunch, RESTARTED};
use crate::update::kind::{detect, Facts, InstallKind};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The argument that makes Shale the crash window (CRASH-005).
pub const WINDOW_ARG: &str = "--crash-window";
/// The option that makes the first vault open no tab (CRASH-008).
pub const WITHOUT_TABS_ARG: &str = "--without-tabs";
/// The option of a start from the crash window, with the start of the run that crashed: the new Shale hands nothing to a Shale that crashed (CRASH-007).
pub const AFTER_CRASH_ARG: &str = "--after-crash";

/// The report named by the arguments of a start as the crash window (exactly `--crash-window <report>`), none for any other start.
pub fn requested(args: &[String]) -> Option<PathBuf> {
    match args {
        [flag, report] if flag == WINDOW_ARG => Some(PathBuf::from(report)),
        _ => None,
    }
}

/// Where this program is: the running executable and, when it runs from an AppImage, the AppImage file.
pub struct Own {
    pub exe: PathBuf,
    pub appimage: Option<PathBuf>,
}

impl Own {
    /// This program, as the system tells.
    pub fn here() -> Own {
        let exe = std::env::current_exe().and_then(|p| p.canonicalize()).unwrap_or_default();
        Own { exe, appimage: std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|p| p.is_file()) }
    }

    fn program(&self) -> PathBuf {
        self.appimage.clone().unwrap_or_else(|| self.exe.clone())
    }
}

/// How to start the crash window for `report`.
pub fn window_plan(own: &Own, report: &Path) -> Relaunch {
    Relaunch { program: own.program(), args: vec![WINDOW_ARG.into(), report.as_os_str().to_os_string()] }
}

/// How to start Shale again: the restart of an update for this kind of install, else this program with `--restarted`; `--after-crash <start of the run that crashed>`
/// always follows (`crashed_started`, from its report), and `--after-crash unknown` when the report could not be read: a start from the crash window must never hand its
/// folders to a Shale that crashed, and cannot tell which Shale that is without it. `without_tabs` adds `--without-tabs`.
pub fn restart_plan(own: &Own, kind: &InstallKind, without_tabs: bool, crashed_started: Option<u64>) -> Relaunch {
    let mut plan = match (&own.appimage, relaunch_for(kind)) {
        (Some(image), _) => Relaunch { program: image.clone(), args: vec![RESTARTED.into()] },
        (None, Some(plan)) => plan,
        (None, None) => Relaunch { program: own.exe.clone(), args: vec![RESTARTED.into()] },
    };
    plan.args.extend([OsString::from(AFTER_CRASH_ARG), OsString::from(crashed_started.map_or_else(|| "unknown".to_string(), |started| started.to_string()))]);
    if without_tabs {
        plan.args.push(OsString::from(WITHOUT_TABS_ARG));
    }
    plan
}

/// Start `plan` detached from this process. The crash window keeps the terminal's standard error, so a start from a terminal sees why it failed.
fn spawn(plan: &Relaunch, keep_stderr: bool) -> Result<(), String> {
    let mut command = crate::program::relaunch_command(&plan.program);
    command.args(&plan.args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
    if !keep_stderr {
        command.stderr(std::process::Stdio::null());
    }
    crate::program::spawn(&mut command).map(|_| ()).map_err(|e| format!("could not start {} ({e})", plan.program.display()))
}

/// Start the crash window for `report`.
pub fn start_window(report: &Path) -> Result<(), String> {
    spawn(&window_plan(&Own::here(), report), true)
}

/// Start Shale again, as the button "Start again" (`without_tabs` false) or "Start without the open tabs" (true) says.
pub fn start_again(without_tabs: bool, crashed_started: Option<u64>) -> Result<(), String> {
    let own = Own::here();
    let kind = detect(&own.exe, &Facts::gather(&own.exe));
    spawn(&restart_plan(&own, &kind, without_tabs, crashed_started), false)
}
