//! What the broker reads from and writes to: a stream whose reads can be limited in time, and a reader that keeps one
//! deadline over many reads, so a peer that sends a byte at a time cannot hold a connection for ever (SEC-072).

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

/// A stream that is read and written and whose reads can be made to give up.
pub trait Wire: Read + Write {
    /// How long one read waits for data (`None`: for ever).
    fn set_read_timeout(&mut self, t: Option<Duration>) -> io::Result<()>;
}

impl Wire for UnixStream {
    fn set_read_timeout(&mut self, t: Option<Duration>) -> io::Result<()> {
        UnixStream::set_read_timeout(self, t)
    }
}

impl Wire for TcpStream {
    fn set_read_timeout(&mut self, t: Option<Duration>) -> io::Result<()> {
        TcpStream::set_read_timeout(self, t)
    }
}

/// Reads of `inner` that all end at one moment: each read waits only for what is left of the time, and none is made
/// after it.
pub struct Deadlined<'a, W: Wire> {
    inner: &'a mut W,
    end: Instant,
}

impl<'a, W: Wire> Deadlined<'a, W> {
    pub fn new(inner: &'a mut W, limit: Duration) -> Deadlined<'a, W> {
        Deadlined { inner, end: Instant::now() + limit }
    }
}

impl<W: Wire> Read for Deadlined<'_, W> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "the time to say what it wants ran out"));
        }
        self.inner.set_read_timeout(Some(left))?;
        match self.inner.read(buf) {
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => Err(io::Error::new(io::ErrorKind::TimedOut, "the time to say what it wants ran out")),
            other => other,
        }
    }
}

/// Whether a read error is the end of a read timeout (the stream is still good).
pub fn is_timeout(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
}

/// A stream in memory for tests: reads from `input`, collects what is written, and has no timeout.
#[cfg(test)]
pub struct Memory {
    pub input: io::Cursor<Vec<u8>>,
    pub output: Vec<u8>,
}

#[cfg(test)]
impl Memory {
    pub fn new(input: &[u8]) -> Memory {
        Memory { input: io::Cursor::new(input.to_vec()), output: Vec::new() }
    }
}

#[cfg(test)]
impl Read for Memory {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.input.read(buf)
    }
}

#[cfg(test)]
impl Write for Memory {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.output.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
impl Wire for Memory {
    fn set_read_timeout(&mut self, _t: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
}
