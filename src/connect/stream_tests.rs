//! The token credential and the SMTP and TLS streams of the host-opened connections (EXT-060): a `Token token=` login for
//! the account's own server only, an SMTP stream that is signed in (TLS from the first byte and `STARTTLS`), and a TLS
//! stream with no sign-in for a host of the manifest. The IMAP stream and the older rules are in `tests.rs`. The mail
//! client and the mail sender over a stream the host signed in are EXT-085 (the end of this file).

use super::http::{request, HttpRequest};
use super::stream::{self, Kind, Logins, Stream, StreamAccount, StreamLogin};
use super::*;
use crate::config::MailSecurity;
use crate::http_curl::tests::{has_curl, mock_http};
use crate::mail::host_connect::{Factory, SmtpLogin, TlsLogin};
use crate::mail::imap_fake_tests::server_cert;
use crate::mail::imap_sync::{AuthFactory, PasswordAuth};
use crate::mail::smtp_fake_tests::FakeSmtp;
use std::io::{Read, Write};

/// A password that must never show up anywhere an extension can see.
const MARKER: &str = "pw-MARKER-4711";

// spec: EXT-060, EXT-042
#[test]
fn ext_060_a_token_is_added_as_token_token_for_the_accounts_own_server_only_and_never_shown() {
    if !has_curl() {
        return;
    }
    let (base, h) = mock_http(1, |_, _, headers, _| {
        assert!(headers.to_ascii_lowercase().contains("authorization: token token=tok-1"), "{headers}");
        (200, "{}".into())
    });
    let own = |credentials| ConnectAccount { grant: Grant::new().own_url(&base).unwrap(), credentials };
    let acct = own(Credentials::token("tok-1"));
    assert_eq!(request(&acct, &HttpRequest::new("GET", &format!("{base}/x"))).unwrap().status, 200);
    h.join().unwrap();
    assert!(!format!("{acct:?}").contains("tok-1"), "{acct:?}");
    // a host of the manifest gets no login
    let (base, h) = mock_http(1, |_, _, headers, _| {
        assert!(!headers.to_ascii_lowercase().contains("authorization"), "{headers}");
        (200, "{}".into())
    });
    let o = crate::http_curl::Origin::parse(&base).unwrap();
    let other = ConnectAccount { grant: Grant::new().extra(&o.host, &[o.port]), credentials: Credentials::token("tok-1") };
    assert_eq!(request(&other, &HttpRequest::new("GET", &format!("{base}/x"))).unwrap().status, 200);
    h.join().unwrap();
    // a token with a line break is an error in words that does not show it
    let broken = ConnectAccount { grant: Grant::new().own_url(&base).unwrap(), credentials: Credentials::token("a\r\nX: y") };
    let e = request(&broken, &HttpRequest::new("GET", &format!("{base}/x"))).unwrap_err();
    assert!(e.contains("line breaks") && !e.contains("X: y"), "{e}");
}

/// An SMTP account on the pretend server: its own server `localhost` at the server's port.
pub(crate) fn smtp_account(security: MailSecurity, port: u16, password: &'static str) -> StreamAccount {
    let factory: Factory = Arc::new(move |_, _| Ok(Arc::new(PasswordAuth { user: "ada".into(), password: password.into() }) as Arc<dyn AuthFactory>));
    StreamAccount { grant: Grant::new().own("localhost", &[port]), login: Arc::new(SmtpLogin::with(security, factory, server_cert())), who: String::new() }
}

/// Sends `line` on `s` and reads until what came back holds `until`.
fn say_and_read(s: &mut Stream, line: &str, until: &str) -> String {
    s.write_all(line.as_bytes()).unwrap();
    s.flush().unwrap();
    let mut seen = String::new();
    let mut buf = [0u8; 512];
    while !seen.contains(until) {
        let n = s.read(&mut buf).unwrap();
        assert!(n > 0, "the server closed the stream: {seen}");
        seen.push_str(&String::from_utf8_lossy(&buf[..n]));
    }
    seen
}

// spec: EXT-060, EXT-018, SEC-070
#[test]
fn ext_060_an_smtp_stream_comes_back_signed_in_with_implicit_tls_and_with_starttls() {
    for security in [MailSecurity::ImplicitTls, MailSecurity::StartTls] {
        let server = FakeSmtp::start(security);
        server.state().password = MARKER.into();
        let port = server.port;
        let mut s = stream::open(&smtp_account(security, port, MARKER), Kind::Smtp, "localhost", port).unwrap();
        // the sign-in is done: the extension can start a mail at once
        let answer = say_and_read(&mut s, "MAIL FROM:<ada@example.com>\r\n", "\r\n");
        assert!(answer.starts_with("250"), "{security:?}: {answer}");
        let answer = say_and_read(&mut s, "QUIT\r\n", "\r\n");
        assert!(answer.starts_with("221"), "{answer}");
        drop(s);
        let auths = server.state().auths.clone();
        assert!(auths.len() == 1 && auths[0].1, "the host signed in once: {auths:?}");
        let commands = server.commands();
        assert!(commands.iter().any(|c| c.starts_with("AUTH ")) && !commands.iter().any(|c| c.contains(MARKER)), "{commands:?}");
    }
}

// spec: EXT-060, SEC-070
#[test]
fn ext_060_an_smtp_stream_is_refused_for_a_stranger_a_wrong_password_and_a_kind_the_account_lacks() {
    let server = FakeSmtp::start(MailSecurity::ImplicitTls);
    server.state().password = MARKER.into();
    let port = server.port;
    // a host of the manifest is no place to sign in
    let mut stranger = smtp_account(MailSecurity::ImplicitTls, port, MARKER);
    stranger.grant = Grant::new().extra("localhost", &[port]);
    let e = stream::open(&stranger, Kind::Smtp, "localhost", port).err().unwrap();
    assert!(e.contains("signs in") && e.contains("own server"), "{e}");
    let e = stream::open(&stranger, Kind::Imap, "localhost", port).err().unwrap();
    assert!(e.contains("signs in"), "{e}");
    assert_eq!(server.state().connections, 0, "nothing was opened");
    // an account that has SMTP only has no IMAP and no plain TLS
    let acct = smtp_account(MailSecurity::ImplicitTls, port, MARKER);
    let e = stream::open(&acct, Kind::Imap, "localhost", port).err().unwrap();
    assert!(e.contains("no imap connection"), "{e}");
    let mut with_tls = acct.clone();
    with_tls.grant = Grant::new().own("localhost", &[port]).extra("other.example", &[port]);
    let e = stream::open(&with_tls, Kind::Tls, "other.example", port).err().unwrap();
    assert!(e.contains("no tls connection"), "{e}");
    // a wrong password is an error in words that does not repeat it
    let e = stream::open(&smtp_account(MailSecurity::ImplicitTls, port, "WRONG-MARKER"), Kind::Smtp, "localhost", port).err().unwrap();
    assert!(e.contains("sign-in failed") && !e.contains("WRONG-MARKER") && !e.contains(MARKER), "{e}");
    // the logins together: each kind goes to the one that offers it
    let both = Logins(vec![acct.login.clone()]);
    assert!(both.offers(Kind::Smtp) && !both.offers(Kind::Imap));
    assert!(both.open(Kind::Imap, "localhost", port, &[]).err().unwrap().contains("no imap connection"));
    let joined = StreamAccount { grant: acct.grant.clone(), login: Arc::new(both), who: acct.who.clone() };
    assert!(stream::open(&joined, Kind::Smtp, "localhost", port).is_ok());
}

// spec: EXT-060, EXT-042
#[test]
fn ext_060_a_tls_stream_signs_in_nowhere_and_reaches_a_host_of_the_manifest() {
    let server = FakeSmtp::start(MailSecurity::ImplicitTls);
    let port = server.port;
    let acct = StreamAccount { grant: Grant::new().extra("localhost", &[port]), login: Arc::new(TlsLogin::with(server_cert())), who: String::new() };
    let mut s = stream::open(&acct, Kind::Tls, "localhost", port).unwrap();
    // the bytes are the server's own, from its greeting on: no sign-in came before
    let seen = say_and_read(&mut s, "", "\r\n");
    assert!(seen.starts_with("220"), "{seen}");
    let seen = say_and_read(&mut s, "EHLO test.example\r\n", "AUTH");
    assert!(seen.contains("250"), "{seen}");
    drop(s);
    assert!(server.state().auths.is_empty(), "the host signed in nowhere");
    // the grant still rules
    assert!(stream::open(&acct, Kind::Tls, "localhost", port.wrapping_add(1)).err().unwrap().contains("not granted"));
    assert!(stream::open(&acct, Kind::Tls, "evil.example", port).err().unwrap().contains("may not connect"));
    // a server that does not speak TLS fails the connect, not the first read
    let plain = FakeSmtp::start(MailSecurity::StartTls);
    let acct = StreamAccount { grant: Grant::new().extra("localhost", &[plain.port]), login: Arc::new(TlsLogin::with(server_cert())), who: String::new() };
    assert!(stream::open(&acct, Kind::Tls, "localhost", plain.port).is_err());
}

/// The pretend IMAP server as an account of the host: its own server `localhost` at the server's port.
fn imap_account(server: &crate::mail::imap_fake_tests::FakeServer) -> (Arc<crate::mail::host_connect::ImapLogin>, StreamAccount) {
    let (user, password) = {
        let s = server.state();
        (s.user.clone(), s.password.clone())
    };
    let factory: Factory = Arc::new(move |_, _| Ok(Arc::new(PasswordAuth { user: user.clone(), password: password.as_str().into() }) as Arc<dyn AuthFactory>));
    let login = Arc::new(crate::mail::host_connect::ImapLogin::with(MailSecurity::ImplicitTls, factory, server_cert()));
    let port = server.settings().port;
    (login.clone(), StreamAccount { grant: Grant::new().own("localhost", &[port]), login, who: String::new() })
}

// spec: EXT-085, EXT-042
#[test]
fn ext_085_the_mail_client_goes_on_over_a_stream_the_host_signed_in() {
    use crate::mail::imap_client::{Client, Limits};
    let server = crate::mail::imap_fake_tests::FakeServer::start(MailSecurity::ImplicitTls);
    server.state().password = MARKER.into();
    server.state().add_folder("INBOX", &[]);
    server.state().add_folder("Archive", &[]);
    let port = server.settings().port;
    let (_, account) = imap_account(&server);
    let stream = stream::open(&account, Kind::Imap, "localhost", port).unwrap();
    // the client takes the stream as it is after the sign-in, asks for what the server offers now and goes on
    let mut client = Client::from_signed_in(stream, &Limits::default()).unwrap();
    assert!(client.has_capability("IMAP4rev1"), "the capabilities were asked for again");
    let names: Vec<String> = client.list_folders().unwrap().into_iter().map(|f| f.name).collect();
    assert!(names.iter().any(|n| n == "INBOX") && names.iter().any(|n| n == "Archive"), "{names:?}");
    assert!(client.examine("INBOX").is_ok());
    client.logout();
    let verbs = server.state().verbs();
    assert_eq!(verbs.iter().filter(|v| v.starts_with("AUTHENTICATE") || v.starts_with("LOGIN")).count(), 1, "the host signed in once: {verbs:?}");
    assert!(!verbs.iter().any(|v| v.contains(MARKER)), "{verbs:?}");
}

// spec: EXT-085
#[test]
fn ext_085_a_failed_sign_in_keeps_the_kind_the_mail_client_gave_it() {
    use crate::mail::imap_client::ImapError;
    let server = crate::mail::imap_fake_tests::FakeServer::start(MailSecurity::ImplicitTls);
    server.state().password = "right-pw".into();
    let port = server.settings().port;
    let (login, account) = imap_account(&server);
    server.state().password = "changed-pw".into();
    // a refused sign-in is an auth error for the sync (it asks for a new password), not a broken connection
    let words = stream::open(&account, Kind::Imap, "localhost", port).err().unwrap();
    assert!(words.contains("sign-in failed"), "{words}");
    assert!(matches!(login.take_failure(), Some(ImapError::Auth(_))));
    assert!(login.take_failure().is_none(), "the error is taken once");
    // a server that is not the account's own is refused by the grant before anything is opened: words only, no kind
    let before = server.state().connections;
    let e = stream::open(&account, Kind::Imap, "evil.example", port).err().unwrap();
    assert!(e.contains("may not connect") && login.take_failure().is_none(), "{e}");
    assert_eq!(server.state().connections, before);
}

// spec: EXT-085
#[test]
fn ext_085_open_imap_names_the_connection_errors_as_the_mail_client_does() {
    use crate::mail::imap_client::{ConnectSettings, ImapError};
    let closed = crate::http_curl::tests::closed_port();
    let settings = ConnectSettings { host: "localhost".into(), port: closed.port, security: MailSecurity::ImplicitTls, limits: Default::default() };
    let auth: Arc<dyn AuthFactory> = Arc::new(PasswordAuth { user: "ada".into(), password: MARKER.into() });
    let e = crate::mail::host_connect::open_imap(&settings, auth.clone()).err().unwrap();
    assert!(matches!(e, ImapError::Connection(_)), "{e}");
    assert!(!e.to_string().contains(MARKER));
    // the pretend server's certificate is not trusted by the system: the real path says so
    let server = crate::mail::imap_fake_tests::FakeServer::start(MailSecurity::ImplicitTls);
    let e = crate::mail::host_connect::open_imap(&server.settings(), auth).err().unwrap();
    assert!(matches!(e, ImapError::Tls(_)), "{e}");
}

// spec: EXT-085, EXT-060
#[test]
fn ext_085_the_mail_sender_goes_on_over_a_stream_the_host_signed_in_and_sends() {
    use crate::mail::smtp_client::{Smtp, SmtpError};
    for security in [MailSecurity::ImplicitTls, MailSecurity::StartTls] {
        let server = FakeSmtp::start(security);
        server.state().password = MARKER.into();
        let port = server.port;
        let account = smtp_account(security, port, MARKER);
        let stream = stream::open(&account, Kind::Smtp, "localhost", port).unwrap();
        let mut smtp = Smtp::from_signed_in(stream, &server.settings()).unwrap();
        assert!(smtp.has_capability("8BITMIME"), "EHLO was said again after the sign-in");
        smtp.send("ada@example.com", &["bob@example.com".to_string()], b"Subject: hi\r\n\r\nhello\r\n").unwrap();
        smtp.quit();
        let state = server.state();
        assert_eq!(state.received.len(), 1, "{security:?}");
        assert_eq!(state.auths.len(), 1, "the host signed in once");
        assert!(!state.commands.iter().any(|c| c.contains(MARKER)));
    }
    // a refused sign-in is an auth error for the sender
    let server = FakeSmtp::start(MailSecurity::ImplicitTls);
    server.state().password = MARKER.into();
    let port = server.port;
    let factory: Factory = Arc::new(|_, _| Ok(Arc::new(PasswordAuth { user: "ada".into(), password: "WRONG".into() }) as Arc<dyn AuthFactory>));
    let login = Arc::new(crate::mail::host_connect::SmtpLogin::with(MailSecurity::ImplicitTls, factory, server_cert()));
    let account = StreamAccount { grant: Grant::new().own("localhost", &[port]), login: login.clone(), who: String::new() };
    assert!(stream::open(&account, Kind::Smtp, "localhost", port).is_err());
    assert!(matches!(login.take_failure(), Some(SmtpError::Auth(_))));
}

/// A login that opens nothing and keeps the addresses the host gave it.
struct Recorder {
    seen: std::sync::Mutex<Vec<Vec<std::net::IpAddr>>>,
}

impl StreamLogin for Recorder {
    fn offers(&self, _: Kind) -> bool {
        true
    }

    fn open(&self, _: Kind, _: &str, _: u16, addrs: &[std::net::IpAddr]) -> Result<Stream, String> {
        self.seen.lock().unwrap().push(addrs.to_vec());
        Err("recorded".into())
    }
}

fn recorder() -> Arc<Recorder> {
    Arc::new(Recorder { seen: std::sync::Mutex::new(Vec::new()) })
}

// spec: SEC-066, SEC-050
#[test]
fn sec_066_a_stream_to_a_stranger_goes_only_to_the_public_address_that_was_checked() {
    let ip = |s: &str| s.parse::<std::net::IpAddr>().unwrap();
    crate::netguard::ENFORCE.with(|e| e.set(true));
    let login = recorder();
    let stranger = StreamAccount { grant: Grant::new().extra("93.184.216.34", &[443]).extra("127.0.0.1", &[443]).extra("192.168.1.5", &[443]).extra("[::1]", &[443]), login: login.clone(), who: String::new() };
    // a public address passes, and the login is given exactly that address
    assert_eq!(stream::open(&stranger, Kind::Tls, "93.184.216.34", 443).err().as_deref(), Some("recorded"));
    assert_eq!(*login.seen.lock().unwrap(), vec![vec![ip("93.184.216.34")]]);
    // an address on this computer or its network is refused before the login sees anything
    for internal in ["127.0.0.1", "192.168.1.5", "[::1]"] {
        let e = stream::open(&stranger, Kind::Tls, internal, 443).err().unwrap();
        assert!(e.contains("not on the internet"), "{internal}: {e}");
    }
    assert_eq!(login.seen.lock().unwrap().len(), 1, "nothing was opened for an internal address");
    // the account's own server may be on this computer or its network (SEC-060), and is connected to at the address given
    let own = StreamAccount { grant: Grant::new().own("127.0.0.1", &[1143]), login: login.clone(), who: String::new() };
    assert_eq!(stream::open(&own, Kind::Imap, "127.0.0.1", 1143).err().as_deref(), Some("recorded"));
    assert_eq!(login.seen.lock().unwrap().last().unwrap(), &vec![ip("127.0.0.1")]);
    crate::netguard::ENFORCE.with(|e| e.set(false));
}

// spec: SEC-066
#[test]
fn sec_066_a_name_is_resolved_once_and_the_login_gets_every_address_of_it() {
    let login = recorder();
    let own = StreamAccount { grant: Grant::new().own("localhost", &[1143]), login: login.clone(), who: String::new() };
    assert_eq!(stream::open(&own, Kind::Imap, "localhost", 1143).err().as_deref(), Some("recorded"));
    let seen = login.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(!seen[0].is_empty() && seen[0].iter().all(|a| a.is_loopback()), "{seen:?}");
    drop(seen);
    // a name that has no address is refused in words
    let nowhere = StreamAccount { grant: Grant::new().own("no-such-host.invalid", &[1143]), login: login.clone(), who: String::new() };
    let e = stream::open(&nowhere, Kind::Imap, "no-such-host.invalid", 1143).err().unwrap();
    assert!(e.contains("could not be found"), "{e}");
    assert_eq!(login.seen.lock().unwrap().len(), 1);
}

// spec: SEC-066
#[test]
fn sec_066_the_mail_client_connects_to_the_addresses_it_is_given_and_to_no_other() {
    use crate::mail::imap_client::{tcp_connect, ConnectSettings, Limits};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    // the name says one thing and the pinned address another: the connection follows the address
    let settings = ConnectSettings { host: "elsewhere.invalid".into(), port, security: MailSecurity::ImplicitTls, limits: Limits::default() };
    let tcp = tcp_connect(&settings, &["127.0.0.1".parse().unwrap()]).unwrap();
    assert_eq!(tcp.peer_addr().unwrap().ip().to_string(), "127.0.0.1");
    assert!(crate::test_net::accept(&listener).is_ok());
    // no address: no connection, and no lookup of the name
    assert!(tcp_connect(&settings, &[]).is_err());
}

// spec: SEC-078
#[test]
fn sec_078_connecting_to_one_address_gives_up_after_10_s_for_the_host_and_its_own_mail_alike() {
    assert_eq!(crate::connect::CONNECT_TIMEOUT, std::time::Duration::from_secs(10));
    assert_eq!(crate::mail::imap_client::Limits::default().connect_timeout, crate::connect::CONNECT_TIMEOUT);
}
