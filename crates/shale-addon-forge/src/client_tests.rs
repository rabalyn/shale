// spec: FRG-011
//! The tests of the client: one request, the retries, the quota, the conditional request and the headers (FRG-008, FRG-011, FRG-018, FRG-023, FRG-107), and the one-shot write
//! with its typed outcome (FRG-183, FRG-188).

use super::*;
use crate::clock::ManualClock;
use crate::fake_net::FakeNet;
use crate::fake_server::REPO;
use crate::fake_write::{Fault, Flavour, WriteFake};
use crate::testkit::{config, START_MS};
use crate::write::Fail;
use shale_source_protocol::framing::INTERNAL_ERROR;
use shale_source_protocol::{HttpRequest, HttpResponse};
use std::time::Duration;

fn fixture() -> (Client, ManualClock, Arc<FakeNet>) {
    let clock = ManualClock::new(START_MS);
    (Client::new(Arc::new(clock.clone())), clock, FakeNet::new())
}

fn issues() -> String {
    format!("/repos/{REPO}/issues?state=open&per_page=30&page=1")
}

#[test]
fn frg_008_only_get_requests_are_ever_sent_and_none_carries_a_body_or_a_login() {
    let (client, _, net) = fixture();
    let account = config("gh");
    for target in [issues(), "/user".to_string(), format!("/repos/{REPO}/commits?per_page=30&page=1"), "/nothing".to_string()] {
        let _ = client.get(&*net, &account, &target, None);
    }
    let requests = net.requests();
    assert_eq!(requests.len(), 4);
    assert!(requests.iter().all(|r| r.starts_with("GET ")), "{requests:?}");
    // (the request type has one constructor, which makes a GET without a body, and the host adds the login: FRG-023)
    let seen = net.server(|s| s.headers_seen.clone());
    assert!(seen.iter().flatten().all(|(n, _)| !n.eq_ignore_ascii_case("authorization") && !n.eq_ignore_ascii_case("cookie")), "{seen:?}");
}

#[test]
fn frg_023_every_request_asks_the_same_way_whatever_the_endpoint_and_the_host_adds_the_bearer_token() {
    let (client, _, net) = fixture();
    let account = config("gh");
    client.get(&*net, &account, "/user", None).unwrap();
    client.get(&*net, &account, &issues(), None).unwrap();
    let seen = net.server(|s| s.headers_seen.clone());
    let names = |h: &Vec<(String, String)>| h.iter().map(|(n, _)| n.to_ascii_lowercase()).collect::<Vec<_>>();
    assert_eq!(names(&seen[0]), names(&seen[1]), "the same headers every time");
    assert_eq!(names(&seen[0]), ["accept", "user-agent", "x-github-api-version"], "no Authorization: the host adds `Bearer <token>` for the account's server (EXT-094)");
}

#[test]
fn frg_018_the_link_header_and_the_etag_of_an_answer_are_read() {
    let (client, _, net) = fixture();
    let reply = client.get(&*net, &config("gh"), &issues(), None).unwrap();
    assert_eq!(reply.status, 200);
    assert!(reply.header("LINK").is_some_and(crate::page::link_has_next), "{:?}", reply.headers);
    assert!(reply.etag().is_some_and(|e| e.starts_with("W/\"")));
    assert!(reply.json().unwrap().is_array());
}

#[test]
fn frg_107_a_request_with_the_etag_gets_the_typed_304_and_no_body() {
    let (client, _, net) = fixture();
    let account = config("gh");
    let first = client.get(&*net, &account, &issues(), None).unwrap();
    let etag = first.etag().unwrap();
    let again = client.get(&*net, &account, &issues(), Some(&etag)).unwrap();
    assert!(again.not_modified() && again.body.is_empty(), "{again:?}");
    let seen = net.server(|s| s.headers_seen.clone());
    assert!(seen[1].iter().any(|(n, v)| n.eq_ignore_ascii_case("if-none-match") && *v == etag), "{:?}", seen[1]);
    assert!(!seen[0].iter().any(|(n, _)| n.eq_ignore_ascii_case("if-none-match")));
}

#[test]
fn frg_011_429_and_5xx_are_tried_again_after_retry_after_or_a_back_off_up_to_three_times() {
    let (client, _, net) = fixture();
    let account = config("gh");
    net.server(|s| (s.throttle, s.retry_after) = (2, Some(7)));
    assert!(client.get(&*net, &account, "/user", None).is_ok());
    assert_eq!(net.waits(), [Duration::from_secs(7), Duration::from_secs(7)], "the wait the forge named, twice");
    assert_eq!(net.count(), 3);
    // a very long Retry-After is obeyed up to 300 seconds only
    let (client, _, net) = fixture();
    net.server(|s| (s.throttle, s.retry_after) = (1, Some(86_400)));
    assert!(client.get(&*net, &account, "/user", None).is_ok());
    assert_eq!(net.waits(), [Duration::from_secs(300)]);
    // no Retry-After: 1 s, 2 s, 4 s, then the error with the forge's own words; the fourth answer is not asked for
    let (client, _, net) = fixture();
    net.server(|s| s.fail_503 = 10);
    let e = client.get(&*net, &account, "/user", None).unwrap_err();
    assert_eq!(e, ForgeError::Status { code: 503, message: "Service unavailable".into() });
    assert!(e.to_string().contains("status 503") && e.to_string().contains("Service unavailable"), "{e}");
    assert_eq!(net.waits(), [Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(4)]);
    assert_eq!(net.count(), 4, "the first try and three retries");
}

#[test]
fn frg_011_a_network_error_is_retried_but_a_refusal_of_the_host_is_not() {
    let (client, _, net) = fixture();
    let account = config("gh");
    net.server(|s| s.unreachable = true);
    let e = client.get(&*net, &account, "/user", None).unwrap_err();
    assert!(matches!(e, ForgeError::Network(_)), "{e}");
    assert_eq!(net.count(), 4, "tried again three times");
    // a request to a host the grant does not name: the same on every try
    let (client, _, net) = fixture();
    let mut stray = config("gh");
    stray.api = "https://evil.example".into();
    let e = client.get(&*net, &stray, "/user", None).unwrap_err();
    assert!(matches!(&e, ForgeError::Network(m) if m.contains("may not connect")), "{e}");
    assert_eq!((net.count(), net.waits().len()), (1, 0));
}

#[test]
fn frg_011_a_used_up_quota_blocks_the_account_until_the_reset_without_a_request_and_then_goes_on() {
    let (client, clock, net) = fixture();
    let account = config("gh");
    let reset_s = START_MS / 1000 + 120;
    net.server(|s| s.quota = Some((0, reset_s)));
    // an answer that reports remaining 0 is still an answer; the next request waits for the reset
    assert!(client.get(&*net, &account, "/user", None).is_ok());
    let e = client.get(&*net, &account, "/user", None).unwrap_err();
    assert!(matches!(&e, ForgeError::RateLimited { until, .. } if until == &crate::clock::rfc3339(reset_s * 1000)), "{e}");
    assert!(e.to_string().contains("rate limit") && e.to_string().contains(&crate::clock::rfc3339(reset_s * 1000)), "{e}");
    assert_eq!(net.count(), 1, "no request while blocked");
    // another account is not blocked
    let mut other = config("other");
    other.id = "other".into();
    net.server(|s| s.quota = None);
    assert!(client.get(&*net, &other, "/user", None).is_ok());
    // the reset passes: the account is asked again, and a quota that is back frees it for good
    clock.advance(Duration::from_secs(121));
    assert!(client.get(&*net, &account, "/user", None).is_ok());
    assert!(client.get(&*net, &account, "/user", None).is_ok());
    assert_eq!(net.count(), 4);
}

#[test]
fn frg_011_a_403_for_a_used_up_quota_is_not_waited_for_in_the_request_and_a_secondary_limit_is() {
    let (client, _, net) = fixture();
    let account = config("gh");
    let reset_s = START_MS / 1000 + 3000;
    net.server(|s| {
        s.exhausted = true;
        s.quota = Some((0, reset_s));
    });
    let e = client.get(&*net, &account, "/user", None).unwrap_err();
    assert!(matches!(&e, ForgeError::RateLimited { message, .. } if message.contains("rate limit exceeded")), "{e}");
    assert!(net.waits().is_empty(), "the quota's reset is not waited for: the account is blocked (at most 300 s)");
    let blocked = client.get(&*net, &account, "/user", None).unwrap_err();
    assert!(matches!(blocked, ForgeError::RateLimited { .. }));
    assert_eq!(net.count(), 1);
    // a 403 with Retry-After and no quota counter is the secondary limit: waited for, then tried again
    let (client, _, net) = fixture();
    net.server(|s| (s.secondary, s.retry_after) = (1, Some(5)));
    assert!(client.get(&*net, &account, "/user", None).is_ok());
    assert_eq!(net.waits(), [Duration::from_secs(5)]);
}

#[test]
fn frg_011_the_other_answers_are_said_in_words_and_are_not_retried() {
    let (client, _, net) = fixture();
    let account = config("gh");
    let e = client.get(&*net, &account, "/repos/labowner/nothing", None).unwrap_err();
    assert_eq!(e, ForgeError::NotFound("Not Found".into()));
    assert_eq!(net.count(), 1);
    assert!(e.to_string().contains("does not have this") && e.to_string().contains("Not Found"));
    // an answer that is no valid JSON is a parse error at the reader, not a panic
    assert!(Reply { status: 200, headers: vec![], body: b"<html>".to_vec() }.json().is_err());
    assert_eq!(encode("a b&c/d~e"), "a%20b%26c%2Fd~e");
}

// ---- the writes (FRG-183, FRG-188) ----

fn write_fixture() -> (Client, Arc<WriteFake>, AccountConfig) {
    let fake = WriteFake::new(Flavour::Github);
    fake.seed_issue("Seed", "", "someone", crate::fake_write::EARLY);
    let mut account = config("gh");
    account.write = true;
    (Client::new(Arc::new(ManualClock::new(START_MS))), fake, account)
}

fn comments() -> String {
    format!("/repos/{REPO}/issues/1/comments")
}

/// A host that answers every `http/request` with this error and counts the requests.
struct ErrNet {
    code: i64,
    message: &'static str,
    asked: std::sync::Mutex<usize>,
}

impl Net for ErrNet {
    fn http(&self, _request: &HttpRequest) -> Result<HttpResponse, RpcError> {
        *self.asked.lock().unwrap() += 1;
        Err(RpcError::new(self.code, self.message))
    }

    fn notify(&self, _method: &str, _params: Value) {}

    fn wait(&self, _duration: Duration) {
        panic!("a write never waits and never tries again");
    }
}

#[test]
fn frg_183_a_write_is_one_request_with_a_json_body_that_follows_no_redirect_and_has_no_login() {
    let (client, fake, account) = write_fixture();
    let reply = client.send(&*fake, &account, "POST", &comments(), Some(&serde_json::json!({"body": "x"}))).unwrap();
    assert_eq!(reply.status, 201);
    let sent = fake.writes();
    assert_eq!(sent.len(), 1);
    assert_eq!((sent[0].method.as_str(), sent[0].target.as_str(), sent[0].body.as_str(), sent[0].follow), ("POST", comments().as_str(), "{\"body\":\"x\"}", false));
    assert_eq!(sent[0].headers, ["accept", "user-agent", "x-github-api-version", "content-type"], "the same headers as a read, a content type, and no login: the host adds it");
    // a request without a body has no content type
    client.send(&*fake, &account, "DELETE", &format!("/repos/{REPO}/issues/1/reactions/5"), None).unwrap();
    assert!(!fake.writes()[1].headers.iter().any(|h| h == "content-type") && fake.writes()[1].body.is_empty());
    // nothing but a write method is ever sent by `send`
    let before = fake.count();
    for method in ["GET", "HEAD", "TRACE", "post", "CONNECT", ""] {
        let e = client.send(&*fake, &account, method, &comments(), None).unwrap_err();
        assert!(matches!(e, Fail::Refused(_)), "{method:?}");
    }
    assert_eq!(fake.count(), before);
}

#[test]
fn frg_183_a_write_is_never_tried_again_after_a_5xx_a_429_or_a_network_error_but_a_read_is() {
    let faults =
        [Fault::Status(500), Fault::Status(503), Fault::Status(429), Fault::StoredThen(502), Fault::LostAnswer("the connection broke while the answer was coming in"), Fault::Network("the server took too long to answer"), Fault::Garbled];
    for fault in faults {
        let (client, fake, account) = write_fixture();
        fake.fail_next_write(fault.clone());
        let outcome = client.send(&*fake, &account, "POST", &comments(), Some(&serde_json::json!({"body": "x"})));
        assert_eq!(fake.writes().len(), 1, "{fault:?}: exactly one request");
        assert!(fake.waits().is_empty(), "{fault:?}: no wait for a back-off or a Retry-After");
        assert!(matches!(outcome, Err(Fail::Refused(_) | Fail::Unsure(_))) || fault == Fault::Garbled, "{fault:?}: {outcome:?}");
    }
    // the same trouble on a read is tried again three times
    let (client, fake, account) = write_fixture();
    fake.fail_reads_after(0, 503);
    assert!(client.get(&*fake, &account, "/user", None).is_err());
    assert_eq!((fake.count(), fake.waits().len()), (4, 3));
}

// spec: FRG-183, FRG-188
#[test]
fn frg_183_the_status_of_a_write_decides_refused_or_unsure_and_a_used_up_quota_blocks_with_no_request() {
    let (client, fake, account) = write_fixture();
    let body = |m: &str| serde_json::json!({"message": m}).to_string().into_bytes();
    let answer = |status: u16| Reply { status, headers: vec![], body: body("the forge's words") };
    for status in [200u16, 201, 204] {
        assert!(client.write_verdict(&account, answer(status)).is_ok(), "{status}");
    }
    for status in [301u16, 302, 307, 400, 401, 403, 404, 405, 409, 410, 422, 429, 451] {
        assert!(matches!(client.write_verdict(&account, answer(status)), Err(Fail::Refused(m)) if m.contains("Nothing was written")), "{status}");
    }
    for status in [500u16, 502, 503, 504, 599, 100, 600] {
        assert!(matches!(client.write_verdict(&account, answer(status)), Err(Fail::Unsure(m)) if m.contains("may have been made")), "{status}");
    }
    // the forge's words are in the refusal, cleaned
    let Err(Fail::Refused(m)) = client.write_verdict(&account, Reply { status: 422, headers: vec![], body: body("bad\u{202e}\u{7} words") }) else { panic!("refused") };
    assert!(m.contains("bad words") && !m.contains('\u{202E}') && !m.contains('\u{7}'), "{m}");
    // a quota that is used up: 403 or 429 with the counter at 0 is a refusal, the account is blocked until the reset, and a write in that time sends nothing
    let reset = (START_MS / 1000 + 120).to_string();
    let used_up = Reply { status: 403, headers: vec![Header { name: "x-ratelimit-remaining".into(), value: "0".into() }, Header { name: "x-ratelimit-reset".into(), value: reset }], body: body("API rate limit exceeded") };
    client.note_quota(&account.id, &used_up);
    assert!(matches!(client.write_verdict(&account, used_up), Err(Fail::Refused(m)) if m.contains("rate limit") && m.contains("Nothing was written")));
    let before = fake.count();
    let e = client.send(&*fake, &account, "POST", &comments(), Some(&serde_json::json!({"body": "x"}))).unwrap_err();
    assert!(matches!(&e, Fail::Refused(m) if m.contains("rate limit")), "{e:?}");
    assert_eq!(fake.count(), before, "no request while the account is blocked");
}

// spec: FRG-183, FRG-188
#[test]
fn frg_183_an_error_of_the_host_is_refused_only_when_it_came_before_the_request_left_and_unsure_otherwise() {
    let before_sending: [(i64, &str); 15] = [
        (shale_source_protocol::framing::INVALID_PARAMS, "headers.value: has a control character"),
        (shale_source_protocol::framing::INVALID_PARAMS, "is an account this extension has no connection for"),
        (INTERNAL_ERROR, "the forge account may not connect to \"x.example\": it is not on the list of servers"),
        (INTERNAL_ERROR, "the server's name x.example could not be found — check the address and your network"),
        (INTERNAL_ERROR, "could not connect to the server — it is down, the address or port is wrong, or a firewall is in the way"),
        (INTERNAL_ERROR, "the secure connection failed — the server's certificate is not trusted or does not match the address (error 60)"),
        (INTERNAL_ERROR, "the secure connection could not be set up — the server closed it, or does not speak TLS at this address"),
        (INTERNAL_ERROR, "the connection was not let through or the server could not be reached — Settings → Data → Connections says why"),
        (INTERNAL_ERROR, "refusing to send the header “X”: it contains line breaks or control characters"),
        (INTERNAL_ERROR, "the header X holds a line break or control character"),
        (INTERNAL_ERROR, "bad port in https://x.example:99999"),
        (INTERNAL_ERROR, "could not prepare the request (no space left)"),
        (INTERNAL_ERROR, "a request with a body goes only to the account's own server, not to y.example"),
        (INTERNAL_ERROR, "the address must not contain a user name or password; enter them in their own fields"),
        (INTERNAL_ERROR, "the request http/request was not sent: it is 1200000 bytes, bigger than the 1048576 bytes one line holds"),
    ];
    let maybe_sent: [(i64, &str); 14] = [
        (INTERNAL_ERROR, "the server took too long to answer"),
        (INTERNAL_ERROR, "the connection broke while the request was going out"),
        (INTERNAL_ERROR, "the connection broke while the answer was coming in"),
        (INTERNAL_ERROR, "the answer was cut short — the server stopped sending before it was complete"),
        (INTERNAL_ERROR, "the server closed the connection without an answer"),
        (INTERNAL_ERROR, "the answer is bigger than 2 MB"),
        (INTERNAL_ERROR, "the answer is more than 1048576 bytes"),
        (INTERNAL_ERROR, "byte budget: this run of the extension has moved all the bytes it may (2 GiB, both ways, streams and HTTP requests together)"),
        (INTERNAL_ERROR, "no answer from the server"),
        (INTERNAL_ERROR, "could not reach the server"),
        (INTERNAL_ERROR, "the request was stopped before it got an answer"),
        (INTERNAL_ERROR, "the host's answer is not an HTTP answer (missing field `status`)"),
        (INTERNAL_ERROR, "the host's answer was not sent: its message is 1200000 bytes, more than the 1048576 bytes one line holds"),
        (shale_source_protocol::framing::METHOD_NOT_FOUND, "something nobody has seen before"),
    ];
    let (client, _, account) = write_fixture();
    let try_with = |code: i64, message: &'static str| {
        let net = ErrNet { code, message, asked: std::sync::Mutex::new(0) };
        let outcome = client.send(&net, &account, "POST", &comments(), Some(&serde_json::json!({"body": "x"})));
        assert_eq!(*net.asked.lock().unwrap(), 1, "{message}: one request");
        outcome.unwrap_err()
    };
    for (code, message) in before_sending {
        assert!(matches!(try_with(code, message), Fail::Refused(m) if m.contains("not sent") && m.contains("Nothing was written")), "{message}");
    }
    for (code, message) in maybe_sent {
        assert!(matches!(try_with(code, message), Fail::Unsure(m) if m.contains("may have reached the forge") && m.contains("not known")), "{message}");
    }
}

// spec: FRG-183, FRG-188
#[test]
fn frg_183_every_phrase_of_before_sending_is_still_a_word_of_the_hosts_own_errors() {
    // the phrases are copied from the host's errors; when the host changes one, this fails and the list is brought up to date (a phrase that no longer matches would only turn
    // a refusal into "not sure", but the message to the person gets worse)
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let host: String =
        ["src/http_curl.rs", "src/http_redirect.rs", "src/grant.rs", "src/connect/http.rs"].iter().map(|f| std::fs::read_to_string(root.join(f)).unwrap_or_else(|e| panic!("{f}: {e}"))).collect::<Vec<_>>().join("\n").to_lowercase();
    // (the SDK fills in the method)
    let sdk = std::fs::read_to_string(root.join("crates/shale-addon-sdk/src/long.rs")).expect("the SDK's file of long messages").replace("{method}", "http/request");
    let host = host + &sdk.to_lowercase();
    for phrase in BEFORE_SENDING {
        assert!(host.contains(phrase), "the host no longer says {phrase:?}: bring BEFORE_SENDING (client.rs) up to date");
    }
}
