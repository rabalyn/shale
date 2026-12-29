//! Linux and macOS: SIGTERM, SIGHUP and SIGINT mean that the session ends (DATA-038, #1456): `kill`, a shutdown or logout (systemd, launchd),
//! a closed terminal, Ctrl+C.
//!
//! What a signal handler may do is very little. Ours stores an atomic and writes one byte to a pipe, nothing else (no allocation, no lock,
//! no log): that is all that is safe in a handler. A thread of ours reads the pipe and wakes the window, which does the saving in its own
//! `logic`. The handler stays installed for the life of the program, so a second signal while the saving runs cannot end the program
//! half way.

use super::PROCESS;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Once;

/// The write end of the pipe that the handler tells the reading thread through; -1 while there is none.
static PIPE_WRITE: AtomicI32 = AtomicI32::new(-1);

/// The process that installed the handler. A child that was forked from it and has not yet started its program (`pre_exec`) inherits the
/// handler and must not act on it: for that child the handler does nothing.
static OWNER: AtomicI32 = AtomicI32::new(0);

/// The signals that say the session ends: `kill` and the shutdown of a login session, the end of a terminal, Ctrl+C.
const SIGNALS: [libc::c_int; 3] = [libc::SIGTERM, libc::SIGHUP, libc::SIGINT];

/// Where this thread's `errno` is (a handler gives it back as it found it, or the code it interrupted would see a wrong error).
#[cfg(any(target_os = "linux", target_os = "android"))]
fn errno_location() -> *mut libc::c_int {
    // SAFETY: the C library's own accessor, which has no preconditions
    unsafe { libc::__errno_location() }
}

/// The same under the name macOS and the BSDs use.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn errno_location() -> *mut libc::c_int {
    // SAFETY: the C library's own accessor, which has no preconditions
    unsafe { libc::__error() }
}

/// The handler. Async-signal-safe calls only: `getpid`, the thread's `errno`, an atomic store and `write`.
extern "C" fn on_signal(_signal: libc::c_int) {
    // SAFETY: only the calls named above; the byte is a local and the length passed is its own
    unsafe {
        if libc::getpid() != OWNER.load(Ordering::Relaxed) {
            return;
        }
        let errno = errno_location();
        let saved = *errno;
        PROCESS.mark();
        let fd = PIPE_WRITE.load(Ordering::Relaxed);
        if fd >= 0 {
            let byte = 1u8;
            // a full pipe (EAGAIN) is no loss: the thread has bytes to read, and the flag is set
            libc::write(fd, std::ptr::addr_of!(byte).cast(), 1);
        }
        *errno = saved;
    }
}

/// Listen for the three signals. Once per process; what fails is told on stderr and the rest still works (the flag is set by the handler
/// even when nothing can wake the window: a window that is shown sees it at its next frame).
pub(super) fn install() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: getpid has no preconditions
        OWNER.store(unsafe { libc::getpid() }, Ordering::Relaxed);
        match pipe() {
            Some((read, write)) => {
                PIPE_WRITE.store(write, Ordering::Relaxed);
                if let Err(e) = std::thread::Builder::new().name("session-end".into()).spawn(move || listen(read)) {
                    eprintln!("shale: the end of a session cannot wake the window: {e}");
                }
            }
            None => eprintln!("shale: the end of a session cannot wake the window: no pipe could be made"),
        }
        for signal in SIGNALS {
            handle(signal);
        }
    });
}

/// A pipe whose two ends close on `exec` (no program Shale starts holds them) and whose write end never blocks (the handler must not wait).
fn pipe() -> Option<(libc::c_int, libc::c_int)> {
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: `pipe` fills the two ints of the array
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return None;
    }
    let ok = add_flag(fds[0], libc::F_GETFD, libc::F_SETFD, libc::FD_CLOEXEC) && add_flag(fds[1], libc::F_GETFD, libc::F_SETFD, libc::FD_CLOEXEC) && add_flag(fds[1], libc::F_GETFL, libc::F_SETFL, libc::O_NONBLOCK);
    if !ok {
        for fd in fds {
            // SAFETY: the descriptors were just made here and are not used again
            unsafe { libc::close(fd) };
        }
        return None;
    }
    Some((fds[0], fds[1]))
}

/// Set one flag of a descriptor: read the flags with `get`, write them back with `set`.
fn add_flag(fd: libc::c_int, get: libc::c_int, set: libc::c_int, flag: libc::c_int) -> bool {
    // SAFETY: fcntl on a descriptor of ours, with the flag commands
    unsafe {
        let old = libc::fcntl(fd, get);
        old >= 0 && libc::fcntl(fd, set, old | flag) >= 0
    }
}

/// The thread that turns a byte of the pipe into a wake of the window. It ends when the pipe is closed (never, in a running program).
fn listen(fd: libc::c_int) {
    let mut buf = [0u8; 16];
    loop {
        // SAFETY: the buffer is ours and the length passed is its own
        let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n > 0 {
            PROCESS.request();
        } else if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            continue;
        } else {
            return;
        }
    }
}

/// Take the signal over, with `SA_RESTART` so that a system call of the program that it interrupts goes on. SIGHUP and SIGINT that the
/// program was started with ignored (`nohup`, a job that a shell runs in the background) stay ignored: whoever ignored them wants the program to
/// outlive its terminal.
fn handle(signal: libc::c_int) {
    // SAFETY: a zeroed `sigaction` is a valid value, and `on_signal` is an `extern "C" fn` of the shape the system calls
    unsafe {
        let mut old: libc::sigaction = std::mem::zeroed();
        if libc::sigaction(signal, std::ptr::null(), &mut old) != 0 {
            return;
        }
        if old.sa_sigaction == libc::SIG_IGN && signal != libc::SIGTERM {
            return;
        }
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
        libc::sigemptyset(&mut action.sa_mask);
        action.sa_flags = libc::SA_RESTART;
        if libc::sigaction(signal, &action, std::ptr::null_mut()) != 0 {
            eprintln!("shale: signal {signal} cannot be taken over: {}", std::io::Error::last_os_error());
        }
    }
}
