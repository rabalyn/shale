//! The line of the connection log for one stream (SEC-077, SEC-078): [`Logged`] wraps the stream that
//! [`super::stream::open`] hands out, counts the bytes that go both ways and writes one line when the stream is dropped,
//! whoever ends it: allowed (with the bytes and how long it lasted), or closed by a limit with the reason, which the relay
//! tells it ([`Duplex::limited`]). So the streams the host opens for its own mail are logged like an extension's.

use super::stream::Duplex;
use crate::connlog::{Line, Verdict};
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

/// A stream that counts its bytes and logs its end.
pub struct Logged {
    inner: Box<dyn Duplex>,
    who: String,
    host: String,
    port: u16,
    started: Instant,
    sent: u64,
    received: u64,
    limit: Option<String>,
}

impl Logged {
    pub fn new(inner: Box<dyn Duplex>, who: &str, host: &str, port: u16) -> Logged {
        Logged { inner, who: who.to_string(), host: host.to_string(), port, started: Instant::now(), sent: 0, received: 0, limit: None }
    }

    /// How the stream ended so far: closed by a limit, or allowed.
    fn verdict(&self) -> Verdict {
        match &self.limit {
            Some(why) => Verdict::Closed(why.clone()),
            None => Verdict::Allowed,
        }
    }
}

impl Read for Logged {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.received += n as u64;
        Ok(n)
    }
}

impl Write for Logged {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.sent += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl Duplex for Logged {
    fn set_read_timeout(&mut self, t: Option<Duration>) -> io::Result<()> {
        self.inner.set_read_timeout(t)
    }

    fn limited(&mut self, why: &str) {
        self.limit = Some(why.to_string());
    }
}

impl Drop for Logged {
    fn drop(&mut self) {
        crate::connlog::record(&Line { who: &self.who, host: &self.host, port: self.port, verdict: self.verdict(), sent: self.sent, received: self.received, duration: self.started.elapsed() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, TcpListener, TcpStream};

    // spec: SEC-078, SEC-077
    #[test]
    fn sec_078_a_stream_counts_its_bytes_both_ways_and_is_allowed_unless_a_limit_closed_it() {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = crate::test_net::accept(&l).unwrap();
            let mut buf = [0u8; 5];
            s.read_exact(&mut buf).unwrap();
            s.write_all(b"pong").unwrap();
        });
        let mut logged = Logged::new(Box::new(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap()), "addon/x/y", "localhost", port);
        logged.write_all(b"hello").unwrap();
        let mut got = [0u8; 4];
        logged.read_exact(&mut got).unwrap();
        assert_eq!((logged.sent, logged.received, &got), (5, 4, b"pong"));
        assert!(matches!(logged.verdict(), Verdict::Allowed));
        logged.limited("idle timeout: test");
        assert!(matches!(logged.verdict(), Verdict::Closed(why) if why == "idle timeout: test"));
        server.join().unwrap();
    }
}
