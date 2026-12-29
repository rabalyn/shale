//! The generic half of a browser sign-in: the loopback listener that waits for the browser's answer,
//! the check every answer must pass, and PKCE (RFC 7636, `S256`). Core service, EXT-040: the mail
//! sign-in (`mail/oauth.rs`), the Matrix sign-in (CHAT-210) and the sources that come after them
//! use this; nothing in it knows a provider.
//!
//! [`Loopback`] listens on `127.0.0.1:<random port>` only. [`parse_request`] is the check every
//! answer must pass whatever the provider (a `GET` with the right `Host` for the path `/`),
//! [`parse_callback`] the full judgement of an OAuth2 authorization-code answer.

use crate::digest::sha256;
use crate::encoding::{base64url, parse_query};
use std::fmt;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How long the browser sign-in may take.
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

/// What a cancelled sign-in says.
pub const CANCELLED_TEXT: &str = "The sign-in was cancelled.";
/// What a sign-in that took too long says.
pub const TIMED_OUT_TEXT: &str = "The sign-in took too long and was given up. Try again.";

/// Why the wait for the browser's answer ended without a code.
#[derive(Clone, Debug, PartialEq)]
pub enum LoopbackError {
    /// The person said no in the browser.
    Denied(String),
    Cancelled,
    TimedOut,
    /// The redirect listener could not start or failed.
    Local(String),
}

impl fmt::Display for LoopbackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoopbackError::Denied(t) | LoopbackError::Local(t) => f.write_str(t),
            LoopbackError::Cancelled => f.write_str(CANCELLED_TEXT),
            LoopbackError::TimedOut => f.write_str(TIMED_OUT_TEXT),
        }
    }
}

impl std::error::Error for LoopbackError {}

/// The PKCE challenge of a verifier: `BASE64URL(SHA256(verifier))`.
pub fn pkce_challenge(verifier: &str) -> String {
    base64url(&sha256(verifier.as_bytes()))
}

#[derive(Debug, PartialEq)]
pub enum Callback {
    /// The authorization code.
    Code(String),
    /// The provider reported an error for our request (the person said no, usually).
    Denied(String),
    /// Not our answer: HTTP status and why. The listener goes on.
    Reject(u16, &'static str),
}

pub fn same_bytes(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

pub fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(200).collect()
}

/// The check every answer on the loopback listener must pass, whatever the provider: a `GET` with the
/// right `Host` for the path `/`. Gives the query as sent and split into its parts, or why not (the
/// listener answers that and goes on). The Matrix sign-in (CHAT-210) judges its answers with this too.
pub fn parse_request(head: &str, port: u16) -> Result<(String, Vec<(String, String)>), Callback> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (method, target) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
    if method != "GET" {
        return Err(Callback::Reject(405, "only GET is answered"));
    }
    let host = lines.find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case("host")).map(|(_, v)| v.trim().to_string()));
    if host.as_deref() != Some(format!("127.0.0.1:{port}").as_str()) {
        return Err(Callback::Reject(400, "wrong Host header"));
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != "/" {
        return Err(Callback::Reject(404, "wrong path"));
    }
    Ok((query.to_string(), parse_query(query)))
}

/// Judge one request that reached the listener. `head` is the request line and the headers.
pub fn parse_callback(head: &str, port: u16, state: &str) -> Callback {
    let q = match parse_request(head, port) {
        Ok((_, q)) => q,
        Err(rejected) => return rejected,
    };
    let get = |k: &str| q.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    if !get("state").is_some_and(|s| same_bytes(s, state)) {
        return Callback::Reject(400, "the state does not match");
    }
    if let Some(e) = get("error") {
        let text = match e {
            "access_denied" => "The sign-in was cancelled in the browser.".to_string(),
            _ => format!("The provider refused the sign-in: {}{}", clean(e), get("error_description").map(|d| format!(" ({})", clean(d))).unwrap_or_default()),
        };
        return Callback::Denied(text);
    }
    match get("code").filter(|c| !c.is_empty()) {
        Some(c) => Callback::Code(c.to_string()),
        None => Callback::Reject(400, "no code in the answer"),
    }
}

fn reply(stream: &mut TcpStream, status: u16, text: &str) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Error",
    };
    let body = format!("<!doctype html><meta charset=utf-8><title>Shale</title><p>{text}</p>");
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

/// Read the head of a request (up to the empty line, at most 16 KB).
fn read_head(stream: &mut TcpStream) -> Option<String> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    while buf.len() < 16 * 1024 && !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let end = buf.windows(4).position(|w| w == b"\r\n\r\n")?;
    Some(String::from_utf8_lossy(&buf[..end]).into_owned())
}

/// The listener for the browser's answer: 127.0.0.1 only, a random port. The mail sign-in and the Matrix
/// sign-in (CHAT-210) both use it.
pub struct Loopback {
    listener: TcpListener,
    pub port: u16,
}

impl Loopback {
    /// Bind the listener.
    pub fn bind() -> Result<Loopback, LoopbackError> {
        let listener = TcpListener::bind(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))).map_err(|e| LoopbackError::Local(format!("could not listen for the browser's answer: {e}")))?;
        listener.set_nonblocking(true).map_err(|e| LoopbackError::Local(e.to_string()))?;
        let port = listener.local_addr().map_err(|e| LoopbackError::Local(e.to_string()))?.port();
        Ok(Loopback { listener, port })
    }

    /// Wait for the browser's answer: `judge` is given the head of every request, and exactly one
    /// [`Callback::Code`] (its text is returned) or [`Callback::Denied`] ends it. Anything else is
    /// answered with an error page and ignored; the wait ends when cancelled or after `timeout`.
    pub fn wait(&self, cancel: &AtomicBool, timeout: Duration, judge: &dyn Fn(&str) -> Callback) -> Result<String, LoopbackError> {
        let deadline = Instant::now() + timeout;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(LoopbackError::Cancelled);
            }
            if Instant::now() >= deadline {
                return Err(LoopbackError::TimedOut);
            }
            match self.listener.accept() {
                Ok((mut s, _)) => {
                    let _ = s.set_nonblocking(false);
                    let Some(head) = read_head(&mut s) else {
                        reply(&mut s, 400, "Not a valid sign-in answer.");
                        continue;
                    };
                    match judge(&head) {
                        Callback::Code(c) => {
                            reply(&mut s, 200, "Shale: you are signed in. You can close this tab.");
                            return Ok(c);
                        }
                        Callback::Denied(t) => {
                            reply(&mut s, 200, "Shale: the sign-in was not completed. You can close this tab.");
                            return Err(LoopbackError::Denied(t));
                        }
                        Callback::Reject(status, _) => reply(&mut s, status, "Not a valid sign-in answer."),
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(25)),
                Err(e) => return Err(LoopbackError::Local(format!("the listener failed: {e}"))),
            }
        }
    }

    /// Tests: the address the listener is bound to.
    #[cfg(test)]
    pub fn local_addr(&self) -> SocketAddr {
        self.listener.local_addr().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A plain HTTP GET: (status, body).
    fn http_get(url: &str) -> (u16, String) {
        let rest = url.strip_prefix("http://").expect("an http address");
        let (authority, path) = rest.split_once('/').map(|(a, p)| (a, format!("/{p}"))).unwrap_or((rest, "/".into()));
        let mut s = TcpStream::connect(authority).expect("connect");
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        write!(s, "GET {path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n\r\n").unwrap();
        let mut raw = Vec::new();
        let _ = s.read_to_end(&mut raw);
        let text = String::from_utf8_lossy(&raw).into_owned();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        (head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0), body.to_string())
    }

    // spec: EXT-040, MAIL-080
    #[test]
    fn pkce_matches_the_rfc_7636_example() {
        // RFC 7636 appendix B
        assert_eq!(pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    // spec: EXT-040, MAIL-081, CHAT-211
    #[test]
    fn a_callback_needs_the_path_the_state_the_host_and_a_code() {
        let req = |target: &str, host: &str| format!("GET {target} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: x\r\n\r\n");
        let h = "127.0.0.1:5000";
        assert_eq!(parse_callback(&req("/?code=abc%2Fdef&state=S1", h), 5000, "S1"), Callback::Code("abc/def".into()));
        assert_eq!(parse_callback(&req("/?state=S1&code=a+b", h), 5000, "S1"), Callback::Code("a b".into()));
        // state mismatch, missing state, wrong path, wrong host, wrong method, missing code
        assert!(matches!(parse_callback(&req("/?code=abc&state=OTHER", h), 5000, "S1"), Callback::Reject(400, _)));
        assert!(matches!(parse_callback(&req("/?code=abc", h), 5000, "S1"), Callback::Reject(400, _)));
        assert!(matches!(parse_callback(&req("/callback?code=abc&state=S1", h), 5000, "S1"), Callback::Reject(404, _)));
        assert!(matches!(parse_callback(&req("/favicon.ico", h), 5000, "S1"), Callback::Reject(404, _)));
        assert!(matches!(parse_callback(&req("/?code=abc&state=S1", "evil.example.com:5000"), 5000, "S1"), Callback::Reject(400, _)), "DNS rebinding");
        assert!(matches!(parse_callback(&req("/?code=abc&state=S1", "127.0.0.1:5001"), 5000, "S1"), Callback::Reject(400, _)));
        assert!(matches!(parse_callback("POST /?code=abc&state=S1 HTTP/1.1\r\nHost: 127.0.0.1:5000\r\n\r\n", 5000, "S1"), Callback::Reject(405, _)));
        assert!(matches!(parse_callback(&req("/?state=S1", h), 5000, "S1"), Callback::Reject(400, _)));
        assert!(matches!(parse_callback(&req("/?state=S1&code=", h), 5000, "S1"), Callback::Reject(400, _)));
        assert!(matches!(parse_callback("", 5000, "S1"), Callback::Reject(_, _)));
        // the person said no
        assert_eq!(parse_callback(&req("/?error=access_denied&state=S1", h), 5000, "S1"), Callback::Denied("The sign-in was cancelled in the browser.".into()));
        let Callback::Denied(t) = parse_callback(&req("/?error=server_error&error_description=Oops%0D%0Aboom&state=S1", h), 5000, "S1") else { panic!("not denied") };
        assert!(t.contains("server_error") && t.contains("Oopsboom"), "{t}");
        // an error answer for another request is not ours
        assert!(matches!(parse_callback(&req("/?error=access_denied&state=NOPE", h), 5000, "S1"), Callback::Reject(400, _)));
    }

    // spec: EXT-040, MAIL-081
    #[test]
    fn the_listener_takes_one_valid_callback_ignores_the_rest_and_can_be_cancelled_or_time_out() {
        let lb = Loopback::bind().unwrap();
        let port = lb.port;
        let state = "STATE1".to_string();
        let judge = |head: &str| parse_callback(head, port, "STATE1");
        let cancel = AtomicBool::new(false);
        let s = state.clone();
        let t = std::thread::spawn(move || {
            // junk first: a wrong state and a wrong path must not end the wait
            let (s1, _) = http_get(&format!("http://127.0.0.1:{port}/?code=evil&state=wrong"));
            let (s2, _) = http_get(&format!("http://127.0.0.1:{port}/steal?code=evil&state={s}"));
            let (s3, body) = http_get(&format!("http://127.0.0.1:{port}/?code=good&state={s}"));
            (s1, s2, s3, body)
        });
        assert_eq!(lb.wait(&cancel, Duration::from_secs(10), &judge), Ok("good".into()));
        let (s1, s2, s3, body) = t.join().unwrap();
        assert_eq!((s1, s2, s3), (400, 404, 200));
        assert!(body.contains("close this tab"));
        // it only listens on the loopback interface
        assert!(lb.local_addr().ip().is_loopback());
        // timeout and cancel
        let q = Loopback::bind().unwrap();
        assert_eq!(q.wait(&cancel, Duration::from_millis(120), &judge), Err(LoopbackError::TimedOut));
        let cancel2 = Arc::new(AtomicBool::new(false));
        let c2 = cancel2.clone();
        let started = Instant::now();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            c2.store(true, Ordering::SeqCst);
        });
        assert_eq!(q.wait(&cancel2, Duration::from_secs(600), &judge), Err(LoopbackError::Cancelled));
        assert!(started.elapsed() < Duration::from_secs(60), "cancelled long before the 600 s wait (a hang guard, DEV-130)");
        // a denied sign-in ends it with the message
        let r = Loopback::bind().unwrap();
        let rport = r.port;
        std::thread::spawn(move || http_get(&format!("http://127.0.0.1:{rport}/?error=access_denied&state=STATE1")));
        let denied = r.wait(&cancel, Duration::from_secs(10), &|head| parse_callback(head, rport, "STATE1"));
        assert!(matches!(denied, Err(LoopbackError::Denied(t)) if t.contains("cancelled")));
    }
}
