//! The transport of the user-only socket (CLI-015): what the running Shale listens on and what a
//! second start, the command line and the native host of the web clipper talk to.
//!
//! - **Linux and macOS:** a Unix domain socket `ctl.sock` in a folder that only this user can
//!   enter (mode 0700): `$XDG_RUNTIME_DIR/shale` for the real data folder, else the data folder
//!   itself. When that path is too long for a socket (`sun_path` holds 104 bytes on macOS, 108 on
//!   Linux) the folder is `/tmp/shale-<user id>-<hash of the data folder>`, made by the same rules
//!   and checked to be ours.
//! - **Windows:** a named pipe `\\.\pipe\shale-<SID of the user>-<hash of the data folder>` with an
//!   access list for this user alone, remote clients rejected, and the first instance claimed so
//!   no other process can have made it first.
//! - **Both ends check the kernel-reported user of the other end** (`SO_PEERCRED` on Linux,
//!   `getpeereid` on macOS, the owner of the process of the pipe's other end on Windows) and
//!   refuse a different one.
//!
//! A [`Stream`] reads and writes bytes and has a read timeout; the protocol on top is
//! `instance.rs`.

use std::io;
use std::path::Path;
use std::time::Duration;

pub use imp::{Listener, Stream};

/// Start listening for the user whose data folder is `dir` (taken by the caller with `instance.lock`).
pub fn bind(dir: &Path) -> io::Result<Listener> {
    imp::bind(dir)
}

/// Whether the socket of `dir` is made in `dir` itself. A path too long for a socket goes to a folder of `/tmp` instead,
/// which a sandbox that hides `/tmp` does not show unless its policy names it (SEC-060).
pub fn is_in(dir: &Path) -> bool {
    imp::is_in(dir)
}

/// Connect to the Shale of `dir`, trying for up to `timeout` while it is busy.
pub fn connect(dir: &Path, timeout: Duration) -> io::Result<Stream> {
    imp::connect(dir, timeout)
}

/// A hash of `text` that is the same in every process and version (FNV-1a), for names that the
/// listener and its clients must work out alike.
pub(crate) fn name_hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

#[cfg(unix)]
mod imp {
    use super::{io, name_hash, Duration, Path};
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;

    const NAME: &str = "ctl.sock";
    /// What a socket path may be at most: `sun_path` has 104 bytes on macOS and 108 on Linux, with the NUL.
    const MAX_PATH: usize = 100;

    pub struct Listener(UnixListener);

    pub struct Stream(UnixStream);

    impl Stream {
        pub fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
            self.0.set_read_timeout(timeout)
        }
    }

    impl Read for Stream {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0.read(buf)
        }
    }

    impl Write for Stream {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }

    /// The user id of this process.
    fn own_uid() -> u32 {
        // SAFETY: `geteuid` has no arguments and cannot fail
        unsafe { libc::geteuid() }
    }

    /// The user id of the process at the other end, as the kernel reports it.
    fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
        let fd = stream.as_raw_fd();
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            // SAFETY: a zeroed `ucred` is valid, and `getsockopt` writes at most `len` bytes into it
            let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
            let mut len = libc::socklen_t::try_from(std::mem::size_of::<libc::ucred>()).map_err(io::Error::other)?;
            // SAFETY: `fd` is open for the whole call, the buffer and its length are those of `cred`
            if unsafe { libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_PEERCRED, std::ptr::addr_of_mut!(cred).cast(), &mut len) } != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(cred.uid)
        }
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        {
            let (mut uid, mut gid) = (0, 0);
            // SAFETY: `fd` is open for the whole call and both results are plain integers
            if unsafe { libc::getpeereid(fd, &mut uid, &mut gid) } != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(uid)
        }
    }

    /// Where the socket of the Shale with the data folder `dir` is.
    pub fn socket_path(dir: &Path) -> PathBuf {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute());
        let base = match runtime {
            // the real data folder: the folder of the session, which the system keeps private and empties at logout
            Some(r) if dir == super::super::default_dir() => r.join("shale"),
            _ => dir.to_path_buf(),
        };
        let path = base.join(NAME);
        if path.as_os_str().len() <= MAX_PATH {
            return path;
        }
        PathBuf::from("/tmp").join(format!("shale-{}-{:016x}", own_uid(), name_hash(&dir.to_string_lossy()))).join(NAME)
    }

    pub fn is_in(dir: &Path) -> bool {
        socket_path(dir) == dir.join(NAME)
    }

    /// Make the folder of the socket, ours and for us alone. A folder that is there but is someone
    /// else's, or a link, is never adopted (`/tmp` is shared).
    fn private_folder(folder: &Path) -> io::Result<()> {
        if let Ok(m) = std::fs::symlink_metadata(folder) {
            if m.file_type().is_symlink() || !m.is_dir() || m.uid() != own_uid() {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} is not a folder of this user", folder.display())));
            }
        }
        crate::fsutil::ensure_private_dir(folder)
    }

    pub fn bind(dir: &Path) -> io::Result<Listener> {
        let path = socket_path(dir);
        if let Some(folder) = path.parent() {
            private_folder(folder)?;
        }
        // the caller holds `instance.lock`: a socket that is still there is what a crash left
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        Ok(Listener(UnixListener::bind(&path)?))
    }

    impl Listener {
        /// The next connection, `None` when it is from another user (it is closed at once).
        pub fn accept(&mut self) -> io::Result<Option<Stream>> {
            let (stream, _) = self.0.accept()?;
            Ok(peer_uid(&stream).is_ok_and(|uid| uid == own_uid()).then_some(Stream(stream)))
        }
    }

    pub fn connect(dir: &Path, _timeout: Duration) -> io::Result<Stream> {
        let stream = UnixStream::connect(socket_path(dir))?;
        if peer_uid(&stream)? != own_uid() {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the socket belongs to another user"));
        }
        Ok(Stream(stream))
    }

    #[cfg(test)]
    pub(super) fn path_for_test(dir: &Path) -> PathBuf {
        socket_path(dir)
    }
}

#[cfg(windows)]
mod imp {
    use super::{io, name_hash, Duration, Path};
    use crate::fsutil::winacl::{process_user_sid, user_sid, OwnerOnly};
    use std::io::{Read, Write};
    use std::ptr::{null, null_mut};
    use std::time::Instant;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FlushFileBuffers, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT};
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId, PeekNamedPipe, WaitNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    };

    /// The most pipe instances: the eight connections of CLI-016 and the one that waits for the next client.
    const INSTANCES: u32 = 9;
    const BUFFER: u32 = 64 * 1024;

    /// A handle that is closed when it ends and may move to another thread.
    struct Handle(HANDLE);

    // SAFETY: a handle is an id that the system looks up; any thread may use it, and one owner closes it
    unsafe impl Send for Handle {}

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle is ours and valid until here
            unsafe { CloseHandle(self.0) };
        }
    }

    fn last() -> io::Error {
        // SAFETY: no arguments
        io::Error::from_raw_os_error(unsafe { GetLastError() } as i32)
    }

    /// A named pipe has no path to be too long.
    pub fn is_in(_dir: &Path) -> bool {
        true
    }

    fn pipe_name(dir: &Path) -> io::Result<Vec<u16>> {
        let name = format!(r"\\.\pipe\shale-{}-{:016x}", user_sid()?, name_hash(&dir.to_string_lossy()));
        Ok(name.encode_utf16().chain(Some(0)).collect())
    }

    pub struct Stream {
        handle: Handle,
        /// made by `accept`: gives the pipe up with `DisconnectNamedPipe` before it is closed
        server: bool,
        timeout: Option<Duration>,
    }

    impl Stream {
        pub fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
            self.timeout = timeout;
            Ok(())
        }
    }

    impl Read for Stream {
        /// A pipe has no read timeout: look whether there is something to read until the time is up.
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let start = Instant::now();
            loop {
                let mut available = 0u32;
                // SAFETY: valid handle and pointers; no data is taken from the pipe
                if unsafe { PeekNamedPipe(self.handle.0, null_mut(), 0, null_mut(), &mut available, null_mut()) } == 0 {
                    let e = last();
                    return match e.raw_os_error().map(|c| c as u32) {
                        Some(ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED) => Ok(0),
                        _ => Err(e),
                    };
                }
                if available > 0 {
                    let want = u32::try_from(buf.len()).unwrap_or(u32::MAX).min(available);
                    let mut got = 0u32;
                    // SAFETY: valid handle; `buf` holds at least `want` bytes
                    if unsafe { ReadFile(self.handle.0, buf.as_mut_ptr().cast(), want, &mut got, null_mut()) } == 0 {
                        return Err(last());
                    }
                    return Ok(got as usize);
                }
                if self.timeout.is_some_and(|t| start.elapsed() >= t) {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    impl Write for Stream {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let mut put = 0u32;
            let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
            // SAFETY: valid handle; `buf` holds at least `len` bytes
            if unsafe { WriteFile(self.handle.0, buf.as_ptr().cast(), len, &mut put, null_mut()) } == 0 {
                return Err(last());
            }
            Ok(put as usize)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Drop for Stream {
        fn drop(&mut self) {
            if self.server {
                // SAFETY: the handle is a connected server end. Disconnecting throws away what the client has
                // not read yet, so the end of the answers is waited for first (it ends at once when the client is gone)
                unsafe {
                    FlushFileBuffers(self.handle.0);
                    DisconnectNamedPipe(self.handle.0);
                }
            }
        }
    }

    pub struct Listener {
        name: Vec<u16>,
        access: OwnerOnly,
        /// the instance that waits for the next client
        waiting: Option<Handle>,
    }

    /// One more instance of the pipe, for this user alone, which no remote client can reach.
    fn instance(name: &[u16], access: &OwnerOnly, first: bool) -> io::Result<Handle> {
        let open_mode = PIPE_ACCESS_DUPLEX | if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
        let attributes = access.attributes();
        // SAFETY: the name is NUL-terminated, the attributes point at a descriptor that `access` keeps alive
        let h = unsafe { CreateNamedPipeW(name.as_ptr(), open_mode, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, INSTANCES, BUFFER, BUFFER, 0, &attributes) };
        if h == INVALID_HANDLE_VALUE {
            return Err(last());
        }
        Ok(Handle(h))
    }

    pub fn bind(dir: &Path) -> io::Result<Listener> {
        let name = pipe_name(dir)?;
        let access = OwnerOnly::new()?;
        // the first instance: when another process made the pipe before us this fails
        let waiting = instance(&name, &access, true)?;
        Ok(Listener { name, access, waiting: Some(waiting) })
    }

    /// The user of the process at the other end of the pipe, the same as ours?
    fn same_user(pid: u32) -> bool {
        process_user_sid(pid).is_ok_and(|sid| user_sid().is_ok_and(|own| sid == own))
    }

    impl Listener {
        /// The next connection, `None` when it is from another user (it is closed at once).
        pub fn accept(&mut self) -> io::Result<Option<Stream>> {
            // (none waits when the instances were all taken: one is made now, or this fails and is tried again)
            let connected = match self.waiting.take() {
                Some(w) => w,
                None => instance(&self.name, &self.access, false)?,
            };
            // SAFETY: a valid pipe instance, no overlapped I/O
            if unsafe { ConnectNamedPipe(connected.0, null_mut()) } == 0 {
                // a client that came before this call is connected already
                let e = last();
                if e.raw_os_error().map(|c| c as u32) != Some(ERROR_PIPE_CONNECTED) {
                    return Err(e);
                }
            }
            // the next client finds an instance waiting; with all of them taken it finds none and waits for one to end
            self.waiting = instance(&self.name, &self.access, false).ok();
            let mut pid = 0u32;
            // SAFETY: valid handle and pointer
            let known = unsafe { GetNamedPipeClientProcessId(connected.0, &mut pid) } != 0;
            let stream = Stream { handle: connected, server: true, timeout: None };
            Ok((known && same_user(pid)).then_some(stream))
        }
    }

    pub fn connect(dir: &Path, timeout: Duration) -> io::Result<Stream> {
        let name = pipe_name(dir)?;
        let start = Instant::now();
        loop {
            // SAFETY: the name is NUL-terminated; the flags say that the server may only identify us
            let h = unsafe { CreateFileW(name.as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, null(), OPEN_EXISTING, SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, null_mut()) };
            if h != INVALID_HANDLE_VALUE {
                let stream = Stream { handle: Handle(h), server: false, timeout: None };
                let mut pid = 0u32;
                // SAFETY: valid handle and pointer
                if unsafe { GetNamedPipeServerProcessId(stream.handle.0, &mut pid) } == 0 || !same_user(pid) {
                    return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the pipe belongs to another user"));
                }
                return Ok(stream);
            }
            let e = last();
            match e.raw_os_error().map(|c| c as u32) {
                Some(ERROR_PIPE_BUSY) if start.elapsed() < timeout => {
                    // SAFETY: the name is NUL-terminated
                    unsafe { WaitNamedPipeW(name.as_ptr(), 50) };
                }
                Some(ERROR_FILE_NOT_FOUND) => return Err(io::ErrorKind::NotFound.into()),
                _ => return Err(e),
            }
        }
    }

    #[cfg(test)]
    pub(super) fn path_for_test(dir: &Path) -> String {
        String::from_utf16_lossy(&pipe_name(dir).unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn dir(tag: &str) -> test_dir::TestDir {
        test_dir::TestDir::new(&format!("socket-{tag}"))
    }

    // spec: CLI-015
    #[test]
    fn cli_015_a_client_reaches_the_listener_and_both_ends_read_what_the_other_wrote() {
        let d = dir("roundtrip");
        let mut listener = bind(&d).unwrap();
        let server = std::thread::spawn(move || {
            let mut s = listener.accept().unwrap().expect("a connection of this user");
            let mut got = [0u8; 5];
            s.read_exact(&mut got).unwrap();
            s.write_all(&got).unwrap();
            s.write_all(b" back").unwrap();
        });
        let mut c = connect(&d, Duration::from_secs(2)).unwrap();
        c.write_all(b"hello").unwrap();
        let mut answer = Vec::new();
        c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        c.read_to_end(&mut answer).unwrap();
        assert_eq!(answer, b"hello back");
        server.join().unwrap();
    }

    // spec: CLI-015
    #[test]
    fn cli_015_nothing_listens_means_connect_fails_at_once() {
        let d = dir("nobody");
        let t = std::time::Instant::now();
        assert!(connect(&d, Duration::from_secs(600)).is_err());
        assert!(t.elapsed() < Duration::from_secs(60), "refused at once, not after the 600 s of the wait (a hang guard, DEV-130)");
    }

    // spec: CLI-015
    #[test]
    fn cli_015_a_read_with_a_timeout_ends_when_nothing_comes() {
        let d = dir("timeout");
        let mut listener = bind(&d).unwrap();
        let held = std::thread::spawn(move || {
            let s = listener.accept().unwrap().unwrap();
            std::thread::sleep(Duration::from_millis(600));
            drop(s);
        });
        let mut c = connect(&d, Duration::from_secs(2)).unwrap();
        c.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        let err = c.read(&mut [0u8; 4]).unwrap_err();
        assert!(matches!(err.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock), "{err:?}");
        held.join().unwrap();
    }

    // spec: CLI-015
    #[test]
    #[cfg(unix)]
    fn cli_015_the_socket_is_in_a_folder_only_the_user_can_enter_and_a_leftover_socket_is_replaced() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("private");
        // a crash leaves the socket file behind
        drop(bind(&d).unwrap());
        let _again = bind(&d).unwrap();
        assert_eq!(std::fs::metadata(&d).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(connect(&d, Duration::from_secs(1)).is_ok());
    }

    // spec: CLI-015
    #[test]
    #[cfg(unix)]
    fn cli_015_a_path_too_long_for_a_socket_goes_through_a_short_private_folder_of_the_user() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("long");
        let long = d.join("a-folder-with-a-very-long-name-that-goes-on-and-on").join("and-another-one-below-it-that-is-just-as-long-as-the-first");
        std::fs::create_dir_all(&long).unwrap();
        let path = imp::path_for_test(&long);
        assert!(path.as_os_str().len() <= 100 && path.starts_with("/tmp"), "{}", path.display());
        let mut listener = bind(&long).unwrap();
        let mode = std::fs::metadata(path.parent().unwrap()).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        let server = std::thread::spawn(move || listener.accept().unwrap().is_some());
        assert!(connect(&long, Duration::from_secs(1)).is_ok());
        assert!(server.join().unwrap());
        // two data folders never share a socket
        assert_ne!(imp::path_for_test(&long), imp::path_for_test(&d.join("x".repeat(120))));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(path.parent().unwrap());
    }

    // spec: CLI-015
    #[test]
    #[cfg(unix)]
    fn cli_015_a_folder_of_the_socket_that_is_a_link_is_never_adopted() {
        let d = dir("link");
        let target = d.join("target");
        std::fs::create_dir_all(&target).unwrap();
        let link = d.join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        // the data folder itself is the link: the socket would go to the folder it points at
        // (a path too long for a socket goes to a folder of its own instead, and never through the link either)
        assert!(bind(&link).is_err() || !is_in(&link));
        assert!(!target.join("ctl.sock").exists());
    }

    // spec: CLI-015
    #[test]
    #[cfg(windows)]
    fn cli_015_the_pipe_is_named_after_the_user_and_the_data_folder() {
        let a = dir("name-a");
        let b = dir("name-b");
        assert!(imp::path_for_test(&a).starts_with(r"\\.\pipe\shale-S-1-"));
        assert_ne!(imp::path_for_test(&a), imp::path_for_test(&b));
    }
}
