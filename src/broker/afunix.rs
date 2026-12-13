//! Unix sockets on Windows (SEC-067, SEC-072, ADR-0065 amendment of 2026-12-13): `AF_UNIX` stream sockets with a path, which Windows
//! has since Windows 10 1803, as the small part of `std::os::unix::net` the broker uses (`UnixListener`, `UnixStream`). Every socket is
//! made not inheritable, so no program Shale starts gets one of them by accident. The process at the other end of a connection is
//! asked with `SIO_AF_UNIX_GETPEERPID` (proven on Windows 11 for a program in an AppContainer, #1250).

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::path::Path;
use std::sync::Once;
use std::time::Duration;
use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT};
use windows_sys::Win32::Networking::WinSock::{
    accept, bind, closesocket, connect, ioctlsocket, listen, recv, send, setsockopt, shutdown, WSADuplicateSocketW, WSAGetLastError, WSAIoctl, WSASocketW, WSAStartup, AF_UNIX, FIONBIO, INVALID_SOCKET, SD_BOTH, SD_RECEIVE, SD_SEND,
    SIO_AF_UNIX_GETPEERPID, SOCKADDR, SOCKADDR_UN, SOCKET, SOCKET_ERROR, SOCK_STREAM, SOL_SOCKET, SO_RCVTIMEO, SO_SNDTIMEO, WSADATA, WSAPROTOCOL_INFOW, WSA_FLAG_NO_HANDLE_INHERIT, WSA_FLAG_OVERLAPPED,
};

/// The bytes of `sun_path`, with the closing zero byte.
pub const SUN_PATH: usize = 108;

/// Winsock is started once per process (the system counts the starts; std's own networking starts it too, lazily).
fn startup() {
    static START: Once = Once::new();
    START.call_once(|| {
        // SAFETY: all zero is a valid `WSADATA`, which the call fills; version 2.2
        let mut data: WSADATA = unsafe { std::mem::zeroed() };
        // SAFETY: plain call with a valid out pointer
        unsafe { WSAStartup(0x0202, &mut data) };
    });
}

fn last_error() -> io::Error {
    // SAFETY: plain query of this thread's last Winsock error
    io::Error::from_raw_os_error(unsafe { WSAGetLastError() })
}

/// One socket, closed when dropped.
#[derive(Debug)]
struct Socket(SOCKET);

impl Drop for Socket {
    fn drop(&mut self) {
        // SAFETY: the socket is this value's own and closed once
        unsafe { closesocket(self.0) };
    }
}

impl Socket {
    /// A new stream socket of the Unix family that no child process inherits.
    fn new() -> io::Result<Socket> {
        startup();
        // SAFETY: plain call; no protocol information is given
        let s = unsafe { WSASocketW(i32::from(AF_UNIX), SOCK_STREAM, 0, std::ptr::null(), 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT) };
        if s == INVALID_SOCKET {
            return Err(last_error());
        }
        Ok(Socket(s))
    }

    /// A socket from `accept`, made not inheritable.
    fn adopt(s: SOCKET) -> io::Result<Socket> {
        let socket = Socket(s);
        // SAFETY: a socket is a handle of this process; only its inherit flag is cleared
        if unsafe { SetHandleInformation(s as HANDLE, HANDLE_FLAG_INHERIT, 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(socket)
    }

    fn duplicate(&self) -> io::Result<Socket> {
        // SAFETY: all zero is a valid `WSAPROTOCOL_INFOW`, which the call fills
        let mut info: WSAPROTOCOL_INFOW = unsafe { std::mem::zeroed() };
        // SAFETY: the socket is open; the information is for this very process
        if unsafe { WSADuplicateSocketW(self.0, std::process::id(), &mut info) } != 0 {
            return Err(last_error());
        }
        // SAFETY: `info` was filled by the call above
        let s = unsafe { WSASocketW(info.iAddressFamily, info.iSocketType, info.iProtocol, &info, 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT) };
        if s == INVALID_SOCKET {
            return Err(last_error());
        }
        Ok(Socket(s))
    }

    fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        let mut arg = u32::from(on);
        // SAFETY: the socket is open and `arg` lives for the call
        if unsafe { ioctlsocket(self.0, FIONBIO, &mut arg) } != 0 {
            return Err(last_error());
        }
        Ok(())
    }

    fn set_timeout(&self, which: i32, t: Option<Duration>) -> io::Result<()> {
        // zero is "no timeout" to Winsock, so a zero duration is refused as std refuses it
        let ms: u32 = match t {
            Some(d) if d.is_zero() => return Err(io::Error::new(io::ErrorKind::InvalidInput, "a zero timeout")),
            Some(d) => u32::try_from(d.as_millis()).unwrap_or(u32::MAX).max(1),
            None => 0,
        };
        // SAFETY: the option value is a `u32` of the size given
        if unsafe { setsockopt(self.0, SOL_SOCKET, which, std::ptr::from_ref(&ms).cast(), 4) } != 0 {
            return Err(last_error());
        }
        Ok(())
    }
}

/// The socket address of `path`: an error when it does not fit, never cut short.
fn address(path: &Path) -> io::Result<SOCKADDR_UN> {
    let text = path.to_str().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "a socket path must be text"))?;
    if text.len() >= SUN_PATH || text.contains('\0') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("the socket path {text} does not fit in a socket address")));
    }
    // SAFETY: all zero is a valid empty address
    let mut addr: SOCKADDR_UN = unsafe { std::mem::zeroed() };
    addr.sun_family = AF_UNIX;
    for (to, from) in addr.sun_path.iter_mut().zip(text.bytes()) {
        // `sun_path` is of `CHAR`, a signed byte on Windows
        *to = i8::from_ne_bytes([from]);
    }
    Ok(addr)
}

const ADDRESS_SIZE: i32 = std::mem::size_of::<SOCKADDR_UN>() as i32;

/// A listening socket at a path.
#[derive(Debug)]
pub struct UnixListener(Socket);

impl UnixListener {
    /// Make the socket file at `path` (it must not be there) and listen on it.
    pub fn bind(path: impl AsRef<Path>) -> io::Result<UnixListener> {
        let addr = address(path.as_ref())?;
        let socket = Socket::new()?;
        // SAFETY: the address is a `SOCKADDR_UN` of the size given
        if unsafe { bind(socket.0, std::ptr::from_ref(&addr).cast::<SOCKADDR>(), ADDRESS_SIZE) } != 0 {
            return Err(last_error());
        }
        // SAFETY: the socket is bound
        if unsafe { listen(socket.0, 128) } != 0 {
            return Err(last_error());
        }
        Ok(UnixListener(socket))
    }

    /// The next connection (`WouldBlock` when non-blocking and there is none).
    pub fn accept(&self) -> io::Result<(UnixStream, ())> {
        // SAFETY: no address is asked for
        let s = unsafe { accept(self.0 .0, std::ptr::null_mut(), std::ptr::null_mut()) };
        if s == INVALID_SOCKET {
            return Err(last_error());
        }
        Ok((UnixStream(Socket::adopt(s)?), ()))
    }

    pub fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        self.0.set_nonblocking(on)
    }
}

/// A connected socket.
#[derive(Debug)]
pub struct UnixStream(Socket);

impl UnixStream {
    /// Connect to the socket at `path`.
    pub fn connect(path: impl AsRef<Path>) -> io::Result<UnixStream> {
        let addr = address(path.as_ref())?;
        let socket = Socket::new()?;
        // SAFETY: the address is a `SOCKADDR_UN` of the size given
        if unsafe { connect(socket.0, std::ptr::from_ref(&addr).cast::<SOCKADDR>(), ADDRESS_SIZE) } != 0 {
            return Err(last_error());
        }
        Ok(UnixStream(socket))
    }

    pub fn try_clone(&self) -> io::Result<UnixStream> {
        self.0.duplicate().map(UnixStream)
    }

    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        let how = match how {
            Shutdown::Read => SD_RECEIVE,
            Shutdown::Write => SD_SEND,
            Shutdown::Both => SD_BOTH,
        };
        // SAFETY: the socket is open
        if unsafe { shutdown(self.0 .0, how) } != 0 {
            return Err(last_error());
        }
        Ok(())
    }

    pub fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        self.0.set_nonblocking(on)
    }

    pub fn set_read_timeout(&self, t: Option<Duration>) -> io::Result<()> {
        self.0.set_timeout(SO_RCVTIMEO, t)
    }

    pub fn set_write_timeout(&self, t: Option<Duration>) -> io::Result<()> {
        self.0.set_timeout(SO_SNDTIMEO, t)
    }

    /// The process at the other end, as the system says (`SIO_AF_UNIX_GETPEERPID`).
    pub fn peer_pid(&self) -> io::Result<u32> {
        let (mut pid, mut got) = (0u32, 0u32);
        // SAFETY: the output buffer is `pid`, four bytes; no overlapped call
        let r = unsafe { WSAIoctl(self.0 .0, SIO_AF_UNIX_GETPEERPID, std::ptr::null(), 0, std::ptr::from_mut(&mut pid).cast(), 4, &mut got, std::ptr::null_mut(), None) };
        if r != 0 {
            return Err(last_error());
        }
        Ok(pid)
    }

    /// Two connected ends, made with a listener in a folder of their own that is removed again.
    #[cfg(test)]
    pub fn pair() -> io::Result<(UnixStream, UnixStream)> {
        let dir = test_dir::TestDir::for_sockets("afunix-pair");
        let path = dir.path().join("p.sock");
        let listener = UnixListener::bind(&path)?;
        let ours = UnixStream::connect(&path)?;
        let (theirs, ()) = listener.accept()?;
        Ok((ours, theirs))
    }
}

/// Map the return value of `recv`/`send` to bytes or an error.
fn done(n: i32) -> io::Result<usize> {
    if n == SOCKET_ERROR {
        return Err(last_error());
    }
    usize::try_from(n).map_err(io::Error::other)
}

impl Read for &UnixStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let len = i32::try_from(buf.len()).unwrap_or(i32::MAX);
        // SAFETY: the buffer has at least `len` bytes
        done(unsafe { recv(self.0 .0, buf.as_mut_ptr(), len, 0) })
    }
}

impl Write for &UnixStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let len = i32::try_from(buf.len()).unwrap_or(i32::MAX);
        // SAFETY: the buffer has at least `len` bytes
        done(unsafe { send(self.0 .0, buf.as_ptr(), len, 0) })
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for UnixStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (&*self).read(buf)
    }
}

impl Write for UnixStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (&*self).write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SEC-072
    #[test]
    fn sec_072_a_windows_unix_socket_carries_bytes_both_ways_and_names_the_process_at_the_other_end() {
        let (mut a, mut b) = UnixStream::pair().unwrap();
        a.write_all(b"ping").unwrap();
        let mut got = [0u8; 4];
        b.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"ping");
        assert_eq!(a.peer_pid().unwrap(), std::process::id(), "both ends are this process");
        let mut c = b.try_clone().unwrap();
        c.write_all(b"pong").unwrap();
        a.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"pong", "a clone is the same connection");
        b.shutdown(Shutdown::Write).unwrap();
        drop(c);
        assert_eq!(a.read(&mut got).unwrap(), 0, "the end of the other side is seen");
    }

    // spec: SEC-072
    #[test]
    fn sec_072_a_windows_socket_path_that_does_not_fit_is_an_error_and_a_read_times_out() {
        let long = std::path::PathBuf::from(format!("C:\\{}", "a".repeat(SUN_PATH)));
        assert_eq!(UnixListener::bind(&long).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        let (a, _b) = UnixStream::pair().unwrap();
        assert_eq!(a.set_read_timeout(Some(Duration::ZERO)).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        a.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let e = (&a).read(&mut [0u8; 1]).unwrap_err();
        assert!(matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock), "{e:?}");
    }
}
