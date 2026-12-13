//! The pretend servers of the tests (a web server, an IMAP server, a mirror) that wait for one connection end at a limit (DEV-058).
//! A program that Shale starts (`curl`, `git`) can fail before it connects, and on macOS every one did while its sandbox profile
//! was wrong; a server that waits in `accept()` for ever then makes the test a hang of two minutes (or the whole run's timeout)
//! instead of a failure with a message. [`accept`] gives the one a test thread has to call: it waits for a connection for
//! [`LIMIT`] and then says so as an error, which the thread's `unwrap` turns into a failed test.
#![cfg(test)]

use std::io;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

/// How long a pretend server waits for a connection, and for what a connection says, before the test fails. Long enough for a
/// loaded machine to start `curl`; far below the two minutes that a test may take.
pub const LIMIT: Duration = Duration::from_secs(30);

/// The next connection to `listener` within [`LIMIT`], as a plain blocking stream whose reads end at the same limit.
pub fn accept(listener: &TcpListener) -> io::Result<(TcpStream, SocketAddr)> {
    accept_within(listener, LIMIT)
}

/// [`accept`] with the time given. The listener is blocking again when a connection came; after an error it is not.
pub fn accept_within(listener: &TcpListener, limit: Duration) -> io::Result<(TcpStream, SocketAddr)> {
    listener.set_nonblocking(true)?;
    let end = Instant::now() + limit;
    loop {
        match listener.accept() {
            Ok((stream, from)) => {
                // the accepted stream does not inherit the non-blocking mode on every system: set what the thread expects
                stream.set_nonblocking(false)?;
                stream.set_read_timeout(Some(limit))?;
                listener.set_nonblocking(false)?;
                return Ok((stream, from));
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock && Instant::now() < end => std::thread::sleep(Duration::from_millis(5)),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                return Err(io::Error::new(io::ErrorKind::TimedOut, format!("nobody connected to the pretend server within {limit:?}: the program under test did not start, or did not connect")));
            }
            Err(e) => return Err(e),
        }
    }
}

/// Whether a test that needs a confined `curl` to a pretend server can run here: `curl` is installed and there is a connection broker.
/// **False where there is no broker (Windows, #1250)**: curl has no network there by design (SEC-067), so a test that asks `curl_usable()`
/// returns early on Windows, as it does without `curl`. A whole module or test that needs a server answer is `#[cfg(unix)]` instead.
pub fn curl_usable() -> bool {
    crate::sandbox::BROKERED && std::process::Command::new("curl").arg("--version").output().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: DEV-058
    #[test]
    fn dev_058_a_pretend_server_that_nobody_connects_to_ends_in_an_error_at_its_limit() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let started = Instant::now();
        let e = accept_within(&listener, Duration::from_millis(100)).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::TimedOut, "{e}");
        assert!(e.to_string().contains("nobody connected") && started.elapsed() < Duration::from_secs(10));
        // a connection that comes is taken, as a blocking stream
        let port = listener.local_addr().unwrap().port();
        let client = std::thread::spawn(move || TcpStream::connect(("127.0.0.1", port)).unwrap());
        let (stream, from) = accept_within(&listener, Duration::from_secs(30)).unwrap();
        assert_eq!(from, client.join().unwrap().local_addr().unwrap());
        assert!(stream.read_timeout().unwrap().is_some());
    }
}
