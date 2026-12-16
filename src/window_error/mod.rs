//! What Shale says when its window cannot open, or has to close (BUILD-079, BUILD-080, #1441).
//!
//! Without this, a window that cannot open ends the program with no message at all: the window toolkit only logs the error, and
//! Shale installs no logger. This module finds out why the start failed, names what is missing and what to try, and ends the
//! program with the exit code 1. The cause is read from the session before the window is made (no display, a missing keyboard
//! library) and from the error the window toolkit gives or logs (the graphics, everything else). The text goes to the terminal
//! always and to the desktop too (`desk.rs`), never for a run of the testing aids.
//!
//! The failure happens before the app is made, so it never touches the vault or the settings. The text holds no password, no
//! path of a note or vault and no account name: the details come from other crates, so the person's home folder in them is
//! replaced by `~` and their length is limited.

#[cfg(target_os = "linux")]
pub mod capture;
mod desk;
#[cfg(target_os = "linux")]
pub mod session;
#[cfg(test)]
mod tests;

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// The exit code of every failure of the window (BUILD-079).
pub const EXIT_CODE: i32 = 1;

/// The most characters of the details line, which comes from other crates.
const MAX_DETAILS: usize = 300;

/// What the text of a graphics error of the window toolkit starts with (`eframe::Error::Wgpu`).
const GRAPHICS_PREFIX: &str = "WGPU error:";

/// Whether the app creator has run, which means the window and the graphics are there.
static WINDOW_OPEN: AtomicBool = AtomicBool::new(false);

/// Said by the app creator: the window is there, so a later error is "had to close", not "could not open".
pub fn window_is_open() {
    WINDOW_OPEN.store(true, Ordering::SeqCst);
}

/// The keyboard library that is missing.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyboardLib {
    /// `libxkbcommon`, which Wayland and X11 need
    Core,
    /// `libxkbcommon-x11`, which an X11 session needs too
    X11,
}

/// Why the window did not open, or had to close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// started without a desktop session: no display variable is set
    #[cfg(target_os = "linux")]
    NoDisplay,
    /// a display is named, but the Wayland or X11 libraries are missing or the session does not answer
    #[cfg(target_os = "linux")]
    Connection,
    /// a keyboard library is missing
    #[cfg(target_os = "linux")]
    Keyboard(KeyboardLib),
    /// no usable graphics driver
    Graphics,
    /// anything else: the system's own words are in the details
    Other,
    /// the window was open and an error ended it
    Closed,
}

/// A window that did not open or had to close: the cause and the system's own words.
#[derive(Debug, PartialEq, Eq)]
pub struct Failure {
    cause: Cause,
    details: String,
}

impl Failure {
    /// A failure of `cause`, with the text the system gave (`details` may be empty).
    pub fn new(cause: Cause, details: impl Into<String>) -> Failure {
        Failure { cause, details: details.into() }
    }

    /// The event loop could not be built although a display is named.
    #[cfg(target_os = "linux")]
    pub fn connection(details: &str) -> Failure {
        Failure::new(Cause::Connection, details)
    }

    /// Says it on the terminal and, unless this is a run of the testing aids, on the desktop; then ends the program with
    /// the exit code 1 (BUILD-079, BUILD-080). Nothing else of the app is touched.
    pub fn end(self, script_run: bool) -> ! {
        let message = Message::of(&self, crate::userdirs::home_dir().as_deref());
        // a release build on Windows has no console: a stream that is not there is not an error
        let _ = writeln!(std::io::stderr(), "{}", message.terminal());
        desk::show(&message, script_run);
        std::process::exit(EXIT_CODE)
    }
}

/// Says `title` and `body` on the terminal and on the desktop, in the way of a failure of the window, and goes on: the program that calls it ends itself. For a
/// program that has its own words to say when its window cannot open (the crash window, CRASH-006). `title` and `body` are Shale's own words; `details` comes
/// from other crates and is cleaned like the details of a [`Failure`] (the home folder is `~`, one line, limited). Nothing of a note belongs in any of them.
pub fn tell(title: &str, body: &str, details: &str) {
    let message = Message { title: title.to_string(), body: body.to_string(), details: clean_details(details, crate::userdirs::home_dir().as_deref()) };
    let _ = writeln!(std::io::stderr(), "{}", message.terminal());
    let _ = desk::show(&message, false);
}

/// How a run of the window ended, as a failure or not (BUILD-079).
///
/// `ran` is what the event loop returned, as text; `recorded` is the error the window toolkit logged when it ended the window
/// (Linux: `capture.rs`; the other systems get the error as `ran`). The toolkit ends its event loop with success after it
/// logged an error, so a recorded error counts as a failure. A run that ended with success, with no error and with no window
/// ever made, is a failure of cause "other".
pub fn outcome(ran: Result<(), String>, recorded: Option<String>) -> Option<Failure> {
    outcome_of(ran, recorded, WINDOW_OPEN.load(Ordering::SeqCst))
}

fn outcome_of(ran: Result<(), String>, recorded: Option<String>, opened: bool) -> Option<Failure> {
    match (ran, recorded) {
        (Err(text), _) | (Ok(()), Some(text)) => Some(Failure::new(run_cause(&text, opened), text)),
        (Ok(()), None) if !opened => Some(Failure::new(Cause::Other, "the window never opened, and the system gave no reason")),
        (Ok(()), None) => None,
    }
}

/// The cause of an error that came after the event loop was made: a window that was open had to close; a graphics error of the
/// window toolkit is the graphics; the rest is "other".
fn run_cause(text: &str, opened: bool) -> Cause {
    if opened {
        Cause::Closed
    } else if text.starts_with(GRAPHICS_PREFIX) {
        Cause::Graphics
    } else {
        Cause::Other
    }
}

/// The text of a failure, in the parts every way of showing it uses.
#[derive(Debug, PartialEq, Eq)]
pub struct Message {
    /// the first sentence: what happened
    title: String,
    /// what is missing and what to try
    body: String,
    /// the system's own words, cleaned; only the terminal gets them
    details: String,
}

impl Message {
    /// The message for `failure`; `home` is the person's home folder, which is not shown.
    pub fn of(failure: &Failure, home: Option<&Path>) -> Message {
        let (title, missing, to_try) = texts(failure.cause);
        Message { title: title.to_string(), body: format!("{missing}\n{to_try}"), details: clean_details(&failure.details, home) }
    }

    /// What goes to the terminal: all of it, with the details line.
    pub fn terminal(&self) -> String {
        let details = if self.details.is_empty() { String::new() } else { format!("\nDetails: {}", self.details) };
        format!("shale: {}\n{}{details}", self.title, self.body)
    }

    /// The text of a dialog of the desktop: the first sentence, an empty line and the rest, without the details.
    fn dialog_text(&self) -> String {
        format!("{}\n\n{}", self.title, self.body)
    }
}

/// The first sentence, what is missing and what to try for a cause.
fn texts(cause: Cause) -> (&'static str, String, String) {
    match cause {
        #[cfg(target_os = "linux")]
        Cause::NoDisplay => no_display(),
        #[cfg(target_os = "linux")]
        Cause::Connection => connection(),
        #[cfg(target_os = "linux")]
        Cause::Keyboard(lib) => keyboard(lib),
        Cause::Graphics => graphics(),
        Cause::Other => (
            "Shale could not open its window.",
            "Something went wrong while the window was made. The system gave an error.".to_string(),
            "What to try: start Shale again. If it keeps happening, start it from a terminal (shale) to see the details, and tell the Shale project about it.".to_string(),
        ),
        Cause::Closed => (
            "Shale had to close its window.",
            "An error ended the window while Shale was running.".to_string(),
            "What to try: start Shale again. If it keeps happening, start it from a terminal (shale) and tell the Shale project what it prints.".to_string(),
        ),
    }
}

#[cfg(target_os = "linux")]
fn no_display() -> (&'static str, String, String) {
    (
        "Shale could not open its window: there is no screen.",
        "Shale was started without a desktop session. WAYLAND_DISPLAY, WAYLAND_SOCKET and DISPLAY are all empty.".to_string(),
        "What to try: start Shale from your desktop, for example from the application menu. Over ssh, use a session with a screen (ssh -X). Commands without a window work anywhere: shale help lists them.".to_string(),
    )
}

#[cfg(target_os = "linux")]
fn connection() -> (&'static str, String, String) {
    (
        "Shale could not open its window: it cannot connect to the screen.",
        "The Wayland or X11 libraries are missing, or the desktop session that WAYLAND_DISPLAY or DISPLAY names does not answer.".to_string(),
        "What to try: start Shale from a running desktop session. If the libraries are missing, install them. \
         Arch: sudo pacman -S wayland libx11 libxcursor libxrandr libxi libxcb. \
         Debian or Ubuntu: sudo apt install libwayland-client0 libx11-6 libxcursor1 libxrandr2 libxi6 libxcb1. \
         Fedora: sudo dnf install libwayland-client libX11 libXcursor libXrandr libXi libxcb."
            .to_string(),
    )
}

#[cfg(target_os = "linux")]
fn keyboard(lib: KeyboardLib) -> (&'static str, String, String) {
    let (missing, arch, debian, fedora) = match lib {
        KeyboardLib::Core => ("The library libxkbcommon.so.0 was not found.", "libxkbcommon", "libxkbcommon0", "libxkbcommon"),
        KeyboardLib::X11 => ("The library libxkbcommon-x11.so.0 was not found. An X11 session needs it.", "libxkbcommon-x11", "libxkbcommon-x11-0", "libxkbcommon-x11"),
    };
    ("Shale could not open its window: a keyboard library is missing.", missing.to_string(), format!("What to try: install it. Arch: sudo pacman -S {arch}. Debian or Ubuntu: sudo apt install {debian}. Fedora: sudo dnf install {fedora}."))
}

fn graphics() -> (&'static str, String, String) {
    let (missing, to_try) = if cfg!(target_os = "linux") {
        (
            "Shale draws its window with Vulkan or OpenGL. Neither works on this computer.",
            "What to try: install or update the graphics driver. \
             Arch: sudo pacman -S mesa vulkan-icd-loader, and vulkan-radeon, vulkan-intel or nvidia-utils for your card. \
             Debian or Ubuntu: sudo apt install mesa-vulkan-drivers libgl1-mesa-dri libegl1. \
             Fedora: sudo dnf install mesa-dri-drivers mesa-vulkan-drivers. \
             If Shale worked before, try another backend: WGPU_BACKEND=gl shale, or WGPU_BACKEND=vulkan shale.",
        )
    } else if cfg!(windows) {
        (
            "Shale draws its window with DirectX 12, Vulkan or OpenGL. None of them works on this computer.",
            "What to try: update the graphics driver, from the maker of your graphics card or through Windows Update. \
             If Shale worked before, try another backend: set the environment variable WGPU_BACKEND to gl or vulkan, then start Shale again.",
        )
    } else {
        ("Shale draws its window with Metal. It does not work on this computer.", "What to try: update macOS, then start Shale again. If it keeps happening, restart the computer.")
    };
    ("Shale could not open its window: no usable graphics driver was found.", missing.to_string(), to_try.to_string())
}

/// The system's own words made fit to show: the home folder is `~`, a line break or other control character is a space, and
/// the length is limited (BUILD-079). The words come from other crates and may name paths.
fn clean_details(raw: &str, home: Option<&Path>) -> String {
    let mut text = raw.to_string();
    // a home of one character (`/`) would replace every slash
    if let Some(home) = home.map(|h| h.display().to_string()).filter(|h| h.chars().count() > 1) {
        text = replace_home(&replace_home(&text, &home), &home.replace('\\', "/"));
    }
    let spaced: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let one_line = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= MAX_DETAILS {
        return one_line;
    }
    let mut cut: String = one_line.chars().take(MAX_DETAILS - 1).collect();
    cut.push('…');
    cut
}

/// `text` with the folder `home` as `~`, where it ends a name: `/home/ann/x` but not `/home/anna/x`.
fn replace_home(text: &str, home: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(home) {
        let after = &rest[at + home.len()..];
        let ends_name = after.chars().next().is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '.')));
        out.push_str(&rest[..at]);
        out.push_str(if ends_name { "~" } else { home });
        rest = after;
    }
    out.push_str(rest);
    out
}
