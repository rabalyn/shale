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
//! Limits (SEC-078): a stream with nothing moving either way for [`IDLE_TIMEOUT`] is closed, and so is one that would pass
//! the byte budget of the run; the last event then is [`Event::Limited`] with the reason. An `imap` stream really in `IDLE`
//! (the extension sent `<tag> IDLE` and the server answered with its continuation, [`IdleWatch`] reads both directions)
//! is exempt from the idle timeout until `DONE`, the server's tagged reply, or any other byte of the extension, and is
//! closed when the one `IDLE` lasts longer than [`IDLE_MAX`] instead. The time comes from a [`Clock`] the tests control.
//!
//! Nothing is read from the stream until [`Relay::go`]: the host first sends the answer to `net/connect`, so the
//! extension knows the stream before its first byte comes.

use super::budget::Budget;
pub use super::idle_watch::IDLE_MAX;
use super::idle_watch::{Expired, IdleWatch};
use super::stream::Stream;
use shale_source_protocol::{MAX_STREAM_CHUNK, STREAM_WINDOW};
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long the stream is read before the commands are looked at again.
const POLL: Duration = Duration::from_millis(20);

/// A stream with no bytes either way for this long is closed (SEC-078, ADR-0065 section 5.5).
pub use crate::netlimits::IDLE_TIMEOUT;
/// The time the relay measures with: the time passed since some start, which only grows. Tests make their own, so that no
/// test waits for a real timeout (DEV-130).
pub type Clock = Arc<dyn Fn() -> Duration + Send + Sync>;

/// The limits of one relayed stream.
#[derive(Clone)]
pub struct Limits {
    /// How long nothing may move before the stream is closed.
    pub idle: Duration,
    /// How long one `IDLE` of an `imap` stream may last, from the server's continuation.
    pub idle_max: Duration,
    /// Whether the stream is an `imap` stream: both directions are then read for `IDLE` and `DONE`.
    pub imap: bool,
    /// The bytes of the whole run of the extension that this stream's bytes count against.
    pub budget: Arc<Budget>,
    pub clock: Clock,
}

impl Limits {
    /// The limits as they are, with the real clock.
    pub fn new(imap: bool, budget: Arc<Budget>) -> Limits {
        let start = Instant::now();
        Limits { idle: IDLE_TIMEOUT, idle_max: IDLE_MAX, imap, budget, clock: Arc::new(move || start.elapsed()) }
    }
}

/// What happened on the stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Bytes from the server, at most [`MAX_STREAM_CHUNK`].
    Data(Vec<u8>),
    /// This many bytes of what [`Relay::write`] was given were written to the server: the sender may send more.
    Wrote(usize),
    /// The stream ended (the server closed it, it failed, or it was closed here); the last event.
    Closed,
    /// A limit ended the stream (idle too long, the byte budget); the words say which. The last event, instead of
    /// [`Event::Closed`].
    Limited(String),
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
    pub fn start(stream: Stream, sink: Sink, limits: Limits) -> Result<Relay, String> {
        let (commands, inbox) = channel();
        let queued = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&queued);
        let thread = std::thread::Builder::new().name("extension-relay".into()).spawn(move || pump(stream, inbox, counted, sink, limits)).map_err(|e| format!("could not start the stream's relay: {e}"))?;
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

/// How a relay ended.
enum Ending {
    /// The server closed the stream, it failed, or it was closed here.
    Closed,
    /// A limit ended it; the words say which.
    Limit(String),
}

/// What the relay's thread has: the stream, the flow control and the limits it keeps.
struct Pump {
    stream: Stream,
    queued: Arc<AtomicUsize>,
    sink: Sink,
    unacked: usize,
    limits: Limits,
    /// What both sides said, read for `IDLE` and `DONE` (an `imap` stream only).
    watch: Option<IdleWatch>,
    /// The reading of the clock at the last bytes that moved either way.
    last_move: Duration,
}

impl Pump {
    /// Notes that bytes moved; the reading of the clock.
    fn touch(&mut self) -> Duration {
        self.last_move = (self.limits.clock)();
        self.last_move
    }

    /// Carries out one command; an ending when the relay is over.
    fn apply(&mut self, command: Command) -> Result<(), Ending> {
        match command {
            Command::Go => Ok(()),
            Command::Ack(n) => {
                self.unacked = self.unacked.saturating_sub(n);
                Ok(())
            }
            Command::Write(bytes) => {
                let result = self.write(&bytes);
                self.queued.fetch_sub(bytes.len(), Ordering::SeqCst);
                result
            }
            Command::Close => Err(Ending::Closed),
        }
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), Ending> {
        self.limits.budget.spend(bytes.len() as u64).map_err(Ending::Limit)?;
        if let Some(watch) = &mut self.watch {
            watch.client(bytes);
        }
        if self.stream.write_all(bytes).and_then(|()| self.stream.flush()).is_err() {
            return Err(Ending::Closed);
        }
        self.touch();
        (self.sink)(Event::Wrote(bytes.len()));
        Ok(())
    }

    /// The idle limit: 120 s of nothing either way, or, for an `imap` stream really in `IDLE`, one `IDLE` of 30 minutes.
    fn check_idle(&self) -> Result<(), Ending> {
        let now = (self.limits.clock)();
        let Limits { idle, idle_max, .. } = self.limits;
        let expired = match &self.watch {
            Some(watch) => watch.expired(now, self.last_move, idle, idle_max),
            None => (now.saturating_sub(self.last_move) >= idle).then_some(Expired::Quiet),
        };
        match expired {
            None => Ok(()),
            Some(Expired::IdleTooLong) => Err(Ending::Limit(format!("IMAP IDLE ran longer than {} minutes without a new IDLE", idle_max.as_secs() / 60))),
            Some(Expired::Quiet) => Err(Ending::Limit(format!("idle timeout: nothing was sent or received for {} s", idle.as_secs()))),
        }
    }

    /// Reads once; an ending when the stream is over.
    fn read(&mut self, buf: &mut [u8]) -> Result<(), Ending> {
        match self.stream.read(buf) {
            Ok(0) => Err(Ending::Closed),
            Ok(n) => {
                self.limits.budget.spend(n as u64).map_err(Ending::Limit)?;
                self.unacked += n;
                let now = self.touch();
                if let Some(watch) = &mut self.watch {
                    watch.server(&buf[..n], now);
                }
                (self.sink)(Event::Data(buf[..n].to_vec()));
                Ok(())
            }
            Err(e) if idle(&e) => Ok(()),
            Err(_) => Err(Ending::Closed),
        }
    }

    /// The commands and the stream in turns, until something ends the relay.
    fn run(&mut self, inbox: &Receiver<Command>) -> Ending {
        let mut buf = vec![0u8; MAX_STREAM_CHUNK];
        loop {
            // with the window full, wait for an acknowledgement instead of reading
            let first = if self.unacked >= STREAM_WINDOW {
                match inbox.recv_timeout(POLL) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return Ending::Closed,
                }
            } else {
                match inbox.try_recv() {
                    Ok(c) => Some(c),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => return Ending::Closed,
                }
            };
            let mut next = first;
            while let Some(c) = next {
                if let Err(ending) = self.apply(c) {
                    return ending;
                }
                next = inbox.try_recv().ok();
            }
            if let Err(ending) = self.check_idle() {
                return ending;
            }
            if self.unacked >= STREAM_WINDOW {
                continue;
            }
            if let Err(ending) = self.read(&mut buf) {
                return ending;
            }
        }
    }

    /// The last event; a limit is also told to the stream, which logs it.
    fn finish(mut self, ending: Ending) {
        match ending {
            Ending::Closed => (self.sink)(Event::Closed),
            Ending::Limit(why) => {
                self.stream.limited(&why);
                (self.sink)(Event::Limited(why));
            }
        }
    }
}

fn pump(mut stream: Stream, inbox: Receiver<Command>, queued: Arc<AtomicUsize>, sink: Sink, limits: Limits) {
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
    let watch = limits.imap.then(IdleWatch::default);
    let last_move = (limits.clock)();
    let mut pump = Pump { stream, queued, sink, unacked: 0, limits, watch, last_move };
    for c in waiting {
        if let Err(ending) = pump.apply(c) {
            return pump.finish(ending);
        }
    }
    let ending = pump.run(&inbox);
    pump.finish(ending);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, TcpListener, TcpStream};
    use std::sync::atomic::AtomicU64;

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
        relay_with(port, Limits::new(false, Arc::new(Budget::default())))
    }

    fn relay_with(port: u16, limits: Limits) -> (Relay, Receiver<Event>) {
        let (tx, rx) = channel();
        let stream: Stream = Box::new(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap());
        (Relay::start(stream, Box::new(move |e| drop(tx.send(e))), limits).unwrap(), rx)
    }

    /// A clock the test moves: no test waits for a real timeout (DEV-130). It counts its readings, so that a test knows the
    /// relay looked at it again after the test moved it.
    #[derive(Default)]
    struct TestClock {
        millis: AtomicU64,
        reads: AtomicUsize,
    }

    impl TestClock {
        fn advance(&self, by: Duration) {
            self.millis.fetch_add(by.as_millis() as u64, Ordering::SeqCst);
        }

        /// Waits until the relay has read the clock a few times more: its loop ran again and saw the time as it is now.
        fn wait_for_looks(&self) {
            let target = self.reads.load(Ordering::SeqCst) + 3;
            let end = Instant::now() + Duration::from_secs(60);
            while self.reads.load(Ordering::SeqCst) < target {
                assert!(Instant::now() < end, "the relay does not look at the clock");
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    fn timed(imap: bool) -> (Arc<TestClock>, Limits) {
        let clock = Arc::new(TestClock::default());
        let read = Arc::clone(&clock);
        let limits = Limits {
            clock: Arc::new(move || {
                read.reads.fetch_add(1, Ordering::SeqCst);
                Duration::from_millis(read.millis.load(Ordering::SeqCst))
            }),
            ..Limits::new(imap, Arc::new(Budget::default()))
        };
        (clock, limits)
    }

    /// Nothing has ended the relay.
    fn still_open(rx: &Receiver<Event>) {
        while let Ok(e) = rx.try_recv() {
            assert!(!matches!(e, Event::Closed | Event::Limited(_)), "{e:?}");
        }
    }

    /// The reason of the limit that ended the relay.
    fn limited(rx: &Receiver<Event>) -> String {
        loop {
            match rx.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::Limited(why) => return why,
                Event::Closed => panic!("closed without a limit"),
                _ => {}
            }
        }
    }

    const SEC: Duration = Duration::from_secs(1);

    /// The bytes of the data events until `n` came or the relay said it was closed.
    fn data(rx: &Receiver<Event>, n: usize) -> Vec<u8> {
        let mut got = Vec::new();
        while got.len() < n {
            match rx.recv_timeout(Duration::from_secs(20)).unwrap() {
                Event::Data(d) => got.extend(d),
                Event::Wrote(_) => {}
                Event::Closed | Event::Limited(_) => break,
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
    // spec: SEC-078
    #[test]
    fn sec_078_a_stream_with_nothing_moving_for_120_s_is_closed_with_the_reason_and_bytes_start_the_count_again() {
        let (port, echo) = server(None, 0);
        let (clock, limits) = timed(false);
        let (relay, rx) = relay_with(port, limits);
        relay.go();
        clock.wait_for_looks();
        clock.advance(100 * SEC);
        clock.wait_for_looks();
        still_open(&rx);
        // a write counts as movement: 100 s after it is not yet 120 s of quiet
        relay.write(b"x".to_vec()).unwrap();
        assert_eq!(data(&rx, 1), b"x");
        clock.advance(100 * SEC);
        clock.wait_for_looks();
        still_open(&rx);
        clock.advance(20 * SEC);
        let why = limited(&rx);
        assert!(why.contains("idle timeout") && why.contains("120 s"), "{why}");
        relay.join();
        echo.join().unwrap();
    }

    /// A server that says only what the test gives it (until the sender is dropped) and reads what the client writes.
    fn scripted() -> (u16, Sender<Vec<u8>>, JoinHandle<()>) {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        let (say, said) = channel::<Vec<u8>>();
        let h = std::thread::spawn(move || {
            let (mut s, _) = crate::test_net::accept(&l).unwrap();
            while let Ok(bytes) = said.recv() {
                if s.write_all(&bytes).is_err() {
                    return;
                }
            }
        });
        (port, say, h)
    }

    /// The test clock, the relay, its events, the lines the scripted server says, and the server's thread.
    type Session = (Arc<TestClock>, Relay, Receiver<Event>, Sender<Vec<u8>>, JoinHandle<()>);

    /// An `imap` relay to a scripted server, started.
    fn imap_session() -> Session {
        let (port, say, server) = scripted();
        let (clock, limits) = timed(true);
        let (relay, rx) = relay_with(port, limits);
        relay.go();
        (clock, relay, rx, say, server)
    }

    /// The extension writes `bytes`, and the relay has passed them on (and looked at them).
    fn write_all(relay: &Relay, rx: &Receiver<Event>, bytes: &[u8]) {
        relay.write(bytes.to_vec()).unwrap();
        let mut wrote = 0;
        while wrote < bytes.len() {
            if let Event::Wrote(n) = rx.recv_timeout(Duration::from_secs(60)).unwrap() {
                wrote += n;
            }
        }
    }

    /// The server says `bytes`, and the relay has read them (and looked at them).
    fn hear(say: &Sender<Vec<u8>>, rx: &Receiver<Event>, bytes: &[u8]) {
        say.send(bytes.to_vec()).unwrap();
        assert_eq!(data(rx, bytes.len()), bytes);
    }

    /// Moves the clock and waits until the relay has seen it.
    fn pass(clock: &TestClock, by: Duration) {
        clock.advance(by);
        clock.wait_for_looks();
    }

    /// Ends the session: the relay, then the scripted server.
    fn end(relay: Relay, say: Sender<Vec<u8>>, server: JoinHandle<()>) {
        drop(say);
        relay.join();
        server.join().unwrap();
    }

    /// The extension asks for IDLE and the server agrees.
    fn start_idle(relay: &Relay, rx: &Receiver<Event>, say: &Sender<Vec<u8>>, tag: &str) {
        write_all(relay, rx, format!("{tag} IDLE\r\n").as_bytes());
        hear(say, rx, b"+ idling\r\n");
    }

    // spec: SEC-078
    #[test]
    fn sec_078_an_imap_stream_in_idle_is_exempt_until_done_then_the_idle_timeout_counts_again() {
        let (clock, relay, rx, say, server) = imap_session();
        // the command and the continuation arrive in pieces
        for piece in [&b"a1 ID"[..], b"LE\r", b"\n"] {
            write_all(&relay, &rx, piece);
        }
        for piece in [&b"+ id"[..], b"ling\r", b"\n"] {
            hear(&say, &rx, piece);
        }
        // ten minutes of quiet in IDLE: no timeout of 120 s
        pass(&clock, 600 * SEC);
        still_open(&rx);
        write_all(&relay, &rx, b"DONE\r\n");
        hear(&say, &rx, b"a1 OK IDLE terminated\r\n");
        pass(&clock, 119 * SEC);
        still_open(&rx);
        clock.advance(SEC);
        let why = limited(&rx);
        assert!(why.contains("idle timeout"), "{why}");
        end(relay, say, server);
    }

    // spec: SEC-078
    #[test]
    fn sec_078_an_idle_the_server_does_not_answer_with_a_continuation_is_closed_after_120_s() {
        let (clock, relay, rx, say, server) = imap_session();
        write_all(&relay, &rx, b"a1 IDLE\r\n");
        pass(&clock, 119 * SEC);
        still_open(&rx);
        clock.advance(SEC);
        assert!(limited(&rx).contains("idle timeout"));
        end(relay, say, server);
    }

    // spec: SEC-078
    #[test]
    fn sec_078_a_refused_idle_or_another_line_than_a_continuation_gives_no_exemption() {
        for answer in [&b"a1 NO not now\r\n"[..], b"a1 BAD what\r\n", b"* 1 EXISTS\r\n"] {
            let (clock, relay, rx, say, server) = imap_session();
            write_all(&relay, &rx, b"a1 IDLE\r\n");
            hear(&say, &rx, answer);
            // a continuation after the other line does not count either
            hear(&say, &rx, b"+ idling\r\n");
            pass(&clock, 119 * SEC);
            still_open(&rx);
            clock.advance(SEC);
            assert!(limited(&rx).contains("idle timeout"), "{:?}", String::from_utf8_lossy(answer));
            end(relay, say, server);
        }
    }

    // spec: SEC-078
    #[test]
    fn sec_078_a_byte_of_the_extension_other_than_done_in_idle_ends_the_exemption_and_the_120_s_start_again() {
        let (clock, relay, rx, say, server) = imap_session();
        start_idle(&relay, &rx, &say, "a1");
        pass(&clock, 60 * SEC);
        still_open(&rx);
        write_all(&relay, &rx, b"NOOP\r\n");
        pass(&clock, 119 * SEC);
        still_open(&rx);
        clock.advance(SEC);
        assert!(limited(&rx).contains("idle timeout"));
        end(relay, say, server);
    }

    // spec: SEC-078
    #[test]
    fn sec_078_one_idle_is_closed_with_the_reason_after_30_minutes_even_with_untagged_traffic() {
        let (clock, relay, rx, say, server) = imap_session();
        start_idle(&relay, &rx, &say, "a1");
        for _ in 0..2 {
            pass(&clock, 600 * SEC);
            hear(&say, &rx, b"* 1 EXISTS\r\n");
        }
        pass(&clock, 540 * SEC);
        hear(&say, &rx, b"* 2 EXISTS\r\n");
        still_open(&rx);
        clock.advance(60 * SEC);
        let why = limited(&rx);
        assert_eq!(why, "IMAP IDLE ran longer than 30 minutes without a new IDLE");
        end(relay, say, server);
    }

    // spec: SEC-078
    #[test]
    fn sec_078_a_new_idle_with_its_continuation_before_the_cap_renews_it() {
        let (clock, relay, rx, say, server) = imap_session();
        start_idle(&relay, &rx, &say, "a1");
        pass(&clock, 29 * 60 * SEC);
        still_open(&rx);
        write_all(&relay, &rx, b"DONE\r\n");
        hear(&say, &rx, b"a1 OK done\r\n");
        start_idle(&relay, &rx, &say, "a2");
        pass(&clock, 29 * 60 * SEC);
        still_open(&rx);
        clock.advance(60 * SEC);
        assert!(limited(&rx).contains("longer than 30 minutes"));
        end(relay, say, server);
    }

    // spec: SEC-078
    #[test]
    fn sec_078_a_server_literal_with_continuation_and_untagged_lines_inside_does_not_start_or_end_idle() {
        let (clock, relay, rx, say, server) = imap_session();
        write_all(&relay, &rx, b"a1 IDLE\r\n");
        hear(&say, &rx, b"+ idling\r\n");
        let lit = b"\r\na1 OK fake\r\n+ x\r\n* 2 EXISTS\r\n";
        hear(&say, &rx, format!("* 1 FETCH (BODY[] {{{}}}\r\n", lit.len()).as_bytes());
        hear(&say, &rx, lit);
        hear(&say, &rx, b")\r\n");
        pass(&clock, 600 * SEC);
        still_open(&rx);
        hear(&say, &rx, b"a1 OK real\r\n");
        pass(&clock, 119 * SEC);
        still_open(&rx);
        clock.advance(SEC);
        assert!(limited(&rx).contains("idle timeout"));
        end(relay, say, server);
    }

    // spec: SEC-078
    #[test]
    fn sec_078_idle_is_not_looked_for_on_a_stream_that_is_not_imap() {
        let (port, echo) = server(None, 0);
        let (clock, limits) = timed(false);
        let (relay, rx) = relay_with(port, limits);
        relay.go();
        relay.write(b"a1 IDLE\r\n".to_vec()).unwrap();
        assert_eq!(data(&rx, 9), b"a1 IDLE\r\n");
        clock.advance(120 * SEC);
        assert!(limited(&rx).contains("idle timeout"));
        relay.join();
        echo.join().unwrap();
    }

    // spec: SEC-078
    #[test]
    fn sec_078_the_byte_budget_counts_both_ways_and_closes_the_stream_with_the_reason() {
        // what the server sends back counts too: 6 bytes written, 6 echoed, a budget of 10
        let (port, echo) = server(None, 0);
        let (_, mut limits) = timed(false);
        limits.budget = Arc::new(Budget::new(10));
        let (relay, rx) = relay_with(port, limits);
        relay.go();
        relay.write(b"abcdef".to_vec()).unwrap();
        let why = limited(&rx);
        assert!(why.contains("byte budget"), "{why}");
        relay.join();
        echo.join().unwrap();
        // and what the extension writes counts: the write that passes it is not made
        let (port, echo) = server(None, 0);
        let (_, mut limits) = timed(false);
        limits.budget = Arc::new(Budget::new(4));
        let (relay, rx) = relay_with(port, limits);
        relay.go();
        relay.write(b"abcdef".to_vec()).unwrap();
        assert!(limited(&rx).contains("byte budget"));
        relay.join();
        echo.join().unwrap();
    }
}
