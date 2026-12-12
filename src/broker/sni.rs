//! The check that a connection goes where it says (SEC-074, ADR-0065 section 5.7): the broker reads the first bytes the
//! program sends, without answering them, and keeps them to send on to the server afterwards.
//!
//! - **TLS** (the first byte is 0x16, on any port): the ClientHello is read in one record of at most 16 KiB, nothing is
//!   decrypted, and its `server_name` must be the requested host. No name (a name host), another name or an Encrypted
//!   Client Hello refuses the connection: the server would be told one host and the broker another (domain fronting).
//! - **Port 443**: a start that is not a ClientHello is refused.
//! - **Plain HTTP** (a request line, only to this computer, SEC-052): the `Host` header of the first request must name the
//!   host. Later requests on the connection are not read (accepted risk, the target is this computer).
//! - Anything else on another port (ssh's banner) passes: the grant limits the host and the port, and there is no name
//!   in it to check.
//!
//! The bytes are hostile, so every read of them is bounds-checked, and an odd shape (a ClientHello over two records, a
//! name twice, an extension twice) is refused, not guessed at.

use super::wire::{Deadlined, Wire};
use crate::http_curl::normalize_host;
use std::collections::BTreeSet;
use std::io::Read;
use std::time::Duration;

/// The most bytes read before the connection is judged (a ClientHello record, or the head of a request).
const MAX_FIRST: usize = 16 * 1024;
const EXT_SERVER_NAME: usize = 0;
/// `encrypted_client_hello` (RFC 9849): it hides the name this check is for.
const EXT_ECH: usize = 0xfe0d;
const METHODS: [&[u8]; 9] = [b"GET", b"HEAD", b"POST", b"PUT", b"DELETE", b"CONNECT", b"OPTIONS", b"TRACE", b"PATCH"];

/// The first bytes of a connection to `host` and `port`, read within `limit` and checked: the bytes to send on to the
/// server, or why the connection is refused.
pub fn first_bytes<W: Wire>(stream: &mut W, host: &str, port: u16, limit: Duration) -> Result<Vec<u8>, String> {
    let want = normalize_host(host)?;
    let mut rd = Deadlined::new(stream, limit);
    let mut buf = Vec::new();
    if !fill(&mut rd, &mut buf, |b| !b.is_empty())? {
        return Err("the program closed the connection without sending anything".to_string());
    }
    if buf[0] == 0x16 {
        tls(&mut rd, &mut buf, &want)?;
    } else if port == 443 {
        return Err("port 443 starts with a TLS ClientHello, and this did not".to_string());
    } else if starts_like_http(&mut rd, &mut buf)? {
        http(&mut rd, &mut buf, &want)?;
    }
    Ok(buf)
}

/// Read into `buf` until `done(buf)`. `Ok(false)`: the stream ended first. An error: no room left (16 KiB) or no time.
fn fill<R: Read>(rd: &mut R, buf: &mut Vec<u8>, done: impl Fn(&[u8]) -> bool) -> Result<bool, String> {
    let mut chunk = [0u8; 4096];
    while !done(buf.as_slice()) {
        let room = MAX_FIRST - buf.len();
        if room == 0 {
            return Err("the first bytes of the connection are longer than 16 KiB".to_string());
        }
        let n = match rd.read(&mut chunk[..room.min(4096)]) {
            Ok(0) => return Ok(false),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => return Err("the program did not send its first bytes in time".to_string()),
            Err(e) => return Err(format!("the first bytes could not be read: {e}")),
        };
        buf.extend_from_slice(&chunk[..n]);
    }
    Ok(true)
}

fn tls<R: Read>(rd: &mut R, buf: &mut Vec<u8>, want: &str) -> Result<(), String> {
    if !fill(rd, buf, |b| b.len() >= 5)? {
        return Err("the TLS record was cut short".to_string());
    }
    if buf[1] != 3 {
        return Err("the first bytes are not a TLS record".to_string());
    }
    let end = 5 + usize::from(u16::from_be_bytes([buf[3], buf[4]]));
    if end > MAX_FIRST {
        return Err("the TLS ClientHello is longer than 16 KiB".to_string());
    }
    if !fill(rd, buf, |b| b.len() >= end)? {
        return Err("the TLS ClientHello was cut short".to_string());
    }
    let named = hello_name(&buf[5..end])?;
    match (named, is_literal(want)) {
        (Some(name), _) if normalize_host(&name).as_deref() == Ok(want) => Ok(()),
        (Some(name), _) => Err(format!("the TLS ClientHello names {name}, not the server that was asked for")),
        // an address has no name to send (RFC 6066): nothing to front with
        (None, true) => Ok(()),
        (None, false) => Err("the TLS ClientHello names no server (no SNI)".to_string()),
    }
}

fn is_literal(host: &str) -> bool {
    host.starts_with('[') || host.parse::<std::net::Ipv4Addr>().is_ok()
}

/// A cursor over bytes that never reads past the end.
struct Cur<'a> {
    b: &'a [u8],
}

impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.b.len() < n {
            return None;
        }
        let (head, tail) = self.b.split_at(n);
        self.b = tail;
        Some(head)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|s| s[0])
    }

    fn u16(&mut self) -> Option<usize> {
        self.take(2).map(|s| usize::from(u16::from_be_bytes([s[0], s[1]])))
    }

    fn u24(&mut self) -> Option<usize> {
        self.take(3).map(|s| (usize::from(s[0]) << 16) | (usize::from(s[1]) << 8) | usize::from(s[2]))
    }

    fn vec8(&mut self) -> Option<&'a [u8]> {
        let n = usize::from(self.u8()?);
        self.take(n)
    }

    fn vec16(&mut self) -> Option<&'a [u8]> {
        let n = self.u16()?;
        self.take(n)
    }
}

const MALFORMED: &str = "the first bytes are not a well-formed TLS ClientHello";

/// The server name of the ClientHello in `record` (the body of one TLS record): `Ok(None)` when it has none, an error
/// when it is malformed, spans records or carries an Encrypted Client Hello.
pub fn hello_name(record: &[u8]) -> Result<Option<String>, String> {
    let bad = || MALFORMED.to_string();
    let mut c = Cur { b: record };
    if c.u8().ok_or_else(bad)? != 1 {
        return Err("the first TLS record is not a ClientHello".to_string());
    }
    let len = c.u24().ok_or_else(bad)?;
    let body = c.take(len).ok_or_else(|| "the ClientHello does not fit in one TLS record".to_string())?;
    if !c.b.is_empty() {
        return Err(bad());
    }
    let mut c = Cur { b: body };
    c.take(2 + 32).ok_or_else(bad)?;
    c.vec8().ok_or_else(bad)?;
    let suites = c.vec16().ok_or_else(bad)?;
    if suites.len() < 2 || suites.len() % 2 != 0 {
        return Err(bad());
    }
    if c.vec8().ok_or_else(bad)?.is_empty() {
        return Err(bad());
    }
    if c.b.is_empty() {
        return Ok(None);
    }
    let exts = c.vec16().ok_or_else(bad)?;
    if !c.b.is_empty() {
        return Err(bad());
    }
    extensions(exts)
}

fn extensions(exts: &[u8]) -> Result<Option<String>, String> {
    let bad = || MALFORMED.to_string();
    let mut e = Cur { b: exts };
    let mut seen = BTreeSet::new();
    let mut name = None;
    while !e.b.is_empty() {
        let kind = e.u16().ok_or_else(bad)?;
        let data = e.vec16().ok_or_else(bad)?;
        if kind == EXT_ECH {
            return Err("the TLS ClientHello hides the server name (Encrypted Client Hello)".to_string());
        }
        if !seen.insert(kind) {
            return Err(bad());
        }
        if kind == EXT_SERVER_NAME {
            name = Some(server_name(data)?);
        }
    }
    Ok(name)
}

fn server_name(data: &[u8]) -> Result<String, String> {
    let bad = || MALFORMED.to_string();
    let mut c = Cur { b: data };
    let list = c.vec16().ok_or_else(bad)?;
    if !c.b.is_empty() {
        return Err(bad());
    }
    let mut l = Cur { b: list };
    let mut host = None;
    while !l.b.is_empty() {
        let kind = l.u8().ok_or_else(bad)?;
        let name = l.vec16().ok_or_else(bad)?;
        if kind == 0 && host.replace(name).is_some() {
            return Err(bad());
        }
    }
    let name = host.ok_or_else(bad)?;
    let text = std::str::from_utf8(name).map_err(|_| bad())?;
    if text.is_empty() || text.len() > super::socks::MAX_DOMAIN || !text.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '.' | '_')) {
        return Err("the TLS ClientHello names a server in a form no server name has".to_string());
    }
    Ok(text.to_string())
}

/// What the first bytes say about an HTTP request: a method and a space begin one, bytes that cannot become that do not,
/// and a start that still can (`GE`) waits for more.
#[derive(PartialEq)]
enum Http {
    Yes,
    No,
    Maybe,
}

fn http_state(b: &[u8]) -> Http {
    let mut maybe = false;
    for method in METHODS {
        let mut start = method.to_vec();
        start.push(b' ');
        if b.starts_with(&start) {
            return Http::Yes;
        }
        maybe |= start.starts_with(b);
    }
    if maybe {
        Http::Maybe
    } else {
        Http::No
    }
}

/// Whether the bytes begin an HTTP request. Reads until that can be told.
fn starts_like_http<R: Read>(rd: &mut R, buf: &mut Vec<u8>) -> Result<bool, String> {
    fill(rd, buf, |b| http_state(b) != Http::Maybe)?;
    Ok(http_state(buf) == Http::Yes)
}

fn http<R: Read>(rd: &mut R, buf: &mut Vec<u8>, want: &str) -> Result<(), String> {
    if !fill(rd, buf, |b| head_end(b).is_some())? {
        return Err("the first HTTP request was cut short".to_string());
    }
    let end = head_end(buf).unwrap_or(buf.len());
    let host = http_host(&buf[..end])?;
    if normalize_host(&host).as_deref() == Ok(want) {
        Ok(())
    } else {
        Err(format!("the Host header names {host}, not the server that was asked for"))
    }
}

/// Where the head of an HTTP request ends (just after the empty line).
fn head_end(b: &[u8]) -> Option<usize> {
    b.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
}

/// The one `Host` header of a request head, without its port. Two, none or a broken one is an error.
fn http_host(head: &[u8]) -> Result<String, String> {
    let mut found: Option<&[u8]> = None;
    for line in head.split(|c| *c == b'\n').skip(1) {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let Some(colon) = line.iter().position(|c| *c == b':') else { continue };
        if line[..colon].eq_ignore_ascii_case(b"host") && found.replace(line[colon + 1..].trim_ascii()).is_some() {
            return Err("the first HTTP request has two Host headers".to_string());
        }
    }
    let value = found.ok_or_else(|| "the first HTTP request has no Host header".to_string())?;
    let text = std::str::from_utf8(value).map_err(|_| "the Host header is not text".to_string())?;
    Ok(strip_port(text).to_string())
}

fn strip_port(host: &str) -> &str {
    if host.starts_with('[') {
        return host.find(']').map_or(host, |i| &host[..=i]);
    }
    match host.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::wire::Memory;
    use super::*;
    use proptest::prelude::*;
    use std::io::{self, Write};

    const LIMIT: Duration = Duration::from_secs(30);

    fn with_len(prefix: &[u8], body: &[u8], width: usize) -> Vec<u8> {
        let mut v = prefix.to_vec();
        v.extend_from_slice(&body.len().to_be_bytes()[std::mem::size_of::<usize>() - width..]);
        v.extend_from_slice(body);
        v
    }

    /// A TLS record with a ClientHello that names `sni` (none: no server_name extension) and, when `ech`, carries an
    /// Encrypted Client Hello extension.
    pub(in crate::broker) fn client_hello(sni: Option<&str>, ech: bool) -> Vec<u8> {
        let mut exts = Vec::new();
        if let Some(name) = sni {
            let entry = with_len(&[0], name.as_bytes(), 2);
            let list = with_len(&[], &entry, 2);
            exts.extend(with_len(&[0, 0], &list, 2));
        }
        exts.extend(with_len(&[0, 43], &[2, 3, 4], 2));
        if ech {
            exts.extend(with_len(&[0xfe, 0x0d], &[0, 1, 2, 3], 2));
        }
        let mut body = vec![3, 3];
        body.extend([0u8; 32]);
        body.push(0);
        body.extend([0, 2, 0x13, 0x01, 1, 0]);
        body.extend(with_len(&[], &exts, 2));
        let hs = with_len(&[1], &body, 3);
        with_len(&[0x16, 3, 1], &hs, 2)
    }

    fn check(input: &[u8], host: &str, port: u16) -> Result<Vec<u8>, String> {
        first_bytes(&mut Memory::new(input), host, port, LIMIT)
    }

    // spec: SEC-074
    #[test]
    fn sec_074_a_client_hello_that_names_the_host_passes_on_any_port_and_is_kept_whole() {
        let hello = client_hello(Some("DAV.Example.com"), false);
        for port in [443, 8443] {
            assert_eq!(check(&hello, "dav.example.com", port), Ok(hello.clone()), "port {port}");
        }
        let mut more = hello.clone();
        more.extend_from_slice(b"more bytes that came with it");
        assert_eq!(check(&more, "dav.example.com", 443), Ok(more.clone()), "what was read ahead is forwarded too");
    }

    // spec: SEC-074
    #[test]
    fn sec_074_another_name_no_name_or_an_encrypted_client_hello_refuses_the_connection() {
        let other = check(&client_hello(Some("evil.example"), false), "dav.example.com", 443).unwrap_err();
        assert!(other.contains("evil.example"), "{other}");
        assert!(check(&client_hello(None, false), "dav.example.com", 443).unwrap_err().contains("no SNI"));
        assert!(check(&client_hello(Some("dav.example.com"), true), "dav.example.com", 443).unwrap_err().contains("Encrypted Client Hello"));
        assert!(check(&client_hello(Some("dav.example.com"), true), "dav.example.com", 8443).is_err());
    }

    // spec: SEC-074
    #[test]
    fn sec_074_an_address_has_no_name_to_send_but_a_name_that_is_not_it_still_refuses() {
        assert!(check(&client_hello(None, false), "10.0.0.5", 8443).is_ok());
        assert!(check(&client_hello(Some("other.example"), false), "10.0.0.5", 8443).is_err());
    }

    // spec: SEC-074
    #[test]
    fn sec_074_on_port_443_a_start_that_is_not_a_client_hello_is_refused_elsewhere_it_passes() {
        assert!(check(b"GET / HTTP/1.1\r\nHost: dav.example.com\r\n\r\n", "dav.example.com", 443).is_err());
        assert!(check(b"SSH-2.0-OpenSSH_9.9\r\n", "git.example.org", 443).is_err());
        assert_eq!(check(b"SSH-2.0-OpenSSH_9.9\r\n", "git.example.org", 22), Ok(b"SSH-2.0-OpenSSH_9.9\r\n".to_vec()));
        assert!(check(b"", "git.example.org", 22).is_err(), "silence is not let through");
        assert_eq!(check(b"ping", "git.example.org", 22), Ok(b"ping".to_vec()), "a short start that cannot be a request is not waited on");
    }

    // spec: SEC-074
    #[test]
    fn sec_074_a_plain_request_must_have_one_host_header_that_names_the_host() {
        let ok = b"GET /x HTTP/1.1\r\nUser-Agent: a\r\nhost: Localhost:8080\r\n\r\n";
        assert_eq!(check(ok, "localhost", 8080), Ok(ok.to_vec()));
        assert!(check(b"GET / HTTP/1.1\r\nHost: [::1]:80\r\n\r\n", "[::1]", 80).is_ok());
        assert!(check(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", "127.0.0.1", 80).is_ok());
        for bad in [&b"GET / HTTP/1.1\r\nHost: evil.example\r\n\r\n"[..], b"GET / HTTP/1.1\r\nAccept: */*\r\n\r\n", b"GET / HTTP/1.1\r\nHost: localhost\r\nHost: evil.example\r\n\r\n", b"GET / HTTP/1.1\r\nHost: localhost\r\n"] {
            assert!(check(bad, "localhost", 80).is_err(), "{}", String::from_utf8_lossy(bad));
        }
    }

    // spec: SEC-074
    #[test]
    fn sec_074_a_cut_short_oversized_or_split_client_hello_is_refused() {
        let hello = client_hello(Some("dav.example.com"), false);
        assert!(check(&hello[..hello.len() - 1], "dav.example.com", 443).is_err(), "cut short");
        assert!(check(&hello[..3], "dav.example.com", 443).is_err());
        let mut big = vec![0x16, 3, 1, 0x7f, 0xff];
        big.extend(vec![0u8; 100]);
        assert!(check(&big, "dav.example.com", 443).unwrap_err().contains("16 KiB"));
        // the handshake says it is longer than its record: it spans records
        let mut split = hello.clone();
        split[8] = split[8].wrapping_add(1);
        assert!(check(&split, "dav.example.com", 443).is_err());
        let endless = [b"GET / HTTP/1.1\r\n".to_vec(), vec![b'a'; MAX_FIRST]].concat();
        assert!(check(&endless, "localhost", 80).unwrap_err().contains("16 KiB"));
    }

    /// Gives one byte per read, as a slow peer does.
    struct Dribble(Memory);

    impl Read for Dribble {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = buf.len().min(1);
            self.0.read(&mut buf[..n])
        }
    }

    impl Write for Dribble {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Wire for Dribble {
        fn set_read_timeout(&mut self, _t: Option<Duration>) -> io::Result<()> {
            Ok(())
        }
    }

    // spec: SEC-074
    #[test]
    fn sec_074_bytes_that_arrive_one_at_a_time_are_judged_the_same() {
        let hello = client_hello(Some("dav.example.com"), false);
        assert_eq!(first_bytes(&mut Dribble(Memory::new(&hello)), "dav.example.com", 443, LIMIT), Ok(hello));
        let request = b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n".to_vec();
        assert_eq!(first_bytes(&mut Dribble(Memory::new(&request)), "localhost", 80, LIMIT), Ok(request));
    }

    proptest! {
        #![proptest_config(crate::property_test_support::config())]

        // spec: SEC-074
        #[test]
        fn sec_074_any_first_bytes_are_judged_without_a_panic_and_a_pass_names_the_host(data in prop::collection::vec(any::<u8>(), 0..400), port in prop_oneof![Just(443u16), Just(80u16), Just(8443u16)]) {
            if let Ok(kept) = check(&data, "dav.example.com", port) {
                prop_assert_eq!(kept, data.clone());
                if data[0] == 0x16 {
                    let end = 5 + usize::from(u16::from_be_bytes([data[3], data[4]]));
                    prop_assert_eq!(hello_name(&data[5..end]).unwrap().map(|n| n.to_ascii_lowercase()), Some("dav.example.com".to_string()));
                }
            }
        }

        // spec: SEC-074
        #[test]
        fn sec_074_a_damaged_client_hello_never_panics_and_never_names_another_host(cut in 0usize..120, flips in prop::collection::vec((0usize..120, any::<u8>()), 0..4)) {
            let mut hello = client_hello(Some("dav.example.com"), false);
            for (at, to) in flips {
                if let Some(b) = hello.get_mut(at) {
                    *b = to;
                }
            }
            hello.truncate(hello.len().saturating_sub(cut));
            if let Ok(kept) = check(&hello, "dav.example.com", 8443) {
                prop_assert_eq!(kept, hello.clone());
            }
            if hello.len() > 5 {
                if let Ok(Some(name)) = hello_name(&hello[5..]) {
                    prop_assert!(!name.is_empty() && name.len() <= 253);
                }
            }
        }

        // spec: SEC-074
        #[test]
        fn sec_074_any_request_head_is_read_without_a_panic(head in prop::collection::vec(any::<u8>(), 0..300)) {
            let _ = http_host(&head);
            let _ = strip_port(&String::from_utf8_lossy(&head));
        }
    }
}
