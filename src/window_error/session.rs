//! What a Linux start asks of the system before the window is made (BUILD-079): a display, and the keyboard libraries that winit
//! loads. winit panics when `libxkbcommon-x11` is missing (`xkbcommon-dl`, `x11.rs`), so the libraries are looked for first, with
//! the safe functions of the same crate and the same names winit uses, and the panic never happens.

use super::{Cause, Failure, KeyboardLib};

/// Which display systems the variables of the process name, read the way winit reads them: a variable that is empty is not set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session {
    /// `WAYLAND_DISPLAY` or `WAYLAND_SOCKET` is set (winit tries Wayland first)
    pub wayland: bool,
    /// `DISPLAY` is set
    pub x11: bool,
}

impl Session {
    /// The session `get` describes (a function that gives the value of a variable).
    pub fn from_vars(get: impl Fn(&str) -> Option<String>) -> Session {
        let set = |name: &str| get(name).is_some_and(|v| !v.is_empty());
        Session { wayland: set("WAYLAND_DISPLAY") || set("WAYLAND_SOCKET"), x11: set("DISPLAY") }
    }

    /// The session of this process.
    pub fn of_process() -> Session {
        Session::from_vars(|name| std::env::var(name).ok())
    }

    pub fn has_display(self) -> bool {
        self.wayland || self.x11
    }
}

/// The failure that stops the start before the window is made, if there is one: no display, or a keyboard library that `is_there`
/// says is missing. A Wayland session does not need `libxkbcommon-x11`.
pub fn preflight_with(session: Session, is_there: impl Fn(KeyboardLib) -> bool) -> Option<Failure> {
    if !session.has_display() {
        Some(Failure::new(Cause::NoDisplay, "no display variable is set"))
    } else if !is_there(KeyboardLib::Core) {
        Some(Failure::new(Cause::Keyboard(KeyboardLib::Core), "libxkbcommon.so.0 could not be loaded"))
    } else if !session.wayland && !is_there(KeyboardLib::X11) {
        Some(Failure::new(Cause::Keyboard(KeyboardLib::X11), "libxkbcommon-x11.so.0 could not be loaded"))
    } else {
        None
    }
}

/// Whether the system has the keyboard library, tried the way winit tries it.
fn keyboard_is_there(lib: KeyboardLib) -> bool {
    match lib {
        KeyboardLib::Core => xkbcommon_dl::xkbcommon_option().is_some(),
        KeyboardLib::X11 => xkbcommon_dl::x11::xkbcommon_x11_option().is_some(),
    }
}

/// The failure that stops this start before the window is made, if any.
pub fn preflight() -> Option<Failure> {
    preflight_with(Session::of_process(), keyboard_is_there)
}

/// Whether the process names a display, for the choice of a dialog program.
pub fn has_display() -> bool {
    Session::of_process().has_display()
}
