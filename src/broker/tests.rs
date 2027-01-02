//! The broker end to end (SEC-071 to SEC-077): a real endpoint in a folder of the test, a `TcpListener` on this computer as
//! the server, and a `UnixStream` as the program. No test asserts on elapsed time: they wait for a condition with a long
//! deadline, and the limits that end a connection are small numbers the test sets.
#![cfg(test)]

use super::session::{Emit, Limits, Resolver, Settings};
use super::sni::tests::client_hello;
use super::*;
use crate::connlog::{self, Entry, Verdict};
use crate::netlimits;
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

/// A hang guard, never a budget: nothing in these tests takes anywhere near it.
const HANG: Duration = test_dir::HANG_GUARD;

fn loopback() -> Resolver {
    Arc::new(|_, _| vec![IpAddr::V4(Ipv4Addr::LOCALHOST)])
}

/// The lines go the way they do in the app: as a `log <json>` line through `forward_log`, into the place of the test (a
/// session runs on another thread than the test, so it takes the place along).
fn emit_to_test_log() -> Emit {
    let place = connlog::testing::current();
    Arc::new(move |line: &LogLine| {
        let _place = place.as_deref().map(connlog::testing::scoped);
        forward_log(&format!("log {}", serde_json::to_string(line).unwrap()));
    })
}

fn settings(resolve: Resolver) -> Settings {
    Settings { limits: Limits { connect: HANG, idle: netlimits::IDLE_TIMEOUT, handshake: HANG, max_connections: netlimits::MAX_CONNECTIONS }, resolve, enforce: false, emit: emit_to_test_log() }
}

fn spec(dir: &Path, grant: Grant) -> BrokerSpec {
    // on Windows the endpoint lets in the processes of a job: the test's own
    #[cfg(windows)]
    let job = Some(super::peer::own_test_job().to_string());
    #[cfg(unix)]
    let job = None;
    BrokerSpec { dir: dir.to_path_buf(), who: "curl".into(), grant: GrantSpec::from(&grant), proxy: None, budget: netlimits::RUN_BUDGET, job }
}

fn start(spec: &BrokerSpec, settings: Settings) -> Endpoint {
    let mut e = Endpoint::bind(spec, settings).expect("the endpoint is made");
    e.start_accepting().expect("the endpoint accepts");
    e.set_peer(std::process::id());
    e
}

/// A server on this computer: its port, and a thread that takes one connection and returns all it was sent.
fn sink() -> (u16, JoinHandle<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let thread = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        s.set_read_timeout(Some(HANG)).unwrap();
        let mut all = Vec::new();
        let _ = s.read_to_end(&mut all);
        all
    });
    (port, thread)
}

/// The program's side of the greeting.
fn greet(path: &Path) -> UnixStream {
    let mut s = UnixStream::connect(path).unwrap();
    s.set_read_timeout(Some(HANG)).unwrap();
    s.write_all(&[5, 1, 0]).unwrap();
    let mut chosen = [0u8; 2];
    s.read_exact(&mut chosen).unwrap();
    assert_eq!(chosen, [5, 0]);
    s
}

/// Send a request (`cmd`, the address with its type byte, the port) and return the reply code.
fn ask(s: &mut UnixStream, cmd: u8, addr: &[u8], port: u16) -> u8 {
    let mut m = vec![5, cmd, 0];
    m.extend_from_slice(addr);
    m.extend_from_slice(&port.to_be_bytes());
    s.write_all(&m).unwrap();
    let mut r = [0u8; 10];
    s.read_exact(&mut r).unwrap();
    assert_eq!(r[0], 5);
    r[1]
}

fn domain(host: &str) -> Vec<u8> {
    let mut a = vec![3, u8::try_from(host.len()).unwrap()];
    a.extend_from_slice(host.as_bytes());
    a
}

/// Connect to `host:port` through the endpoint: the open stream and the reply code.
fn open(path: &Path, host: &str, port: u16) -> (UnixStream, u8) {
    let mut s = greet(path);
    let code = ask(&mut s, 1, &domain(host), port);
    (s, code)
}

/// The log's lines, once there are `n` of them (a line is written when a connection has ended).
fn lines(n: usize) -> Vec<Entry> {
    let mut got = connlog::read();
    let end = std::time::Instant::now() + HANG;
    while std::time::Instant::now() < end {
        if got.len() >= n {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        got = connlog::read();
    }
    assert!(got.len() >= n, "the log has {} lines, wanted {n}: {got:?}", got.len());
    got
}

/// `open` for a peer line that the broker may not have read yet: tries again until the connection is let in.
fn open_when_ready(path: &Path, host: &str, port: u16) -> (UnixStream, u8) {
    let end = std::time::Instant::now() + HANG;
    while std::time::Instant::now() < end {
        let mut s = UnixStream::connect(path).unwrap();
        s.set_read_timeout(Some(HANG)).unwrap();
        let mut chosen = [0u8; 2];
        if s.write_all(&[5, 1, 0]).is_ok() && s.read_exact(&mut chosen).is_ok() {
            let code = ask(&mut s, 1, &domain(host), port);
            return (s, code);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the endpoint never let the program in");
}

fn is_closed(s: &mut UnixStream) -> bool {
    let mut b = [0u8; 1];
    matches!(s.read(&mut b), Ok(0) | Err(_))
}

struct Fixture {
    dir: test_dir::TestDir,
    /// the folder the endpoints of the test go in: the test's own when its path is short enough for a socket, else a
    /// private one below `/tmp` (a long `TMPDIR`, #1248), removed with the fixture
    ep: PathBuf,
    _log: connlog::testing::Scoped,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if !self.ep.starts_with(&*self.dir) {
            let _ = std::fs::remove_dir_all(&self.ep);
        }
    }
}

fn fixture(tag: &str) -> Fixture {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = test_dir::TestDir::new(tag);
    let log = connlog::testing::scoped(&dir.join("connections.log"));
    let ep = if dir.as_os_str().len() <= super::max_dir_bytes() {
        dir.to_path_buf()
    } else {
        // Windows has no `/tmp`: its temporary folder is the short place there
        let short = if cfg!(windows) { std::env::temp_dir() } else { PathBuf::from("/tmp") };
        let root = crate::fsutil::private_temp_root_in(&short, "shale-broker-test").unwrap();
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let ep = root.join(format!("{}-{nanos:x}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        crate::fsutil::create_private_dir_new(&ep).unwrap();
        ep
    };
    Fixture { dir, ep, _log: log }
}

// spec: SEC-071, SEC-077
#[test]
fn sec_071_a_granted_server_is_reached_through_the_endpoint_and_the_connection_is_logged() {
    let f = fixture("broker-allowed");
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let echo = std::thread::spawn(move || {
        let (mut s, _) = server.accept().unwrap();
        s.set_read_timeout(Some(HANG)).unwrap();
        let mut ping = [0u8; 4];
        s.read_exact(&mut ping).unwrap();
        assert_eq!(&ping, b"ping");
        s.write_all(b"pong!").unwrap();
        let mut rest = Vec::new();
        let _ = s.read_to_end(&mut rest);
    });
    let endpoint = start(&spec(&f.ep, Grant::new().own("127.0.0.1", &[port])), settings(loopback()));
    let (mut s, code) = open(endpoint.path(), "127.0.0.1", port);
    assert_eq!(code, socks::SUCCEEDED);
    s.write_all(b"ping").unwrap();
    let mut pong = [0u8; 5];
    s.read_exact(&mut pong).unwrap();
    assert_eq!(&pong, b"pong!");
    s.shutdown(std::net::Shutdown::Write).unwrap();
    assert!(is_closed(&mut s), "the server ends when the program has");
    echo.join().unwrap();
    let log = lines(1);
    assert_eq!((log[0].who.as_str(), log[0].host.as_str(), log[0].port), ("curl", "127.0.0.1", port));
    assert_eq!((log[0].verdict.clone(), log[0].sent, log[0].received), (Verdict::Allowed, 4, 5));
}

// spec: SEC-072, SEC-077
#[test]
fn sec_072_bind_and_udp_associate_are_refused_with_07_and_logged() {
    let f = fixture("broker-cmd");
    let endpoint = start(&spec(&f.ep, Grant::new().own("127.0.0.1", &[80])), settings(loopback()));
    for cmd in [2u8, 3] {
        let mut s = greet(endpoint.path());
        assert_eq!(ask(&mut s, cmd, &[1, 127, 0, 0, 1], 80), socks::COMMAND_UNSUPPORTED);
        assert!(is_closed(&mut s));
    }
    let log = lines(2);
    assert!(log.iter().all(|l| matches!(&l.verdict, Verdict::Refused(w) if w.contains("BIND or UDP"))), "{log:?}");
}

// spec: SEC-071, SEC-077
#[test]
fn sec_071_a_name_that_is_not_on_the_grant_or_a_port_that_is_not_granted_is_refused_with_02() {
    let f = fixture("broker-grant");
    let endpoint = start(&spec(&f.ep, Grant::new().own("dav.example", &[8443])), settings(loopback()));
    assert_eq!(open(endpoint.path(), "other.example", 8443).1, socks::NOT_ALLOWED);
    assert_eq!(open(endpoint.path(), "dav.example", 22).1, socks::NOT_ALLOWED);
    let log = lines(2);
    assert!(log.iter().any(|l| l.host == "other.example" && matches!(&l.verdict, Verdict::Refused(w) if w.contains("may not connect"))), "{log:?}");
    assert!(log.iter().any(|l| l.host == "dav.example" && l.port == 22), "{log:?}");
}

// spec: SEC-073, SEC-077
#[test]
fn sec_073_a_host_that_looks_like_a_number_and_a_literal_that_is_not_granted_are_refused() {
    let f = fixture("broker-number");
    let endpoint = start(&spec(&f.ep, Grant::new().own("127.0.0.1", &[80])), settings(loopback()));
    for odd in ["2130706433", "0x7f.1", "127.1"] {
        assert_eq!(open(endpoint.path(), odd, 80).1, socks::NOT_ALLOWED, "{odd}");
    }
    let mut s = greet(endpoint.path());
    assert_eq!(ask(&mut s, 1, &[1, 127, 0, 0, 2], 80), socks::NOT_ALLOWED, "another address");
    let mut s = greet(endpoint.path());
    assert_eq!(ask(&mut s, 1, &domain("localhost"), 80), socks::NOT_ALLOWED, "a name is not the literal entry");
    assert_eq!(lines(5).len(), 5);
}

// spec: SEC-073
#[test]
fn sec_073_a_stranger_name_that_resolves_inside_is_refused_and_an_own_server_is_resolved_once() {
    let f = fixture("broker-stranger");
    let (port, got) = sink();
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let resolve: Resolver = Arc::new(move |_, _| {
        counted.fetch_add(1, Ordering::Relaxed);
        vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]
    });
    let mut strict = settings(resolve);
    strict.enforce = true;
    let grant = Grant::new().own("dav.example", &[port]).extra("stranger.example", &[port]);
    let endpoint = start(&spec(&f.ep, grant), strict);
    let (_, code) = open(endpoint.path(), "stranger.example", port);
    assert_eq!(code, socks::NOT_ALLOWED, "a stranger's name that leads inside");
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    let (mut s, code) = open(endpoint.path(), "dav.example", port);
    assert_eq!(code, socks::SUCCEEDED, "the account's own server may be inside");
    assert_eq!(calls.load(Ordering::Relaxed), 2, "one lookup for each connection, none after the check");
    s.write_all(b"hello").unwrap();
    s.shutdown(std::net::Shutdown::Write).unwrap();
    assert_eq!(got.join().unwrap(), b"hello");
    let log = lines(2);
    assert!(log.iter().any(|l| l.host == "stranger.example" && matches!(&l.verdict, Verdict::Refused(w) if w.contains("not on the internet"))), "{log:?}");
}

// spec: SEC-073
#[test]
fn sec_073_a_name_that_does_not_resolve_is_answered_host_unreachable() {
    let f = fixture("broker-unresolved");
    let nothing: Resolver = Arc::new(|_, _| Vec::new());
    let endpoint = start(&spec(&f.ep, Grant::new().own("gone.example", &[80])), settings(nothing));
    assert_eq!(open(endpoint.path(), "gone.example", 80).1, socks::HOST_UNREACHABLE);
    let _ = lines(1);
}

// spec: SEC-072, SEC-077
#[test]
fn sec_072_the_ninth_parallel_connection_is_answered_05_and_logged() {
    let f = fixture("broker-ninth");
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let endpoint = start(&spec(&f.ep, Grant::new().own("127.0.0.1", &[port])), settings(loopback()));
    let held: Vec<UnixStream> = (0..netlimits::MAX_CONNECTIONS)
        .map(|_| {
            let (s, code) = open(endpoint.path(), "127.0.0.1", port);
            assert_eq!(code, socks::SUCCEEDED);
            s
        })
        .collect();
    let mut ninth = UnixStream::connect(endpoint.path()).unwrap();
    ninth.set_read_timeout(Some(HANG)).unwrap();
    let mut reply = [0u8; 10];
    ninth.read_exact(&mut reply).unwrap();
    assert_eq!(reply[..2], [5, socks::REFUSED]);
    assert!(is_closed(&mut ninth));
    let log = lines(1);
    assert!(log.iter().any(|l| matches!(&l.verdict, Verdict::Refused(w) if w.contains("too many connections"))), "{log:?}");
    drop(held);
}

/// A child process that does nothing, ended when dropped.
struct Sleeper(std::process::Child);

impl Drop for Sleeper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// spec: SEC-072, SEC-077
#[test]
fn sec_072_a_peer_that_is_not_the_sandbox_is_closed_and_logged() {
    let f = fixture("broker-peer");
    // a process that is not the sandbox's (Windows has no `sleep`: `ping` of this computer waits a second between its echoes)
    let mut sleeper = if cfg!(windows) { std::process::Command::new("ping") } else { std::process::Command::new("sleep") };
    if cfg!(windows) {
        sleeper.args(["-n", "600", "127.0.0.1"]).stdout(std::process::Stdio::null());
    } else {
        sleeper.arg("600");
    }
    let other = Sleeper(sleeper.spawn().unwrap());
    let mut spec = spec(&f.ep, Grant::new().own("127.0.0.1", &[80]));
    // on Windows the test process is in the job of `spec`, whoever the sandbox is: here the run has a job of its own, which it is not in
    spec.job = spec.job.map(|own| format!("{own}-other"));
    let mut endpoint = Endpoint::bind(&spec, settings(loopback())).unwrap();
    endpoint.start_accepting().unwrap();
    for n in 1..=2 {
        // no peer line yet, then one that names another process: both are refused
        let mut s = UnixStream::connect(endpoint.path()).unwrap();
        s.set_read_timeout(Some(HANG)).unwrap();
        assert!(is_closed(&mut s), "nothing is answered to a process that is not the sandbox's");
        assert_eq!(lines(n)[0].verdict, Verdict::Refused("not the sandbox's process".into()));
        endpoint.set_peer(other.0.id());
    }
}

// spec: SEC-074, SEC-077
#[test]
fn sec_074_a_tls_start_that_names_the_host_goes_through_and_any_other_start_is_refused() {
    let f = fixture("broker-sni");
    let (port, got) = sink();
    let endpoint = start(&spec(&f.ep, Grant::new().own("dav.example", &[port])), settings(loopback()));
    let hello = client_hello(Some("DAV.example"), false);
    let (mut s, code) = open(endpoint.path(), "dav.example", port);
    assert_eq!(code, socks::SUCCEEDED);
    s.write_all(&hello).unwrap();
    s.shutdown(std::net::Shutdown::Write).unwrap();
    assert_eq!(got.join().unwrap(), hello, "the bytes that were read ahead reach the server whole");
    assert_eq!(lines(1)[0].verdict, Verdict::Allowed);
    drop(s);

    for (n, (what, bytes)) in [("another name", client_hello(Some("evil.example"), false)), ("no name", client_hello(None, false)), ("an ECH", client_hello(Some("dav.example"), true))].into_iter().enumerate() {
        let (port, got) = sink();
        let endpoint = start(&spec(&f.ep, Grant::new().own("dav.example", &[port])), settings(loopback()));
        let (mut s, code) = open(endpoint.path(), "dav.example", port);
        assert_eq!(code, socks::SUCCEEDED);
        s.write_all(&bytes).unwrap();
        assert!(is_closed(&mut s), "{what}");
        assert!(got.join().unwrap().is_empty(), "{what}: nothing reaches the server");
        let log = lines(n + 2);
        assert!(log.iter().any(|l| matches!(&l.verdict, Verdict::Refused(w) if w.contains("ClientHello"))), "{what}: {log:?}");
        drop(endpoint);
    }
}

// spec: SEC-074
#[test]
fn sec_074_a_plain_request_must_carry_the_granted_host() {
    let f = fixture("broker-host");
    let (port, got) = sink();
    let endpoint = start(&spec(&f.ep, Grant::new().own("localhost", &[port])), settings(loopback()));
    let good = format!("GET /x HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n");
    let (mut s, code) = open(endpoint.path(), "localhost", port);
    assert_eq!(code, socks::SUCCEEDED);
    s.write_all(good.as_bytes()).unwrap();
    s.shutdown(std::net::Shutdown::Write).unwrap();
    assert_eq!(got.join().unwrap(), good.as_bytes());

    let (port, got) = sink();
    let endpoint = start(&spec(&f.ep, Grant::new().own("localhost", &[port])), settings(loopback()));
    let (mut s, code) = open(endpoint.path(), "localhost", port);
    assert_eq!(code, socks::SUCCEEDED);
    s.write_all(b"GET /x HTTP/1.1\r\nHost: evil.example\r\n\r\n").unwrap();
    assert!(is_closed(&mut s));
    assert!(got.join().unwrap().is_empty());
    let log = lines(2);
    assert!(log.iter().any(|l| matches!(&l.verdict, Verdict::Refused(w) if w.contains("Host header"))), "{log:?}");
    drop(endpoint);
}

// spec: SEC-072, SEC-077
#[test]
fn sec_072_a_connection_with_nothing_moving_is_closed_after_the_idle_time() {
    let f = fixture("broker-idle");
    let (port, got) = sink();
    let mut small = settings(loopback());
    // the time is what is under test: long enough that no load of the machine cuts the connection before "ping" has moved (DEV-130)
    small.limits.idle = Duration::from_secs(3);
    let endpoint = start(&spec(&f.ep, Grant::new().own("127.0.0.1", &[port])), small);
    let (mut s, _) = open(endpoint.path(), "127.0.0.1", port);
    s.write_all(b"ping").unwrap();
    assert!(is_closed(&mut s), "the idle limit closes it");
    assert_eq!(got.join().unwrap(), b"ping");
    let log = lines(1);
    assert!(matches!(&log[0].verdict, Verdict::Closed(w) if w.contains("idle")), "{log:?}");
    assert_eq!(log[0].sent, 4);
}

// spec: SEC-072, SEC-077
#[test]
fn sec_072_the_byte_budget_of_the_run_ends_a_connection() {
    let f = fixture("broker-budget");
    let (port, got) = sink();
    let mut small = spec(&f.ep, Grant::new().own("127.0.0.1", &[port]));
    small.budget = 10;
    let endpoint = start(&small, settings(loopback()));
    let (mut s, _) = open(endpoint.path(), "127.0.0.1", port);
    s.write_all(&[b'x'; 20]).unwrap();
    assert!(is_closed(&mut s));
    assert!(got.join().unwrap().is_empty(), "the bytes over the budget are not sent");
    let log = lines(1);
    assert!(matches!(&log[0].verdict, Verdict::Closed(w) if w.contains("budget")), "{log:?}");
}

// spec: SEC-072
#[test]
fn sec_072_the_folder_is_private_holds_the_one_socket_and_goes_with_the_endpoint() {
    let f = fixture("broker-folder");
    let endpoint = start(&spec(&f.ep, Grant::new()), settings(loopback()));
    let path = endpoint.path().to_path_buf();
    let folder = path.parent().unwrap().to_path_buf();
    assert_eq!(path.file_name().unwrap(), "broker.sock");
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&folder).unwrap().permissions()) & 0o777, 0o700);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    drop(endpoint);
    assert!(!folder.exists(), "the folder and the socket are removed");
}

// spec: SEC-072
#[test]
fn sec_072_a_socket_path_that_is_too_long_is_an_error_and_no_folder_is_made() {
    let f = fixture("broker-long");
    let long = f.dir.join("x".repeat(120));
    std::fs::create_dir(&long).unwrap();
    let why = Endpoint::bind(&spec(&long, Grant::new()), settings(loopback())).err().expect("too long");
    assert!(why.contains("bytes long"), "{why}");
    assert_eq!(std::fs::read_dir(&long).unwrap().count(), 0, "nothing was made");
    assert!(Endpoint::bind(&spec(Path::new("relative"), Grant::new()), settings(loopback())).is_err());
}

// spec: SEC-072
#[test]
fn sec_072_the_end_of_standard_input_ends_the_endpoint_and_its_connections() {
    let f = fixture("broker-stdin");
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let (mut parent_in, broker_in) = UnixStream::pair().unwrap();
    let (broker_out, parent_out) = UnixStream::pair().unwrap();
    let settings = settings(loopback());
    let other_pid = 1;
    let broker = std::thread::spawn(move || {
        let mut out = broker_out;
        serve(BufReader::new(broker_in), &mut out, settings)
    });
    write_spec(&mut parent_in, &spec(&f.ep, Grant::new().own("127.0.0.1", &[port]))).unwrap();
    let path = read_ready(parent_out, HANG).unwrap();
    write_peer(&mut parent_in, other_pid).unwrap();
    write_peer(&mut parent_in, std::process::id()).unwrap();
    let (mut s, code) = open_when_ready(&path, "127.0.0.1", port);
    assert_eq!(code, socks::SUCCEEDED);
    assert!(path.exists());
    parent_in.shutdown(std::net::Shutdown::Both).unwrap();
    assert_eq!(broker.join().unwrap(), Ok(()));
    assert!(is_closed(&mut s), "the connection ended with the broker");
    assert!(!path.exists() && !path.parent().unwrap().exists(), "the endpoint is gone");
}

// spec: SEC-072
#[test]
fn sec_072_a_broker_that_cannot_start_says_error_and_a_bad_peer_line_is_refused() {
    let (mut parent_in, broker_in) = UnixStream::pair().unwrap();
    let (broker_out, parent_out) = UnixStream::pair().unwrap();
    parent_in.write_all(b"not json\n").unwrap();
    let mut out = broker_out;
    let why = serve(BufReader::new(broker_in), &mut out, settings(loopback())).unwrap_err();
    assert!(why.contains("not understood"), "{why}");
    drop(out);
    assert_eq!(read_ready(parent_out, HANG), Err("the broker ended before it was ready".to_string()));
    assert_eq!(parse_ready("error the folder is gone"), Err("the broker could not start: the folder is gone".to_string()));
    assert_eq!(parse_ready("ready /a/b"), Ok(PathBuf::from("/a/b")));
    assert_eq!((parse_peer("peer 0"), parse_peer("peer x"), parse_peer("pear 4"), parse_peer("peer 41")), (None, None, None, Some(41)));
}

// spec: SEC-072
#[test]
fn sec_072_the_spec_round_trips_exactly_and_never_shows_the_proxy_credentials() {
    let grant = Grant::new()
        .named("Zammad of the office")
        .keyed("caldav/dav.example:8443")
        .own_url("https://dav.example:8443/x")
        .unwrap()
        .extra("*.cdn.example", &[443])
        .extra("git.example", &[22, 443])
        .approved(&["a.example:8443".to_string(), "*.b.example".to_string()]);
    for grant in [grant, Grant::any(), Grant::new()] {
        let original = BrokerSpec {
            dir: PathBuf::from("/run/shale"),
            who: "git".into(),
            grant: GrantSpec::from(&grant),
            proxy: Some(ProxySpec { host: "proxy.example".into(), port: 3128, authorization: Some("Basic c2VjcmV0".into()) }),
            budget: 7,
            job: Some("Local\\shale-run-00ff".into()),
        };
        let mut wire = Vec::new();
        write_spec(&mut wire, &original).unwrap();
        assert_eq!(wire.iter().filter(|b| **b == b'\n').count(), 1, "one line");
        let back = read_spec(&mut BufReader::new(&wire[..])).unwrap();
        assert_eq!(back, original);
        for (host, port) in [("dav.example", 8443), ("x.cdn.example", 443), ("git.example", 22), ("a.example", 8443), ("a.example", 443), ("z.b.example", 443), ("evil.example", 443)] {
            assert_eq!((back.grant.0.check(host, port), back.grant.0.is_own(host, port)), (grant.check(host, port), grant.is_own(host, port)), "{host}:{port}");
        }
        assert!(!format!("{back:?}").contains("c2VjcmV0"), "the credentials stay out of Debug");
    }
    let mut broken = BufReader::new(&b"{\"dir\":\"/x\",\"who\":\"w\",\"grant\":{},\"proxy\":{\"host\":\"h\",\"port\":\"topsecret\",\"authorization\":null},\"budget\":1}\n"[..]);
    let why = read_spec(&mut broken).unwrap_err();
    assert!(why.contains("not understood") && !why.contains("topsecret"), "the error names a place, not a value: {why}");
}

// spec: SEC-075, SEC-076
#[test]
fn sec_075_the_relay_client_reaches_the_server_by_name_and_no_lookup_happens_in_the_program() {
    let f = fixture("broker-relay");
    let (port, got) = sink();
    let calls = Arc::new(AtomicUsize::new(0));
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (counted, names) = (calls.clone(), asked.clone());
    let resolve: Resolver = Arc::new(move |host, _| {
        counted.fetch_add(1, Ordering::Relaxed);
        names.lock().unwrap().push(host.to_string());
        vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]
    });
    let endpoint = start(&spec(&f.ep, Grant::new().own("git.example", &[port])), settings(resolve));
    let mut output = Vec::new();
    relay(endpoint.path(), "git.example", port, io::Cursor::new(b"SSH-2.0-test\r\n".to_vec()), &mut output).unwrap();
    assert_eq!(got.join().unwrap(), b"SSH-2.0-test\r\n");
    assert!(output.is_empty());
    assert_eq!(calls.load(Ordering::Relaxed), 1, "the broker looked the name up, once");
    assert_eq!(*asked.lock().unwrap(), ["git.example"]);
    let why = relay(endpoint.path(), "evil.example", port, io::Cursor::new(Vec::new()), &mut output).unwrap_err();
    assert!(why.contains("not allowed"), "{why}");
    assert!(relay(&f.dir.join("none.sock"), "git.example", port, io::Cursor::new(Vec::new()), &mut output).is_err());
}

/// A proxy on this computer: answers a `CONNECT` with `status`, then says `pong` to `ping`. Returns the head it was sent.
fn proxy(status: &'static str) -> (u16, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let thread = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        s.set_read_timeout(Some(HANG)).unwrap();
        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            s.read_exact(&mut b).unwrap();
            head.push(b[0]);
        }
        s.write_all(format!("HTTP/1.1 {status}\r\n\r\n").as_bytes()).unwrap();
        if status.starts_with("200") {
            let mut ping = [0u8; 4];
            s.read_exact(&mut ping).unwrap();
            s.write_all(b"pong").unwrap();
        }
        String::from_utf8(head).unwrap()
    });
    (port, thread)
}

// spec: SEC-071, SEC-077
#[test]
fn sec_071_with_an_upstream_proxy_the_broker_sends_the_connect_and_keeps_the_credentials() {
    let f = fixture("broker-proxy");
    let (proxy_port, head) = proxy("200 Connection established");
    let mut with_proxy = spec(&f.ep, Grant::new().extra("dav.example", &[8443]));
    with_proxy.proxy = Some(ProxySpec { host: "127.0.0.1".into(), port: proxy_port, authorization: Some("Basic c2VjcmV0".into()) });
    let nothing: Resolver = Arc::new(|_, _| Vec::new());
    let endpoint = start(&with_proxy, settings(nothing));
    let (mut s, code) = open(endpoint.path(), "dav.example", 8443);
    assert_eq!(code, socks::SUCCEEDED);
    s.write_all(b"ping").unwrap();
    let mut pong = [0u8; 4];
    s.read_exact(&mut pong).unwrap();
    assert_eq!(&pong, b"pong");
    let head = head.join().unwrap();
    assert!(head.starts_with("CONNECT dav.example:8443 HTTP/1.1\r\n"), "{head}");
    assert!(head.contains("\r\nProxy-Authorization: Basic c2VjcmV0\r\n"), "{head}");
    drop(s);
    let _ = lines(1);
    assert!(!std::fs::read_to_string(f.dir.join("connections.log")).unwrap().contains("c2VjcmV0"), "the log never holds credentials");

    let (proxy_port, _) = proxy("407 Proxy Authentication Required");
    let mut refused = spec(&f.ep, Grant::new().extra("dav.example", &[8443]));
    refused.proxy = Some(ProxySpec { host: "127.0.0.1".into(), port: proxy_port, authorization: None });
    let endpoint = start(&refused, settings(Arc::new(|_, _| Vec::new())));
    assert_eq!(open(endpoint.path(), "dav.example", 8443).1, socks::NETWORK_UNREACHABLE);
    assert!(lines(2).iter().any(|l| matches!(&l.verdict, Verdict::Refused(w) if w.contains("407"))));
}

// spec: SEC-077
#[test]
fn sec_077_a_log_line_from_the_broker_is_written_by_the_app_and_other_lines_are_ignored() {
    let f = fixture("broker-forward");
    forward_log("ready /x/y");
    forward_log("log {not json");
    forward_log("log {\"who\":\"git\",\"host\":\"a.example\",\"port\":22,\"verdict\":\"sideways\",\"reason\":null,\"sent\":0,\"received\":0,\"ms\":0}");
    assert!(connlog::read().is_empty());
    forward_log("log {\"who\":\"git\",\"host\":\"a.example\",\"port\":22,\"verdict\":\"closed\",\"reason\":\"idle\",\"sent\":3,\"received\":4,\"ms\":5}\n");
    let log = connlog::read();
    assert_eq!(log.len(), 1);
    assert_eq!((log[0].who.as_str(), log[0].port, log[0].sent, log[0].received, log[0].duration_ms), ("git", 22, 3, 4, 5));
    assert_eq!(log[0].verdict, Verdict::Closed("idle".into()));
    drop(f);
}
