//! The tests of the Paperless client (phase 2 of #870, DMS-001 and DMS-010 to DMS-015, DMS-022, DMS-023) against the
//! pretend server of `fake_server.rs`. What needs a real Paperless-ngx (the exact answer shapes of 3.x, the 406 of an
//! older server) comes with the test stack of phase 1 (#966).

use super::client::*;
use super::fake_server::{FakePaperless, Request, Response, TOKEN};
use super::seam::Hit;
use crate::secret::Secret;
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Waits = Arc<Mutex<Vec<Duration>>>;

pub(super) fn client_for(fake: &FakePaperless, dir: &test_dir::TestDir) -> (Client, Waits) {
    let waits: Waits = Arc::default();
    let w = waits.clone();
    let client = Client::new(&fake.address(), Secret::new(TOKEN)).unwrap().with_temp(dir.path().join("spool")).with_pause(move |d| w.lock().unwrap().push(d));
    (client, waits)
}

fn secs(w: &Waits) -> Vec<u64> {
    w.lock().unwrap().iter().map(Duration::as_secs).collect()
}

fn authorised(r: &Request) -> bool {
    r.header("authorization") == Some(&format!("Token {TOKEN}"))
}

/// A server that answers everything with `rest` (the version probe is a document list too).
fn with_root(rest: impl FnMut(&Request) -> Response + Send + 'static) -> FakePaperless {
    FakePaperless::start(rest)
}

// spec: DMS-001
#[test]
fn dms_001_every_request_asks_for_api_version_10_and_a_406_ends_the_calls_in_words() {
    let fake = FakePaperless::start(|_| Response::json(406, &json!({"detail": "Invalid version"})));
    let dir = test_dir::TestDir::new("dms-001");
    let (c, _) = client_for(&fake, &dir);
    assert_eq!(c.check_version(), Err(Error::Unsupported));
    assert!(Error::Unsupported.to_string().contains("not supported"), "in words");
    assert_eq!(c.search("", "rechnung", 1), Err(Error::Unsupported), "no further call is made");
    let seen = fake.requests();
    assert_eq!(seen.len(), 1, "the 406 was the only request: {seen:?}");
    assert_eq!(seen[0].header("accept"), Some("application/json; version=10"));
}

// spec: DMS-010
#[test]
fn dms_010_the_token_reaches_the_server_as_a_header_and_the_request_is_a_plain_get() {
    let fake = with_root(|_| Response::json(200, &json!({"count": 0, "results": []})));
    let dir = test_dir::TestDir::new("dms-010");
    let (c, _) = client_for(&fake, &dir);
    c.check_version().unwrap();
    assert!(authorised(&fake.requests()[0]));
    assert_eq!(fake.requests()[0].method, "GET");
}

// spec: DMS-011
#[test]
fn dms_011_the_client_never_shows_its_token_or_address() {
    let c = Client::new("http://127.0.0.1:9", Secret::new(TOKEN)).unwrap();
    let shown = format!("{c:?}");
    assert!(!shown.contains(TOKEN) && !shown.contains("127.0.0.1"), "{shown}");
    assert!(matches!(Client::new("http://127.0.0.1:9", Secret::new("  ")), Err(Error::Setup(_))), "an empty token");
    assert!(matches!(Client::new("http://127.0.0.1:9", Secret::new("a\nb")), Err(Error::Setup(_))), "a token with a line break");
}

// spec: DMS-012
#[test]
fn dms_012_the_token_goes_only_to_https_or_this_computer_and_never_to_another_server() {
    assert!(matches!(clean_base("http://paperless.example.com"), Err(Error::Setup(_))), "plain http to another computer");
    assert!(matches!(clean_base("https://p.example.com/?a=b"), Err(Error::Setup(_))), "a query");
    assert_eq!(clean_base("https://p.example.com/"), Ok("https://p.example.com".into()));
    assert!(clean_base("http://127.0.0.1:8000").is_ok());
    // a server that sends the request on to another server: the token does not follow
    let other = FakePaperless::start(|_| Response::json(200, &json!({})));
    let target = other.address();
    let fake = FakePaperless::start(move |_| Response::json(302, &json!({})).with_header("Location", &format!("{target}/api/")));
    let dir = test_dir::TestDir::new("dms-012");
    let (c, _) = client_for(&fake, &dir);
    let e = c.check_version().unwrap_err();
    assert!(matches!(e, Error::Network(_)), "{e:?}");
    assert!(other.requests().is_empty(), "the other server saw nothing: {:?}", other.requests());
}

// spec: DMS-013
#[test]
fn dms_013_the_version_check_asks_a_one_document_list_and_refuses_an_answer_that_is_no_api() {
    let fake = FakePaperless::start(|_| Response::json(200, &json!({"count": 0, "results": []})));
    let dir = test_dir::TestDir::new("dms-013");
    assert_eq!(client_for(&fake, &dir).0.check_version(), Ok(0));
    assert_eq!(fake.requests()[0].target, "/api/documents/?page_size=1&fields=id");
    let fake = FakePaperless::start(|_| Response::json(200, &json!(["not", "an", "object"])));
    assert!(matches!(client_for(&fake, &dir).0.check_version(), Err(Error::Parse(_))));
}

// spec: DMS-014
#[test]
fn dms_014_the_title_search_asks_the_field_list_with_the_query_as_one_encoded_value() {
    let fake = with_root(|_| {
        Response::json(
            200,
            &json!({"count": 3, "results": [
                {"id": 7, "title": "Rechnung\nMärz  \u{202e}2026", "created": "2026-03-05T00:00:00+01:00", "correspondent": 2, "document_type": 3, "tags": [1, 4]},
                {"id": "x", "title": "bad id"},
                {"id": 0, "title": "zero"},
                {"id": 99999999999u64, "title": "huge"},
                {"id": 8, "title": "Plain", "created": "<script>alpha", "correspondent": null, "document_type": null, "tags": []}
            ]}),
        )
    });
    let dir = test_dir::TestDir::new("dms-014");
    let (c, _) = client_for(&fake, &dir);
    let hits = c.search("", "a b&c=d/../é", 1).unwrap().items;
    assert_eq!(hits.len(), 2, "a hit with a bad id is dropped, the answer is not: {hits:?}");
    assert_eq!(hits[0], Hit { id: 7, title: "Rechnung März 2026".into(), created: "2026-03-05".into(), correspondent: Some(2), document_type: Some(3), tags: vec![1, 4] });
    assert_eq!(hits[1].created, "", "a date that is no date is dropped");
    let q = fake.requests()[0].target.clone();
    assert_eq!(q, "/api/documents/?title_search=a%20b%26c%3Dd%2F..%2F%C3%A9&fields=id,title,created,correspondent,document_type,tags&page_size=20");
}

// spec: DMS-070, DMS-014
// the break: in `search_full`, send `title_search=` in the place of `query=`
#[test]
fn dms_070_the_full_search_asks_the_same_fields_and_pages_with_the_query_as_one_value() {
    let fake = with_root(|_| Response::json(200, &json!({"results": [{"id": 1, "title": "a"}], "next": null})));
    let dir = test_dir::TestDir::new("dms-070");
    let (c, _) = client_for(&fake, &dir);
    assert_eq!(c.search_full("tag:a&b c*", 1).unwrap().items.len(), 1);
    c.search_full("x", 2).unwrap();
    let seen: Vec<String> = fake.requests().iter().map(|r| r.target.clone()).collect();
    assert_eq!(
        seen,
        ["/api/documents/?query=tag%3Aa%26b%20c%2A&fields=id,title,created,correspondent,document_type,tags&page_size=20", "/api/documents/?query=x&fields=id,title,created,correspondent,document_type,tags&page_size=20&page=2"]
    );
}

// spec: DMS-014
#[test]
fn dms_014_names_and_the_checksum_lookup_ask_for_their_fields_only_and_refuse_a_made_up_checksum() {
    let fake = with_root(|r| {
        if r.path().starts_with("/api/documents/") {
            Response::json(200, &json!({"results": [{"id": 5, "title": "Same file"}]}))
        } else {
            Response::json(200, &json!({"results": [{"id": 1, "name": "ACME\nGmbH"}, {"id": "no", "name": "x"}]}))
        }
    });
    let dir = test_dir::TestDir::new("dms-014n");
    let (c, _) = client_for(&fake, &dir);
    assert_eq!(c.names(Names::Correspondents).unwrap().into_iter().collect::<Vec<_>>(), [(1, "ACME GmbH".to_string())]);
    let sha = "ab".repeat(32);
    assert_eq!(c.find_by_checksum(&sha).unwrap(), Some((5, "Same file".into())));
    let seen = fake.requests();
    assert_eq!(seen[0].target, "/api/correspondents/?page_size=1000&fields=id,name");
    assert_eq!(seen[1].target, format!("/api/documents/?checksum__iexact={sha}&fields=id,title&page_size=1"));
    assert!(matches!(c.find_by_checksum("x&y=1"), Err(Error::Refused(_))), "nothing but 64 hex digits goes into the address");
    assert_eq!(fake.requests().len(), 2);
    c.names(Names::DocumentTypes).unwrap();
    c.names(Names::Tags).unwrap();
    assert_eq!(fake.requests()[2].path(), "/api/document_types/");
    assert_eq!(fake.requests()[3].path(), "/api/tags/");
}

// spec: DMS-015
#[test]
fn dms_015_an_answer_that_is_too_big_or_no_json_is_an_error_and_the_text_is_one_plain_line() {
    let fake = with_root(|_| Response { status: 200, headers: vec![], body: vec![b' '; 9 << 20] });
    let dir = test_dir::TestDir::new("dms-015");
    let (c, _) = client_for(&fake, &dir);
    assert!(matches!(c.search("", "x", 1), Err(Error::Network(_))), "an answer over the cap");
    let fake = with_root(|_| Response { status: 200, headers: vec![], body: b"<html>not json</html>".to_vec() });
    assert_eq!(client_for(&fake, &dir).0.search("", "x", 1), Err(Error::Parse("not JSON".into())));
    let fake = with_root(|_| Response { status: 200, headers: vec![], body: format!("{}1{}", "[".repeat(5000), "]".repeat(5000)).into_bytes() });
    assert!(matches!(client_for(&fake, &dir).0.search("", "x", 1), Err(Error::Parse(_))), "a nesting that deep is refused by the parser");
    let fake = with_root(|_| Response::json(400, &json!({"detail": "line one\nline two \u{200b}\u{202e}end"})));
    assert_eq!(client_for(&fake, &dir).0.search("", "x", 1), Err(Error::Status { code: 400, message: "line one line two end".into() }));
}

// spec: DMS-022
#[test]
fn dms_022_each_status_has_its_own_words_and_busy_servers_are_tried_again_with_a_back_off() {
    let dir = test_dir::TestDir::new("dms-022");
    for (code, want) in [(401, Error::Unauthorized), (403, Error::Forbidden), (404, Error::NotFound), (413, Error::TooLarge), (418, Error::Status { code: 418, message: String::new() })] {
        let fake = with_root(move |_| Response::json(code, &json!({})));
        assert_eq!(client_for(&fake, &dir).0.search("", "x", 1), Err(want.clone()));
        assert!(!want.to_string().is_empty());
        assert_eq!(fake.requests().len(), 1, "{code} is not tried again");
    }
    // 429 with Retry-After, then fine
    let mut n = 0;
    let fake = with_root(move |_| {
        n += 1;
        if n <= 2 {
            Response::json(429, &json!({})).with_header("Retry-After", "5")
        } else {
            Response::json(200, &json!({"results": []}))
        }
    });
    let (c, waits) = client_for(&fake, &dir);
    assert_eq!(c.search("", "x", 1), Ok(Page { items: vec![], more: false }));
    assert_eq!(secs(&waits), [5, 5], "Retry-After is obeyed");
    // 503 for ever: three more tries with 1 s, 2 s, 4 s, then the words of a server problem
    let fake = with_root(|_| Response::json(503, &json!({})));
    let (c, waits) = client_for(&fake, &dir);
    assert_eq!(c.search("", "x", 1), Err(Error::Server(503)));
    assert_eq!(secs(&waits), [1, 2, 4]);
    assert_eq!(fake.requests().len(), 4);
    // a very long Retry-After is cut to a minute
    let fake = with_root(|_| Response::json(429, &json!({})).with_header("Retry-After", "86400"));
    let (c, waits) = client_for(&fake, &dir);
    assert_eq!(c.search("", "x", 1), Err(Error::Throttled));
    assert_eq!(secs(&waits), [60, 60, 60]);
    // a server that cannot be reached is named in words
    let port = crate::http_curl::tests::closed_port();
    let c = Client::new(&format!("http://127.0.0.1:{}", port.port), Secret::new(TOKEN)).unwrap().with_pause(|_| {});
    assert!(matches!(c.search("", "x", 1), Err(Error::Network(m)) if !m.is_empty()));
}

// spec: DMS-023
#[test]
fn dms_023_no_error_text_holds_the_token_or_the_address() {
    let fake = with_root(|_| Response::json(500, &json!({"detail": "boom"})));
    let dir = test_dir::TestDir::new("dms-023");
    let (c, _) = client_for(&fake, &dir);
    let shown = format!("{:?} {}", c.search("", "secret title", 1), c.search("", "secret title", 1).unwrap_err());
    assert!(!shown.contains(TOKEN) && !shown.contains("127.0.0.1") && !shown.contains("secret title"), "{shown}");
}

/// The number of the page a request asks for.
fn page_of(r: &Request) -> u64 {
    r.query().split('&').find_map(|p| p.strip_prefix("page=")).map_or(1, |n| n.parse().unwrap())
}

// spec: DMS-065
#[test]
fn dms_065_a_search_asks_one_page_and_says_whether_there_is_another_and_never_follows_the_servers_address() {
    let fake = with_root(|r| {
        let n = page_of(r);
        if n > 2 {
            return Response::json(404, &json!({"detail": "Invalid page."}));
        }
        let next = if n == 1 { json!("http://elsewhere.invalid/api/documents/?page=2") } else { json!(null) };
        Response::json(200, &json!({"count": 25, "next": next, "results": [{"id": n, "title": "a"}]}))
    });
    let dir = test_dir::TestDir::new("dms-065");
    let (c, _) = client_for(&fake, &dir);
    let first = c.search("", "rech", 1).unwrap();
    assert_eq!((first.items.len(), first.more), (1, true));
    assert!(!c.search("", "rech", 2).unwrap().more);
    assert_eq!(c.search("", "rech", 3), Ok(Page { items: vec![], more: false }), "a later page that is not there is the end");
    let seen: Vec<String> = fake.requests().iter().map(|r| r.query().rsplit("tags&").next().unwrap().to_string()).collect();
    assert_eq!(seen, ["page_size=20", "page_size=20&page=2", "page_size=20&page=3"]);
    // the first page that is not there is an error, not an empty list
    let fake = with_root(|_| Response::json(404, &json!({})));
    assert_eq!(client_for(&fake, &dir).0.search("", "rech", 1), Err(Error::NotFound));
}

// spec: DMS-066
#[test]
fn dms_066_the_names_are_read_from_every_page() {
    let fake = with_root(|r| {
        let n = page_of(r);
        let next = if n < 3 { json!("x") } else { json!(null) };
        Response::json(200, &json!({"next": next, "results": [{"id": n, "name": format!("name {n}")}]}))
    });
    let dir = test_dir::TestDir::new("dms-066");
    let (c, _) = client_for(&fake, &dir);
    assert_eq!(c.names(Names::Tags).unwrap().into_keys().collect::<Vec<_>>(), [1, 2, 3]);
    let seen: Vec<String> = fake.requests().iter().map(|r| r.target.clone()).collect();
    assert_eq!(seen, ["/api/tags/?page_size=1000&fields=id,name", "/api/tags/?page_size=1000&fields=id,name&page=2", "/api/tags/?page_size=1000&fields=id,name&page=3"]);
}

// spec: DMS-066
#[test]
fn dms_066_a_name_list_that_shrinks_or_repeats_ends_and_a_failed_later_page_is_an_error() {
    let dir = test_dir::TestDir::new("dms-066e");
    let answer = |second: u16| {
        with_root(move |r| if page_of(r) == 1 { Response::json(200, &json!({"next": "x", "results": [{"id": 1, "name": "one"}]})) } else { Response::json(second, &json!({"next": "x", "results": [{"id": 1, "name": "one"}]})) })
    };
    for status in [404, 200] {
        let fake = answer(status);
        assert_eq!(client_for(&fake, &dir).0.names(Names::Tags).unwrap().len(), 1, "page 2 answers {status}");
        assert_eq!(fake.requests().len(), 2);
    }
    let fake = answer(400);
    assert!(client_for(&fake, &dir).0.names(Names::Tags).is_err(), "half a list is not given out");
}
