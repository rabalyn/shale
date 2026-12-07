//! The CalDAV client against a scripted HTTP server on a loopback port (`http_curl::tests::mock_http_with`):
//! redirects and error statuses of discovery, saving and deleting, and answers that are not HTTP
//! at all. No container is needed; the real-server suite is `env_tests.rs`.

use crate::calendar::dav;
use crate::calendar::ics::{self, Event};
use crate::http_curl::tests::{closed_port, mock_http_with};
use crate::http_curl::{self, Account};
use std::io::{Read, Write};
use std::net::TcpListener;

fn has_curl() -> bool {
    std::process::Command::new("curl").arg("--version").output().is_ok()
}

fn acct(url: &str) -> Account {
    Account { url: url.into(), username: "ada".into(), password: "pw".into() }
}

const EMPTY: &str = r#"<d:multistatus xmlns:d="DAV:"/>"#;

/// An answer that lists one calendar at `/dav/work/`.
fn calendar_answer() -> String {
    r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:href>/dav/work/</d:href><d:propstat><d:prop><d:displayname>Work</d:displayname><d:resourcetype><d:collection/><c:calendar/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#.into()
}

fn redirect(status: u16, to: &str) -> (u16, String, String) {
    (status, format!("Location: {to}\r\n"), String::new())
}

fn event() -> Event {
    Event { uid: "ev1".into(), summary: "Lunch".into(), start: 1_800_000_000, end: 1_800_001_800, ..Default::default() }
}

/// A server that answers every request (`n` of them) with this status and body.
fn answering(n: usize, status: u16, body: &'static str) -> (String, std::thread::JoinHandle<Vec<String>>) {
    mock_http_with(n, move |_, _, _, _| (status, String::new(), body.into()))
}

/// A server that sends `bytes` to the first connection, whatever it asks, and hangs up.
fn raw_server(bytes: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    let h = std::thread::spawn(move || {
        let (mut s, _) = crate::test_net::accept(&l).unwrap();
        let mut buf = [0u8; 4096];
        let _ = s.read(&mut buf);
        s.write_all(&bytes).unwrap();
    });
    (base, h)
}

// spec: CAL-019
#[test]
fn discovery_says_in_words_what_the_server_answered() {
    if !has_curl() {
        return;
    }
    // (status of the answer, its body, requests it takes, words in the error)
    for (status, body, requests, words) in [
        (401, "", 1, "refused the user name or password"),
        (403, "", 1, "refused the user name or password"),
        (404, "", 2, "nothing found at this address (404)"),
        (500, "", 1, "status 500"),
        (503, "busy", 1, "status 503"),
        (200, "this is not xml at all", 2, "could not be read"),
        (200, "<html><body>Welcome", 2, "could not be read"),
        (207, EMPTY, 3, "no calendars with events found"),
    ] {
        let (base, h) = answering(requests, status, body);
        let err = dav::discover(&acct(&format!("{base}/"))).unwrap_err();
        assert!(err.contains(words), "{status}: {err}");
        let seen = h.join().unwrap();
        assert_eq!(seen.len(), requests, "{status}: {seen:?}");
        if requests > 1 {
            assert_eq!(seen[1], "PROPFIND /.well-known/caldav", "{status}: the well-known address is tried second");
        }
    }
}

// spec: CAL-019
#[test]
fn discovery_asks_the_well_known_address_when_the_first_is_not_found() {
    if !has_curl() {
        return;
    }
    for first in [404, 405] {
        let (base, h) = mock_http_with(2, move |_, path, _, _| if path == "/.well-known/caldav" { (207, String::new(), calendar_answer()) } else { (first, String::new(), String::new()) });
        let found = dav::discover(&acct(&format!("{base}/"))).unwrap();
        assert_eq!(found.len(), 1, "{first}");
        assert_eq!(found[0].url, format!("{base}/dav/work/"));
        assert_eq!(h.join().unwrap(), vec!["PROPFIND /".to_string(), "PROPFIND /.well-known/caldav".into()]);
    }
}

// spec: CAL-019
#[test]
fn discovery_follows_each_kind_of_redirect_on_the_same_server() {
    if !has_curl() {
        return;
    }
    for status in [301, 302, 307, 308] {
        // the entered address is sent on
        let (base, h) = mock_http_with(2, move |_, path, _, _| if path == "/" { redirect(status, "/dav/") } else { (207, String::new(), calendar_answer()) });
        let found = dav::discover(&acct(&format!("{base}/"))).unwrap();
        assert_eq!(found[0].url, format!("{base}/dav/work/"), "{status}");
        assert_eq!(h.join().unwrap(), vec!["PROPFIND /".to_string(), "PROPFIND /dav/".into()], "{status}: the method stays PROPFIND");
        // the well-known address is sent on (the usual way hosted services do it)
        let (base, h) = mock_http_with(3, move |_, path, _, _| match path {
            "/" => (404, String::new(), String::new()),
            "/.well-known/caldav" => redirect(status, "/dav/"),
            _ => (207, String::new(), calendar_answer()),
        });
        let found = dav::discover(&acct(&format!("{base}/"))).unwrap();
        assert_eq!(found[0].url, format!("{base}/dav/work/"), "{status}");
        assert_eq!(h.join().unwrap().last().unwrap(), "PROPFIND /dav/", "{status}");
    }
}

// spec: CAL-019, SEC-001, SEC-066
#[test]
fn a_redirect_to_another_server_is_not_followed_and_never_gets_the_password() {
    if !has_curl() {
        return;
    }
    for status in [301, 302, 307, 308] {
        // "another server" is the same computer on another port; it is not on the list of the account, so it is not asked
        // (nothing listens there: a request would be "could not connect", not the question)
        let other = closed_port();
        let target = format!("http://127.0.0.1:{}/dav/", other.port);
        let (base, h) = mock_http_with(1, move |_, _, _, _| redirect(status, &target));
        let err = dav::discover(&acct(&format!("{base}/"))).unwrap_err();
        assert!(err.contains("approve") && err.contains(&format!("127.0.0.1:{}", other.port)), "{status}: {err}");
        assert_eq!(h.join().unwrap().len(), 1);
    }
}

// spec: CAL-019, SEC-001
#[test]
fn redirects_that_are_not_allowed_are_refused() {
    if !has_curl() {
        return;
    }
    // to a scheme that is neither http nor https: nothing is requested there
    let (base, h) = mock_http_with(1, |_, _, _, _| redirect(301, "ftp://127.0.0.1/x"));
    let err = http_curl::request_with("GET", &format!("{base}/x"), &[], "", &acct(&base)).unwrap_err();
    assert!(err.contains("redirected to an address that is not allowed"), "{err}");
    h.join().unwrap();
    // a redirect that never ends stops after 10 follow-ups and is an error in words (CAL-030)
    let (base, h) = mock_http_with(11, |_, path, _, _| redirect(302, &format!("{path}x")));
    let err = http_curl::request_with("GET", &format!("{base}/a"), &[], "", &acct(&base)).unwrap_err();
    assert!(err.contains("redirect loop"), "{err}");
    assert_eq!(h.join().unwrap().len(), 11);
}

// spec: CAL-019, SEC-001
#[test]
fn a_redirect_is_not_followed_when_the_caller_says_so_and_an_access_token_stays_home() {
    if !has_curl() {
        return;
    }
    let (base, h) = mock_http_with(1, |_, _, _, _| redirect(307, "/elsewhere"));
    let r = http_curl::request_opts("POST", &format!("{base}/token"), &[], "a=b", &acct(&base), false).unwrap();
    assert_eq!((r.status, r.url), (307, format!("{base}/token")), "the answer is the redirect itself");
    assert_eq!(h.join().unwrap(), vec!["POST /token".to_string()]);
    // a bearer token is never sent on to another server, even a granted one (SEC-066); this one is not granted: it is a
    // question and the server is not asked at all (SEC-051)
    let target = "http://127.0.0.1:9/x".to_string();
    let (base, h) = mock_http_with(1, move |_, _, _, _| redirect(302, &target));
    let err = http_curl::request_with("GET", &format!("{base}/x"), &["Authorization: Bearer secret"], "", &acct("")).unwrap_err();
    assert!(err.contains("approve") && err.contains("127.0.0.1:9"), "{err}");
    h.join().unwrap();
}

// spec: CAL-020
#[test]
fn saving_names_what_the_server_refused() {
    if !has_curl() {
        return;
    }
    let e = event();
    // (status, creating, words)
    for (status, creating, words) in [
        (401, true, "refused the user name or password"),
        (403, true, "permission to write"),
        (405, true, "read-only"),
        (501, true, "read-only"),
        (412, true, "same ID already exists"),
        (412, false, "changed on the server meanwhile"),
        (415, true, "doesn't accept events"),
        (507, true, "no space left"),
        (500, true, "status 500"),
        (404, false, "status 404"),
        (502, false, "status 502"),
    ] {
        let (base, h) = answering(1, status, "garbage <<<");
        let cal = format!("{base}/cal/");
        let existing = format!("{base}/cal/ev1.ics");
        let r = dav::put_event(&cal, &acct(&cal), std::slice::from_ref(&e), if creating { None } else { Some((existing.as_str(), Some("\"v1\""))) }, &[]);
        let err = r.unwrap_err();
        assert!(err.contains(words), "{status}: {err}");
        assert_eq!(h.join().unwrap().len(), 1, "{status}: one request, no retry");
    }
}

// spec: CAL-020
#[test]
fn a_save_that_is_sent_on_keeps_its_body() {
    if !has_curl() {
        return;
    }
    for status in [307, 308] {
        let (base, h) =
            mock_http_with(2, move |_, path, _, body| if path.starts_with("/old/") { redirect(status, "/new/ev1.ics") } else { (if body.contains("SUMMARY:Lunch") { 201 } else { 400 }, "ETag: \"n1\"\r\n".into(), String::new()) });
        let cal = format!("{base}/old/");
        let (href, etag) = dav::put_event(&cal, &acct(&cal), &[event()], None, &[]).unwrap();
        assert!(href.starts_with(&format!("{base}/old/")), "the event's address is the one Shale chose: {href}");
        assert_eq!(etag.as_deref(), Some("\"n1\""));
        let seen = h.join().unwrap();
        assert!(seen[1].starts_with("PUT /new/"), "{status}: the body went along to the new place: {seen:?}");
    }
}

// spec: CAL-020
#[test]
fn deleting_names_what_the_server_refused() {
    if !has_curl() {
        return;
    }
    // with a version tag the DELETE is the only request
    for (status, words) in
        [(200, ""), (204, ""), (404, ""), (410, ""), (401, "refused the user name or password"), (403, "permission to write"), (405, "read-only"), (412, "changed on the server meanwhile"), (500, "status 500"), (507, "no space left")]
    {
        let (base, h) = answering(1, status, "garbage");
        let a = acct(&format!("{base}/cal/"));
        let r = dav::delete_event(&format!("{base}/cal/ev1.ics"), &a, Some("\"v1\""), &[]);
        if words.is_empty() {
            r.unwrap_or_else(|e| panic!("{status}: {e}"));
        } else {
            let err = r.unwrap_err();
            assert!(err.contains(words), "{status}: {err}");
        }
        assert_eq!(h.join().unwrap().len(), 1, "{status}");
    }
}

// spec: CAL-020, CAL-016
#[test]
fn deleting_without_a_version_tag_reads_first_and_names_what_went_wrong() {
    if !has_curl() {
        return;
    }
    const ICS: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:ev1\r\nDTSTART:20261113T090000Z\r\nSUMMARY:Lunch\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let before = ics::parse_ics(ICS);
    // the look at the event fails: no DELETE follows
    for (status, words) in [(401, "refused the user name or password"), (403, "could not check the event on the server first"), (500, "status 500")] {
        let (base, h) = answering(1, status, "");
        let err = dav::delete_event(&format!("{base}/cal/ev1.ics"), &acct(&format!("{base}/cal/")), None, &before).unwrap_err();
        assert!(err.contains(words), "{status}: {err}");
        assert_eq!(h.join().unwrap(), vec!["GET /cal/ev1.ics".to_string()]);
    }
    // gone already: nothing to delete
    for status in [404, 410] {
        let (base, h) = answering(1, status, "");
        dav::delete_event(&format!("{base}/cal/ev1.ics"), &acct(&format!("{base}/cal/")), None, &before).unwrap();
        assert_eq!(h.join().unwrap().len(), 1, "{status}");
    }
    // it reads, is the same, and the DELETE is refused
    for (status, words) in [(412, "changed on the server meanwhile"), (403, "permission to write"), (500, "status 500")] {
        let (base, h) = mock_http_with(2, move |m, _, _, _| if m == "GET" { (200, String::new(), ICS.into()) } else { (status, String::new(), String::new()) });
        let err = dav::delete_event(&format!("{base}/cal/ev1.ics"), &acct(&format!("{base}/cal/")), None, &before).unwrap_err();
        assert!(err.contains(words), "{status}: {err}");
        assert_eq!(h.join().unwrap(), vec!["GET /cal/ev1.ics".to_string(), "DELETE /cal/ev1.ics".into()]);
    }
    // what it reads is rubbish: not the event Shale read, so nothing is deleted
    let (base, h) = answering(1, 200, "<<< not a calendar >>>");
    let err = dav::delete_event(&format!("{base}/cal/ev1.ics"), &acct(&format!("{base}/cal/")), None, &before).unwrap_err();
    assert!(err.contains("changed on the server meanwhile"), "{err}");
    assert_eq!(h.join().unwrap().len(), 1);
}

// spec: CAL-020, SEC-001
#[test]
fn a_delete_sent_to_another_server_by_a_redirect_asks_for_the_right_address() {
    if !has_curl() {
        return;
    }
    // another server is not on the account's list: it is a question and is not asked (nothing listens there)
    let other = closed_port();
    let target = format!("http://127.0.0.1:{}/cal/ev1.ics", other.port);
    let (base, h) = mock_http_with(1, move |_, _, _, _| redirect(301, &target));
    let err = dav::delete_event(&format!("{base}/cal/ev1.ics"), &acct(&format!("{base}/cal/")), Some("\"v1\""), &[]).unwrap_err();
    assert!(err.contains("approve") && err.contains("the server's address"), "{err}");
    h.join().unwrap();
    // on the same server a redirect is followed with the method kept
    let (base, h) = mock_http_with(2, |_, path, _, _| if path == "/cal/ev1.ics" { redirect(308, "/moved/ev1.ics") } else { (204, String::new(), String::new()) });
    dav::delete_event(&format!("{base}/cal/ev1.ics"), &acct(&format!("{base}/cal/")), Some("\"v1\""), &[]).unwrap();
    assert_eq!(h.join().unwrap(), vec!["DELETE /cal/ev1.ics".to_string(), "DELETE /moved/ev1.ics".into()]);
}

// spec: CAL-019
#[test]
fn an_answer_that_is_not_http_is_an_error() {
    if !has_curl() {
        return;
    }
    for bytes in [&b"this is not http\r\n"[..], &b""[..], &b"HTTP/1.1 2"[..]] {
        let (base, h) = raw_server(bytes.to_vec());
        let err = dav::discover(&acct(&format!("{base}/"))).unwrap_err();
        assert!(!err.is_empty(), "{bytes:?}");
        h.join().unwrap();
    }
    // nobody listens at all
    let down = closed_port();
    let err = dav::discover(&acct(&format!("http://127.0.0.1:{}/", down.port))).unwrap_err();
    assert!(!err.is_empty());
}

// spec: SEC-001
#[test]
fn bad_requests_are_refused_before_anything_is_sent() {
    let a = acct("http://127.0.0.1:1/");
    let url = "http://127.0.0.1:1/";
    assert!(http_curl::request_bytes("get", url, &[], "", &a, 10).unwrap_err().contains("bad request method"));
    assert!(http_curl::request_bytes("", url, &[], "", &a, 10).unwrap_err().contains("bad request method"));
    let colon = Account { username: "a:b".into(), ..a.clone() };
    assert!(http_curl::request_bytes("GET", url, &[], "", &colon, 10).unwrap_err().contains("user name"));
    let nul = Account { password: "a\0b".into(), ..a.clone() };
    assert!(http_curl::request_bytes("GET", url, &[], "", &nul, 10).unwrap_err().contains("NUL"));
    assert!(http_curl::request_bytes("PUT", url, &[], "a\0b", &a, 10).unwrap_err().contains("NUL"));
}

// spec: SEC-001
#[test]
fn an_answer_bigger_than_allowed_is_an_error_and_a_small_one_keeps_its_headers() {
    if !has_curl() {
        return;
    }
    let (base, h) = mock_http_with(2, |_, _, _, _| (200, "ETag: \"abc\"\r\n".into(), "x".repeat(5000)));
    let err = http_curl::request_bytes("GET", &format!("{base}/big"), &[], "", &acct(&base), 1000);
    assert!(err.unwrap_err().contains("bigger than 1000 bytes"));
    let ok = http_curl::request_bytes("GET", &format!("{base}/big"), &[], "", &acct(&base), 10_000).unwrap();
    assert_eq!((ok.status, ok.body.len(), ok.etag.as_deref(), ok.content_type.as_deref()), (200, 5000, Some("\"abc\""), Some("application/xml")));
    h.join().unwrap();
}

// spec: CAL-030
#[test]
fn a_redirect_loop_is_named_and_not_shown_as_its_last_status() {
    if !has_curl() {
        return;
    }
    // ten redirects are followed and the eleventh answer ends it
    let (base, h) = mock_http_with(11, |_, _, _, _| redirect(302, "/again"));
    let url = format!("{base}/loop");
    let err = http_curl::request_bytes("GET", &url, &[], "", &acct(&base), 10_000).unwrap_err();
    assert!(err.contains("redirect loop"), "{err}");
    h.join().unwrap();
    let (base, h) = mock_http_with(11, |_, _, _, _| redirect(302, "/again"));
    let err = dav::discover(&acct(&format!("{base}/"))).unwrap_err();
    assert!(err.contains("redirect loop") && !err.contains("302"), "{err}");
    h.join().unwrap();
}

// spec: CAL-030
#[test]
fn an_empty_reply_a_refused_connection_and_a_cut_short_answer_are_named() {
    if !has_curl() {
        return;
    }
    // a server that hangs up on every connection without an answer: a read is asked twice (EXT-084), then the person is told
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    let h = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut s, _) = crate::test_net::accept(&l).unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
        }
    });
    let err = http_curl::request_bytes("GET", &format!("{base}/"), &[], "", &acct(&base), 10_000).unwrap_err();
    assert!(err.contains("closed the connection without an answer"), "{err}");
    h.join().unwrap();

    // nobody listens at this port
    let down = closed_port();
    let base = format!("http://127.0.0.1:{}", down.port);
    let err = http_curl::request_bytes("GET", &format!("{base}/"), &[], "", &acct(&base), 10_000).unwrap_err();
    assert!(err.contains("could not connect"), "{err}");

    // a 200 with a body that stops before its announced length is not a success
    let (base, h) = raw_server(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nabc".to_vec());
    let err = http_curl::request_bytes("GET", &format!("{base}/"), &[], "", &acct(&base), 10_000).unwrap_err();
    assert!(err.contains("cut short"), "{err}");
    h.join().unwrap();
}

// spec: SEC-060
#[test]
fn sec_060_a_confined_curl_reaches_a_public_host_by_its_name() {
    use std::net::ToSocketAddrs;
    if !has_curl() {
        eprintln!("SKIPPED: curl is not installed");
        return;
    }
    // unconfined, in this process: when the name does not resolve here, there is nothing to compare with
    if ("api.github.com", 443).to_socket_addrs().map_or(true, |mut a| a.next().is_none()) {
        eprintln!("SKIPPED: api.github.com does not resolve without the sandbox either (no network)");
        return;
    }
    let none = Account { url: String::new(), username: String::new(), password: crate::secret::Secret::default() };
    // any answer counts as reached; a name that is not found (curl 6), no connection (7) or a timeout (28) is the failure
    let got = http_curl::request_bytes("GET", "https://api.github.com/", &["Accept: application/json"], "", &none, 1 << 20);
    assert!(got.is_ok(), "a confined curl reaches the host by its name: {:?}", got.err());
}

/// What the server saw of the login of each request: whether it had the Basic header of `ada:pw`.
type Logins = std::sync::Arc<std::sync::Mutex<Vec<bool>>>;

fn has_login(headers: &str) -> bool {
    // `YWRhOnB3` is base64 of `ada:pw`
    headers.to_ascii_lowercase().contains("authorization: basic ywrhonb3")
}

// spec: EXT-084, EXT-042, SEC-070
#[test]
fn ext_084_caldav_sends_through_the_connection_service_with_the_login_added_there_for_its_own_server() {
    if !has_curl() {
        return;
    }
    let seen: Logins = Default::default();
    let log = seen.clone();
    let (base, h) = mock_http_with(1, move |_, _, headers, body| {
        log.lock().unwrap().push(has_login(headers) && headers.contains("Depth: 0") && headers.to_ascii_lowercase().contains("content-type: application/xml") && body == "<x/>");
        (207, String::new(), calendar_answer())
    });
    let r = dav::request("PROPFIND", &format!("{base}/dav/"), "0", "<x/>", &acct(&base)).unwrap();
    assert_eq!((r.status, r.url.as_str()), (207, format!("{base}/dav/").as_str()));
    h.join().unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![true], "the host added the login, and the caller's headers and body went along");
    // an account without a user name sends no login (a server that needs none)
    let seen: Logins = Default::default();
    let log = seen.clone();
    let (base, h) = mock_http_with(1, move |_, _, headers, _| {
        log.lock().unwrap().push(headers.to_ascii_lowercase().contains("authorization"));
        (207, String::new(), EMPTY.into())
    });
    let none = Account { url: base.clone(), username: String::new(), password: Default::default() };
    assert_eq!(dav::request("PROPFIND", &format!("{base}/"), "0", "<x/>", &none).unwrap().status, 207);
    h.join().unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![false]);
}

// spec: EXT-084, SEC-066
#[test]
fn ext_084_discovery_keeps_the_login_on_the_same_server_and_never_takes_it_to_another() {
    if !has_curl() {
        return;
    }
    // .well-known redirects on the same server: the login goes along, and the calendars are found
    let seen: Logins = Default::default();
    let log = seen.clone();
    let (base, h) = mock_http_with(3, move |_, path, headers, _| {
        log.lock().unwrap().push(has_login(headers));
        match path {
            "/.well-known/caldav" => (301, "Location: /dav/\r\n".into(), String::new()),
            "/dav/" => (207, String::new(), calendar_answer()),
            _ => (404, String::new(), String::new()),
        }
    });
    let found = dav::discover(&acct(&base)).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].url, format!("{base}/dav/work/"));
    h.join().unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![true, true, true], "every request of the discovery carried the login");
    // a redirect to another server is a question, not a request: nothing goes there and there is no login in the words
    let closed = closed_port();
    let other = format!("http://127.0.0.1:{}/x", closed.port);
    let (base, h) = mock_http_with(2, move |_, path, _, _| match path {
        "/.well-known/caldav" => (301, format!("Location: {other}\r\n"), String::new()),
        _ => (404, String::new(), String::new()),
    });
    let err = dav::discover(&acct(&base)).unwrap_err();
    assert!(err.contains("approve") && !err.contains("pw") && !err.contains("ada:"), "{err}");
    h.join().unwrap();
}

/// What a server did to the first `PUT` whose answer it then dropped.
#[derive(Clone, Copy, PartialEq)]
enum Fate {
    /// the write was saved, only its answer was lost
    Saved,
    /// nothing was saved
    Nothing,
    /// nothing of ours was saved, and somebody else's edit is there with a new version tag
    SomebodyElse,
}

const OLD_EVENT: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:ev1\r\nDTSTART:20300101T090000Z\r\nDTEND:20300101T100000Z\r\nSUMMARY:Old\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
const THEIR_EVENT: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:ev1\r\nDTSTART:20300101T090000Z\r\nDTEND:20300101T100000Z\r\nSUMMARY:Theirs\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

/// A CalDAV server with one event file (`held`: its version tag and text; none: not there) and its log, one line per request.
/// The first `PUT` is done as `fate` says and then the connection is dropped before any answer; later ones are answered
/// (`412` when their `If-Match` / `If-None-Match` does not hold). A `GET` returns the file.
fn lossy_server(held: Option<(&'static str, String)>, fate: Fate, requests: usize) -> (String, std::thread::JoinHandle<Vec<String>>) {
    use std::io::BufRead;
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let h = std::thread::spawn(move || {
        let (mut file, mut puts, mut seen) = (held, 0, Vec::new());
        for stream in l.incoming().take(requests) {
            let mut s = stream.unwrap();
            let mut r = std::io::BufReader::new(s.try_clone().unwrap());
            let mut first = String::new();
            r.read_line(&mut first).unwrap();
            let (mut len, mut cond) = (0usize, String::new());
            loop {
                let mut h = String::new();
                r.read_line(&mut h).unwrap();
                if h.trim().is_empty() {
                    break;
                }
                let lower = h.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
                if lower.starts_with("if-match:") || lower.starts_with("if-none-match:") {
                    cond = h.trim().to_string();
                }
            }
            let mut body = vec![0u8; len];
            r.read_exact(&mut body).unwrap();
            let body = String::from_utf8_lossy(&body).into_owned();
            let method = first.split_whitespace().next().unwrap().to_string();
            seen.push(format!("{method} [{cond}]"));
            let reply = |status: &str, tag: &str, text: &str| format!("HTTP/1.1 {status}\r\nETag: {tag}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
            let answer = if method == "GET" {
                match &file {
                    Some((tag, text)) => reply("200 OK", tag, text),
                    None => reply("404 Not Found", "\"none\"", ""),
                }
            } else {
                puts += 1;
                let holds = match (&file, cond.to_ascii_lowercase().as_str()) {
                    (None, "if-none-match: *") => true,
                    (Some((tag, _)), c) => c == format!("if-match: {tag}").to_ascii_lowercase(),
                    _ => false,
                };
                if puts == 1 {
                    match fate {
                        Fate::Saved if holds => file = Some(("\"v2\"", body)),
                        Fate::SomebodyElse => file = Some(("\"v9\"", THEIR_EVENT.into())),
                        _ => {}
                    }
                    continue; // dropped: no answer
                }
                if holds {
                    file = Some(("\"v3\"", body));
                    reply("204 No Content", "\"v3\"", "")
                } else {
                    reply("412 Precondition Failed", "\"x\"", "")
                }
            };
            s.write_all(answer.as_bytes()).unwrap();
        }
        seen
    });
    (base, h)
}

// spec: EXT-084
#[test]
fn ext_084_a_change_whose_answer_was_lost_after_it_was_saved_is_done_and_never_a_false_conflict() {
    if !has_curl() {
        return;
    }
    // the server saved the PUT (new version "v2") and dropped the connection; the client reads the file back, sees its own
    // event under another version, and is done: no second PUT, no 412
    let (base, h) = lossy_server(Some(("\"v1\"", OLD_EVENT.into())), Fate::Saved, 2);
    let (cal, href) = (format!("{base}/cal/"), format!("{base}/cal/ev1.ics"));
    let (got_href, etag) = dav::put_event(&cal, &acct(&cal), &[event()], Some((&href, Some("\"v1\""))), &[]).expect("done, not a conflict");
    assert_eq!((got_href, etag.as_deref()), (href, Some("\"v2\"")));
    assert_eq!(h.join().unwrap(), ["PUT [If-Match: \"v1\"]", "GET []"]);
}

// spec: EXT-084
#[test]
fn ext_084_a_change_whose_answer_was_lost_before_it_was_saved_is_sent_once_more() {
    if !has_curl() {
        return;
    }
    let (base, h) = lossy_server(Some(("\"v1\"", OLD_EVENT.into())), Fate::Nothing, 3);
    let (cal, href) = (format!("{base}/cal/"), format!("{base}/cal/ev1.ics"));
    let (_, etag) = dav::put_event(&cal, &acct(&cal), &[event()], Some((&href, Some("\"v1\""))), &[]).expect("sent again");
    assert_eq!(etag.as_deref(), Some("\"v3\""));
    assert_eq!(h.join().unwrap(), ["PUT [If-Match: \"v1\"]", "GET []", "PUT [If-Match: \"v1\"]"]);
}

// spec: EXT-084
#[test]
fn ext_084_a_change_whose_answer_was_lost_while_somebody_else_changed_the_event_is_the_lost_connection_and_not_a_conflict_or_a_success() {
    if !has_curl() {
        return;
    }
    let (base, h) = lossy_server(Some(("\"v1\"", OLD_EVENT.into())), Fate::SomebodyElse, 2);
    let (cal, href) = (format!("{base}/cal/"), format!("{base}/cal/ev1.ics"));
    let err = dav::put_event(&cal, &acct(&cal), &[event()], Some((&href, Some("\"v1\""))), &[]).unwrap_err();
    assert!(http_curl::is_lost_answer(&err), "the first error is told, not a 412: {err}");
    assert_eq!(h.join().unwrap(), ["PUT [If-Match: \"v1\"]", "GET []"], "nothing was sent again over their edit");
}

// spec: EXT-084
#[test]
fn ext_084_a_new_event_whose_answer_was_lost_is_found_or_sent_once_more() {
    if !has_curl() {
        return;
    }
    // saved, answer lost: the event is there with the ID that was sent, so it is done
    let (base, h) = lossy_server(None, Fate::Saved, 2);
    let cal = format!("{base}/cal/");
    let (href, etag) = dav::put_event(&cal, &acct(&cal), &[event()], None, &[]).expect("created");
    assert_eq!((href, etag.as_deref()), (format!("{base}/cal/ev1.ics"), Some("\"v2\"")));
    assert_eq!(h.join().unwrap(), ["PUT [If-None-Match: *]", "GET []"]);
    // not saved: it is not there (404), and is sent once more
    let (base, h) = lossy_server(None, Fate::Nothing, 3);
    let cal = format!("{base}/cal/");
    let (_, etag) = dav::put_event(&cal, &acct(&cal), &[event()], None, &[]).expect("created at the second try");
    assert_eq!(etag.as_deref(), Some("\"v3\""));
    assert_eq!(h.join().unwrap(), ["PUT [If-None-Match: *]", "GET []", "PUT [If-None-Match: *]"]);
    // somebody else's event with another ID is there: the lost connection is told, nothing is sent over it
    let (base, h) = lossy_server(None, Fate::SomebodyElse, 2);
    let cal = format!("{base}/cal/");
    let err = dav::put_event(&cal, &acct(&cal), &[Event { uid: "other".into(), ..event() }], None, &[]).unwrap_err();
    assert!(http_curl::is_lost_answer(&err), "{err}");
    assert_eq!(h.join().unwrap(), ["PUT [If-None-Match: *]", "GET []"]);
}
