//! The tests of the client, all on the fake host whose `http/request` answers from the pretend Zammad server (ZAM-086, EXT-109).

use super::*;
use crate::clock::{iso_utc, parse_iso_utc};
use crate::fake_host::FakeHost;
use crate::fake_server::TOKEN;
use serde_json::json;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};

fn client() -> Client {
    Client::new("work", "http://127.0.0.1:3000").unwrap()
}

/// A fake host with `n` tickets (ids 1 to n, every third tagged `vpn`).
fn setup(n: u64) -> FakeHost {
    let mut host = FakeHost::new();
    for id in 1..=n {
        host.zammad.add_ticket(id, &format!("Ticket {id} about printers"), if id % 2 == 0 { "closed" } else { "open" }, &format!("2026-11-{:02}T10:00:00.000Z", id.min(28)), if id % 3 == 0 { &["vpn"] } else { &[] });
    }
    host
}

fn secs(host: &FakeHost) -> Vec<u64> {
    host.waits.iter().map(Duration::as_secs).collect()
}

fn ids(t: &[Ticket]) -> Vec<u64> {
    t.iter().map(|t| t.id).collect()
}

// spec: ZAM-004
#[test]
fn zam_004_the_client_can_only_send_get_and_everything_it_sent_was_a_get() {
    assert_eq!(Method::ALL.map(Method::as_str), ["GET"], "the list of every method the client can send");
    let mut host = setup(4);
    host.zammad.tickets[1]["state"] = json!("merged");
    host.zammad.add_article(1, json!({"id": 1, "body": "x"}));
    host.zammad.attachments.insert((1, 1, 1), b"abc".to_vec());
    let c = client();
    c.me(&mut host).unwrap();
    c.search_all(&mut host, "*", 2).unwrap();
    c.search_first(&mut host, "*", 1).unwrap();
    c.count(&mut host, "*").unwrap();
    c.has_search_index(&mut host).unwrap();
    c.ticket(&mut host, 1).unwrap();
    c.tags(&mut host, 1).unwrap();
    c.articles(&mut host, 1).unwrap();
    c.user(&mut host, 1).unwrap();
    let requests = host.zammad.requests();
    assert!(requests.len() >= 9, "{requests:?}");
    assert!(requests.iter().all(|r| r.starts_with("GET /api/v1/")), "{requests:?}");
    assert!(host.sent.iter().all(|r| r.method == "GET" && r.body.is_none()));
}

// spec: ZAM-005
#[test]
fn zam_005_the_token_only_goes_to_an_https_address_or_this_computer() {
    assert!(Client::new("a", "https://zammad.example.com/").is_ok());
    assert!(Client::new("a", "http://127.0.0.1:3000").is_ok());
    assert!(Client::new("a", "http://localhost:3000").is_ok());
    assert!(Client::new("a", "http://[::1]:3000").is_ok());
    for bad in
        ["http://zammad.example.com", "ftp://zammad.example.com", "https://user:pw@zammad.example.com", "https://zammad.example.com/?x=1", "https://zammad.example.com/#top", "zammad.example.com", "https://zam mad.test", "", "https://"]
    {
        assert!(matches!(Client::new("a", bad), Err(Error::Setup(_))), "{bad}");
    }
    assert_eq!(Client::new("a", "https://zammad.example.com///").unwrap().base(), "https://zammad.example.com");
    assert_eq!(Client::new("a", "  https://zammad.example.com/ ").unwrap().base(), "https://zammad.example.com", "the outer spaces are not part of it");
}

// spec: EXT-094
#[test]
fn ext_094_the_add_on_never_sends_a_credential_and_the_token_the_host_adds_is_what_the_server_checks() {
    let mut host = setup(2);
    let c = client();
    c.me(&mut host).unwrap();
    c.search_all(&mut host, "*", 10).unwrap();
    assert!(!host.sent.is_empty());
    for r in &host.sent {
        assert_eq!(r.account, "work");
        assert!(r.headers.iter().all(|h| !["authorization", "cookie", "proxy-authorization"].contains(&h.name.to_ascii_lowercase().as_str())), "{r:?}");
        assert!(!serde_json::to_string(r).unwrap().contains(TOKEN));
    }
    assert!(host.zammad.auth_seen.iter().all(|a| a == &format!("Token token={TOKEN}")), "the host added it: {:?}", host.zammad.auth_seen);
}

// spec: ZAM-086
#[test]
fn a_bad_token_is_refused_at_once_and_never_retried() {
    let mut host = setup(1);
    host.token = "wrong".into();
    let c = client();
    assert_eq!(c.me(&mut host).unwrap_err(), Error::Unauthorized);
    assert_eq!(c.search_all(&mut host, "*", 10).unwrap_err(), Error::Unauthorized);
    assert_eq!(c.has_search_index(&mut host).unwrap_err(), Error::Unauthorized);
    assert!(secs(&host).is_empty());
    assert!(Error::Unauthorized.to_string().contains("token"));
}

#[test]
fn the_check_reads_the_name_the_roles_and_whether_tickets_can_be_read() {
    let mut host = setup(0);
    let me = client().me(&mut host).unwrap();
    assert_eq!(me, Me { id: 7, login: "julia".into(), name: "Julia Agent".into(), roles: vec!["Agent".into()] });
    assert!(me.can_read_tickets());
    assert!(!Me { roles: vec!["Customer".into()], ..me }.can_read_tickets());
}

// spec: ZAM-006
#[test]
fn zam_006_a_429_is_tried_again_and_the_retry_after_is_honoured() {
    let mut host = setup(1);
    host.zammad.throttle = 2;
    host.zammad.retry_after = Some(7);
    assert!(client().me(&mut host).is_ok());
    assert_eq!(secs(&host), [7, 7]);
    assert_eq!(host.zammad.requests().len(), 3);
}

// spec: ZAM-006
#[test]
fn zam_006_without_a_retry_after_the_wait_doubles_and_a_long_one_is_cut_to_five_minutes() {
    let mut host = setup(1);
    let c = client();
    host.zammad.throttle = 3;
    assert!(c.me(&mut host).is_ok());
    assert_eq!(secs(&host), [1, 2, 4]);
    host.waits.clear();
    host.zammad.throttle = 1;
    host.zammad.retry_after = Some(86_400);
    assert!(c.me(&mut host).is_ok());
    assert_eq!(secs(&host), [300]);
    host.waits.clear();
    host.zammad.fail_503 = 1;
    assert!(c.me(&mut host).is_ok(), "a 5xx is tried again too");
    assert_eq!(secs(&host), [1]);
}

// spec: ZAM-006
#[test]
fn zam_006_after_five_retries_the_error_is_shown_with_zammads_words() {
    let mut host = setup(1);
    host.zammad.throttle = 100;
    let err = client().me(&mut host).unwrap_err();
    assert_eq!(err, Error::Status { code: 429, message: "Too many requests".into() });
    assert_eq!(secs(&host), [1, 2, 4, 8, 16]);
    assert_eq!(host.zammad.requests().len(), 6, "the first try and five more");
    assert_eq!(err.to_string(), "Zammad answered with status 429: Too many requests");
    assert_eq!(Error::Status { code: 500, message: String::new() }.to_string(), "Zammad answered with status 500.");
}

// spec: ZAM-006
#[test]
fn zam_006_a_server_that_cannot_be_reached_is_tried_again_and_then_named_in_words() {
    let mut host = setup(1);
    host.zammad.unreachable = true;
    let err = client().me(&mut host).unwrap_err();
    assert!(matches!(&err, Error::Network(m) if m.contains("could not connect")), "{err:?}");
    assert_eq!(secs(&host), [1, 2, 4, 8, 16]);
}

// spec: ZAM-006, EXT-062
#[test]
fn zam_006_a_refusal_of_the_host_is_the_same_on_every_try_and_is_not_tried_again() {
    let mut host = setup(1);
    host.refuse.insert("http/request".into(), RpcError::new(INTERNAL_ERROR, "this account may not connect to evil.example (not on its list of servers)"));
    let err = client().me(&mut host).unwrap_err();
    assert!(matches!(&err, Error::Network(m) if m.contains("not on its list of servers")), "{err:?}");
    assert!(secs(&host).is_empty());
    assert!(host.zammad.requests().is_empty(), "the pretend server saw nothing");
}

// spec: ZAM-007
#[test]
fn zam_007_paging_goes_by_ascending_id_until_a_page_is_empty() {
    let mut host = setup(25);
    let c = client();
    let found = c.search_all(&mut host, "*", 10).unwrap();
    assert_eq!(ids(&found.tickets), (1..=25).collect::<Vec<_>>());
    assert_eq!(found.tickets[2].title, "Ticket 3 about printers");
    assert_eq!(found.tickets[2].state, "open");
    let pages: Vec<String> = host.zammad.requests().iter().filter(|r| r.contains("tickets/search")).cloned().collect();
    assert_eq!(pages.len(), 4, "three pages and the empty one");
    assert!(pages.iter().all(|p| p.contains("sort_by=id&order_by=asc") && !p.contains("updated_at") && p.contains("per_page=10") && p.contains("expand=true")), "{pages:?}");
    assert!(pages[3].contains("page=4"));
    assert_eq!(c.search_all(&mut host, "tags:vpn", 100).unwrap().tickets.len(), 8);
    assert!(c.search_all(&mut host, "tags:none", 100).unwrap().tickets.is_empty());
}

// spec: ZAM-007
#[test]
fn zam_007_a_server_that_caps_the_page_size_loses_nothing_and_one_that_ignores_page_does_not_loop() {
    let mut host = setup(25);
    let c = client();
    host.zammad.page_cap = Some(7);
    assert_eq!(ids(&c.search_all(&mut host, "*", 100).unwrap().tickets), (1..=25).collect::<Vec<_>>());
    host.zammad.page_cap = None;
    host.zammad.ignore_page = true;
    host.zammad.requests.clear();
    assert_eq!(ids(&c.search_all(&mut host, "*", 10).unwrap().tickets), (1..=10).collect::<Vec<_>>());
    assert_eq!(host.zammad.requests().len(), 2, "the second page brought no new ticket id");
}

// spec: ZAM-007
#[test]
fn zam_007_both_answer_shapes_of_the_search_are_read() {
    let mut host = setup(5);
    host.zammad.assets_shape = true;
    let found = client().search_all(&mut host, "state.name:open", 2).unwrap();
    assert_eq!(ids(&found.tickets), [1, 3, 5]);
    assert_eq!(found.tickets[0].number, "10001");
    assert_eq!(found.tickets[0].raw["group"], "1st Level");
    assert!(tickets_of(&json!({"nothing": 1})).is_err());
    assert!(tickets_of(&json!("text")).is_err());
    assert!(tickets_of(&json!([{"no_id": 1}])).is_err());
    assert_eq!(tickets_of(&json!({"tickets": [3, 4], "assets": {"Ticket": {"3": {"id": 3}}}})).unwrap().len(), 1, "an id without an asset is skipped");
}

#[test]
fn the_search_gives_the_servers_clock_for_the_sync_point_and_the_range_query_finds_only_the_changed() {
    let mut host = setup(10);
    let c = client();
    let found = c.search_all(&mut host, "*", 100).unwrap();
    let noon = 1_795_886_880; // Sat, 28 Nov 2026 17:28:00 GMT
    assert_eq!(found.server_time, Some(noon));
    assert_eq!(iso_utc(noon), "2026-11-28T17:28:00Z");
    let query = crate::query::since("tags:vpn", parse_iso_utc("2026-11-05T00:00:00Z").unwrap());
    assert_eq!(query, "(tags:vpn) AND updated_at:[2026-11-05T00:00:00Z TO *]");
    assert_eq!(ids(&c.search_all(&mut host, &query, 100).unwrap().tickets), [6, 9], "tickets 3 is older than the 5th");
}

#[test]
fn a_text_for_a_query_string_is_percent_encoded_but_for_the_unreserved_characters() {
    assert_eq!(encode("a b&c=d:[1 TO *]/é"), "a%20b%26c%3Dd%3A%5B1%20TO%20%2A%5D%2F%C3%A9");
    assert_eq!(encode("AZaz09-_.~"), "AZaz09-_.~");
}

// spec: ZAM-019
#[test]
fn zam_019_a_server_without_a_search_index_is_found_by_a_probe() {
    let mut host = setup(3);
    let c = client();
    assert_eq!(c.has_search_index(&mut host), Ok(true));
    host.zammad.no_index = true;
    assert_eq!(c.has_search_index(&mut host), Ok(false));
    host.zammad.throttle = 1;
    assert!(matches!(c.has_search_index(&mut host), Err(Error::Status { code: 429, .. })), "a throttled probe says nothing about the index");
    assert!(secs(&host).is_empty(), "the probe is one request");
}

// spec: ZAM-007, ZAM-086
#[test]
fn a_deleted_ticket_and_one_the_token_may_not_read_are_one_answer() {
    let mut host = setup(4);
    host.zammad.removed.insert(1);
    host.zammad.forbidden.insert(2);
    let c = client();
    for id in [1, 2] {
        assert_eq!(c.ticket(&mut host, id).unwrap_err(), Error::Removed, "ticket {id}");
        assert_eq!(c.articles(&mut host, id).unwrap_err(), Error::Removed);
    }
    assert_eq!(c.ticket(&mut host, 99).unwrap_err(), Error::Removed, "an id that never existed answers the same");
    assert_eq!(ids(&c.search_all(&mut host, "*", 100).unwrap().tickets), [3, 4], "the search stops listing them");
    assert_eq!(Error::Removed.to_string(), "The ticket was deleted in Zammad or is no longer accessible.");
    assert!(secs(&host).is_empty(), "404 and 403 are not tried again");
}

// spec: ZAM-008
#[test]
fn a_token_without_the_right_to_read_users_gets_a_403_the_caller_can_tell_from_a_removed_ticket() {
    let mut host = setup(1);
    let c = client();
    host.zammad.forbid_users = true;
    assert!(matches!(c.user(&mut host, 5), Err(Error::Status { code: 403, .. })));
    host.zammad.forbid_users = false;
    assert_eq!(c.user(&mut host, 5).unwrap()["id"], 5);
}

// spec: ZAM-086
#[test]
fn tags_are_one_more_request_per_ticket() {
    let mut host = setup(6);
    let c = client();
    let found = c.search_all(&mut host, "*", 100).unwrap().tickets;
    let tags: Vec<Vec<String>> = found.iter().map(|t| c.tags(&mut host, t.id).unwrap()).collect();
    assert_eq!(tags[2], ["vpn"]);
    assert!(tags[0].is_empty());
    assert_eq!(host.zammad.requests().iter().filter(|r| r.starts_with("GET /api/v1/tags?object=Ticket&o_id=")).count(), 6);
    host.zammad.forbid_tags = true;
    assert!(matches!(c.tags(&mut host, 1), Err(Error::Status { code: 403, .. })), "named by the caller as a missing right");
}

#[test]
fn articles_come_with_their_attachments() {
    let mut host = setup(1);
    host.zammad.add_article(
        1,
        json!({"id": 11, "ticket_id": 1, "sender": "Customer", "from": "Ada <ada@example.com>", "internal": false, "content_type": "text/html", "created_at": "2026-11-01T10:00:00.000Z",
               "body": "<p>Thanks</p>", "attachments": [{"id": 5, "filename": "a.png", "size": "2048"}, {"filename": "no id"},
               {"id": 6, "filename": "logo.png", "size": 90, "preferences": {"Content-ID": "<logo@x>", "Mime-Type": "Image/PNG"}}]}),
    );
    host.zammad.add_article(1, json!({"id": 12, "internal": true, "content_type": "text/plain", "body": "> quoted\r\nanswer\r\n", "attachments": []}));
    let articles = client().articles(&mut host, 1).unwrap();
    assert_eq!(articles.len(), 2);
    assert_eq!(articles[0].body, "<p>Thanks</p>", "the body stays as Zammad has it: the host converts it (EXT-100)");
    assert_eq!(articles[0].attachments[0], Attachment { id: 5, filename: "a.png".into(), size: 2048, inline: false, content_id: String::new(), mime: String::new() });
    assert_eq!(articles[0].attachments[1], Attachment { id: 6, filename: "logo.png".into(), size: 90, inline: true, content_id: "logo@x".into(), mime: "image/png".into() });
    assert_eq!(articles[0].attachments.len(), 2, "an attachment without an id is left out");
    assert!(!articles[0].internal && articles[1].internal);
    assert!(client().articles(&mut host, 5).unwrap().is_empty());
}

// spec: EXT-101
#[test]
fn ext_101_the_request_of_a_file_asks_for_a_blob_without_credentials_and_answers_the_bytes() {
    let mut host = setup(1);
    host.zammad.attachments.insert((1, 11, 5), b"file bytes".to_vec());
    let r = client().attachment_request(1, 11, 5);
    assert!(r.to_blob && r.method == "GET" && r.url == "http://127.0.0.1:3000/api/v1/ticket_attachment/1/11/5", "{r:?}");
    assert!(r.headers.iter().all(|h| !h.name.eq_ignore_ascii_case("authorization")));
    // the host runs it through the account's credentials (the fake host adds the token and ignores the spool)
    let answer: HttpResponse = serde_json::from_value(host.call(methods::HTTP_REQUEST, serde_json::to_value(&r).unwrap()).unwrap()).unwrap();
    assert_eq!(answer.status, 200);
    assert_eq!(base64::engine::general_purpose::STANDARD.decode(answer.body_base64).unwrap(), b"file bytes");
}

/// A ticket with `n` articles of about 2 KB of text each, so the list of articles is over one protocol line.
fn big_articles(n: u64) -> FakeHost {
    let mut host = setup(1);
    for id in 1..=n {
        let body: String = (0..2000).map(|i| (b'a' + ((i as u64 * 7 + id) % 26) as u8) as char).collect();
        host.zammad.add_article(1, json!({"id": id, "ticket_id": 1, "sender": "Customer", "internal": false, "content_type": "text/plain", "created_at": "2026-11-01T10:00:00.000Z", "body": body, "attachments": []}));
    }
    host
}

// spec: EXT-110
#[test]
fn ext_110_a_list_of_articles_over_512_kib_is_read_in_chunks_until_eof_and_is_the_same_as_a_small_one() {
    let mut host = big_articles(600);
    let list = serde_json::to_vec(&host.zammad.articles[&1]).unwrap();
    assert!(list.len() > 2 * 512 * 1024 && list.len() < 3 * 512 * 1024, "{}", list.len());
    let articles = client().articles(&mut host, 1).unwrap();
    assert_eq!(articles.len(), 600);
    assert_eq!(articles[599].id, 600);
    assert_eq!(articles[0].body.len(), 2000);
    // three reads, each starting where the last ended
    assert_eq!(host.reads.iter().map(|r| r.1).collect::<Vec<_>>(), [0, 512 * 1024, 1024 * 1024]);
    assert!(host.reads.iter().all(|r| r.0 == host.reads[0].0), "one handle");
    assert!(host.large.is_empty(), "the host drops the answer when it was read to the end");
    // the same articles as the host that sends the list whole (before the feature)
    let mut whole = big_articles(600);
    whole.large_answers = false;
    let same = client().articles(&mut whole, 1).unwrap();
    assert!(whole.reads.is_empty());
    assert_eq!(articles.iter().map(|a| (a.id, a.body.clone())).collect::<Vec<_>>(), same.iter().map(|a| (a.id, a.body.clone())).collect::<Vec<_>>());
}

// spec: EXT-110
#[test]
fn ext_110_a_big_answer_that_is_cut_changed_or_refused_on_the_way_is_an_error_and_never_half_a_list() {
    use crate::fake_host::Damage;
    for damage in [Damage::Flip, Damage::Cut] {
        let mut host = big_articles(600);
        host.damage = damage;
        let err = client().articles(&mut host, 1).unwrap_err();
        assert!(matches!(&err, Error::Network(m) if m.contains("not what the host announced")), "{damage:?}: {err:?}");
    }
    // the host refuses a read (the handle is gone): the words of the host
    let mut host = big_articles(600);
    host.refuse.insert(methods::HTTP_READ.into(), RpcError::new(shale_source_protocol::framing::INVALID_PARAMS, "handle is not an answer that is still kept"));
    let err = client().articles(&mut host, 1).unwrap_err();
    assert!(matches!(&err, Error::Network(m) if m.contains("still kept")), "{err:?}");
    // an answer the host announces as bigger than the client reads is not read at all
    let mut host = FakeHost::new();
    let large = LargeBody { handle: 1, size: MAX_JSON_BYTES as u64 + 1, sha256: "0".repeat(64) };
    assert!(matches!(read_large(&mut host, &large), Err(Error::Network(m)) if m.contains("bigger than")));
    assert!(host.reads.is_empty());
}
