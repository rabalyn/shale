//! The handover of an open stream to another process (EXT-060, ADR-0064 step 3): the portable default is a byte relay.
//! The host keeps the stream it opened and signed in (it holds the TLS session and the sign-in), listens on a port of
//! this computer's loopback address for one connection, and copies bytes between that connection and the stream. The
//! extension gets the port and a one-time `nonce` in the answer of `net/connect`; it connects and sends the nonce and a
//! line break first, so that no other process of this computer can take the stream. This works the same on every
//! system (no descriptor passing, which Windows does differently) and the extension never holds the server's
//! connection, only a plain connection to the host.
//!
//! One relay serves one connection and ends when either side closes or fails; it also gives up when nobody connects
//! in time. The nonce is the only thing the extension needs to know and holds no credential of the account.

use super::stream::Stream;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long the relay waits for the extension to connect.
pub const ACCEPT_WAIT: Duration = Duration::from_secs(30);
/// How long a new connection may take to send its nonce.
const NONCE_WAIT: Duration = Duration::from_secs(5);
/// How long each end is read before the other is looked at.
const POLL: Duration = Duration::from_millis(20);
/// How long a write to the extension may stall (an extension that does not read) before the stream is dropped.
const WRITE_WAIT: Duration = Duration::from_secs(30);

/// A running relay: where the extension connects, and what it sends first.
pub struct Relay {
    pub port: u16,
    pub nonce: String,
    thread: JoinHandle<()>,
}

impl Relay {
    /// Starts a relay for `stream` that waits [`ACCEPT_WAIT`] for its one connection.
    pub fn start(stream: Stream) -> Result<Relay, String> {
        Relay::start_waiting(stream, ACCEPT_WAIT)
    }

    /// Like [`Relay::start`] with the time to wait for the connection (the tests wait less).
    pub fn start_waiting(stream: Stream, accept_wait: Duration) -> Result<Relay, String> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| format!("could not open a port for the stream: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let nonce = crate::encoding::base64_encode(&crate::random::random_bytes(24)?);
        let want = nonce.clone();
        let thread = std::thread::Builder::new().name("extension-relay".into()).spawn(move || {
            if let Some(peer) = accept(&listener, &want, accept_wait) {
                pump(stream, peer);
            }
        });
        let thread = thread.map_err(|e| format!("could not start the stream's relay: {e}"))?;
        Ok(Relay { port, nonce, thread })
    }

    /// Whether the relay has ended (the stream was closed, or nobody connected in time).
    pub fn is_finished(&self) -> bool {
        self.thread.is_finished()
    }

    /// Waits until the relay has ended.
    pub fn join(self) {
        let _ = self.thread.join();
    }
}

/// The first connection that sends `nonce` and a line break; a connection that sends anything else is closed and the
/// wait goes on, until `wait` is over.
fn accept(listener: &TcpListener, nonce: &str, wait: Duration) -> Option<TcpStream> {
    let end = Instant::now() + wait;
    while Instant::now() < end {
        match listener.accept() {
            Ok((tcp, _)) => {
                if tcp.set_nonblocking(false).is_ok() && sent_nonce(&tcp, nonce) {
                    return Some(tcp);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => return None,
        }
    }
    None
}

/// Whether `tcp` sends exactly the nonce and a line break next. Compared without stopping at the first difference.
fn sent_nonce(mut tcp: &TcpStream, nonce: &str) -> bool {
    let mut got = vec![0u8; nonce.len() + 1];
    if tcp.set_read_timeout(Some(NONCE_WAIT)).is_err() || tcp.read_exact(&mut got).is_err() {
        return false;
    }
    let want = nonce.bytes().chain(std::iter::once(b'\n'));
    got.iter().zip(want).fold(0u8, |diff, (a, b)| diff | (a ^ b)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server on this computer that answers every byte it gets with the same byte, until the client closes; `bye`
    /// makes it send that text and close at once instead.
    fn server(bye: Option<&'static str>) -> (u16, JoinHandle<()>) {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            if let Some(text) = bye {
                s.write_all(text.as_bytes()).unwrap();
                return;
            }
            let mut buf = [0u8; 256];
            while let Ok(n) = s.read(&mut buf) {
                if n == 0 || s.write_all(&buf[..n]).is_err() {
                    return;
                }
            }
        });
        (port, h)
    }

    fn stream_to(port: u16) -> Stream {
        Box::new(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap())
    }

    fn read_n(c: &mut TcpStream, n: usize) -> String {
        let mut got = vec![0u8; n];
        c.read_exact(&mut got).unwrap();
        String::from_utf8(got).unwrap()
    }

    // spec: EXT-061
    #[test]
    fn ext_061_the_relay_copies_bytes_both_ways_and_ends_when_the_extension_closes() {
        let (port, echo) = server(None);
        let relay = Relay::start_waiting(stream_to(port), Duration::from_secs(20)).unwrap();
        let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, relay.port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        c.write_all(format!("{}\nhello", relay.nonce).as_bytes()).unwrap();
        assert_eq!(read_n(&mut c, 5), "hello");
        // bytes in both directions, in pieces, in order
        for word in ["one", "two", "three"] {
            c.write_all(word.as_bytes()).unwrap();
            assert_eq!(read_n(&mut c, word.len()), word);
        }
        assert!(!relay.is_finished());
        drop(c);
        relay.join();
        echo.join().unwrap();
    }

    // spec: EXT-061
    #[test]
    fn ext_061_the_relay_ends_when_the_server_closes_and_the_extension_gets_what_came_before() {
        let (port, server) = server(Some("bye\r\n"));
        let relay = Relay::start_waiting(stream_to(port), Duration::from_secs(20)).unwrap();
        let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, relay.port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        c.write_all(format!("{}\n", relay.nonce).as_bytes()).unwrap();
        let mut all = String::new();
        c.read_to_string(&mut all).unwrap();
        assert_eq!(all, "bye\r\n", "the text, then the end of the stream");
        relay.join();
        server.join().unwrap();
    }

    // spec: EXT-061
    #[test]
    fn ext_061_a_connection_with_a_wrong_nonce_is_closed_and_the_right_one_still_gets_the_stream() {
        let (port, echo) = server(None);
        let relay = Relay::start_waiting(stream_to(port), Duration::from_secs(20)).unwrap();
        assert_eq!(relay.nonce.len(), 32, "24 random bytes");
        // one byte too long, and the right length but not the nonce
        for wrong in [format!("{}x\n", relay.nonce), format!("{}\n", "!".repeat(relay.nonce.len()))] {
            let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, relay.port)).unwrap();
            c.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            c.write_all(wrong.as_bytes()).unwrap();
            // closed without a byte of the stream (a reset or an end of stream, depending on the system)
            let mut buf = [0u8; 16];
            assert!(matches!(c.read(&mut buf), Ok(0) | Err(_)), "{wrong:?}");
        }
        assert!(!relay.is_finished(), "a stranger does not end the relay");
        let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, relay.port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        c.write_all(format!("{}\nping", relay.nonce).as_bytes()).unwrap();
        assert_eq!(read_n(&mut c, 4), "ping");
        drop(c);
        relay.join();
        echo.join().unwrap();
    }

    // spec: EXT-061
    #[test]
    fn ext_061_a_relay_nobody_connects_to_ends_by_itself_and_each_relay_has_its_own_nonce() {
        let (port, _echo) = server(None);
        let relay = Relay::start_waiting(stream_to(port), Duration::from_millis(100)).unwrap();
        let end = Instant::now() + Duration::from_secs(20);
        while !relay.is_finished() {
            assert!(Instant::now() < end, "the relay never ended");
            std::thread::sleep(Duration::from_millis(10));
        }
        let (port2, _echo2) = server(None);
        let other = Relay::start_waiting(stream_to(port2), Duration::from_millis(50)).unwrap();
        assert_ne!(relay.nonce, other.nonce);
        assert_ne!(relay.port, other.port);
    }
}

/// Whether a read ended because nothing came in time.
fn idle(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
}

/// Copies bytes both ways until either side closes or fails. Each end is read for [`POLL`] in turn, because a TLS
/// stream cannot be read and written from two threads.
fn pump(mut stream: Stream, mut peer: TcpStream) {
    let _ = peer.set_nodelay(true);
    if peer.set_read_timeout(Some(POLL)).is_err() || peer.set_write_timeout(Some(WRITE_WAIT)).is_err() || stream.set_read_timeout(Some(POLL)).is_err() {
        return;
    }
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => {
                if peer.write_all(&buf[..n]).is_err() {
                    return;
                }
            }
            Err(e) if idle(&e) => {}
            Err(_) => return,
        }
        match peer.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => {
                if stream.write_all(&buf[..n]).and_then(|()| stream.flush()).is_err() {
                    return;
                }
            }
            Err(e) if idle(&e) => {}
            Err(_) => return,
        }
    }
}
