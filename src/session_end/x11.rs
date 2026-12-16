//! X11: the X server goes away (DATA-029, #1456). A logout on X11 can end the server before any signal arrives. winit reads its events with Xlib
//! and sets no handler for a broken connection, so Xlib's own default ends the process with `exit(1)` and `on_exit` never runs.
//!
//! From libX11 1.7 on, `XSetIOErrorExitHandler` replaces that exit by a handler, and Xlib returns to its caller when the handler returns. The
//! function is looked up with `dlsym` (an older libX11 has none: the program goes on without, and says so). The handler does what the signal
//! handler does, no more: it makes this a request of the system and wakes the window. The window's `logic` does the saving, and then the program
//! ends itself (`ShaleApp::session_end_tick`): it does not close the window, which would call the dead display.

use std::ffi::c_void;

/// `XIOErrorExitHandler` of Xlib.h.
type ExitHandler = unsafe extern "C" fn(display: *mut c_void, data: *mut c_void);

/// `XSetIOErrorExitHandler` of Xlib.h (libX11 1.7 and later).
type SetExitHandler = unsafe extern "C" fn(display: *mut c_void, handler: Option<ExitHandler>, data: *mut c_void);

/// Called by Xlib on the window's thread, inside the failing call: it must not call Xlib, and does not.
unsafe extern "C" fn on_io_error(_display: *mut c_void, _data: *mut c_void) {
    super::PROCESS.lose_display();
}

/// Watch the connection of this event loop's X display. False for another display system, or when this libX11 cannot (told on stderr).
pub fn attach(handle: &impl winit::raw_window_handle::HasDisplayHandle) -> bool {
    let Ok(h) = handle.display_handle() else { return false };
    let winit::raw_window_handle::RawDisplayHandle::Xlib(x) = h.as_raw() else { return false };
    let Some(display) = x.display else { return false };
    let Some(set) = set_exit_handler() else {
        eprintln!("shale: this libX11 is older than 1.7, so a lost X server ends Shale without saving; the end of a session by signal is saved");
        return false;
    };
    // SAFETY: `set` is XSetIOErrorExitHandler with the signature of Xlib.h; the display belongs to the event loop, which lives as long as the program
    unsafe { set(display.as_ptr(), Some(on_io_error), std::ptr::null_mut()) };
    true
}

/// `XSetIOErrorExitHandler` from the libX11 that the window toolkit has loaded, when it has it.
fn set_exit_handler() -> Option<SetExitHandler> {
    // SAFETY: both names are NUL-terminated; the library is never closed, so the function stays valid; the type is the one of Xlib.h
    unsafe {
        let lib = libc::dlopen(b"libX11.so.6\0".as_ptr().cast(), libc::RTLD_NOW);
        if lib.is_null() {
            return None;
        }
        let symbol = libc::dlsym(lib, b"XSetIOErrorExitHandler\0".as_ptr().cast());
        (!symbol.is_null()).then(|| std::mem::transmute::<*mut c_void, SetExitHandler>(symbol))
    }
}
