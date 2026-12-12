//! The SOCKS5 the broker speaks (SEC-072, ADR-0065 section 5.4), strictly: no authentication, only `CONNECT`, a domain of
//! 1 to 253 bytes or an address, exact lengths, and one deadline for the whole handshake. The bytes come from a program
//! that may be compromised, so everything that is not exactly this closes the connection. The parser reads and writes a
//! [`Wire`], never a socket of its own, so tests and fuzzing need none.
//!
//! The client half ([`connect`]) is what `shale --relay` (ssh's `ProxyCommand`) speaks.

use super::wire::{Deadlined, Wire};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::Duration;

/// Reply codes of RFC 1928.
pub const SUCCEEDED: u8 = 0x00;
pub const GENERAL_FAILURE: u8 = 0x01;
pub const NOT_ALLOWED: u8 = 0x02;
pub const NETWORK_UNREACHABLE: u8 = 0x03;
pub const HOST_UNREACHABLE: u8 = 0x04;
pub const REFUSED: u8 = 0x05;
pub const TTL_EXPIRED: u8 = 0x06;
pub const COMMAND_UNSUPPORTED: u8 = 0x07;
pub const ADDRESS_TYPE_UNSUPPORTED: u8 = 0x08;

const VERSION: u8 = 5;
const NO_AUTH: u8 = 0x00;
const NO_ACCEPTABLE: u8 = 0xFF;
const CMD_CONNECT: u8 = 1;
const ATYP_V4: u8 = 1;
const ATYP_DOMAIN: u8 = 3;
const ATYP_V6: u8 = 4;
/// The longest domain name there is.
pub const MAX_DOMAIN: usize = 253;

/// What the program asked for: a host as text (a name, `1.2.3.4`, or `[::1]` for IPv6) and a port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub host: String,
    pub port: u16,
}

/// Whether `name` is something a domain of a request may be: letters, digits, `-`, `.` and `_` (not an address with a
/// colon, no space, slash or control character), 1 to 253 bytes.
fn valid_domain(name: &[u8]) -> Option<String> {
    if name.is_empty() || name.len() > MAX_DOMAIN {
        return None;
    }
    let text = std::str::from_utf8(name).ok()?;
    text.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '.' | '_')).then(|| text.to_string())
}

/// Read the greeting and the request of one connection, within `limit` in all. The answer to the greeting is written
/// here; the answer to the request is not (the caller says whether the connection was made: [`reply`]). `Err` has the
/// reason, and the failure answer has been written when the protocol has one; the caller closes the connection.
pub fn handshake<W: Wire>(stream: &mut W, limit: Duration) -> Result<Request, String> {
    greeting(stream, limit)?;
    request(stream, limit)
}

fn io_reason(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::UnexpectedEof => "the program closed the connection in the middle of the handshake".to_string(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => "the program did not finish the handshake in time".to_string(),
        _ => format!("the handshake failed: {e}"),
    }
}

fn greeting<W: Wire>(stream: &mut W, limit: Duration) -> Result<(), String> {
    let mut head = [0u8; 2];
    Deadlined::new(stream, limit).read_exact(&mut head).map_err(|e| io_reason(&e))?;
    if head[0] != VERSION {
        return Err("the program did not speak SOCKS5".to_string());
    }
    let mut methods = vec![0u8; usize::from(head[1])];
    Deadlined::new(stream, limit).read_exact(&mut methods).map_err(|e| io_reason(&e))?;
    if !methods.contains(&NO_AUTH) {
        let _ = stream.write_all(&[VERSION, NO_ACCEPTABLE]).and_then(|()| stream.flush());
        return Err("the program asked for a way to sign in that the broker does not have".to_string());
    }
    stream.write_all(&[VERSION, NO_AUTH]).and_then(|()| stream.flush()).map_err(|e| io_reason(&e))
}

fn fail<W: Write>(stream: &mut W, code: u8, why: &str) -> Result<Request, String> {
    let _ = reply(stream, code);
    Err(why.to_string())
}

fn request<W: Wire>(stream: &mut W, limit: Duration) -> Result<Request, String> {
    let mut head = [0u8; 4];
    Deadlined::new(stream, limit).read_exact(&mut head).map_err(|e| io_reason(&e))?;
    if head[0] != VERSION || head[2] != 0 {
        return fail(stream, GENERAL_FAILURE, "the request is not a SOCKS5 request");
    }
    if head[1] != CMD_CONNECT {
        return fail(stream, COMMAND_UNSUPPORTED, "the program asked for something other than a connection (BIND or UDP)");
    }
    let host = match head[3] {
        ATYP_V4 => {
            let mut a = [0u8; 4];
            Deadlined::new(stream, limit).read_exact(&mut a).map_err(|e| io_reason(&e))?;
            Ipv4Addr::from(a).to_string()
        }
        ATYP_V6 => {
            let mut a = [0u8; 16];
            Deadlined::new(stream, limit).read_exact(&mut a).map_err(|e| io_reason(&e))?;
            format!("[{}]", Ipv6Addr::from(a))
        }
        ATYP_DOMAIN => match domain(stream, limit)? {
            Some(name) => name,
            None => return fail(stream, GENERAL_FAILURE, "the server name is empty, too long or has characters a name does not have"),
        },
        _ => return fail(stream, ADDRESS_TYPE_UNSUPPORTED, "the request names its server in a way the broker does not know"),
    };
    let mut p = [0u8; 2];
    Deadlined::new(stream, limit).read_exact(&mut p).map_err(|e| io_reason(&e))?;
    let port = u16::from_be_bytes(p);
    if port == 0 {
        return fail(stream, GENERAL_FAILURE, "the request names port 0");
    }
    Ok(Request { host, port })
}

/// The domain of a request: its length byte and the name. `Ok(None)`: the name is no name (the whole name is read
/// first, so the stream is where the next field begins either way).
fn domain<W: Wire>(stream: &mut W, limit: Duration) -> Result<Option<String>, String> {
    let mut len = [0u8; 1];
    Deadlined::new(stream, limit).read_exact(&mut len).map_err(|e| io_reason(&e))?;
    let mut name = vec![0u8; usize::from(len[0])];
    Deadlined::new(stream, limit).read_exact(&mut name).map_err(|e| io_reason(&e))?;
    Ok(valid_domain(&name))
}

/// Answer a request with `code` (the bound address is always 0.0.0.0:0, the program has no use for it).
pub fn reply<W: Write>(stream: &mut W, code: u8) -> io::Result<()> {
    stream.write_all(&[VERSION, code, 0, ATYP_V4, 0, 0, 0, 0, 0, 0])?;
    stream.flush()
}

/// The client half: greet, ask for a connection to `host` and `port` by name, and read the answer. `Ok` when the broker
/// made the connection; the bytes of the program follow on the same stream.
pub fn connect<S: Read + Write>(stream: &mut S, host: &str, port: u16) -> Result<(), String> {
    if host.is_empty() || host.len() > MAX_DOMAIN {
        return Err(format!("the server name {host:?} is empty or longer than {MAX_DOMAIN} bytes"));
    }
    let say = |e: io::Error| format!("the broker could not be spoken to: {e}");
    stream.write_all(&[VERSION, 1, NO_AUTH]).map_err(say)?;
    let mut chosen = [0u8; 2];
    stream.read_exact(&mut chosen).map_err(say)?;
    if chosen != [VERSION, NO_AUTH] {
        return Err("the broker did not accept the greeting".to_string());
    }
    let mut ask = vec![VERSION, CMD_CONNECT, 0, ATYP_DOMAIN, u8::try_from(host.len()).map_err(|e| e.to_string())?];
    ask.extend_from_slice(host.as_bytes());
    ask.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&ask).and_then(|()| stream.flush()).map_err(say)?;
    let mut answer = [0u8; 10];
    stream.read_exact(&mut answer).map_err(say)?;
    match (answer[0], answer[1]) {
        (VERSION, SUCCEEDED) => Ok(()),
        (VERSION, code) => Err(format!("the broker did not make the connection ({})", code_words(code))),
        _ => Err("the broker's answer was not SOCKS5".to_string()),
    }
}

/// A reply code in words, for the relay's message. The words are those of ssh's own (`Connection refused`, `Connection timed out`, `Could not
/// resolve hostname`), which the diagnosis of a failed git run reads (`git::host::test_sync::classify`).
fn code_words(code: u8) -> &'static str {
    match code {
        GENERAL_FAILURE => "refused",
        NOT_ALLOWED => "not allowed for this program",
        NETWORK_UNREACHABLE => "could not connect to the server",
        HOST_UNREACHABLE => "could not resolve host, the server name was not found",
        REFUSED => "connection refused by the server, or the broker is busy",
        TTL_EXPIRED => "connection timed out, the server did not answer in time",
        COMMAND_UNSUPPORTED => "command not supported",
        ADDRESS_TYPE_UNSUPPORTED => "address type not supported",
        _ => "unknown reason",
    }
}

#[cfg(test)]
mod tests {
    use super::super::wire::Memory;
    use super::*;
    use proptest::prelude::*;

    const LIMIT: Duration = Duration::from_secs(30);

    fn domain_request(name: &[u8], port: u16) -> Vec<u8> {
        let mut m = vec![5, 1, 0, 5, 1, 0, 3, u8::try_from(name.len()).unwrap_or(255)];
        m.extend_from_slice(name);
        m.extend_from_slice(&port.to_be_bytes());
        m
    }

    // spec: SEC-072
    #[test]
    fn sec_072_a_connect_by_name_address_v4_and_address_v6_is_read() {
        let mut s = Memory::new(&domain_request(b"dav.example.com", 8443));
        assert_eq!(handshake(&mut s, LIMIT), Ok(Request { host: "dav.example.com".into(), port: 8443 }));
        assert_eq!(s.output, [5, 0], "only the greeting is answered; the request is the caller's to answer");

        let mut v4 = Memory::new(&[5, 1, 0, 5, 1, 0, 1, 127, 0, 0, 1, 0, 80]);
        assert_eq!(handshake(&mut v4, LIMIT), Ok(Request { host: "127.0.0.1".into(), port: 80 }));

        let mut v6 = vec![5, 1, 0, 5, 1, 0, 4];
        v6.extend_from_slice(&Ipv6Addr::LOCALHOST.octets());
        v6.extend_from_slice(&443u16.to_be_bytes());
        assert_eq!(handshake(&mut Memory::new(&v6), LIMIT), Ok(Request { host: "[::1]".into(), port: 443 }));
    }

    // spec: SEC-072
    #[test]
    fn sec_072_a_greeting_without_the_no_authentication_method_gets_ff_and_is_closed() {
        let mut s = Memory::new(&[5, 2, 1, 2]);
        assert!(handshake(&mut s, LIMIT).is_err());
        assert_eq!(s.output, [5, 0xFF]);
        let mut none = Memory::new(&[5, 0]);
        assert!(handshake(&mut none, LIMIT).is_err());
        assert_eq!(none.output, [5, 0xFF], "no method offered is no method accepted");
        let mut v4 = Memory::new(&[4, 1, 0, 80, 1, 2, 3, 4, 0]);
        assert!(handshake(&mut v4, LIMIT).is_err());
        assert!(v4.output.is_empty(), "a program that is not SOCKS5 gets nothing");
    }

    // spec: SEC-072
    #[test]
    fn sec_072_bind_and_udp_associate_get_reply_07() {
        for cmd in [2u8, 3] {
            let mut s = Memory::new(&[5, 1, 0, 5, cmd, 0, 1, 1, 2, 3, 4, 0, 80]);
            assert!(handshake(&mut s, LIMIT).is_err());
            assert_eq!(s.output[2..4], [5, COMMAND_UNSUPPORTED], "command {cmd}");
        }
    }

    // spec: SEC-072
    #[test]
    fn sec_072_a_name_of_254_bytes_or_with_bad_characters_or_none_is_refused_and_253_passes() {
        let long = vec![b'a'; 254];
        assert!(handshake(&mut Memory::new(&domain_request(&long, 80)), LIMIT).is_err());
        let ok = [vec![b'a'; 63], vec![b'.'], vec![b'b'; 63], vec![b'.'], vec![b'c'; 63], vec![b'.'], vec![b'd'; 61]].concat();
        assert_eq!(ok.len(), 253);
        assert!(handshake(&mut Memory::new(&domain_request(&ok, 80)), LIMIT).is_ok());
        for bad in [&b""[..], b"a b.example", b"a/b.example", b"[::1]", b"::1", b"a\r\nb", b"a\0b", b"a@b", b"\xff\xfe"] {
            let mut s = Memory::new(&domain_request(bad, 80));
            assert!(handshake(&mut s, LIMIT).is_err(), "{bad:?}");
            assert_eq!(s.output[2..4], [5, GENERAL_FAILURE], "{bad:?}");
        }
    }

    // spec: SEC-072
    #[test]
    fn sec_072_an_unknown_address_type_a_reserved_byte_or_port_zero_is_refused() {
        let mut atyp = Memory::new(&[5, 1, 0, 5, 1, 0, 9, 1, 2]);
        assert!(handshake(&mut atyp, LIMIT).is_err());
        assert_eq!(atyp.output[2..4], [5, ADDRESS_TYPE_UNSUPPORTED]);
        assert!(handshake(&mut Memory::new(&[5, 1, 0, 5, 1, 7, 1, 1, 2, 3, 4, 0, 80]), LIMIT).is_err());
        assert!(handshake(&mut Memory::new(&[5, 1, 0, 5, 1, 0, 1, 1, 2, 3, 4, 0, 0]), LIMIT).is_err(), "port 0");
        assert!(handshake(&mut Memory::new(&[5, 1, 0, 5, 1, 0, 1, 1, 2, 3]), LIMIT).is_err(), "cut short");
    }

    // spec: SEC-072
    #[test]
    fn sec_072_the_client_half_speaks_what_the_server_half_reads() {
        // the client's bytes, read by the server half
        struct Pipe(Memory);
        impl Read for Pipe {
            fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
                self.0.read(b)
            }
        }
        impl Write for Pipe {
            fn write(&mut self, b: &[u8]) -> io::Result<usize> {
                self.0.output.write(b)
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut c = Pipe(Memory::new(&[5, 0, 5, 0, 0, 1, 0, 0, 0, 0, 0, 0]));
        assert_eq!(connect(&mut c, "git.example.org", 22), Ok(()));
        let sent = c.0.output.clone();
        assert_eq!(handshake(&mut Memory::new(&sent), LIMIT), Ok(Request { host: "git.example.org".into(), port: 22 }));
        let mut refused = Pipe(Memory::new(&[5, 0, 5, 2, 0, 1, 0, 0, 0, 0, 0, 0]));
        assert!(connect(&mut refused, "x.example", 1).unwrap_err().contains("not allowed"));
        assert!(connect(&mut Pipe(Memory::new(&[])), &"a".repeat(254), 1).is_err(), "the client does not send a name the broker refuses");
    }

    fn request_bytes() -> impl Strategy<Value = (Vec<u8>, Vec<u8>)> {
        let methods = prop::collection::vec(any::<u8>(), 0..4);
        let rest = prop::collection::vec(any::<u8>(), 0..40);
        (methods, rest)
    }

    proptest! {
        #![proptest_config(crate::property_test_support::config())]

        // spec: SEC-072
        #[test]
        fn sec_072_any_bytes_never_panic_and_a_connect_comes_only_from_a_well_formed_request(data in prop::collection::vec(any::<u8>(), 0..300)) {
            let mut s = Memory::new(&data);
            if let Ok(r) = handshake(&mut s, LIMIT) {
                prop_assert!(data.len() >= 2 && data[0] == 5);
                let n = usize::from(data[1]);
                prop_assert!(data[2..2 + n].contains(&0));
                let q = &data[2 + n..];
                prop_assert!(q[0] == 5 && q[1] == 1 && q[2] == 0);
                prop_assert!(r.port != 0);
                prop_assert!(!r.host.is_empty() && r.host.len() <= MAX_DOMAIN + 2);
            }
        }

        // spec: SEC-072
        #[test]
        fn sec_072_a_structured_request_is_a_connect_exactly_when_it_is_well_formed((methods, rest) in request_bytes(), cmd in 0u8..6, atyp in 0u8..6, rsv in 0u8..2, len in prop_oneof![0usize..20, 240usize..260]) {
            let mut data = vec![5, u8::try_from(methods.len()).unwrap(), ];
            data.extend_from_slice(&methods);
            data.extend_from_slice(&[5, cmd, rsv, atyp]);
            let name: Vec<u8> = (0..len).map(|i| b"abc-._9 "[usize::from(rest.get(i % rest.len().max(1)).copied().unwrap_or(0)) % 8]).collect();
            match atyp {
                1 => data.extend_from_slice(&[10, 0, 0, 1]),
                4 => data.extend_from_slice(&[0x20, 1, 0xd, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]),
                3 => {
                    data.push(u8::try_from(name.len().min(255)).unwrap());
                    data.extend_from_slice(&name[..name.len().min(255)]);
                }
                _ => {}
            }
            data.extend_from_slice(&[1, 187]);
            let got = handshake(&mut Memory::new(&data), LIMIT);
            let name_ok = atyp != 3 || (!name.is_empty() && name.len() <= MAX_DOMAIN && valid_domain(&name).is_some());
            let well = methods.contains(&0) && cmd == 1 && rsv == 0 && matches!(atyp, 1 | 3 | 4) && name_ok;
            prop_assert_eq!(got.is_ok(), well);
        }
    }

    // spec: SEC-072
    #[test]
    fn sec_072_a_peer_that_goes_quiet_is_given_up_on_after_the_handshake_time() {
        use std::os::unix::net::UnixStream;
        let (mut server_end, _quiet) = UnixStream::pair().unwrap();
        let why = handshake(&mut server_end, Duration::from_millis(50)).unwrap_err();
        assert!(why.contains("in time"), "{why}");
    }
}
