//! X11: the X server goes away (DATA-029, #1456). A logout on X11 can end the server before a signal comes. Two things then end the program without a save:
//!
//! * Xlib's own default for a broken connection, `exit(1)`. From libX11 1.7 on, `XSetIOErrorExitHandler` replaces it by a handler, and Xlib returns to its
//!   caller when the handler returns. The handler makes this a request of the system and wakes the window, and does nothing else (no Xlib call).
//!   Xlib's default IO error handler does not reach that exit handler (it calls `exit(1)` itself, as the stack of the exit shows), so a handler of the process that
//!   only returns is set too: Xlib then calls the exit handler of the display and returns.
//! * A panic in winit. eframe asks the window for its size before `App::logic` runs (`take_egui_input`), and winit's X11 `inner_size` unwraps the answer of the
//!   server: on a dead connection it panics, and `logic` is never reached. Also x11rb may see the dead connection before Xlib does, so the handler may never run.
//!
//! So Shale owns the event loop on Linux and wraps eframe's application in [`Watched`], which forwards every callback. On X11 only, before each callback it asks
//! whether the display is gone (the flag of the Xlib handler, or the file descriptor of the connection reports a hang-up), and if so it does not forward but runs
//! eframe's `exiting` once: `App::on_exit` then does the work of a session end and ends the process (`ShaleApp::leave_on_exit`), so nothing calls the display.
//! A forwarded callback that panics while the display is gone (the server died during a frame) takes the same way. A panic while the display is there goes on
//! unchanged, to the report of a crash (`crash::guard`, CRASH-002).

use super::State;
use std::ffi::{c_int, c_void};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicI32, Ordering};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, StartCause, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

/// `XIOErrorExitHandler` of Xlib.h.
type ExitHandler = unsafe extern "C" fn(display: *mut c_void, data: *mut c_void);

/// `XSetIOErrorExitHandler` of Xlib.h (libX11 1.7 and later).
type SetExitHandler = unsafe extern "C" fn(display: *mut c_void, handler: Option<ExitHandler>, data: *mut c_void);

/// `XIOErrorHandler` of Xlib.h and `XSetIOErrorHandler`: the handler for every display of the process.
type IoHandler = unsafe extern "C" fn(display: *mut c_void) -> c_int;
type SetIoHandler = unsafe extern "C" fn(handler: Option<IoHandler>) -> Option<IoHandler>;

/// `XConnectionNumber` of Xlib.h: the file descriptor of the connection.
type ConnectionNumber = unsafe extern "C" fn(display: *mut c_void) -> c_int;

/// Called by Xlib on the window's thread, inside the failing call: it must not call Xlib, and does not.
unsafe extern "C" fn on_io_error(_display: *mut c_void, _data: *mut c_void) {
    super::PROCESS.lose_display();
}

/// The IO error handler of the process: it returns. Xlib's default handler ends the process with `exit(1)` itself, so the exit handler above is never reached (measured
/// on libX11 1.8.14: the stack of the exit is `_XDefaultIOError`); with a handler that returns, Xlib calls the exit handler of the display and returns to its caller.
pub(crate) unsafe extern "C" fn returning_io_handler(_display: *mut c_void) -> c_int {
    0
}

/// The file descriptor of the X connection that [`watch`] found, or -1.
static CONNECTION: AtomicI32 = AtomicI32::new(-1);

/// Is the display gone: the flag of the Xlib handler, or a hang-up of the connection ([`connection_gone`]). The same question the watch asks before a callback.
pub fn display_gone() -> bool {
    let fd = CONNECTION.load(Ordering::SeqCst);
    super::PROCESS.display_lost() || (fd >= 0 && connection_gone(fd))
}

/// What the call of a callback is to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Pass the callback on.
    Forward,
    /// The display is gone: run `exiting` instead, once.
    Leave,
}

/// Is the connection with this file descriptor broken? A poll without waiting: the peer closed it (hang-up, read hang-up) or it is in error. Pending input
/// is no sign (the mask has no `POLLIN`).
pub(crate) fn connection_gone(fd: c_int) -> bool {
    let mut p = libc::pollfd { fd, events: libc::POLLRDHUP, revents: 0 };
    // SAFETY: one `pollfd` of ours, with a timeout of 0
    let n = unsafe { libc::poll(&mut p, 1, 0) };
    n > 0 && p.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL | libc::POLLRDHUP) != 0
}

/// What decides whether a callback is forwarded.
pub(crate) struct Watch {
    state: &'static State,
    /// The X11 display is watched; false for Wayland and for a run without a window of the person's: everything is forwarded as it is.
    watching: bool,
    /// The file descriptor of the connection, when `XConnectionNumber` was found.
    fd: Option<c_int>,
    /// `exiting` was run: nothing is forwarded any more.
    left: bool,
}

impl Watch {
    pub(crate) fn new(state: &'static State, watching: bool, fd: Option<c_int>) -> Watch {
        Watch { state, watching, fd, left: false }
    }

    /// Is the display gone? The flag of the Xlib handler, or the hang-up of the connection (which then also sets the flag, so `on_exit` knows).
    fn gone(&self) -> bool {
        if self.state.display_lost() {
            return true;
        }
        if self.fd.is_some_and(connection_gone) {
            self.state.lose_display();
            return true;
        }
        false
    }

    /// Run one callback: `work(Phase::Forward)` passes it on, `work(Phase::Leave)` runs `exiting`. Never both, and `Leave` at most once.
    pub(crate) fn call(&mut self, work: &mut dyn FnMut(Phase)) {
        if self.left {
            return;
        }
        if !self.watching {
            return work(Phase::Forward);
        }
        if self.gone() {
            self.left = true;
            return work(Phase::Leave);
        }
        if let Err(panic) = catch_unwind(AssertUnwindSafe(|| work(Phase::Forward))) {
            if !self.gone() {
                resume_unwind(panic);
            }
            self.left = true;
            work(Phase::Leave);
        }
    }
}

/// The application of eframe with the watch before each callback.
pub struct Watched<H> {
    inner: H,
    watch: Watch,
}

/// Watch the X11 display of this event loop when there is one and `windowed`; any other application is forwarded as it is. Installs the handler of Xlib
/// when this libX11 has `XSetIOErrorExitHandler` (older: told on stderr, the watch of the connection still works).
pub fn watch<H>(inner: H, handle: &impl winit::raw_window_handle::HasDisplayHandle, windowed: bool) -> Watched<H> {
    let x11 = if windowed { x11_display(handle) } else { None };
    let watch = match x11 {
        Some(display) => {
            let (set, number, set_io) = lookup();
            if let Some(set) = set {
                // SAFETY: `set` is XSetIOErrorExitHandler with the signature of Xlib.h; the display belongs to the event loop, which lives as long as the program
                unsafe { set(display, Some(on_io_error), std::ptr::null_mut()) };
                // the handler of the process only makes Xlib reach the exit handler above; it is no use (and not set) without it
                if let Some(set_io) = set_io {
                    // SAFETY: `set_io` is XSetIOErrorHandler with the signature of Xlib.h; the handler does not look at its argument and calls nothing
                    unsafe { set_io(Some(returning_io_handler)) };
                }
            } else {
                eprintln!("shale: this libX11 is older than 1.7: a lost X server is noticed by the connection only, and Xlib's own exit may come first");
            }
            // SAFETY: `number` is XConnectionNumber with the signature of Xlib.h, called with the display of this event loop
            let fd = number.map(|number| unsafe { number(display) });
            CONNECTION.store(fd.unwrap_or(-1), Ordering::SeqCst);
            Watch::new(&super::PROCESS, true, fd)
        }
        None => Watch::new(&super::PROCESS, false, None),
    };
    Watched { inner, watch }
}

/// The Xlib display of this event loop, when it is an X11 one.
fn x11_display(handle: &impl winit::raw_window_handle::HasDisplayHandle) -> Option<*mut c_void> {
    let h = handle.display_handle().ok()?;
    match h.as_raw() {
        winit::raw_window_handle::RawDisplayHandle::Xlib(x) => x.display.map(|d| d.as_ptr()),
        _ => None,
    }
}

/// The two functions of the libX11 that the window toolkit has loaded, when it has them.
fn lookup() -> (Option<SetExitHandler>, Option<ConnectionNumber>, Option<SetIoHandler>) {
    // SAFETY: the names are C strings; the library is never closed, so the functions stay valid; the types are those of Xlib.h
    unsafe {
        let lib = libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_NOW);
        if lib.is_null() {
            return (None, None, None);
        }
        let set = libc::dlsym(lib, c"XSetIOErrorExitHandler".as_ptr());
        let number = libc::dlsym(lib, c"XConnectionNumber".as_ptr());
        let set_io = libc::dlsym(lib, c"XSetIOErrorHandler".as_ptr());
        (
            (!set.is_null()).then(|| std::mem::transmute::<*mut c_void, SetExitHandler>(set)),
            (!number.is_null()).then(|| std::mem::transmute::<*mut c_void, ConnectionNumber>(number)),
            (!set_io.is_null()).then(|| std::mem::transmute::<*mut c_void, SetIoHandler>(set_io)),
        )
    }
}

/// `exiting` and then the end of the loop: what the toolkit does when the display is gone.
fn leave<H: ApplicationHandler<eframe::UserEvent>>(inner: &mut H, event_loop: &ActiveEventLoop) {
    inner.exiting(event_loop);
    event_loop.exit();
}

impl<H: ApplicationHandler<eframe::UserEvent>> ApplicationHandler<eframe::UserEvent> for Watched<H> {
    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        let inner = &mut self.inner;
        self.watch.call(&mut |phase| match phase {
            Phase::Forward => inner.new_events(event_loop, cause),
            Phase::Leave => leave(inner, event_loop),
        });
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let inner = &mut self.inner;
        self.watch.call(&mut |phase| match phase {
            Phase::Forward => inner.resumed(event_loop),
            Phase::Leave => leave(inner, event_loop),
        });
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: eframe::UserEvent) {
        let (inner, mut event) = (&mut self.inner, Some(event));
        self.watch.call(&mut |phase| match (phase, event.take()) {
            (Phase::Forward, Some(event)) => inner.user_event(event_loop, event),
            _ => leave(inner, event_loop),
        });
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, window_id: WindowId, event: WindowEvent) {
        let (inner, mut event) = (&mut self.inner, Some(event));
        self.watch.call(&mut |phase| match (phase, event.take()) {
            (Phase::Forward, Some(event)) => inner.window_event(event_loop, window_id, event),
            _ => leave(inner, event_loop),
        });
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, device_id: DeviceId, event: DeviceEvent) {
        let (inner, mut event) = (&mut self.inner, Some(event));
        self.watch.call(&mut |phase| match (phase, event.take()) {
            (Phase::Forward, Some(event)) => inner.device_event(event_loop, device_id, event),
            _ => leave(inner, event_loop),
        });
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let inner = &mut self.inner;
        self.watch.call(&mut |phase| match phase {
            Phase::Forward => inner.about_to_wait(event_loop),
            Phase::Leave => leave(inner, event_loop),
        });
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        let inner = &mut self.inner;
        self.watch.call(&mut |phase| match phase {
            Phase::Forward => inner.suspended(event_loop),
            Phase::Leave => leave(inner, event_loop),
        });
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        // when `exiting` already ran because the display was gone, `call` forwards nothing
        let inner = &mut self.inner;
        self.watch.call(&mut |_| inner.exiting(event_loop));
    }

    fn memory_warning(&mut self, event_loop: &ActiveEventLoop) {
        let inner = &mut self.inner;
        self.watch.call(&mut |phase| match phase {
            Phase::Forward => inner.memory_warning(event_loop),
            Phase::Leave => leave(inner, event_loop),
        });
    }
}
