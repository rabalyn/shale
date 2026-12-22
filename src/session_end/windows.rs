//! Windows: the end of the session arrives as messages to every top-level window (DATA-027, #1456): `WM_QUERYENDSESSION` ("may the session
//! end?") and `WM_ENDSESSION` ("it does end", `wParam` TRUE, or "it was cancelled", FALSE). The window toolkit does not handle them, and a
//! message-only window does not get them, so a thread of ours owns a hidden **top-level** window and a message loop.
//!
//! `WM_QUERYENDSESSION` is answered TRUE and nothing else happens: another program can still say no, and a session that goes on
//! must not find Shale closed. `WM_ENDSESSION` with TRUE sets the flag, wakes the window, and does **not return** until the window said it
//! is done (or the wait is over): Windows may end the process right after the message returns, and the window's `logic` has to save first.

use super::State;
use std::cell::Cell;
use std::ptr::{null, null_mut};
use std::sync::mpsc::Sender;
use std::sync::OnceLock;
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW, TranslateMessage, MSG, WM_ENDSESSION, WM_QUERYENDSESSION, WNDCLASSW, WS_OVERLAPPED};

thread_local! {
    /// What the window procedure of this thread reports to, and how long `WM_ENDSESSION` waits. The window lives on this thread alone, so the
    /// procedure (which has no argument for it) finds them here.
    static REPORT: Cell<Option<(&'static State, Duration)>> = const { Cell::new(None) };
}

/// Start the thread with the hidden window. `state` is told of the end of the session; `wait` is how long `WM_ENDSESSION` waits for its
/// `finish`. The window's handle (as a number) when it was made, `None` when the thread or the window could not be made.
pub(super) fn start(state: &'static State, wait: Duration) -> Option<isize> {
    let (made, handle) = std::sync::mpsc::channel();
    std::thread::Builder::new().name("session-end".into()).spawn(move || run(state, wait, &made)).ok()?;
    handle.recv().ok().flatten()
}

/// The body of the thread: make the window, tell `made` its handle (or `None`), and run the message loop until the process ends.
fn run(state: &'static State, wait: Duration, made: &Sender<Option<isize>>) {
    REPORT.with(|r| r.set(Some((state, wait))));
    let Some(hwnd) = make_window() else {
        let _ = made.send(None);
        return;
    };
    let _ = made.send(Some(hwnd as isize));
    // SAFETY: a message loop over a `MSG` of ours, on the thread that owns the window
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// A top-level window that is never shown (no `WS_VISIBLE`, no `ShowWindow`) and has no size: it exists to get the messages.
fn make_window() -> Option<HWND> {
    // A class belongs to the process and its name is taken for as long as the process lives: registering it a second time fails
    // (ERROR_CLASS_ALREADY_EXISTS). So it is registered once, for every window of this process; all of them have the same procedure.
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    let class: Vec<u16> = "ShaleSessionEnd".encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: the class and window title are NUL-terminated and live through the calls; the class names this thread's own procedure
    unsafe {
        let instance = GetModuleHandleW(null());
        let registered = *REGISTERED.get_or_init(|| RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: instance, lpszClassName: class.as_ptr(), ..Default::default() }) != 0);
        if !registered {
            return None;
        }
        let hwnd = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), WS_OVERLAPPED, 0, 0, 0, 0, null_mut(), null_mut(), instance, null());
        (!hwnd.is_null()).then_some(hwnd)
    }
}

/// The messages of the hidden window.
unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        // yes, the session may end: nothing is done until it does end
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION => {
            // wParam TRUE: the session ends. FALSE: another program said no, and the program goes on as it was (with its mark of the run, CRASH-010).
            if wparam == 0 {
                crate::run_mark::restore();
            } else {
                if let Some((state, wait)) = REPORT.with(Cell::get) {
                    state.request();
                    state.wait_finished(wait);
                }
            }
            0
        }
        // SAFETY: the arguments are those this procedure was called with
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Tests: the window's message procedure through a window of its own, as the system calls it.
#[cfg(test)]
pub(super) fn send(hwnd: isize, msg: u32, wparam: usize) -> isize {
    // SAFETY: `hwnd` is the handle `start` gave; SendMessageW calls the procedure on the window's thread and returns its answer
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW(hwnd as HWND, msg, wparam, 0) }
}
