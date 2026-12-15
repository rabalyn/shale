// spec: FRG-011
//! The tests of the client: one request, the retries, the quota, the conditional request and the headers (FRG-008, FRG-011, FRG-018, FRG-023, FRG-107).

use super::*;
use crate::clock::ManualClock;
use crate::fake_net::FakeNet;
use crate::fake_server::REPO;
use crate::testkit::{config, START_MS};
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
