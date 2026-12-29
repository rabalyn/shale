//! The message on the desktop, for a person who started Shale from a menu and has no terminal (BUILD-080). The terminal gets the
//! message always; this is the second way, with the short text and without the system's own words.
//!
//! One way, then another if it fails, then none (`choose`): Linux asks the notification service of the desktop, which keeps a
//! notification of urgency critical until it is closed, and else starts the first of `zenity`, `kdialog` and `xmessage` that it
//! finds on the `PATH`; Windows shows a message box; macOS asks `osascript` for an alert. The text is always an argument or a
//! string of its own, never a part of a command line and never of a script (SEC-005). Nothing waits for a dialog program, and
//! the call on the notification service has a limit, so a service that does not answer cannot hold the end of the program.

use super::Message;

/// How the desktop was told, for the tests and the trace.
#[derive(Debug, PartialEq, Eq)]
pub enum Way {
    /// a run of the testing aids: only the terminal gets it
    Skipped,
    /// the first way worked
    First,
    /// the second way worked: the program that was started
    Second(String),
    /// neither worked: only the terminal got it
    Nothing,
}

/// Tells the desktop with `first(title, body)` and, when that fails, with `second(title, text)`, which names what it started.
/// A run of the testing aids (`--screenshot`, `--record`, `--keys`) tells nobody: those run in tests and recordings, where a
/// dialog would stand in the way (BUILD-080).
pub(super) fn choose(message: &Message, script_run: bool, first: impl FnOnce(&str, &str) -> Result<(), String>, second: impl FnOnce(&str, &str) -> Result<String, String>) -> Way {
    if script_run {
        return Way::Skipped;
    }
    if first(&message.title, &message.body).is_ok() {
        return Way::First;
    }
    match second(&message.title, &message.dialog_text()) {
        Ok(program) => Way::Second(program),
        Err(_) => Way::Nothing,
    }
}

#[cfg(target_os = "linux")]
pub(super) fn show(message: &Message, script_run: bool) -> Way {
    let has_display = super::session::has_display();
    choose(
        message,
        script_run,
        |summary, body| {
            let (summary, body) = (summary.to_string(), body.to_string());
            with_limit(NOTIFY_LIMIT, move || crate::notify::post_critical(&summary, &body))
        },
        // the dialog programs need a screen; without one there is nothing to start
        |title, text| if has_display { start_dialog(title, text, &path_dirs()) } else { Err("no display".to_string()) },
    )
}

/// How long the call on the notification service may take: only a guard against a hang, not an expectation (DEV-130).
#[cfg(target_os = "linux")]
const NOTIFY_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

/// The result of `job`, which runs on a thread of its own; an error text if it has not finished within `limit`.
#[cfg(target_os = "linux")]
pub(super) fn with_limit(limit: std::time::Duration, job: impl FnOnce() -> Result<(), String> + Send + 'static) -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("shale-window-error-notify".into())
        .spawn(move || {
            let _ = tx.send(job());
        })
        .map_err(|e| e.to_string())?;
    rx.recv_timeout(limit).unwrap_or_else(|_| Err("the notification service did not answer".to_string()))
}

/// The folders of the `PATH`, and no others: a program that is only in a usual place of `program::search_dirs` is not looked for,
/// so a start with an empty `PATH` (the process test of BUILD-080) can never show a dialog on the machine.
#[cfg(target_os = "linux")]
fn path_dirs() -> Vec<std::path::PathBuf> {
    std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default()
}

/// The dialog programs, in the order they are tried.
#[cfg(target_os = "linux")]
const DIALOG_PROGRAMS: [&str; 3] = ["zenity", "kdialog", "xmessage"];

/// The first of the dialog programs that is in `dirs`: its name and its file.
#[cfg(target_os = "linux")]
pub(super) fn first_program(dirs: &[std::path::PathBuf]) -> Option<(&'static str, std::path::PathBuf)> {
    DIALOG_PROGRAMS.iter().find_map(|name| crate::program::find_in(name, dirs).map(|file| (*name, file)))
}

/// The arguments of a dialog program that shows `text` as it is: `zenity` without markup, `kdialog` and `xmessage` take text.
/// The text starts with a letter, so no program reads it as an option.
#[cfg(target_os = "linux")]
pub(super) fn dialog_args(program: &str, title: &str, text: &str) -> Vec<String> {
    let args: &[&str] = match program {
        "zenity" => &["--error", "--no-markup", "--title", title, "--text", text],
        "kdialog" => &["--error", text, "--title", title],
        _ => &["-center", text],
    };
    args.iter().map(|a| a.to_string()).collect()
}

/// Starts the first dialog program found in `dirs`, with no shell and without waiting for it; the name of what started.
#[cfg(target_os = "linux")]
pub(super) fn start_dialog(title: &str, text: &str, dirs: &[std::path::PathBuf]) -> Result<String, String> {
    use std::process::Stdio;
    let (name, file) = first_program(dirs).ok_or_else(|| "no dialog program found".to_string())?;
    let mut command = crate::program::unconfined(&file, crate::program::Why::ShowsMessage);
    command.args(dialog_args(name, title, text)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    crate::program::spawn(&mut command).map(|_child| name.to_string()).map_err(|e| e.to_string())
}

#[cfg(windows)]
pub(super) fn show(message: &Message, script_run: bool) -> Way {
    choose(message, script_run, |title, body| message_box("Shale", &format!("{title}\n\n{body}")), |_, _| Err("no other way".to_string()))
}

/// A message box with an OK button, which waits for the person: the program ends after it.
#[cfg(windows)]
fn message_box(title: &str, text: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (title, text) = (wide(title), wide(text));
    // SAFETY: both are NUL-terminated UTF-16 strings that live until the call returns; the box has no owner window
    let shown = unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR) };
    if shown == 0 {
        Err("MessageBoxW failed".to_string())
    } else {
        Ok(())
    }
}

#[cfg(target_os = "macos")]
pub(super) fn show(message: &Message, script_run: bool) -> Way {
    choose(message, script_run, start_alert, |_, _| Err("no other way".to_string()))
}

/// The program that shows an alert.
#[cfg(target_os = "macos")]
const OSASCRIPT: &str = "/usr/bin/osascript";

/// The arguments of `osascript` for an alert: the script is fixed and takes the title and the text as its arguments, so the text
/// is never a part of the script. The text starts with a letter, so `osascript` reads it as an argument and not an option.
#[cfg(target_os = "macos")]
pub(super) fn osascript_args(title: &str, text: &str) -> Vec<String> {
    ["-e", "on run argv", "-e", "display alert (item 1 of argv) message (item 2 of argv) as critical", "-e", "end run", title, text].iter().map(|a| a.to_string()).collect()
}

/// Starts `osascript` for an alert, without waiting for it.
#[cfg(target_os = "macos")]
fn start_alert(title: &str, text: &str) -> Result<(), String> {
    use std::process::Stdio;
    let mut command = crate::program::unconfined(OSASCRIPT, crate::program::Why::ShowsMessage);
    command.args(osascript_args(title, text)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    crate::program::spawn(&mut command).map(|_child| ()).map_err(|e| e.to_string())
}
