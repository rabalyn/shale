//! The token credential and the SMTP and TLS streams of the host-opened connections (EXT-060): a `Token token=` login for
//! the account's own server only, an SMTP stream that is signed in (TLS from the first byte and `STARTTLS`), and a TLS
//! stream with no sign-in for a host of the manifest. The IMAP stream and the older rules are in `tests.rs`.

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
    StreamAccount { grant: Grant::new().own("localhost", &[port]), login: Arc::new(SmtpLogin::with(security, factory, server_cert())) }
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
    assert!(both.open(Kind::Imap, "localhost", port).err().unwrap().contains("no imap connection"));
    let joined = StreamAccount { grant: acct.grant.clone(), login: Arc::new(both) };
    assert!(stream::open(&joined, Kind::Smtp, "localhost", port).is_ok());
}

// spec: EXT-060, EXT-042
#[test]
fn ext_060_a_tls_stream_signs_in_nowhere_and_reaches_a_host_of_the_manifest() {
    let server = FakeSmtp::start(MailSecurity::ImplicitTls);
    let port = server.port;
    let acct = StreamAccount { grant: Grant::new().extra("localhost", &[port]), login: Arc::new(TlsLogin::with(server_cert())) };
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
    let acct = StreamAccount { grant: Grant::new().extra("localhost", &[plain.port]), login: Arc::new(TlsLogin::with(server_cert())) };
    assert!(stream::open(&acct, Kind::Tls, "localhost", plain.port).is_err());
}
