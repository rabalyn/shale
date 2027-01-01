//! A small proxy between the host and a server of a stack: it passes every request on. The answer to the request for an original file is
//! either cut off (only the first half of the body is sent and the connection closed) or held back until the test releases it.

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

/// What the cut answer says about its length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Length {
    /// the length of the whole file, as the server sent it
    Honest,
    /// none: the body ends where the connection ends
    Unsaid,
}

#[derive(Default)]
struct State {
    stop: AtomicBool,
    cuts: AtomicUsize,
    /// how many answers for an original are there and wait at the gate
    waiting: AtomicUsize,
    /// the gate is closed: answers for an original wait
    closed: Mutex<bool>,
    opened: Condvar,
}

impl State {
    fn open(&self) {
        *self.closed.lock().unwrap_or_else(|e| e.into_inner()) = false;
        self.opened.notify_all();
    }

    fn wait_at_the_gate(&self) {
        let closed = self.closed.lock().unwrap_or_else(|e| e.into_inner());
        self.waiting.fetch_add(1, Ordering::SeqCst);
        drop(self.opened.wait_while(closed, |closed| *closed));
    }
}

pub(super) struct Proxy {
    port: u16,
    state: Arc<State>,
}

impl Proxy {
    /// A proxy to the server at `upstream` (`127.0.0.1:<port>`) that cuts off the originals.
    pub(super) fn start(upstream: &'static str, length: Length) -> Proxy {
        Proxy::serve(upstream, Some(length), State::default())
    }

    /// A proxy that passes on the whole originals, each only after [`Proxy::release`] (or when the proxy is dropped).
    pub(super) fn held(upstream: &'static str) -> Proxy {
        Proxy::serve(upstream, None, State { closed: Mutex::new(true), ..State::default() })
    }

    fn serve(upstream: &'static str, cut: Option<Length>, state: State) -> Proxy {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port for the proxy");
        let port = listener.local_addr().expect("the address of the proxy").port();
        let state = Arc::new(state);
        let shared = Arc::clone(&state);
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                if shared.stop.load(Ordering::SeqCst) {
                    break;
                }
                let state = Arc::clone(&shared);
                // (a connection that breaks is the business of the two ends)
                std::thread::spawn(move || pass(client, upstream, cut, &state).ok());
            }
        });
        Proxy { port, state }
    }

    pub(super) fn address(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// How many answers were cut off.
    pub(super) fn cuts(&self) -> usize {
        self.state.cuts.load(Ordering::SeqCst)
    }

    /// How many answers for an original have arrived at the gate.
    pub(super) fn waiting(&self) -> usize {
        self.state.waiting.load(Ordering::SeqCst)
    }

    /// Lets the held answers go, and every later one.
    pub(super) fn release(&self) {
        self.state.open();
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        // (no thread stays at the gate)
        self.state.open();
        self.state.stop.store(true, Ordering::SeqCst);
        // (wakes the loop, which then ends)
        TcpStream::connect(("127.0.0.1", self.port)).ok();
    }
}

/// The head of a message (without the empty line) and what was read of its body with it.
fn head(stream: &mut TcpStream) -> io::Result<(String, Vec<u8>)> {
    let mut read = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(at) = read.windows(4).position(|w| w == b"\r\n\r\n") {
            let body = read.split_off(at + 4);
            read.truncate(at);
            return Ok((String::from_utf8_lossy(&read).into_owned(), body));
        }
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        read.extend_from_slice(&chunk[..n]);
    }
}

/// The head without the headers `without`, with `Connection: close`.
pub(super) fn closing(head: &str, without: &[&str]) -> String {
    let drop = |line: &str| {
        let name = line.split(':').next().unwrap_or_default().to_ascii_lowercase();
        name == "connection" || without.contains(&name.as_str())
    };
    let mut lines: Vec<&str> = head.split("\r\n").filter(|l| !drop(l)).collect();
    lines.push("Connection: close");
    format!("{}\r\n\r\n", lines.join("\r\n"))
}

/// The head and the whole body of the request that `client` sends.
pub(super) fn request_of(client: &mut TcpStream) -> io::Result<(String, Vec<u8>)> {
    let (request, mut body) = head(client)?;
    let said = request.lines().filter_map(|l| l.split_once(':')).find(|(name, _)| name.eq_ignore_ascii_case("content-length"));
    let size: usize = said.and_then(|(_, n)| n.trim().parse().ok()).unwrap_or(0);
    let had = body.len();
    body.resize(size.max(had), 0);
    client.read_exact(&mut body[had..])?;
    Ok((request, body))
}

/// How long the body of this answer is, when its head says so. (KitchenOwl keeps the connection open though it is asked to close it.)
fn length_of(request: &str, answer: &str) -> Option<usize> {
    let status = answer.split(' ').nth(1).unwrap_or_default();
    if request.starts_with("HEAD ") || status == "204" || status == "304" {
        return Some(0);
    }
    let said = answer.lines().filter_map(|l| l.split_once(':')).find(|(name, _)| name.eq_ignore_ascii_case("content-length"));
    said.and_then(|(_, n)| n.trim().parse().ok())
}

/// The head and the whole body of what the server at `upstream` answers to this request: as long as the answer says, else up to the end of
/// the connection.
pub(super) fn answer_of(upstream: &str, request: &str, body: &[u8]) -> io::Result<(String, Vec<u8>)> {
    let mut server = TcpStream::connect(upstream)?;
    server.write_all(closing(request, &[]).as_bytes())?;
    server.write_all(body)?;
    let (answer, mut rest) = head(&mut server)?;
    match length_of(request, &answer) {
        Some(size) => server.take(size.saturating_sub(rest.len()) as u64).read_to_end(&mut rest)?,
        None => server.read_to_end(&mut rest)?,
    };
    Ok((answer, rest))
}

fn pass(mut client: TcpStream, upstream: &str, cut: Option<Length>, state: &State) -> io::Result<()> {
    let (request, body) = request_of(&mut client)?;
    let (answer, mut rest) = answer_of(upstream, &request, &body)?;
    let line = request.lines().next().unwrap_or_default();
    let original = line.starts_with("GET ") && line.contains("/original") && answer.starts_with("HTTP/1.1 200");
    let cut = cut.filter(|_| original);
    let without: &[&str] = if cut == Some(Length::Unsaid) { &["content-length", "transfer-encoding"] } else { &[] };
    if cut.is_some() {
        state.cuts.fetch_add(1, Ordering::SeqCst);
        rest.truncate(rest.len() / 2);
    }
    if original {
        state.wait_at_the_gate();
    }
    client.write_all(closing(&answer, without).as_bytes())?;
    client.write_all(&rest)
}

// spec: DEV-243
#[test]
fn dev_243_an_answer_ends_at_its_length_though_the_server_keeps_the_connection() {
    use std::sync::mpsc::channel;
    let get = "GET /list HTTP/1.1\r\nHost: 127.0.0.1";
    for (answer, body) in [("HTTP/1.1 200 OK\r\ncontent-length: 5", "Bread"), ("HTTP/1.1 204 NO CONTENT", "")] {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let address = listener.local_addr().expect("its address").to_string();
        let (done, was_done) = channel();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("the request");
            request_of(&mut stream).expect("the whole request");
            stream.write_all(format!("{answer}\r\n\r\n{body}").as_bytes()).expect("the answer is sent");
            // the connection stays open until the answer was taken; the time only ends a test that waits for ever
            was_done.recv_timeout(test_dir::HANG_GUARD).is_ok()
        });
        let (head, rest) = answer_of(&address, get, b"").expect("an answer");
        done.send(()).expect("the server waits for it");
        assert!(server.join().expect("the server"), "the answer was taken while the connection was open");
        assert_eq!((head.as_str(), rest.as_slice()), (answer, body.as_bytes()));
    }
}
