//! The handover of an open stream to another process (EXT-061, ADR-0064 step 3): the bytes travel over the helper's own
//! protocol channel, which exists on every system and needs nothing from the helper's sandbox (no loopback connection,
//! no socket, no descriptor passing). The host keeps the stream it opened and signed in (it holds the TLS session);
//! this module is the copy loop between that stream and two queues, and knows nothing of the protocol: bytes read from
//! the stream come out as [`Event::Data`] to a sink (the host sends them as `net/data`), bytes for the stream go in
//! with [`Relay::write`], and the receiver's acknowledgements go in with [`Relay::ack`].
//!
//! Flow control keeps one stream from filling the channel or the memory: at most [`STREAM_WINDOW`] bytes are out
//! (read from the server, not yet acknowledged) and the reading stops until an acknowledgement; the other way, at most
//! [`STREAM_WINDOW`] bytes wait to be written to the server and [`Relay::write`] refuses more. A TLS stream cannot be
//! read and written from two threads, so one thread serves both: it looks at the commands, then reads the stream for a
//! moment, in turns.
//!
//! Nothing is read from the stream until [`Relay::go`]: the host first sends the answer to `net/connect`, so the
//! extension knows the stream before its first byte comes.

use super::stream::Stream;
use shale_source_protocol::{MAX_STREAM_CHUNK, STREAM_WINDOW};
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

/// How long the stream is read before the commands are looked at again.
const POLL: Duration = Duration::from_millis(20);

/// What happened on the stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Bytes from the server, at most [`MAX_STREAM_CHUNK`].
    Data(Vec<u8>),
    /// This many bytes of what [`Relay::write`] was given were written to the server: the sender may send more.
    Wrote(usize),
    /// The stream ended (the server closed it, it failed, or it was closed here); the last event.
    Closed,
}

/// Where the events go. Called on the relay's thread, so it must not block for long.
pub type Sink = Box<dyn Fn(Event) + Send>;

enum Command {
    Go,
    Write(Vec<u8>),
    Ack(usize),
    Close,
}

/// A stream being relayed. Dropping it ends the relay.
pub struct Relay {
    commands: Sender<Command>,
    /// The bytes given to [`Relay::write`] that are not yet written to the stream.
    queued: Arc<AtomicUsize>,
    thread: JoinHandle<()>,
}

impl Relay {
    /// Starts the relay for `stream`; it reads nothing until [`Relay::go`].
    pub fn start(stream: Stream, sink: Sink) -> Result<Relay, String> {
        let (commands, inbox) = channel();
        let queued = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&queued);
        let thread = std::thread::Builder::new().name("extension-relay".into()).spawn(move || pump(stream, inbox, counted, sink)).map_err(|e| format!("could not start the stream's relay: {e}"))?;
        Ok(Relay { commands, queued, thread })
    }

    /// Lets the relay read the stream.
    pub fn go(&self) {
        let _ = self.commands.send(Command::Go);
    }

    /// Queues bytes for the server (at most [`MAX_STREAM_CHUNK`] at a time). An error when more than the window waits
    /// to be written: the sender broke the flow control and the stream should be closed.
    pub fn write(&self, bytes: Vec<u8>) -> Result<(), String> {
        if bytes.len() > MAX_STREAM_CHUNK {
            return Err("a chunk of the stream is bigger than allowed".into());
        }
        let n = bytes.len();
        if self.queued.fetch_add(n, Ordering::SeqCst) + n > STREAM_WINDOW {
            self.queued.fetch_sub(n, Ordering::SeqCst);
            return Err("more data was sent on the stream than the window allows".into());
        }
        self.commands.send(Command::Write(bytes)).map_err(|_| "the stream has ended".to_string())
    }

    /// The receiver has taken `bytes` of what the relay sent: that much more may be read from the server.
    pub fn ack(&self, bytes: u64) {
        let _ = self.commands.send(Command::Ack(usize::try_from(bytes).unwrap_or(usize::MAX)));
    }

    /// Ends the relay and closes the stream.
    pub fn close(&self) {
        let _ = self.commands.send(Command::Close);
    }

    /// Whether the relay has ended.
    pub fn is_finished(&self) -> bool {
        self.thread.is_finished()
    }

    /// Waits until the relay has ended.
    #[cfg(test)]
    pub fn join(self) {
        drop(self.commands);
        let _ = self.thread.join();
    }
}

/// Whether a read ended because nothing came in time.
fn idle(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
}

/// Carries out one command; false when the relay is over.
fn apply(command: Command, stream: &mut Stream, queued: &AtomicUsize, sink: &Sink, unacked: &mut usize) -> bool {
    match command {
        Command::Go => true,
        Command::Ack(n) => {
            *unacked = unacked.saturating_sub(n);
            true
        }
        Command::Write(bytes) => {
            let written = stream.write_all(&bytes).and_then(|()| stream.flush()).is_ok();
            queued.fetch_sub(bytes.len(), Ordering::SeqCst);
            if written {
                sink(Event::Wrote(bytes.len()));
            }
            written
        }
        Command::Close => false,
    }
}

fn pump(mut stream: Stream, inbox: Receiver<Command>, queued: Arc<AtomicUsize>, sink: Sink) {
    // nothing is read, and nothing written, before the go (what is given meanwhile waits); a relay dropped before it ends
    let mut waiting = Vec::new();
    loop {
        match inbox.recv() {
            Ok(Command::Go) => break,
            Ok(Command::Close) | Err(_) => return,
            Ok(c) => waiting.push(c),
        }
    }
    if stream.set_read_timeout(Some(POLL)).is_err() {
        return sink(Event::Closed);
    }
    let mut unacked = 0usize;
    for c in waiting {
        if !apply(c, &mut stream, &queued, &sink, &mut unacked) {
            return sink(Event::Closed);
        }
    }
    let mut buf = vec![0u8; MAX_STREAM_CHUNK];
    loop {
        // with the window full, wait for an acknowledgement instead of reading
        let first = if unacked >= STREAM_WINDOW {
            match inbox.recv_timeout(POLL) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match inbox.try_recv() {
                Ok(c) => Some(c),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => break,
            }
        };
        let mut next = first;
        while let Some(c) = next {
            if !apply(c, &mut stream, &queued, &sink, &mut unacked) {
                return sink(Event::Closed);
            }
            next = inbox.try_recv().ok();
        }
        if unacked >= STREAM_WINDOW {
            continue;
        }
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                unacked += n;
                sink(Event::Data(buf[..n].to_vec()));
            }
            Err(e) if idle(&e) => {}
            Err(_) => break,
        }
    }
    sink(Event::Closed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, TcpListener, TcpStream};

    /// A server on this computer: it answers every byte with the same byte, until the client closes. `bye` makes it
    /// send that text and close at once instead; `flood` makes it send that many bytes and then hold the connection.
    fn server(bye: Option<&'static str>, flood: usize) -> (u16, JoinHandle<()>) {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let (mut s, _) = crate::test_net::accept(&l).unwrap();
            if let Some(text) = bye {
                s.write_all(text.as_bytes()).unwrap();
                return;
            }
            if flood > 0 {
                // the client stops reading at the window and closes: this write may fail then
                let _ = s.write_all(&vec![7u8; flood]);
            }
            let mut buf = [0u8; 256];
            while let Ok(n) = s.read(&mut buf) {
                if n == 0 || (flood == 0 && s.write_all(&buf[..n]).is_err()) {
                    return;
                }
            }
        });
        (port, h)
    }

    fn relay_to(port: u16) -> (Relay, Receiver<Event>) {
        let (tx, rx) = channel();
        let stream: Stream = Box::new(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap());
        (Relay::start(stream, Box::new(move |e| drop(tx.send(e)))).unwrap(), rx)
    }

    /// The bytes of the data events until `n` came or the relay said it was closed.
    fn data(rx: &Receiver<Event>, n: usize) -> Vec<u8> {
        let mut got = Vec::new();
        while got.len() < n {
            match rx.recv_timeout(Duration::from_secs(20)).unwrap() {
                Event::Data(d) => got.extend(d),
                Event::Wrote(_) => {}
                Event::Closed => break,
            }
        }
        got
    }

    // spec: EXT-061
    #[test]
    fn ext_061_the_relay_reads_nothing_before_go_then_copies_both_ways_and_ends_on_close() {
        let (port, echo) = server(None, 0);
        let (relay, rx) = relay_to(port);
        relay.write(b"early".to_vec()).unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err(), "nothing happens before the go");
        relay.go();
        // what was queued before the go is written, in order, and comes back
        assert_eq!(data(&rx, 5), b"early");
        for word in ["one", "two", "three"] {
            relay.write(word.as_bytes().to_vec()).unwrap();
            assert_eq!(data(&rx, word.len()), word.as_bytes());
        }
        relay.ack(5 + 3 + 3 + 5);
        assert!(!relay.is_finished());
        relay.close();
        loop {
            if rx.recv_timeout(Duration::from_secs(20)).unwrap() == Event::Closed {
                break;
            }
        }
        relay.join();
        echo.join().unwrap();
    }

    // spec: EXT-061
    #[test]
    fn ext_061_every_write_is_reported_as_written_so_the_sender_may_send_more() {
        let (port, echo) = server(None, 0);
        let (relay, rx) = relay_to(port);
        relay.go();
        relay.write(vec![b'a'; 1000]).unwrap();
        relay.write(vec![b'b'; 24]).unwrap();
        let mut wrote = 0;
        while wrote < 1024 {
            if let Event::Wrote(n) = rx.recv_timeout(Duration::from_secs(20)).unwrap() {
                wrote += n;
            }
        }
        assert_eq!(wrote, 1024);
        relay.join();
        echo.join().unwrap();
    }

    // spec: EXT-061
    #[test]
    fn ext_061_the_relay_ends_when_the_server_closes_after_the_bytes_it_sent() {
        let (port, server) = server(Some("bye\r\n"), 0);
        let (relay, rx) = relay_to(port);
        relay.go();
        assert_eq!(data(&rx, 5), b"bye\r\n");
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)).unwrap(), Event::Closed);
        relay.join();
        server.join().unwrap();
    }

    // spec: EXT-061
    #[test]
    fn ext_061_reading_stops_at_the_window_until_the_receiver_acknowledges() {
        let flood = 4 * STREAM_WINDOW;
        let (port, server) = server(None, flood);
        let (relay, rx) = relay_to(port);
        relay.go();
        // no acknowledgement: it stops after about one window, though the server has more
        let mut got = 0;
        while let Ok(e) = rx.recv_timeout(Duration::from_millis(500)) {
            if let Event::Data(d) = e {
                assert!(d.len() <= MAX_STREAM_CHUNK);
                got += d.len();
            }
        }
        assert!((STREAM_WINDOW..STREAM_WINDOW + MAX_STREAM_CHUNK).contains(&got), "{got}");
        // an acknowledgement lets it go on
        relay.ack(got as u64);
        let more = data(&rx, 1).len();
        assert!(more > 0);
        relay.close();
        relay.join();
        server.join().unwrap();
    }

    // spec: EXT-061
    #[test]
    fn ext_061_more_than_the_window_waiting_for_the_server_is_refused() {
        let (port, _server) = server(None, 0);
        let (relay, _rx) = relay_to(port);
        // not started: nothing is written yet, so everything given stays queued
        for _ in 0..STREAM_WINDOW / MAX_STREAM_CHUNK {
            relay.write(vec![0u8; MAX_STREAM_CHUNK]).unwrap();
        }
        let rest = STREAM_WINDOW % MAX_STREAM_CHUNK;
        relay.write(vec![0u8; rest]).unwrap();
        assert!(relay.write(vec![0u8; 1]).unwrap_err().contains("window"));
        assert!(relay.write(vec![0u8; MAX_STREAM_CHUNK + 1]).unwrap_err().contains("bigger"));
    }
}
