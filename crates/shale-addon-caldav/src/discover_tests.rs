//! Discovery and the state of a calendar on the fake host (CAL-002, CAL-019, SEC-051, EXT-197, EXT-198): the cases of `dav.rs` and
//! `dav_status_tests.rs` that are the add-on's, rewritten on the pretend server.

use super::*;
use crate::fake_host::FakeHost;
use crate::fake_server::{Reply, SERVER};
use crate::http::Dav;
use shale_dav::Multistatus;

fn dav() -> Dav {
    Dav::new("acct")
}

fn entered() -> String {
    format!("{SERVER}/")
}

fn has_login(host: &FakeHost) -> bool {
    host.sent().iter().any(|r| r.headers.iter().any(|h| h.name.eq_ignore_ascii_case("authorization")))
}

const EMPTY: &str = r#"<d:multistatus xmlns:d="DAV:"/>"#;

fn calendar_answer() -> String {
    r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:href>/dav/work/</d:href><d:propstat><d:prop><d:displayname>Work</d:displayname><d:resourcetype><d:collection/><c:calendar/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#.into()
}

fn status(host: &mut FakeHost, n: usize, code: u16, body: &str) {
    for _ in 0..n {
        host.dav().script("", "", Reply::Status(code, Vec::new(), body.into()));
    }
}

// spec: CAL-002, CAL-019, EXT-094, EXT-084
#[test]
fn discovery_goes_from_the_server_by_the_principal_and_the_home_to_the_calendars_and_the_add_on_sends_no_login() {
    let mut host = FakeHost::new();
    host.dav().add_calendar("work").color = Some("#1971c2".into());
    host.dav().add_calendar("holidays").read_only = true;
    host.dav().add_calendar("todo").tasks_only = true;
    let found = discover(&dav(), &mut host, &entered()).unwrap();
    assert_eq!(found.iter().map(|f| (f.name.as_str(), f.read_only, f.color.as_deref())).collect::<Vec<_>>(), [("work", false, Some("#1971c2")), ("holidays", true, None)], "the list of tasks is left out");
    assert_eq!(found[0].url, format!("{SERVER}/calendars/ada/work/"));
    assert_eq!(host.requests(), ["PROPFIND /", "PROPFIND /principals/ada/", "PROPFIND /calendars/ada/"]);
    assert!(!has_login(&host), "the add-on sends no Authorization header: the host adds the login");
}

// spec: CAL-019, CAL-010
#[test]
fn an_address_that_is_a_calendar_or_the_principal_is_found_with_one_or_two_requests() {
    let mut host = FakeHost::new();
    host.dav().add_calendar("work");
    let principal = format!("{SERVER}/principals/ada/");
    assert_eq!(discover(&dav(), &mut host, &principal).unwrap().len(), 1);
    assert_eq!(host.requests(), ["PROPFIND /principals/ada/", "PROPFIND /calendars/ada/"], "the principal names the home");
    let mut host = FakeHost::new();
    host.dav().add_calendar("work");
    let found = discover(&dav(), &mut host, &format!("{SERVER}/calendars/ada/work/")).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(host.requests(), ["PROPFIND /calendars/ada/work/"], "a calendar needs no more than itself");
}

// spec: CAL-019
#[test]
fn discovery_says_in_words_what_the_server_answered() {
    // (status of the answer, its body, requests it takes, words in the error)
    for (code, body, requests, words) in [
        (401, "", 1, "refused the user name or password"),
        (403, "", 1, "refused the user name or password"),
        (404, "", 2, "nothing found at this address (404)"),
        (500, "", 1, "status 500"),
        (503, "busy", 1, "status 503"),
        (200, "this is not xml at all", 2, "could not be read"),
        (200, "<html><body>Welcome", 2, "could not be read"),
        (207, EMPTY, 3, "no calendars with events found"),
    ] {
        let mut host = FakeHost::new();
        status(&mut host, requests, code, body);
        let err = discover(&dav(), &mut host, &entered()).unwrap_err();
        assert!(err.contains(words), "{code}: {err}");
        assert_eq!(host.requests().len(), requests, "{code}: {:?}", host.requests());
        if requests > 1 {
            assert_eq!(host.requests()[1], "PROPFIND /.well-known/caldav", "{code}: the well-known address is tried second");
        }
    }
}

// spec: CAL-019
#[test]
fn discovery_asks_the_well_known_address_when_the_first_is_not_found() {
    for first in [404, 405] {
        let mut host = FakeHost::new();
        host.dav().add_calendar("work");
        host.dav().root_status = Some(first);
        let found = discover(&dav(), &mut host, &entered()).unwrap();
        assert_eq!(found.len(), 1, "{first}");
        assert_eq!(host.requests()[..2], ["PROPFIND /", "PROPFIND /.well-known/caldav"]);
    }
}

// spec: CAL-019
#[test]
fn a_first_answer_that_lists_calendars_is_the_discovery() {
    let mut host = FakeHost::new();
    host.dav().script("PROPFIND", "/", Reply::Status(207, Vec::new(), calendar_answer()));
    // the first answer lists a calendar at `/dav/work/`: nothing more is asked of the home
    let found = discover(&dav(), &mut host, &entered()).unwrap();
    assert_eq!(found[0].url, format!("{SERVER}/dav/work/"));
    assert_eq!(host.requests(), ["PROPFIND /"]);
}

// spec: CAL-019, SEC-051, EXT-084
#[test]
fn a_principal_or_home_on_another_server_is_refused_and_never_asked() {
    let mut host = FakeHost::new();
    let other = r#"<d:multistatus xmlns:d="DAV:"><d:response><d:href>/</d:href><d:propstat><d:prop><d:current-user-principal><d:href>https://other.example/principals/a/</d:href></d:current-user-principal></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;
    host.dav().script("PROPFIND", "/", Reply::Status(207, Vec::new(), other.into()));
    let err = discover(&dav(), &mut host, &entered()).unwrap_err();
    assert!(err.contains("other.example") && err.contains("another server"), "{err}");
    assert_eq!(host.sent().len(), 1, "nothing was sent to the other server");
    let home = r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:href>/</d:href><d:propstat><d:prop><c:calendar-home-set><d:href>https://other.example/calendars/a/</d:href></c:calendar-home-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;
    let mut host = FakeHost::new();
    host.dav().script("PROPFIND", "/", Reply::Status(207, Vec::new(), home.into()));
    let err = discover(&dav(), &mut host, &entered()).unwrap_err();
    assert!(err.contains("other.example") && err.contains("another server"), "{err}");
    assert_eq!(host.sent().len(), 1);
}

// spec: CAL-002, SEC-051
#[test]
fn task_lists_read_only_calendars_and_calendars_at_addresses_that_are_not_used_are_sorted_out() {
    let x = r##"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:a="http://apple.com/ns/ical/">
      <d:response><d:href>/cal/tasks/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype><c:supported-calendar-component-set><c:comp name="VTODO"/></c:supported-calendar-component-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
      <d:response><d:href>/cal/holidays/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype><c:supported-calendar-component-set><c:comp name="VEVENT"/></c:supported-calendar-component-set><d:current-user-privilege-set><d:privilege><d:read/></d:privilege></d:current-user-privilege-set><a:calendar-color>#ff00aaff</a:calendar-color></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat><d:propstat><d:prop><d:displayname/></d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat></d:response>
      <d:response><d:href>/cal/work/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype><d:current-user-privilege-set><d:privilege><d:read/></d:privilege><d:privilege><d:write/></d:privilege></d:current-user-privilege-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
      <d:response><d:href>http://evil.example/cal/x/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype></d:prop></d:propstat></d:response>
      <d:response><d:href>https://other.example/cal/y/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype></d:prop></d:propstat></d:response>
    </d:multistatus>"##;
    let ms = Multistatus::parse(x).unwrap();
    let (found, refused) = calendars_in(&ms.responses, "https://h.example/cal/", "https://h.example/");
    assert_eq!(refused, 2, "the http:// calendar and the one on another server are left out");
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!((found[0].name.as_str(), found[0].read_only, found[0].color.as_deref()), ("holidays", true, Some("#ff00aa")));
    assert_eq!((found[1].name.as_str(), found[1].read_only), ("work", false));
}

// spec: CAL-019
#[test]
fn a_server_that_offers_only_calendars_at_addresses_that_are_not_used_says_so() {
    let mut host = FakeHost::new();
    let only = r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:href>http://evil.example/cal/x/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype></d:prop></d:propstat></d:response></d:multistatus>"#;
    status(&mut host, 3, 207, only);
    let err = discover(&dav(), &mut host, &entered()).unwrap_err();
    assert!(err.contains("addresses that Shale does not use"), "{err}");
}

// spec: DEV-038
#[test]
fn a_server_answer_nested_too_deeply_is_an_error() {
    let deep = format!("<d:multistatus xmlns:d=\"DAV:\">{}{}</d:multistatus>", "<d:response>".repeat(5000), "</d:response>".repeat(5000));
    let mut host = FakeHost::new();
    status(&mut host, 2, 207, &deep);
    let err = discover(&dav(), &mut host, &entered()).unwrap_err();
    assert!(err.starts_with("the server's answer could not be read (the XML is nested too deeply"), "{err}");
}

// spec: CAL-010, CAL-030, CAL-019
#[test]
fn a_request_that_got_no_answer_is_an_error_in_the_words_of_the_host() {
    let mut host = FakeHost::new();
    host.dav().script("", "", Reply::Fail("could not connect to the server — it is down, the address or port is wrong, or a firewall is in the way".into()));
    let err = discover(&dav(), &mut host, &entered()).unwrap_err();
    assert!(err.contains("could not connect"), "{err}");
    assert_eq!(host.sent().len(), 1, "no second try: the host has repeated a read already (EXT-084)");
    // an address on another server than the account's is refused by the host
    let mut host = FakeHost::new();
    let err = discover(&dav(), &mut host, "https://elsewhere.example/").unwrap_err();
    assert!(err.contains("may not connect"), "{err}");
}

// spec: CAL-019
#[test]
fn no_address_and_an_unsafe_address_are_refused_before_anything_is_sent() {
    let mut host = FakeHost::new();
    assert_eq!(discover(&dav(), &mut host, "  ").unwrap_err(), "enter the server address");
    assert!(discover(&dav(), &mut host, "http://dav.example.com/").unwrap_err().contains("only https://"));
    assert!(discover(&dav(), &mut host, "https://dav.example/a b").unwrap_err().contains("spaces"));
    assert!(discover(&dav(), &mut host, "ftp://dav.example/").is_err());
    assert!(host.sent().is_empty());
}

// spec: JOB-034
#[test]
fn a_cancelled_discovery_stops_between_two_requests() {
    let mut host = FakeHost::new();
    host.dav().add_calendar("work");
    host.cancel_after = Some(("http/request".into(), 1));
    assert_eq!(discover(&dav(), &mut host, &entered()).unwrap_err(), STOPPED);
    assert_eq!(host.sent().len(), 1, "the request that ran is finished, the next is not sent");
}

// spec: CAL-002
#[test]
fn the_state_of_a_calendar_is_its_tags_and_its_permission() {
    let mut host = FakeHost::new();
    let x = r#"<d:multistatus xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/"><d:response><d:href>/c/</d:href><d:propstat><d:prop><cs:getctag>42</cs:getctag><d:current-user-privilege-set><d:privilege><d:read/></d:privilege></d:current-user-privilege-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat><d:propstat><d:prop><d:sync-token/></d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat></d:response></d:multistatus>"#;
    host.dav().script("PROPFIND", "", Reply::Status(207, Vec::new(), x.into()));
    let st = calendar_state(&dav(), &mut host, &format!("{SERVER}/c/")).unwrap();
    assert_eq!(st, CalState { ctag: Some("42".into()), sync_token: None, read_only: Some(true) });
    // a server with a sync token and a writable calendar
    let mut host = FakeHost::new();
    host.dav().add_calendar("work");
    let st = calendar_state(&dav(), &mut host, &format!("{SERVER}/calendars/ada/work/")).unwrap();
    assert_eq!((st.ctag.as_deref(), st.sync_token.as_deref(), st.read_only), (Some("1"), Some("http://fake.example/sync/1"), Some(false)));
    // an error status is words
    let mut host = FakeHost::new();
    status(&mut host, 1, 404, "");
    assert_eq!(calendar_state(&dav(), &mut host, &format!("{SERVER}/c/")).unwrap_err(), "nothing found at this address (404)");
}
