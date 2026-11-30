//! The tests of the client, all against the pretend Zammad server of `fake_server.rs` (ZAM-086).

use super::*;
use crate::calendar::dav::tests::closed_port;
use crate::property_test_support;
use crate::zammad::fake_server::{FakeZammad, TOKEN};
use proptest::prelude::*;
use serde_json::json;
use std::sync::Mutex;

type Waits = Arc<Mutex<Vec<Duration>>>;

/// A pretend server with `n` tickets (ids 1 to n, every third tagged `vpn`) and a client that records its waits.
fn setup(n: u64) -> (FakeZammad, Client, Waits) {
    let fake = FakeZammad::start();
    {
        let mut g = fake.state.lock().unwrap();
        for id in 1..=n {
            g.add_ticket(id, &format!("Ticket {id} about printers"), if id % 2 == 0 { "closed" } else { "open" }, &format!("2026-11-{:02}T10:00:00.000Z", id.min(28)), if id % 3 == 0 { &["vpn"] } else { &[] });
        }
    }
    let (client, waits) = client_for(&fake, TOKEN);
    (fake, client, waits)
}

fn client_for(fake: &FakeZammad, token: &str) -> (Client, Waits) {
    let waits: Waits = Arc::default();
    let w = waits.clone();
    let client = Client::new(&fake.address(), Secret::new(token)).unwrap().with_pause(move |d| w.lock().unwrap().push(d));
    (client, waits)
}

fn secs(w: &Waits) -> Vec<u64> {
    w.lock().unwrap().iter().map(Duration::as_secs).collect()
}

fn ids(t: &[Ticket]) -> Vec<u64> {
    t.iter().map(|t| t.id).collect()
}

// spec: ZAM-004
#[test]
fn zam_004_the_client_can_only_send_get_and_everything_it_sent_was_a_get() {
    assert_eq!(Method::ALL.map(Method::as_str), ["GET"], "the list of every method the client can send");
    let (fake, client, _) = setup(4);
    fake.state.lock().unwrap().links.insert(2, vec![("parent".into(), 3)]);
    fake.state.lock().unwrap().tickets[1]["state"] = json!("merged");
    fake.state.lock().unwrap().add_article(1, json!({"id": 1, "body": "x"}));
    fake.state.lock().unwrap().attachments.insert((1, 1, 1), b"abc".to_vec());
    client.me().unwrap();
    client.search_all("*", 2).unwrap();
    client.search_first("*", 1).unwrap();
    client.count("*").unwrap();
    client.has_search_index().unwrap();
    client.fetch(1).unwrap();
    client.fetch(2).unwrap();
    client.tags(1).unwrap();
    client.articles(1).unwrap();
    client.user(1).unwrap();
    client.organization(1).unwrap();
    client.attachment(1, 1, 1, 100).unwrap();
    let requests = fake.requests();
    assert!(requests.len() >= 14, "{requests:?}");
    assert!(requests.iter().all(|r| r.starts_with("GET /api/v1/")), "{requests:?}");
}

// spec: ZAM-005
#[test]
fn zam_005_the_token_only_goes_to_an_https_address_or_this_computer() {
    let token = || Secret::new("tok");
    assert!(Client::new("https://zammad.example.com/", token()).is_ok());
    assert!(Client::new("http://127.0.0.1:3000", token()).is_ok());
    for bad in ["http://zammad.example.com", "ftp://zammad.example.com", "https://user:pw@zammad.example.com", "https://zammad.example.com/?x=1", "zammad.example.com", "https://zam mad.test", ""] {
        assert!(matches!(Client::new(bad, token()), Err(Error::Setup(_))), "{bad}");
    }
    assert!(matches!(Client::new("https://zammad.example.com", Secret::new("  ")), Err(Error::Setup(_))));
    assert!(matches!(Client::new("https://zammad.example.com", Secret::new("a\nb")), Err(Error::Setup(_))));
    assert_eq!(Client::new("https://zammad.example.com///", token()).unwrap().base, "https://zammad.example.com");
}

// spec: ZAM-005
// spec: ZAM-084
#[test]
fn zam_084_a_redirect_to_another_server_is_refused_and_that_server_sees_nothing() {
    let other = FakeZammad::start();
    let (fake, client, waits) = setup(1);
    fake.state.lock().unwrap().redirect_to = Some(other.address());
    let err = client.me().unwrap_err();
    assert!(matches!(&err, Error::Network(m) if m.contains("does not send your access token")), "{err:?}");
    assert!(other.state.lock().unwrap().auth_seen.iter().all(String::is_empty), "the other server never saw the token");
    assert!(fake.state.lock().unwrap().auth_seen.iter().all(|a| a.contains(TOKEN)));
    assert!(secs(&waits).is_empty(), "a refusal is not tried again");
}

// spec: ZAM-005
#[test]
fn zam_005_an_answer_bigger_than_the_limit_is_an_error_and_not_tried_again() {
    let (fake, client, waits) = setup(1);
    fake.state.lock().unwrap().attachments.insert((1, 1, 1), vec![b'x'; 5000]);
    assert_eq!(client.attachment(1, 1, 1, 6000).unwrap().len(), 5000);
    let err = client.attachment(1, 1, 1, 1000).unwrap_err();
    assert!(matches!(&err, Error::Network(m) if m.contains("bigger than")), "{err:?}");
    assert!(secs(&waits).is_empty());
}

// spec: ZAM-003
#[test]
fn zam_003_the_token_comes_from_the_keyring_and_is_never_shown() {
    let fake = FakeZammad::start();
    let base = fake.address();
    assert!(crate::secrets::zammad_store(&base, "work", TOKEN));
    let client = Client::for_account(&base, "work", &Secret::default()).unwrap();
    assert_eq!(client.me().unwrap().login, "julia");
    let shown = format!("{client:?} {:?}", Client::new(&base, Secret::new("secret-token-text")).unwrap());
    assert!(!shown.contains(TOKEN) && !shown.contains("secret-token-text") && shown.contains("***"), "{shown}");
    crate::secrets::zammad_clear(&base, "work");
    assert!(matches!(Client::for_account(&base, "work", &Secret::default()), Err(Error::Setup(_))), "no token at all");
    let from_file = Client::for_account(&base, "work", &Secret::new(TOKEN)).unwrap();
    assert!(from_file.me().is_ok(), "the settings file's token when the keyring has none");
}

// spec: ZAM-086
#[test]
fn a_bad_token_is_refused_at_once_and_never_retried() {
    let (fake, _, _) = setup(1);
    let (client, waits) = client_for(&fake, "wrong");
    assert_eq!(client.me().unwrap_err(), Error::Unauthorized);
    assert_eq!(client.search_all("*", 10).unwrap_err(), Error::Unauthorized);
    assert_eq!(client.has_search_index().unwrap_err(), Error::Unauthorized);
    assert!(secs(&waits).is_empty());
    assert!(Error::Unauthorized.to_string().contains("token"));
}

#[test]
fn the_check_reads_the_name_the_roles_and_whether_tickets_can_be_read() {
    let (_fake, client, _) = setup(0);
    let me = client.me().unwrap();
    assert_eq!(me, Me { id: 7, login: "julia".into(), name: "Julia Agent".into(), roles: vec!["Agent".into()] });
    assert!(me.can_read_tickets());
    assert!(!Me { roles: vec!["Customer".into()], ..me }.can_read_tickets());
}

// spec: ZAM-006
#[test]
fn zam_006_a_429_is_tried_again_and_the_retry_after_is_honoured() {
    let (fake, client, waits) = setup(1);
    {
        let mut g = fake.state.lock().unwrap();
        g.throttle = 2;
        g.retry_after = Some(7);
    }
    assert!(client.me().is_ok());
    assert_eq!(secs(&waits), [7, 7]);
    assert_eq!(fake.requests().len(), 3);
}

// spec: ZAM-006
#[test]
fn zam_006_without_a_retry_after_the_wait_doubles_and_a_long_one_is_cut_to_five_minutes() {
    let (fake, client, waits) = setup(1);
    fake.state.lock().unwrap().throttle = 3;
    assert!(client.me().is_ok());
    assert_eq!(secs(&waits), [1, 2, 4]);
    waits.lock().unwrap().clear();
    {
        let mut g = fake.state.lock().unwrap();
        g.throttle = 1;
        g.retry_after = Some(86_400);
    }
    assert!(client.me().is_ok());
    assert_eq!(secs(&waits), [300]);
    waits.lock().unwrap().clear();
    fake.state.lock().unwrap().fail_503 = 1;
    assert!(client.me().is_ok(), "a 5xx is tried again too");
    assert_eq!(secs(&waits), [1]);
}

// spec: ZAM-006
#[test]
fn zam_006_after_five_retries_the_error_is_shown_with_zammads_words() {
    let (fake, client, waits) = setup(1);
    fake.state.lock().unwrap().throttle = 100;
    let err = client.me().unwrap_err();
    assert_eq!(err, Error::Status { code: 429, message: "Too many requests".into() });
    assert_eq!(secs(&waits), [1, 2, 4, 8, 16]);
    assert_eq!(fake.requests().len(), 6, "the first try and five more");
    assert_eq!(err.to_string(), "Zammad answered with status 429: Too many requests");
    assert_eq!(Error::Status { code: 500, message: String::new() }.to_string(), "Zammad answered with status 500.");
}

// spec: ZAM-006
#[test]
fn zam_006_a_server_that_cannot_be_reached_is_tried_again_and_then_named_in_words() {
    let down = closed_port();
    let waits: Waits = Arc::default();
    let w = waits.clone();
    let client = Client::new(&format!("http://127.0.0.1:{}", down.port), Secret::new("t")).unwrap().with_pause(move |d| w.lock().unwrap().push(d));
    let err = client.me().unwrap_err();
    assert!(matches!(&err, Error::Network(m) if m.contains("could not connect")), "{err:?}");
    assert_eq!(secs(&waits), [1, 2, 4, 8, 16]);
}

// spec: ZAM-007
#[test]
fn zam_007_paging_goes_by_ascending_id_until_a_page_is_empty() {
    let (fake, client, _) = setup(25);
    let found = client.search_all("*", 10).unwrap();
    assert_eq!(ids(&found.tickets), (1..=25).collect::<Vec<_>>());
    assert_eq!(found.tickets[2].title, "Ticket 3 about printers");
    assert_eq!(found.tickets[2].state, "open");
    let pages: Vec<String> = fake.requests().iter().filter(|r| r.contains("tickets/search")).cloned().collect();
    assert_eq!(pages.len(), 4, "three pages and the empty one");
    assert!(pages.iter().all(|p| p.contains("sort_by=id&order_by=asc") && !p.contains("updated_at") && p.contains("per_page=10") && p.contains("expand=true")), "{pages:?}");
    assert!(pages[3].contains("page=4"));
    assert_eq!(client.search_all("tags:vpn", 100).unwrap().tickets.len(), 8);
    assert!(client.search_all("tags:none", 100).unwrap().tickets.is_empty());
}

// spec: ZAM-007
#[test]
fn zam_007_a_server_that_caps_the_page_size_loses_nothing_and_one_that_ignores_page_does_not_loop() {
    let (fake, client, _) = setup(25);
    fake.state.lock().unwrap().page_cap = Some(7);
    assert_eq!(ids(&client.search_all("*", 100).unwrap().tickets), (1..=25).collect::<Vec<_>>());
    fake.state.lock().unwrap().page_cap = None;
    fake.state.lock().unwrap().ignore_page = true;
    fake.state.lock().unwrap().requests.clear();
    assert_eq!(ids(&client.search_all("*", 10).unwrap().tickets), (1..=10).collect::<Vec<_>>());
    assert_eq!(fake.requests().len(), 2, "the second page brought no new ticket id");
}

// spec: ZAM-007
#[test]
fn zam_007_both_answer_shapes_of_the_search_are_read() {
    let (fake, client, _) = setup(5);
    fake.state.lock().unwrap().assets_shape = true;
    let found = client.search_all("state.name:open", 2).unwrap();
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
    let (_fake, client, _) = setup(10);
    let found = client.search_all("*", 100).unwrap();
    let noon = 1_795_886_880; // Sat, 28 Nov 2026 17:28:00 GMT
    assert_eq!(found.server_time, Some(noon));
    assert_eq!(iso_utc(noon), "2026-11-28T17:28:00Z");
    let query = super::super::query::since("tags:vpn", crate::calendar::time::days_from_civil(2026, 11, 5) * 86_400);
    assert_eq!(query, "(tags:vpn) AND updated_at:[2026-11-05T00:00:00Z TO *]");
    assert_eq!(ids(&client.search_all(&query, 100).unwrap().tickets), [6, 9], "tickets 3 is older than the 5th");
}

#[test]
fn dates_are_read_and_written_in_the_forms_zammad_and_http_use() {
    assert_eq!(parse_http_date("Sat, 28 Nov 2026 17:28:00 GMT"), Some(1_795_886_880));
    assert_eq!(parse_iso_utc("2026-11-28T17:28:00.000Z"), Some(1_795_886_880));
    assert_eq!(parse_iso_utc("2026-11-28T17:28:00Z"), Some(1_795_886_880));
    assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
    for bad in ["", "yesterday", "Sat, 28 Nov 2026 17:28:00 CET", "Sat, 32 Nov 2026 17:28:00 GMT", "Sat, 28 Foo 2026 17:28:00 GMT", "Sat, 28 Nov 2026 25:28:00 GMT", "Sat, 28 Nov 2026 17:28 GMT", "Sat, 28 Nov 2026 17:28:00:01 GMT"] {
        assert_eq!(parse_http_date(bad), None, "{bad}");
    }
    for bad in ["", "2026-11-28", "2026-11-28 17:28:00Z", "2026-13-28T17:28:00Z", "2026-11-28T17:28:00+01:00", "2026-11-28T24:00:00Z"] {
        assert_eq!(parse_iso_utc(bad), None, "{bad}");
    }
    assert_eq!(encode("a b&c=d:[1 TO *]/é"), "a%20b%26c%3Dd%3A%5B1%20TO%20%2A%5D%2F%C3%A9");
}

proptest! {
    #![proptest_config(property_test_support::config())]

    // spec: ZAM-007
    #[test]
    fn zam_007_the_range_query_time_reads_back_as_written(secs in 0i64..4_102_444_800) {
        prop_assert_eq!(parse_iso_utc(&iso_utc(secs)), Some(secs));
    }
}

// spec: ZAM-013
// spec: ZAM-015
#[test]
fn zam_015_the_count_and_the_first_five_titles_come_before_a_query_is_saved() {
    let (fake, client, _) = setup(30);
    assert_eq!(client.count("tags:vpn").unwrap(), 10);
    let p = super::super::query::preview(&client, "title:*printers*").unwrap();
    assert_eq!(p.total, 30);
    assert_eq!(p.titles, ["Ticket 1 about printers", "Ticket 2 about printers", "Ticket 3 about printers", "Ticket 4 about printers", "Ticket 5 about printers"]);
    let requests = fake.requests();
    assert!(requests.iter().any(|r| r.contains("only_total_count=true")) && requests.iter().any(|r| r.contains("limit=5")), "{requests:?}");
    let none = super::super::query::preview(&client, "tags:nothing").unwrap();
    assert_eq!((none.total, none.titles.len()), (0, 0));
    // a refused query shows Zammad's answer
    let err = super::super::query::preview(&client, "BAD(").unwrap_err();
    assert_eq!(err, Error::Status { code: 422, message: "Unable to parse the search query".into() });
}

// spec: ZAM-019
#[test]
fn zam_019_a_server_without_a_search_index_is_found_by_a_probe() {
    let (fake, client, waits) = setup(3);
    assert_eq!(client.has_search_index(), Ok(true));
    fake.state.lock().unwrap().no_index = true;
    assert_eq!(client.has_search_index(), Ok(false));
    fake.state.lock().unwrap().throttle = 1;
    assert!(matches!(client.has_search_index(), Err(Error::Status { code: 429, .. })), "a throttled probe says nothing about the index");
    assert!(secs(&waits).is_empty(), "the probe is one request");
}

// spec: ZAM-007
// spec: ZAM-086
#[test]
fn a_deleted_ticket_and_one_the_token_may_not_read_are_one_answer() {
    let (fake, client, waits) = setup(4);
    {
        let mut g = fake.state.lock().unwrap();
        g.removed.insert(1);
        g.forbidden.insert(2);
    }
    for id in [1, 2] {
        assert_eq!(client.fetch(id).unwrap_err(), Error::Removed, "ticket {id}");
        assert_eq!(client.articles(id).unwrap_err(), Error::Removed);
    }
    assert_eq!(client.fetch(99).unwrap_err(), Error::Removed, "an id that never existed answers the same");
    assert_eq!(ids(&client.search_all("*", 100).unwrap().tickets), [3, 4], "the search stops listing them");
    assert_eq!(Error::Removed.to_string(), "The ticket was deleted in Zammad or is no longer accessible.");
    assert!(secs(&waits).is_empty(), "404 and 403 are not tried again");
}

// spec: ZAM-008
#[test]
fn a_token_without_the_right_to_read_users_gets_a_403_the_caller_can_tell_from_a_removed_ticket() {
    let (fake, client, _) = setup(1);
    fake.state.lock().unwrap().forbid_users = true;
    assert!(matches!(client.user(5), Err(Error::Status { code: 403, .. })));
    assert!(matches!(client.organization(5), Err(Error::Status { code: 403, .. })));
    fake.state.lock().unwrap().forbid_users = false;
    assert_eq!(client.user(5).unwrap()["id"], 5);
    assert_eq!(client.organization(6).unwrap()["id"], 6);
}

// spec: ZAM-086
#[test]
fn a_merged_ticket_names_the_ticket_it_went_into_by_its_parent_link() {
    let (fake, client, _) = setup(3);
    {
        let mut g = fake.state.lock().unwrap();
        g.tickets[0]["state"] = json!("merged");
        g.links.insert(1, vec![("normal".into(), 9), ("parent".into(), 3)]);
    }
    let merged = client.fetch(1).unwrap();
    assert!(merged.ticket.is_merged());
    assert_eq!(merged.merged_into, Some(3));
    let plain = client.fetch(2).unwrap();
    assert_eq!((plain.ticket.is_merged(), plain.merged_into), (false, None));
    assert_eq!(fake.requests().iter().filter(|r| r.contains("/links")).count(), 1, "only a merged ticket asks for its links");
    // a token that may not read links still gets the ticket
    fake.state.lock().unwrap().forbid_links = true;
    let blind = client.fetch(1).unwrap();
    assert!(blind.ticket.is_merged());
    assert_eq!(blind.merged_into, None);
}

// spec: ZAM-086
#[test]
fn tags_are_one_more_request_per_ticket() {
    let (fake, client, _) = setup(6);
    let mut found = client.search_all("*", 100).unwrap().tickets;
    assert!(found.iter().all(|t| t.tags.is_empty()));
    for t in &mut found {
        client.fill_tags(t).unwrap();
    }
    assert_eq!(found[2].tags, ["vpn"]);
    assert!(found[0].tags.is_empty());
    assert_eq!(fake.requests().iter().filter(|r| r.starts_with("GET /api/v1/tags?object=Ticket&o_id=")).count(), 6);
    fake.state.lock().unwrap().forbid_tags = true;
    assert!(matches!(client.tags(1), Err(Error::Status { code: 403, .. })), "named by the caller as a missing right");
}

#[test]
fn articles_come_with_their_attachments_and_their_body_as_markdown() {
    let (fake, client, _) = setup(1);
    fake.state.lock().unwrap().add_article(
        1,
        json!({"id": 11, "ticket_id": 1, "sender": "Customer", "from": "Ada <ada@example.com>", "internal": false, "content_type": "text/html", "created_at": "2026-11-01T10:00:00.000Z",
               "body": "<p>Thanks</p><blockquote type=\"cite\"><p>Question</p><blockquote type=\"cite\"><p>First</p></blockquote></blockquote>", "attachments": [{"id": 5, "filename": "a.png", "size": "2048"}, {"filename": "no id"}]}),
    );
    fake.state.lock().unwrap().add_article(1, json!({"id": 12, "internal": true, "content_type": "text/plain", "body": "> quoted\r\nanswer\r\n", "attachments": []}));
    let articles = client.articles(1).unwrap();
    assert_eq!(articles.len(), 2);
    assert_eq!(articles[0].markdown(&[]).text, "Thanks\n\n> Question\n>\n> > First");
    assert_eq!(articles[0].attachments, [Attachment { id: 5, filename: "a.png".into(), size: 2048, inline: false, content_id: String::new(), mime: String::new() }]);
    assert!(!articles[0].internal && articles[1].internal);
    assert_eq!(articles[1].markdown(&[]).text, "> quoted\nanswer");
    assert!(client.articles(5).unwrap().is_empty());
}
