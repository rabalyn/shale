//! The socket of the askpass channel (SEC-054, SEC-122): a Unix socket in a folder that only this user can enter, on every system. On
//! Linux and macOS it is [`crate::instance::socket`]. On Windows that one is a named pipe, which a program in the AppContainer can't
//! open; a socket file it can, with a permission on that one file (as for the connection broker, #1250).

#[cfg(unix)]
pub use crate::instance::socket::{bind, connect, is_in, Listener, Stream};
#[cfg(windows)]
pub use imp::{bind, connect, is_in, Listener, Stream};

use std::path::{Path, PathBuf};

const NAME: &str = "ctl.sock";

/// The socket of the channel in the folder `dir`, when it is there ([`is_in`]).
pub fn path_in(dir: &Path) -> PathBuf {
    dir.join(NAME)
}

/// Whether the process at the other end of `stream` belongs to the run that Shale started as process `sandbox`, in the job named `job` on
/// Windows: the check of the connection broker ([`crate::broker::peer`]).
pub fn is_of_run(stream: &Stream, sandbox: u32, job: Option<&str>) -> bool {
    crate::broker::peer::check(stream.unix(), sandbox, job).is_ok()
}

#[cfg(windows)]
mod imp {
    use super::path_in;
    use crate::broker::afunix::{UnixListener, UnixStream, SUN_PATH};
    use crate::fsutil::winacl::{process_user_sid, user_sid};
    use std::io::{self, Read, Write};
    use std::path::Path;
    use std::time::Duration;

    pub struct Listener(UnixListener);

    pub struct Stream(UnixStream);

    impl Stream {
        pub fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
            self.0.set_read_timeout(timeout)
        }
    }

    impl Stream {
        pub(crate) fn unix(&self) -> &UnixStream {
            &self.0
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
            Ok(())
        }
    }

    pub fn is_in(dir: &Path) -> bool {
        path_in(dir).as_os_str().len() < SUN_PATH
    }

    /// Listen in the new folder `dir`, which is made for this user alone.
    pub fn bind(dir: &Path) -> io::Result<Listener> {
        crate::fsutil::ensure_private_dir(dir)?;
        UnixListener::bind(path_in(dir)).map(Listener)
    }

    impl Listener {
        /// The next connection, `None` when it is from another user (it is closed at once).
        pub fn accept(&mut self) -> io::Result<Option<Stream>> {
            let (stream, ()) = self.0.accept()?;
            let ours = stream.peer_pid().and_then(process_user_sid).is_ok_and(|sid| user_sid().is_ok_and(|own| sid == own));
            Ok(ours.then_some(Stream(stream)))
        }
    }

    /// Connect to the channel in `dir`. Who listens there needs no check: only this user can make a file in the folder, and a program in
    /// the AppContainer may not look at the process at the other end.
    pub fn connect(dir: &Path, _timeout: Duration) -> io::Result<Stream> {
        UnixStream::connect(path_in(dir)).map(Stream)
    }
}
