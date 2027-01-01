//! The host-opened connections (EXT-018, EXT-042): grants, host-added credentials, refused credential headers,
//! credentials never in what comes back, and an IMAP stream that is logged in.

use super::http::{request, HttpRequest};
use super::write_pass::{WriteForm, WritePass};
use super::*;
use crate::http_curl::tests::{closed_port, has_curl, mock_http, mock_http_with};

/// A password that must never show up anywhere an extension can see.
const MARKER: &str = "pw-MARKER-4711";

fn basic() -> Credentials {
    Credentials::Basic { user: "ada".into(), password: MARKER.into() }
}

fn account(base: &str, credentials: Credentials) -> ConnectAccount {
    ConnectAccount { grant: Grant::new().own_url(base).unwrap(), credentials }
}

// spec: EXT-042
#[test]
fn ext_042_a_grant_allows_its_hosts_and_ports_only() {
    let g = Grant::new().own("Dav.Example.com.", &[443, 8443]).extra("cdn.example.net", &[443]);
    assert!(g.check("dav.example.com", 443).is_ok() && g.check("DAV.example.com", 8443).is_ok(), "case and a trailing dot do not matter");
    assert!(g.check("cdn.example.net", 443).is_ok());
    let other = g.check("evil.example.org", 443).unwrap_err();
    assert!(other.contains("evil.example.org") && other.contains("may not connect"), "{other}");
    let port = g.check("dav.example.com", 80).unwrap_err();
    assert!(port.contains("port 80") && port.contains("not granted"), "{port}");
    assert!(g.check("example.com", 443).is_err() && g.check("sub.dav.example.com", 443).is_err(), "a name is matched whole");
    assert!(g.is_own("dav.example.com", 443) && !g.is_own("cdn.example.net", 443) && !g.is_own("evil.example.org", 443));
    assert_eq!(Grant::new().own_url("https://h.example:8443/x").unwrap(), Grant::new().own("h.example", &[8443]));
    assert_eq!(Grant::new().own_url("http://[::1]:5232/").unwrap(), Grant::new().own("[::1]", &[5232]));
    assert!(Grant::new().own_url("ftp://h/").is_err());
}

// spec: EXT-042
#[test]
fn ext_042_a_request_for_another_host_or_port_is_refused_before_anything_is_opened() {
    let acct = ConnectAccount { grant: Grant::new().own("dav.example.com", &[443]), credentials: basic() };
    for url in ["https://evil.example.org/", "https://dav.example.com:8443/", "https://sub.dav.example.com/"] {
        let e = request(&acct, &HttpRequest::new("GET", url)).unwrap_err();
        assert!(e.contains("may not connect"), "{url}: {e}");
        assert!(!e.contains(MARKER) && !e.contains("ada"), "{e}");
    }
    // the address rules of the HTTP client hold as well: no plain http to another computer
    let e = request(&acct, &HttpRequest::new("GET", "http://dav.example.com/")).unwrap_err();
    assert!(e.contains("https"), "{e}");
}

// spec: EXT-042, SEC-070
#[test]
fn ext_042_a_credential_header_of_the_caller_is_refused_in_any_case() {
    let acct = account("http://127.0.0.1:1/", Credentials::bearer("tok"));
    for name in ["Authorization", "authorization", "AUTHORIZATION", "Cookie", "Proxy-Authorization", " Authorization "] {
        let e = request(&acct, &HttpRequest::new("GET", "http://127.0.0.1:1/").header(name, "Bearer stolen")).unwrap_err();
        assert!(e.contains("carries a login"), "{name}: {e}");
        assert!(!e.contains("stolen"), "{e}");
    }
    for name in ["", "Bad Name", "X:Y", "X\r\nY"] {
        let e = request(&acct, &HttpRequest::new("GET", "http://127.0.0.1:1/").header(name, "v")).unwrap_err();
        assert!(e.contains("not a header name"), "{name:?}: {e}");
    }
    let e = request(&acct, &HttpRequest::new("GET", "http://127.0.0.1:1/").header("X-A", "a\r\nAuthorization: x")).unwrap_err();
    assert!(e.contains("line break"), "{e}");
}

// spec: EXT-042, EXT-084, SEC-002
#[test]
fn ext_042_basic_credentials_are_added_by_the_host_and_never_come_back() {
    if !has_curl() {
        return;
    }
    let want = format!("Authorization: Basic {}", crate::encoding::base64_encode(format!("ada:{MARKER}").as_bytes()));
    let (base, h) = mock_http(1, move |m, p, headers, body| {
        assert!(headers.contains(&want), "{headers}");
        assert!(headers.contains("Depth: 1") && body == "<q/>" && m == "PROPFIND" && p == "/cal", "{m} {p} {headers} {body}");
        (207, "<multistatus/>".into())
    });
    let r = request(&account(&base, basic()), &HttpRequest::new("PROPFIND", &format!("{base}/cal")).header("Depth", "1").body("<q/>")).unwrap();
    assert_eq!((r.status, r.body.as_slice()), (207, b"<multistatus/>".as_slice()));
    assert!(r.headers.iter().any(|(k, v)| k == "Content-Type" && v == "application/xml"), "{:?}", r.headers);
    h.join().unwrap();
    let shown = format!("{r:?}");
    assert!(!shown.contains(MARKER) && !shown.to_lowercase().contains("authorization"), "{shown}");
}

// spec: EXT-042, EXT-084
#[test]
fn ext_084_a_refusal_the_server_cuts_short_is_still_the_refusal() {
    use std::io::{Read, Write};
    if !has_curl() {
        return;
    }
    // a server that answers 401 with a length it does not keep and closes at once (a login refused before the request
    // body was read, the reset that follows): curl fails with 18 or 56, the answer is the 401 all the same
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut c, _) = crate::test_net::accept(&listener).unwrap();
            let mut head = [0u8; 4096];
            let _ = c.read(&mut head).unwrap();
            c.write_all(b"HTTP/1.0 401 Unauthorized\r\nContent-Length: 1000\r\nWWW-Authenticate: Basic realm=\"x\"\r\n\r\nno\n").unwrap();
        }
    });
    let acct = account(&base, basic());
    for method in ["PROPFIND", "PUT"] {
        let r = request(&acct, &HttpRequest::new(method, &format!("{base}/cal")).body("<q/>")).unwrap();
        assert_eq!(r.status, 401, "{method}");
    }
    server.join().unwrap();
}

// spec: EXT-042, EXT-084
#[test]
fn ext_084_a_refusal_lost_in_a_reset_is_found_again_by_asking_without_a_body() {
    use std::io::{Read, Write};
    if !has_curl() {
        return;
    }
    // a server that closes at once, with the request body unread (the kernel resets the connection and drops an answer that
    // was on its way), and answers 401 to a request that has no body: the request with the body is told as the refusal
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut c, _) = crate::test_net::accept(&listener).unwrap();
        let mut one = [0u8; 1];
        let _ = c.read(&mut one).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        drop(c);
        let (mut c, _) = crate::test_net::accept(&listener).unwrap();
        let mut head = [0u8; 4096];
        let _ = c.read(&mut head).unwrap();
        c.write_all(b"HTTP/1.0 401 Unauthorized\r\nContent-Length: 0\r\nWWW-Authenticate: Basic realm=\"x\"\r\n\r\n").unwrap();
    });
    let acct = account(&base, basic());
    // large for the reset, but one that curl 7.88 (Debian bookworm) still reads: it refuses a line of its configuration of more than about 100 KB
    let body = "x".repeat(80_000);
    let r = request(&acct, &HttpRequest::new("PUT", &format!("{base}/cal")).body(&body)).unwrap();
    assert_eq!(r.status, 401);
    server.join().unwrap();
}

// spec: EXT-042
#[test]
fn ext_042_a_bearer_token_is_asked_for_at_each_request_and_added() {
    if !has_curl() {
        return;
    }
    let (base, h) = mock_http(2, |_, path, headers, _| {
        let low = headers.to_ascii_lowercase();
        let want = if path == "/one" { "authorization: bearer token-1" } else { "authorization: bearer token-2" };
        assert!(low.contains(want), "{path}: {headers}");
        (200, "{}".into())
    });
    let n = std::sync::atomic::AtomicUsize::new(0);
    let n = Arc::new(n);
    let counter = n.clone();
    let acct = account(&base, Credentials::Bearer(Arc::new(move || Ok(Zeroizing::new(format!("token-{}", counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1))))));
    assert_eq!(request(&acct, &HttpRequest::new("GET", &format!("{base}/one"))).unwrap().status, 200);
    assert_eq!(request(&acct, &HttpRequest::new("GET", &format!("{base}/two"))).unwrap().status, 200);
    h.join().unwrap();
    // a token that cannot be fetched, or holds a line break, is an error in words
    let broken = account(&base, Credentials::Bearer(Arc::new(|| Err("sign in again".into()))));
    assert_eq!(request(&broken, &HttpRequest::new("GET", &format!("{base}/x"))).unwrap_err(), "sign in again");
    let e = request(&account(&base, Credentials::bearer("a\r\nX: y")), &HttpRequest::new("GET", &format!("{base}/x"))).unwrap_err();
    assert!(e.contains("line breaks") && !e.contains("X: y"), "{e}");
}

// spec: EXT-042, SEC-070
#[test]
fn ext_042_a_failed_request_and_the_debug_text_of_everything_hold_no_credential() {
    let closed = closed_port();
    let base = format!("http://127.0.0.1:{}", closed.port);
    for credentials in [basic(), Credentials::bearer(MARKER)] {
        let acct = account(&base, credentials);
        let e = request(&acct, &HttpRequest::new("POST", &format!("{base}/x")).body(&format!("client_secret={MARKER}"))).unwrap_err();
        assert!(!e.contains(MARKER), "{e}");
        let shown = format!("{acct:?} {:?}", HttpRequest::new("POST", &base).body(MARKER));
        assert!(!shown.contains(MARKER), "{shown}");
    }
}

// spec: EXT-042
#[test]
fn ext_042_a_redirect_is_followed_on_the_same_server_and_refused_off_the_grant() {
    if !has_curl() {
        return;
    }
    // inside the grant: followed, and the login goes along on the same server
    let (base, h) = mock_http_with(2, |_, path, headers, _| {
        assert!(headers.to_ascii_lowercase().contains("authorization: bearer tok"), "{path}: {headers}");
        if path == "/a" {
            (302, "Location: /b\r\n".into(), String::new())
        } else {
            (200, String::new(), "arrived".into())
        }
    });
    let r = request(&account(&base, Credentials::bearer("tok")), &HttpRequest::new("GET", &format!("{base}/a"))).unwrap();
    assert_eq!((r.status, r.body.as_slice(), r.url.as_str()), (200, b"arrived".as_slice(), format!("{base}/b").as_str()));
    h.join().unwrap();
    // off the grant (another port of this computer): refused, nothing is sent there
    let closed = closed_port();
    let off = format!("http://127.0.0.1:{}/steal", closed.port);
    let (base, h) = mock_http_with(1, move |_, _, _, _| (302, format!("Location: {off}\r\n"), String::new()));
    let e = request(&account(&base, Credentials::bearer("tok")), &HttpRequest::new("GET", &format!("{base}/a"))).unwrap_err();
    assert!(e.contains("approve") && e.contains(&format!("127.0.0.1:{}", closed.port)), "{e}");
    assert!(!e.contains("tok"), "{e}");
    h.join().unwrap();
    // inside the grant but another server of the account: followed, the login is not sent along (SEC-066)
    let seen = Arc::new(std::sync::Mutex::new(String::new()));
    let log = seen.clone();
    let (second, h2) = mock_http_with(1, move |_, _, headers, _| {
        *log.lock().unwrap() = headers.to_ascii_lowercase();
        (200, String::new(), "there".into())
    });
    let (base, h) = mock_http_with(1, {
        let second = second.clone();
        move |_, _, _, _| (302, format!("Location: {second}/next\r\n"), String::new())
    });
    let acct = ConnectAccount { grant: Grant::new().own_url(&base).unwrap().own_url(&second).unwrap(), credentials: Credentials::bearer("tok") };
    let r = request(&acct, &HttpRequest::new("GET", &format!("{base}/a"))).unwrap();
    assert_eq!((r.status, r.body.as_slice()), (200, b"there".as_slice()));
    assert!(!seen.lock().unwrap().contains("authorization"), "{}", seen.lock().unwrap());
    h.join().unwrap();
    h2.join().unwrap();
    // not following: the redirect comes back as it is, with its address
    let (base, h) = mock_http_with(1, |_, _, _, _| (302, "Location: /b\r\n".into(), String::new()));
    let mut req = HttpRequest::new("GET", &format!("{base}/a"));
    req.follow = false;
    let r = request(&account(&base, Credentials::None), &req).unwrap();
    assert_eq!(r.status, 302);
    assert!(r.headers.contains(&("Location".to_string(), "/b".to_string())), "{:?}", r.headers);
    h.join().unwrap();
}

// spec: EXT-042
#[test]
fn ext_042_a_host_that_is_not_the_accounts_own_gets_no_login_and_no_body() {
    if !has_curl() {
        return;
    }
    let (base, h) = mock_http(1, |_, _, headers, _| {
        assert!(!headers.to_ascii_lowercase().contains("authorization"), "{headers}");
        (200, "{}".into())
    });
    let o = crate::http_curl::Origin::parse(&base).unwrap();
    let acct = ConnectAccount { grant: Grant::new().extra(&o.host, &[o.port]), credentials: Credentials::bearer("tok") };
    assert_eq!(request(&acct, &HttpRequest::new("GET", &format!("{base}/x"))).unwrap().status, 200);
    h.join().unwrap();
    let e = request(&acct, &HttpRequest::new("POST", &format!("{base}/x")).body("data")).unwrap_err();
    assert!(e.contains("only to the account's own server"), "{e}");
}

// spec: EXT-018, EXT-042, SEC-070
#[test]
fn ext_018_an_imap_stream_comes_back_logged_in_and_the_extension_can_select() {
    use crate::config::MailSecurity;
    use crate::connect::stream::{self, Kind, StreamAccount};
    use crate::mail::host_connect::ImapLogin;
    use crate::mail::imap_fake_tests::{server_cert, FakeServer};
    use crate::mail::imap_sync::{AuthFactory, PasswordAuth};
    use std::io::{Read, Write};

    let server = FakeServer::start(MailSecurity::ImplicitTls);
    server.state().password = MARKER.into();
    server.state().add_folder("INBOX", &[]);
    let port = server.settings().port;
    let factory = |password: &'static str| -> crate::mail::host_connect::Factory { Arc::new(move |_, _| Ok(Arc::new(PasswordAuth { user: "ada".into(), password: password.into() }) as Arc<dyn AuthFactory>)) };
    let acct = |password: &'static str| StreamAccount { grant: Grant::new().own("localhost", &[port]), login: Arc::new(ImapLogin::with(MailSecurity::ImplicitTls, factory(password), server_cert())), who: String::new() };

    let mut s = stream::open(&acct(MARKER), Kind::Imap, "localhost", port).unwrap();
    s.write_all(b"a1 SELECT INBOX\r\n").unwrap();
    s.flush().unwrap();
    let mut seen = String::new();
    let mut buf = [0u8; 512];
    // until the whole line of the answer is there (a read may end in the middle of `a1 OK [READ-WRITE]`)
    while !(seen.contains("a1 OK") && seen.ends_with("\r\n")) {
        let n = s.read(&mut buf).unwrap();
        assert!(n > 0, "the server closed the stream: {seen}");
        seen.push_str(&String::from_utf8_lossy(&buf[..n]));
    }
    assert!(seen.contains("EXISTS") && seen.contains("READ-WRITE"), "{seen}");
    drop(s);
    let verbs = server.state().verbs();
    assert!(verbs.iter().any(|v| v.starts_with("AUTHENTICATE") || v.starts_with("LOGIN")), "the host signed in: {verbs:?}");

    // refused before any connection is made
    let before = server.state().connections;
    let e = stream::open(&acct(MARKER), Kind::Imap, "evil.example", port).err().unwrap();
    assert!(e.contains("may not connect"), "{e}");
    let e = stream::open(&acct(MARKER), Kind::Imap, "localhost", port.wrapping_add(1)).err().unwrap();
    assert!(e.contains("not granted"), "{e}");
    assert_eq!(server.state().connections, before, "nothing was opened");

    // a wrong password is an error in words that does not repeat it
    let e = stream::open(&acct("WRONG-MARKER"), Kind::Imap, "localhost", port).err().unwrap();
    assert!(e.contains("sign-in failed") && !e.contains("WRONG-MARKER") && !e.contains(MARKER), "{e}");
}

// spec: SEC-065
#[test]
fn sec_065_a_grant_matches_the_normalised_host_exactly() {
    let g = Grant::new().named("Office wiki").own("Bücher.Example.", &[443]);
    assert!(g.check("xn--bcher-kva.example", 443).is_ok() && g.check("BÜCHER.example", 443).is_ok(), "IDNA, case and trailing dot");
    let e = g.check("evil.example", 443).unwrap_err();
    assert!(e.contains("Office wiki") && e.contains("evil.example"), "{e}");
    assert!(g.check("www.xn--bcher-kva.example", 443).is_err(), "an unlisted subdomain is refused");
    assert_eq!(Grant::new().own("[0:0:0:0:0:0:0:1]", &[80]), Grant::new().own("::1", &[80]), "IPv6 in one form");
    assert!(Grant::new().own("::1", &[80]).check("[::1]", 80).is_ok());
    assert!(Grant::new().own("127.0.0.1", &[80]).check("127.0.0.1.", 80).is_ok());
    assert_eq!(g.connector(), "Office wiki");
    assert_eq!(Grant::new().own("dav.example.com", &[443]).connector(), "dav.example.com");
}

// spec: SEC-065
#[test]
fn sec_065_a_wildcard_allows_the_names_below_it_on_port_443_and_never_the_suffix() {
    let g = Grant::new().own("dav.example.com", &[443]).extra("*.CDN.example.org", &[8443, 443]);
    for ok in ["a.cdn.example.org", "A.B.cdn.example.org", "a.cdn.example.org."] {
        assert!(g.check(ok, 443).is_ok(), "{ok}");
        assert!(!g.is_own(ok, 443), "a pattern is never the own server: {ok}");
    }
    for no in ["cdn.example.org", "xcdn.example.org", "cdn.example.org.evil.com", "a.example.org", ".cdn.example.org"] {
        assert!(g.check(no, 443).is_err(), "{no}");
    }
    assert!(g.check("a.cdn.example.org", 8443).is_err() && g.check("a.cdn.example.org", 80).is_err(), "port 443 only");
    // an address is never a pattern's suffix
    assert!(Grant::new().extra("*.10.0.0.1", &[443]).check("a.10.0.0.1", 443).is_err());
    // approved redirect hosts: not the account's own server
    let g = Grant::new().own("dav.example.com", &[443]).approved(&["cdn.example.net".into(), "files.example.net:8443".into(), "*.static.example.net".into(), "".into(), "*.example.net:8443".into()]);
    assert!(g.check("cdn.example.net", 443).is_ok() && g.check("files.example.net", 8443).is_ok() && g.check("x.static.example.net", 443).is_ok());
    assert!(g.check("files.example.net", 443).is_err() && g.check("example.net", 443).is_err() && g.check("x.example.net", 443).is_err());
    assert!(!g.is_own("cdn.example.net", 443) && g.is_own("dav.example.com", 443));
    assert!(Grant::any().check("anything.example", 1).is_ok() && !Grant::any().is_own("anything.example", 443));
}

fn api_key(value: &'static str) -> Credentials {
    Credentials::ApiKey(Arc::new(move || Ok(Zeroizing::new(value.to_string()))))
}

fn auth_token(value: &'static str) -> Credentials {
    Credentials::AuthToken { secret: Arc::new(move || Ok(Zeroizing::new(value.to_string()))), bearer_prefix: Some("nbt_".into()) }
}

// spec: EXT-443
#[test]
fn ext_443_the_host_adds_the_api_key_and_the_auth_token_lines() {
    if !has_curl() {
        return;
    }
    for (credentials, expected) in [(api_key("k-1"), "x-api-key: k-1"), (auth_token("abc"), "authorization: token abc"), (auth_token("nbt_abc"), "authorization: bearer nbt_abc")] {
        let (base, h) = mock_http_with(1, move |_, _, headers, _| {
            assert!(headers.to_ascii_lowercase().contains(expected), "{headers}");
            (200, String::new(), "ok".into())
        });
        assert_eq!(request(&account(&base, credentials), &HttpRequest::new("GET", &base)).unwrap().status, 200);
        h.join().unwrap();
    }
}

// spec: EXT-443
#[test]
fn ext_443_an_add_on_may_not_set_the_key_header_and_a_key_with_a_line_break_is_not_sent() {
    let closed = closed_port();
    let base = format!("http://127.0.0.1:{}", closed.port);
    for name in ["x-api-key", "X-Api-Key", " X-API-KEY "] {
        let e = request(&account(&base, Credentials::None), &HttpRequest::new("GET", &base).header(name, "k")).unwrap_err();
        assert!(e.contains("carries a login"), "{e}");
    }
    for credentials in [api_key("bad\r\nkey"), auth_token("bad\r\nkey")] {
        let text = format!("{credentials:?}");
        assert!(!text.contains("bad"), "{text}");
        let e = request(&account(&base, credentials), &HttpRequest::new("GET", &base)).unwrap_err();
        assert!(e.contains("control characters") && !e.contains("bad"), "{e}");
    }
}

// spec: EXT-443
#[test]
fn ext_443_the_api_key_is_not_sent_to_another_server_after_a_redirect() {
    if !has_curl() {
        return;
    }
    let seen = Arc::new(std::sync::Mutex::new(String::new()));
    let log = seen.clone();
    let (second, h2) = mock_http_with(1, move |_, _, headers, _| {
        *log.lock().unwrap() = headers.to_ascii_lowercase();
        (200, String::new(), "there".into())
    });
    let (base, h) = mock_http_with(1, {
        let second = second.clone();
        move |_, _, _, _| (302, format!("Location: {second}/next\r\n"), String::new())
    });
    let acct = ConnectAccount { grant: Grant::new().own_url(&base).unwrap().own_url(&second).unwrap(), credentials: api_key("k-1") };
    assert_eq!(request(&acct, &HttpRequest::new("GET", &format!("{base}/a"))).unwrap().status, 200);
    assert!(!seen.lock().unwrap().contains("x-api-key"), "{}", seen.lock().unwrap());
    h.join().unwrap();
    h2.join().unwrap();
}

fn reading(method: &str, url: &str) -> HttpRequest {
    let mut req = HttpRequest::new(method, url);
    req.read_only = Some(vec!["/api/search".into()]);
    req
}

// spec: EXT-442
#[test]
fn ext_442_an_add_on_that_only_reads_is_refused_before_anything_is_sent() {
    let closed = closed_port();
    let server = format!("http://127.0.0.1:{}", closed.port);
    let base = format!("{server}/immich");
    let acct = ConnectAccount { grant: Grant::new().own_url(&base).unwrap().below(&base), credentials: Credentials::None };
    for method in ["PUT", "PATCH", "DELETE", "PROPFIND", "get", "post"] {
        let e = request(&acct, &reading(method, &format!("{base}/api/search"))).unwrap_err();
        assert!(e.contains("only reads"), "{method}: {e}");
    }
    for url in ["/api/search", "/immich/api/search?q=1", "/immich/api/search/", "/immich/api/search/../assets", "/immich/x/../api/search", "/immich/api/%73earch", "/immich/api/other"] {
        let e = request(&acct, &reading("POST", &format!("{server}{url}"))).unwrap_err();
        assert!(e.contains("only reads"), "{url}: {e}");
    }
    for name in ["X-HTTP-Method-Override", "x-method-override"] {
        let e = request(&acct, &reading("GET", &base).header(name, "DELETE")).unwrap_err();
        assert!(e.contains("only reads"), "{name}: {e}");
    }
}

// spec: EXT-442
#[test]
fn ext_442_a_listed_post_goes_and_every_hop_of_a_redirect_is_checked() {
    if !has_curl() {
        return;
    }
    let (server, h) = mock_http_with(2, |_, path, _, _| if path == "/immich/api/search" { (307, "Location: /immich/api/assets\r\n".into(), String::new()) } else { (200, String::new(), "ok".into()) });
    let base = format!("{server}/immich");
    let acct = ConnectAccount { grant: Grant::new().own_url(&base).unwrap().below(&base), credentials: Credentials::None };
    assert_eq!(request(&acct, &reading("GET", &format!("{base}/anything?q=1"))).unwrap().status, 200);
    let e = request(&acct, &reading("POST", &format!("{base}/api/search")).body("{}")).unwrap_err();
    assert!(e.contains("only reads"), "{e}");
    assert_eq!(h.join().unwrap().len(), 2, "the redirected POST was not sent");
}

fn put_form(path: &str) -> Vec<WriteForm> {
    vec![WriteForm { method: "PUT".into(), path: path.into() }]
}

fn writing(method: &str, url: &str, pass: &Arc<WritePass>) -> HttpRequest {
    let mut req = reading(method, url);
    req.write = Some(pass.clone());
    req
}

// spec: EXT-594
#[test]
fn ext_594_a_form_matches_its_method_and_path_as_written_and_nothing_near_it() {
    let pass = WritePass::new(put_form("/api/a/{id}/item/{id}"));
    let covers = |method: &str, url: &str, base: &str| pass.covers(method, url, base);
    for url in ["http://h.test/api/a/1/item/2", "http://h.test/api/a/0/item/18446744073709551615"] {
        assert!(covers("PUT", url, ""), "{url}");
    }
    assert!(covers("PUT", "https://h.test/kitchen/api/a/1/item/2", "/kitchen"));
    assert!(!covers("POST", "http://h.test/api/a/1/item/2", "") && !covers("put", "http://h.test/api/a/1/item/2", ""));
    let misses = [
        "/api/a/1/item/2/x",
        "/api/a/1/item/2/",
        "/api/a/1/item",
        "/api/a/-1/item/2",
        "/api/a/+1/item/2",
        "/api/a/x/item/2",
        "/api/a/1x/item/2",
        "/api/a/01/item/2",
        "/api/a/18446744073709551616/item/2",
        "/api/a//item/2",
        "/api//a/1/item/2",
        "/api/a/1/item/2?q=1",
        "/api/a/1/item/2#f",
        "/api/a/%31/item/2",
        "/api/%61/1/item/2",
        "/api/a/../a/1/item/2",
        "/api/a/1/item/{id}",
        "//api/a/1/item/2",
        "/x/api/a/1/item/2",
    ];
    for path in misses {
        assert!(!covers("PUT", &format!("http://h.test{path}"), ""), "{path}");
    }
    assert!(!covers("PUT", "https://h.test/api/a/1/item/2", "/kitchen"), "below the account's path only");
    assert!(!covers("PUT", "https://h.test/kitchenx/api/a/1/item/2", "/kitchen"));
}

// spec: EXT-594
#[test]
fn ext_594_of_two_at_the_same_moment_one_uses_the_pass_and_after_the_end_none() {
    for _ in 0..50 {
        let pass = WritePass::new(put_form("/api/a"));
        let gate = std::sync::Barrier::new(2);
        let claims = std::thread::scope(|s| {
            let claim = || {
                gate.wait();
                pass.claim()
            };
            let (a, b) = (s.spawn(claim), s.spawn(claim));
            [a.join().unwrap(), b.join().unwrap()]
        });
        assert_eq!(claims.iter().filter(|c| **c).count(), 1);
        assert!(pass.close(), "it was used");
    }
    let pass = WritePass::new(put_form("/api/a"));
    assert!(!pass.close(), "never used");
    assert!(!pass.claim(), "after the end");
    assert!(!pass.close());
}

// spec: EXT-594
#[test]
fn ext_594_nothing_that_is_not_the_one_write_is_sent_or_uses_the_pass() {
    let closed = closed_port();
    let server = format!("http://127.0.0.1:{}", closed.port);
    let acct = ConnectAccount { grant: Grant::new().own_url(&server).unwrap(), credentials: Credentials::None };
    let pass = Arc::new(WritePass::new(put_form("/api/a/{id}")));
    let mut upload = writing("PUT", &format!("{server}/api/a/1"), &pass);
    upload.upload = Some("body".into());
    let others = [
        writing("DELETE", &format!("{server}/api/a/1"), &pass),
        writing("PUT", &format!("{server}/api/b/1"), &pass),
        writing("PUT", &format!("{server}/api/a/1?x=1"), &pass),
        writing("PUT", &format!("{server}/api/a/1"), &pass).header("X-HTTP-Method-Override", "DELETE"),
        upload,
        reading("PUT", &format!("{server}/api/a/1")),
    ];
    for req in others {
        let e = request(&acct, &req).unwrap_err();
        assert!(e.contains("only reads"), "{}: {e}", req.url);
    }
    // another server of the grant is not the account's own
    let wide = ConnectAccount { grant: Grant::new().own_url("http://own.test").unwrap().extra("127.0.0.1", &[closed.port]), credentials: Credentials::None };
    assert!(request(&wide, &writing("PUT", &format!("{server}/api/a/1"), &pass)).is_err());
    assert!(!pass.close(), "none of them used it");
}

// spec: EXT-594
#[test]
fn ext_594_one_write_goes_once_reads_beside_it_stay_and_no_redirect_is_followed() {
    if !has_curl() {
        return;
    }
    let (server, h) = mock_http_with(3, |method, _, _, _| if method == "PUT" { (307, "Location: /api/a/2\r\n".into(), String::new()) } else { (200, String::new(), "ok".into()) });
    let acct = ConnectAccount { grant: Grant::new().own_url(&server).unwrap(), credentials: Credentials::None };
    let pass = Arc::new(WritePass::new(put_form("/api/a/{id}")));
    assert_eq!(request(&acct, &writing("GET", &format!("{server}/api/a/1"), &pass)).unwrap().status, 200);
    let reply = request(&acct, &writing("PUT", &format!("{server}/api/a/1"), &pass).body("{}")).unwrap();
    assert_eq!(reply.status, 307, "the redirect is the answer");
    let e = request(&acct, &writing("PUT", &format!("{server}/api/a/1"), &pass).body("{}")).unwrap_err();
    assert!(e.contains("only reads"), "a second time: {e}");
    assert_eq!(request(&acct, &writing("GET", &format!("{server}/api/a/1"), &pass)).unwrap().status, 200);
    assert_eq!(h.join().unwrap(), ["GET /api/a/1", "PUT /api/a/1", "GET /api/a/1"]);
    assert!(pass.close());
}

// spec: EXT-594
#[test]
fn ext_594_a_redirect_of_a_read_post_never_becomes_the_write() {
    if !has_curl() {
        return;
    }
    let (server, h) = mock_http_with(1, |_, _, _, _| (307, "Location: /api/a/1\r\n".into(), String::new()));
    let acct = ConnectAccount { grant: Grant::new().own_url(&server).unwrap(), credentials: Credentials::None };
    let pass = Arc::new(WritePass::new(vec![WriteForm { method: "POST".into(), path: "/api/a/{id}".into() }]));
    let e = request(&acct, &writing("POST", &format!("{server}/api/search"), &pass).body("{}")).unwrap_err();
    assert!(e.contains("only reads"), "{e}");
    assert_eq!(h.join().unwrap().len(), 1);
    assert!(!pass.close());
}
