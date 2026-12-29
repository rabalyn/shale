//! The request layer on the fake host (EXT-084, EXT-110, EXT-197, EXT-198, SEC-051): what the add-on sends, how it reads an answer, and the
//! words of a status.

use super::*;
use crate::fake_host::{Damage, FakeHost};
use crate::fake_server::{ics, Reply, PASSWORD, SERVER};

const CAL: &str = "/calendars/ada/work/";

// spec: SEC-051, SEC-004
#[test]
fn two_addresses_are_on_the_same_server_when_scheme_host_and_port_agree() {
    assert!(same_server("https://dav.example/a/", "https://DAV.example:443/b"));
    assert!(same_server("http://127.0.0.1:8080/a", "http://127.0.0.1:8080/"));
    assert!(same_server("https://[::1]/a", "https://[::1]:443/b"));
    assert!(!same_server("https://dav.example/", "http://dav.example/"));
    assert!(!same_server("https://dav.example/", "https://dav.example:8443/"));
    assert!(!same_server("https://dav.example/", "https://other.example/"));
    assert!(!same_server("https://dav.example/", "not an address"));
    assert!(!same_server("https://user@dav.example/", "https://dav.example/"), "an address with a user name is no address of the server");
    assert_eq!(host_of("https://Dav.Example/x"), "dav.example");
    assert_eq!(host_of("nonsense"), "nonsense");
}

// spec: SEC-001, CAL-019
#[test]
fn only_https_addresses_and_http_on_this_computer_are_taken() {
    assert!(check_url("https://dav.example/").is_ok());
    for local in ["http://localhost:5232/", "http://127.0.0.1/", "http://[::1]:5232/x", "http://dav.localhost/"] {
        assert!(check_url(local).is_ok(), "{local}");
    }
    assert!(check_url("http://dav.example/").unwrap_err().contains("only https://"));
    assert!(check_url("ftp://dav.example/").is_err());
    assert!(check_url("file:///etc/passwd").is_err());
    assert!(check_url("https://dav.example/a\nb").unwrap_err().contains("spaces or line breaks"));
    assert!(check_url("https://ada:pw@dav.example/").is_err(), "no user name or password in an address");
    assert!(check_url("https:///x").is_err());
}

// spec: EXT-084
#[test]
fn a_failure_is_lost_only_in_the_three_words_of_a_connection_that_broke_without_an_answer() {
    for m in ["the server closed the connection without an answer", "the connection broke while the request was going out", "the connection broke while the answer was coming in"] {
        assert!(Failure::new(m).lost, "{m}");
    }
    for m in ["could not connect to the server — it is down", "the server took too long to answer", "the secure connection failed", ""] {
        assert!(!Failure::new(m).lost, "{m}");
    }
}

// spec: CAL-019, CAL-020
#[test]
fn the_words_of_a_status_are_the_ones_of_the_calendar_rows() {
    assert_eq!(read_words(401), "the server refused the user name or password");
    assert_eq!(read_words(403), read_words(401));
    assert_eq!(read_words(404), "nothing found at this address (404)");
    assert_eq!(read_words(502), "the server answered with status 502");
    for (status, creating, words) in [
        (401, false, "refused the user name or password"),
        (403, false, "you don't have permission to write to this calendar"),
        (405, false, "this calendar is read-only"),
        (501, true, "this calendar is read-only"),
        (412, true, "an event with the same ID already exists in this calendar"),
        (412, false, "changed on the server meanwhile"),
        (415, false, "doesn't accept events"),
        (507, false, "no space left"),
        (500, false, "status 500"),
    ] {
        assert!(write_words(status, creating).contains(words), "{status}: {}", write_words(status, creating));
    }
}

// spec: EXT-197, EXT-094, EXT-084
#[test]
fn a_request_carries_the_account_the_method_the_headers_and_the_body_and_no_login() {
    let mut host = FakeHost::with_calendar();
    let r = Dav::new("acct").xml(&mut host, "PROPFIND", &format!("{SERVER}{CAL}"), "0", "<x/>").unwrap();
    assert_eq!(r.status, 207);
    let sent = host.sent().remove(0);
    assert_eq!((sent.account.as_str(), sent.method.as_str(), sent.body.as_deref(), sent.follow, sent.to_blob), ("acct", "PROPFIND", Some("<x/>"), true, false));
    let header = |n: &str| sent.headers.iter().find(|h| h.name == n).map(|h| h.value.as_str());
    assert_eq!((header("Depth"), header("Content-Type"), header("User-Agent")), (Some("0"), Some("application/xml; charset=utf-8"), Some("Shale")));
    assert!(sent.headers.iter().all(|h| !h.name.eq_ignore_ascii_case("authorization")), "the host adds the login");
    // a body-less request sends no body
    Dav::new("acct").send(&mut host, "GET", &format!("{SERVER}{CAL}x.ics"), &[], "").unwrap();
    assert_eq!(host.sent()[1].body, None);
    // the server accepted the login the host added; a wrong one is a 401, an answer like any other
    host.set_password(&format!("{PASSWORD}x"));
    assert_eq!(Dav::new("acct").send(&mut host, "GET", &format!("{SERVER}{CAL}x.ics"), &[], "").unwrap().status, 401);
}

// spec: EXT-197
#[test]
fn the_version_tag_of_an_answer_is_cleaned_and_a_missing_one_is_none() {
    let mut host = FakeHost::with_calendar();
    host.dav().write(CAL, "a.ics", &ics("a", "A", "20261113"));
    let r = Dav::new("acct").send(&mut host, "GET", &format!("{SERVER}{CAL}a.ics"), &[], "").unwrap();
    assert_eq!((r.status, r.etag.as_deref()), (200, Some("\"e1\"")));
    host.dav().script("GET", "", Reply::Status(200, vec![("etag".into(), "\"x\"\r\nX-Evil: 1".into())], "t".into()));
    let r = Dav::new("acct").send(&mut host, "GET", &format!("{SERVER}{CAL}a.ics"), &[], "").unwrap();
    assert_eq!(r.etag, None, "a tag with a control character is not taken");
    host.dav().no_etags = true;
    host.dav().write(CAL, "b.ics", &ics("b", "B", "20261113"));
    let r = Dav::new("acct").send(&mut host, "GET", &format!("{SERVER}{CAL}b.ics"), &[], "").unwrap();
    assert_eq!(r.etag, None);
}

fn big_event() -> String {
    format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:big\r\nDTSTART:20261113T090000Z\r\nDESCRIPTION:{}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n", "a".repeat(700_000))
}

// spec: EXT-110, EXT-084
#[test]
fn an_answer_of_more_than_one_line_is_read_in_chunks_and_checked() {
    let mut host = FakeHost::with_calendar();
    host.dav().write(CAL, "big.ics", &big_event());
    let url = format!("{SERVER}{CAL}big.ics");
    let r = Dav::new("acct").send(&mut host, "GET", &url, &[], "").unwrap();
    assert_eq!(r.body, big_event());
    assert_eq!(host.reads().len(), 2, "700 000 bytes are two chunks of at most 512 KiB: {:?}", host.reads());
    assert_eq!(host.reads()[1].1, shale_source_protocol::MAX_READ_CHUNK as u64, "the second read starts where the first ended");
    // a body that was changed on the way is an error and never half an answer
    host.set_damage(Damage::Flip);
    let err = Dav::new("acct").send(&mut host, "GET", &url, &[], "").unwrap_err();
    assert!(err.message.contains("not what the host announced"), "{err:?}");
    assert!(!err.lost);
    // a host that keeps nothing (no `http-read`) sends it whole
    let mut host = FakeHost::with_calendar();
    host.set_large_answers(false);
    host.dav().write(CAL, "big.ics", &big_event());
    assert_eq!(Dav::new("acct").send(&mut host, "GET", &url, &[], "").unwrap().body, big_event());
    assert!(host.reads().is_empty());
}

// spec: EXT-084
#[test]
fn a_refusal_of_the_host_and_an_answer_that_is_no_answer_are_failures_in_words() {
    let mut host = FakeHost::with_calendar();
    let err = Dav::new("acct").send(&mut host, "GET", "https://elsewhere.example/x", &[], "").unwrap_err();
    assert!(err.message.contains("may not connect") && !err.lost, "{err:?}");
    let mut host = FakeHost::with_calendar();
    host.refuse.insert("http/request".into(), shale_source_protocol::framing::RpcError::new(shale_source_protocol::framing::INTERNAL_ERROR, "the connection broke while the request was going out"));
    let err = Dav::new("acct").send(&mut host, "PUT", &format!("{SERVER}{CAL}x.ics"), &[], "x").unwrap_err();
    assert!(err.lost, "{err:?}");
}
