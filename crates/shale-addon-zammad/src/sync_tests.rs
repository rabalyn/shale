//! The tests of the sync on the fake host (ZAM-013 to ZAM-040, ZAM-049, EXT-103, EXT-105, EXT-109): the pretend server answers the
//! `http/request` of the add-on, the fake host keeps what it proposes as the note's identity, list keys and dates that `vault/list` then
//! shows, as the real host does. What the host writes into a note (the merge, the files, the folders) has its own tests.

use super::*;
use crate::fake_host::FakeHost;
use crate::query::Query;
use crate::state::path_of;
use serde_json::json;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{LayoutKey, LayoutProposal};
use std::path::PathBuf;

struct Rig {
    host: FakeHost,
    dir: test_dir::TestDir,
    settings: AccountConfig,
    zone: Zone,
    /// counts the changes made with `touch`, so that each gives the ticket a time of its own
    ticks: u32,
}

/// 2026-11-28 18:00:00 UTC, the time of the runs.
fn run_time() -> i64 {
    parse_iso_utc("2026-11-28T18:00:00Z").unwrap()
}

impl Rig {
    /// A pretend Zammad with `n` tickets (1 to n, every third tagged `vpn`, each with one customer article) and an account with one query for all.
    fn new(n: u64) -> Rig {
        let mut host = FakeHost::new();
        for id in 1..=n {
            host.zammad.add_ticket(id, &format!("Ticket {id} about printers"), if id % 2 == 0 { "closed" } else { "open" }, "2026-11-28T08:00:00.000Z", if id % 3 == 0 { &["vpn"] } else { &[] });
            let t = &mut host.zammad.tickets[id as usize - 1];
            t["owner_id"] = json!(7);
            t["customer_id"] = json!(5);
            t["created_at"] = json!("2026-11-01T10:00:00.000Z");
            host.zammad.add_article(
                id,
                json!({"id": id * 100, "ticket_id": id, "type": "email", "sender": "Customer", "internal": false, "from": "Max Mustermann <max@kunde.example>", "to": "support@example.com",
                "subject": format!("Ticket {id}"), "content_type": "text/plain", "body": format!("Hello from ticket {id}"), "created_at": "2026-11-01T10:00:00.000Z", "created_by": "max", "attachments": []}),
            );
        }
        host.zammad.users.insert(7, json!({"id": 7, "firstname": "Julia", "lastname": "Agent", "login": "julia"}));
        host.zammad.users.insert(5, json!({"id": 5, "firstname": "Max", "lastname": "Mustermann", "login": "max@kunde.example"}));
        let settings = AccountConfig { url: "http://127.0.0.1:3000".into(), queries: vec![Query { name: "all".into(), text: "*".into(), paused: false }], ..AccountConfig::default() };
        Rig { host, dir: test_dir::TestDir::new("zammad-sync"), settings, zone: Zone::utc(), ticks: 0 }
    }

    fn state(&self) -> PathBuf {
        self.dir.path().join("state.json")
    }

    fn run_with(&mut self, confirmed: bool) -> RunResult {
        let state = self.state();
        run(&mut self.host, &Run { account: "Work", settings: &self.settings, state_path: &state, zone: &self.zone, confirmed, now: run_time() })
    }

    fn run(&mut self) -> RunResult {
        self.run_with(true)
    }

    /// The last proposal made for a ticket.
    fn proposal(&self, id: u64) -> &LayoutProposal {
        self.host.last_proposal(id).unwrap_or_else(|| panic!("no proposal for ticket {id}"))
    }

    fn touch(&mut self, id: u64, f: impl FnOnce(&mut serde_json::Value)) {
        self.ticks += 1;
        let t = self.host.zammad.tickets.iter_mut().find(|t| t["id"] == id).unwrap();
        f(t);
        t["updated_at"] = json!(format!("2026-11-28T09:{:02}:00.000Z", self.ticks));
    }

    fn proposed_ids(&self) -> Vec<String> {
        self.host.proposals.iter().map(|p| p.id.clone()).collect()
    }

    fn value(&self, id: u64, key: &str) -> Option<&KeyValue> {
        self.proposal(id).keys.iter().chain(&self.proposal(id).late_keys).find(|k| k.key == key).map(|k| &k.value)
    }

    fn requests_since(&self, from: usize) -> Vec<String> {
        self.host.zammad.requests().iter().skip(from).cloned().collect()
    }
}

fn text(s: &str) -> Option<KeyValue> {
    Some(KeyValue::Text(s.into()))
}

// spec: ZAM-013
#[test]
fn zam_013_an_account_without_a_runnable_query_syncs_nothing_and_says_so() {
    let mut rig = Rig::new(2);
    rig.settings.queries = vec![Query { name: "off".into(), text: "*".into(), paused: true }];
    let r = rig.run();
    assert_eq!(r.stopped.as_deref(), Some(query::NO_QUERIES));
    assert!(rig.host.proposals.is_empty() && rig.host.zammad.requests().is_empty(), "nothing was asked for");
    assert!(r.failed_run() && !r.clean);
}

// spec: ZAM-005
#[test]
fn zam_005_an_address_the_token_may_not_go_to_stops_the_run_before_a_request() {
    let mut rig = Rig::new(2);
    rig.settings.url = "http://zammad.example.com".into();
    let r = rig.run();
    assert!(r.stopped.as_deref().is_some_and(|s| s.contains("https")), "{r:?}");
    assert!(rig.host.calls.is_empty());
}

// spec: ZAM-031, ZAM-050, EXT-096
#[test]
fn zam_031_the_seed_proposes_one_note_per_ticket_named_number_and_title_in_the_month_of_its_creation() {
    let mut rig = Rig::new(7);
    let r = rig.run();
    assert_eq!((r.new, r.changed, r.unchanged, r.failed), (7, 0, 0, 0), "{r:?}");
    assert!(r.clean && r.stopped.is_none() && r.errors.is_empty());
    assert_eq!(rig.proposed_ids(), ["1", "2", "3", "4", "5", "6", "7"], "in the order of the ticket ids");
    assert_eq!(rig.proposal(1).name, "10001 Ticket 1 about printers");
    assert_eq!(rig.proposal(1).month, "2026-11", "the creation month of the ticket, not the day of the sync (ZAM-050)");
    assert_eq!((rig.value(3, "owner"), rig.value(3, "customer")), (text("Julia Agent").as_ref(), text("Max Mustermann").as_ref()));
    assert_eq!(rig.value(3, "tags"), Some(&KeyValue::List(vec!["zammad/vpn".into()])));
    assert_eq!(rig.value(3, "zammad-queries"), Some(&KeyValue::List(vec!["all".into()])));
    let s = &rig.proposal(3).sections[0];
    assert_eq!((s.id.as_str(), s.heading.as_str(), s.body.text.as_str()), ("300", "Max Mustermann, 2026-11-01 10:00, mail", "Hello from ticket 3"));
    assert_eq!(rig.proposal(3).title, "Ticket 3 about printers");
    // the progress counts the tickets of the run and names the task the person can cancel
    let steps: Vec<&str> = rig.host.progress.iter().filter_map(|p| p.step.as_deref()).collect();
    assert_eq!((steps.first(), steps.last()), (Some(&"0 of 7"), Some(&"7 of 7")));
    assert!(rig.host.progress.iter().all(|p| p.key == "sync-Work" && p.cancellable));
    // the state: the query is seeded and its point is the server's start time
    let st = AccountState::load(&rig.state());
    assert_eq!(st.queries["all"], QueryState { seeded: true, last_id: 0, last_ok: crate::clock::parse_http_date("Sat, 28 Nov 2026 17:28:00 GMT").unwrap() });
}

// spec: EXT-094
#[test]
fn ext_094_a_whole_run_goes_through_the_host_without_a_credential_in_any_message() {
    let mut rig = Rig::new(3);
    rig.run();
    let text = rig.host.calls.iter().map(|(m, p)| format!("{m} {p}")).collect::<Vec<_>>().join("\n");
    assert!(!text.contains(crate::fake_server::TOKEN) && !text.to_ascii_lowercase().contains("authorization"), "{text}");
    assert!(rig.host.sent.iter().all(|r| r.account == "Work"));
}

// spec: ZAM-034
#[test]
fn zam_034_a_run_without_a_change_proposes_nothing_and_does_not_fetch_a_ticket_again() {
    let mut rig = Rig::new(4);
    rig.run();
    let proposed = rig.host.proposals.len();
    let mark = rig.host.zammad.requests().len();
    let r = rig.run();
    assert_eq!((r.new, r.changed, r.unchanged), (0, 0, 4), "{r:?}");
    assert_eq!(rig.host.proposals.len(), proposed, "no note is proposed again");
    let asked = rig.requests_since(mark);
    assert!(asked.iter().all(|r| r.contains("tickets/search")), "only the search: {asked:?}");
}

// spec: ZAM-034, EXT-102
#[test]
fn zam_034_the_notes_the_host_lists_are_read_page_by_page_and_only_those_of_this_account() {
    let mut rig = Rig::new(5);
    rig.run();
    rig.host.page_size = 2;
    rig.host.add_note("Other", 1, "2026-11-30T00:00:00.000Z", &["other"]);
    let mark = rig.host.calls.len();
    let r = rig.run();
    assert_eq!(r.unchanged, 5, "{r:?}");
    let lists = rig.host.calls[mark..].iter().filter(|(m, _)| m == "vault/list").count();
    assert_eq!(lists, 3, "five notes in pages of two");
    assert!(rig.host.calls[mark..].iter().all(|(m, p)| m != "vault/list" || p["account"] == "Work"));
}

// spec: ZAM-034
#[test]
fn zam_034_when_the_host_cannot_list_its_notes_every_ticket_is_proposed_and_the_host_decides() {
    let mut rig = Rig::new(3);
    rig.run();
    rig.host.refuse.insert("vault/list".into(), RpcError::new(INTERNAL_ERROR, "no list"));
    let before = rig.host.proposals.len();
    let r = rig.run();
    assert_eq!((r.new, r.failed), (3, 0), "nothing is known, so each ticket goes out: {r:?}");
    assert_eq!(rig.host.proposals.len(), before + 3);
}

// spec: ZAM-032
#[test]
fn zam_032_an_incremental_run_asks_the_range_query_from_the_last_start_minus_the_margin() {
    let mut rig = Rig::new(3);
    rig.run();
    let mark = rig.host.zammad.requests().len();
    rig.host.zammad.date = "Sun, 29 Nov 2026 08:00:00 GMT".into();
    rig.run();
    let want = query::since("*", crate::clock::parse_http_date("Sat, 28 Nov 2026 17:28:00 GMT").unwrap() - 86_400);
    let asked = rig.requests_since(mark);
    assert!(asked[0].contains(&crate::client::encode(&want)), "{asked:?} for {want}");
    assert!(want.ends_with("updated_at:[2026-11-27T17:28:00Z TO *]"), "{want}");
    // the next run is from the start of this one: the server's clock of that answer
    let st = AccountState::load(&rig.state());
    assert_eq!(st.queries["all"].last_ok, crate::clock::parse_http_date("Sun, 29 Nov 2026 08:00:00 GMT").unwrap());
}

// spec: ZAM-037, ZAM-040
#[test]
fn zam_037_an_incremental_run_proposes_only_the_changed_ticket_and_a_state_title_tag_and_owner_change_is_in_it() {
    let mut rig = Rig::new(4);
    rig.run();
    let before = rig.host.proposals.len();
    rig.touch(2, |t| {
        t["state"] = json!("open");
        t["title"] = json!("Ticket 2 about printers, now urgent");
        t["owner_id"] = json!(5);
    });
    rig.host.zammad.tags.insert(2, vec!["urgent".into(), "vpn".into()]);
    let mark = rig.host.zammad.requests().len();
    let r = rig.run();
    assert_eq!((r.new, r.changed, r.unchanged), (0, 1, 3), "{r:?}");
    assert_eq!(rig.host.proposals.len(), before + 1);
    assert_eq!(rig.host.proposals.last().unwrap().id, "2");
    assert_eq!((rig.value(2, "state"), rig.value(2, "title"), rig.value(2, "owner")), (text("open").as_ref(), text("Ticket 2 about printers, now urgent").as_ref(), text("Max Mustermann").as_ref()));
    assert_eq!(rig.value(2, "tags"), Some(&KeyValue::List(vec!["zammad/urgent".into(), "zammad/vpn".into()])));
    assert_eq!(rig.proposal(2).title, "Ticket 2 about printers, now urgent");
    let asked = rig.requests_since(mark);
    assert!(asked.iter().filter(|r| r.contains("ticket_articles")).count() == 1 && asked.iter().all(|r| !r.contains("ticket_articles/by_ticket/1")), "only the changed ticket was fetched: {asked:?}");
}

// spec: ZAM-037
#[test]
fn zam_037_a_new_article_comes_with_the_older_ones_and_the_host_keeps_those_that_did_not_change() {
    let mut rig = Rig::new(2);
    rig.run();
    rig.host.zammad.add_article(
        1,
        json!({"id": 150, "ticket_id": 1, "type": "note", "sender": "Agent", "internal": true, "from": "Julia Agent via Support <support@example.com>",
        "content_type": "text/html", "body": "<p>Neu gestartet.</p><blockquote type=\"cite\"><p>Alt</p></blockquote>", "created_at": "2026-11-26T12:00:00.000Z", "created_by": "julia", "attachments": []}),
    );
    rig.touch(1, |t| t["article_count"] = json!(2));
    let r = rig.run();
    assert_eq!((r.changed, r.unchanged), (1, 1), "{r:?}");
    let p = rig.proposal(1);
    assert_eq!(p.sections.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["100", "150"], "all the articles: the host compares them by id (EXT-097)");
    assert_eq!(p.sections[1].heading, "Julia Agent via Support, 2026-11-26 12:00, internal note");
    assert_eq!(p.sections[1].body.kind, shale_source_protocol::BodyKind::Html);
    assert_eq!(p.sections[1].body.text, "<p>Neu gestartet.</p><blockquote type=\"cite\"><p>Alt</p></blockquote>");
}

// spec: ZAM-016
#[test]
fn zam_016_a_ticket_found_by_two_queries_is_one_proposal_that_names_both() {
    let mut rig = Rig::new(6);
    rig.settings.queries = vec![Query { name: "vpn".into(), text: "tags:vpn".into(), paused: false }, Query { name: "all".into(), text: "*".into(), paused: false }];
    let r = rig.run();
    assert_eq!(r.new, 6, "{r:?}");
    assert_eq!(rig.host.proposals.len(), 6);
    assert_eq!(rig.value(3, "zammad-queries"), Some(&KeyValue::List(vec!["vpn".into(), "all".into()])));
    assert_eq!(rig.value(1, "zammad-queries"), Some(&KeyValue::List(vec!["all".into()])));
    assert_eq!(rig.host.zammad.requests().iter().filter(|r| r.contains("ticket_articles/by_ticket/3")).count(), 1, "fetched once");
}

// spec: ZAM-016, ZAM-017
#[test]
fn zam_017_a_query_that_is_paused_adds_nothing_and_a_new_query_seeds_while_the_old_one_runs_incrementally() {
    let mut rig = Rig::new(6);
    let q = |name: &str, text: &str, paused: bool| Query { name: name.into(), text: text.into(), paused };
    rig.settings.queries = vec![q("vpn", "tags:vpn", false)];
    assert_eq!(rig.run().new, 2);
    rig.settings.queries = vec![q("vpn", "tags:vpn", true), q("closed", "state.name:closed", false)];
    let r = rig.run();
    assert_eq!((r.new, r.changed), (2, 1), "tickets 2 and 4 are new, 6 is known and gets the name of the query; the vpn notes are not asked for: {r:?}");
    assert_eq!(rig.host.proposals.len(), 5);
    let six = rig.proposal(6);
    assert_eq!(rig.value(6, "zammad-queries"), Some(&KeyValue::List(vec!["closed".into()])), "the host adds it to the note's queries");
    assert!(six.sections.is_empty() && !rig.proposal(6).keys.iter().any(|k| k.key == "tags" || k.key == "owner"), "only the queries change: the articles, tags and names stay as the note has them");
    rig.settings.queries = vec![q("vpn", "tags:vpn", false), q("closed", "state.name:closed", false)];
    let r = rig.run();
    assert_eq!((r.new, r.changed, r.unchanged), (0, 0, 4), "both queries run incrementally now and find the four tickets as they were: {r:?}");
}

// spec: ZAM-031, EXT-105
#[test]
fn zam_031_a_seed_over_the_limit_asks_first_and_runs_when_the_person_says_yes() {
    let mut rig = Rig::new(8);
    rig.settings.ask_above = 5;
    let r = rig.run_with(false);
    assert_eq!(r.ask, Some(8));
    assert!(rig.host.proposals.is_empty() && !r.clean && !r.failed_run(), "nothing was proposed and it is no failure");
    assert!(rig.host.zammad.requests().iter().all(|q| q.contains("only_total_count")), "only the count was asked for");
    let r = rig.run_with(true);
    assert_eq!((r.ask, r.new), (None, 8));
    // a limit of 0 never asks, and a seed that is done is never asked about again
    rig.settings.ask_above = 0;
    assert_eq!(rig.run_with(false).ask, None);
    rig.settings.ask_above = 5;
    assert_eq!(rig.run_with(false).ask, None, "the seed is done");
}

// spec: ZAM-030, ZAM-031, EXT-015
#[test]
fn zam_031_a_seed_that_is_cancelled_keeps_a_cursor_and_the_next_run_goes_on_after_it() {
    let mut rig = Rig::new(10);
    rig.host.cancel_at_step = Some("4 of 10".into());
    let r = rig.run();
    assert!(r.cancelled && !r.clean && r.stopped.is_none(), "{r:?}");
    assert_eq!(r.new, 4, "every note that was proposed is complete");
    let st = AccountState::load(&rig.state());
    assert_eq!(st.queries["all"], QueryState { seeded: false, last_id: 4, last_ok: 0 });
    rig.host.cancel_at_step = None;
    rig.host.cancelled = false;
    let mark = rig.host.zammad.requests().len();
    let r = rig.run();
    assert_eq!((r.new, r.unchanged), (6, 0), "the rest, not the first four again: {r:?}");
    assert!(rig.requests_since(mark).iter().all(|q| !q.contains("by_ticket/1?") && !q.contains("by_ticket/4?")), "{:?}", rig.requests_since(mark));
    assert_eq!(rig.host.notes.len(), 10);
    assert!(AccountState::load(&rig.state()).queries["all"].seeded);
}

// spec: ZAM-030
#[test]
fn zam_030_a_run_that_is_stopped_before_its_first_ticket_proposes_nothing() {
    let mut rig = Rig::new(3);
    rig.host.cancelled = true;
    let r = rig.run();
    assert!(r.cancelled && rig.host.proposals.is_empty());
    assert!(!AccountState::load(&rig.state()).queries.get("all").is_some_and(|q| q.seeded), "a stopped seed is not recorded as done");
}

// spec: ZAM-032, ZAM-006
#[test]
fn zam_032_a_run_that_fails_records_no_sync_point_and_a_throttling_server_is_no_partial_run() {
    let mut rig = Rig::new(3);
    rig.host.zammad.throttle = 1000;
    let r = rig.run();
    assert!(!r.clean && r.failed == 1 && r.new == 0 && r.failed_run(), "{r:?}");
    assert!(r.errors[0].contains("429") || r.errors[0].contains("Too many"), "{:?}", r.errors);
    assert!(!AccountState::load(&rig.state()).queries.contains_key("all"), "no point recorded");
    rig.host.zammad.throttle = 0;
    assert_eq!(rig.run().new, 3, "the next run is the seed again");
    // an incremental run that fails keeps its last point
    let before = AccountState::load(&rig.state());
    rig.host.zammad.fail_503 = 1000;
    let r = rig.run();
    assert!(!r.clean && r.failed == 1);
    assert_eq!(AccountState::load(&rig.state()), before);
}

// spec: ZAM-032
#[test]
fn zam_032_a_ticket_that_fails_freezes_the_points_of_its_queries_and_the_others_are_proposed() {
    let mut rig = Rig::new(4);
    // a ticket whose articles come back as something that is no list of articles
    rig.host.zammad.articles.insert(2, vec![json!({"body": "an article without an id"})]);
    let r = rig.run();
    assert_eq!((r.new, r.failed), (3, 1), "{r:?}");
    assert!(!r.clean && r.errors[0].starts_with("Ticket 10002:"), "{:?}", r.errors);
    let st = AccountState::load(&rig.state());
    assert_eq!(st.queries["all"], QueryState { seeded: false, last_id: 1, last_ok: 0 }, "the cursor stops before the ticket that failed");
    rig.host.zammad.articles.remove(&2);
    let r = rig.run();
    assert_eq!((r.new, r.unchanged, r.clean), (1, 2, true), "after the failed one: 2 is new, 3 and 4 are as the notes have them: {r:?}");
}

// spec: ZAM-032, EXT-096
#[test]
fn zam_032_a_note_the_host_does_not_take_is_a_failed_ticket_and_the_run_goes_on() {
    let mut rig = Rig::new(2);
    rig.host.refuse.insert("vault/propose".into(), RpcError::new(INTERNAL_ERROR, "the vault is not at hand"));
    let r = rig.run();
    assert_eq!((r.new, r.failed, r.clean), (0, 2, false), "{r:?}");
    assert!(r.errors[0].contains("the host did not take the note: the vault is not at hand"), "{:?}", r.errors);
    assert!(!AccountState::load(&rig.state()).queries.get("all").is_some_and(|q| q.seeded));
}

// spec: ZAM-008
#[test]
fn zam_008_a_token_that_lacks_a_right_is_named_and_the_proposal_leaves_out_what_it_could_not_read() {
    let mut rig = Rig::new(2);
    rig.host.zammad.forbid_tags = true;
    rig.host.zammad.forbid_users = true;
    let r = rig.run();
    assert_eq!((r.new, r.failed), (2, 0), "{r:?}");
    let mut lacked = r.lacked.clone();
    lacked.sort();
    assert_eq!(lacked, ["tags", "users"]);
    let p = rig.proposal(1);
    assert!(!p.keys.iter().any(|k| ["tags", "owner", "customer"].contains(&k.key.as_str())), "a key that is not there keeps the note's value: {:?}", p.keys.iter().map(|k| &k.key).collect::<Vec<_>>());
    assert_eq!(p.sections[0].body.text, "Hello from ticket 1");
    assert!(r.clean, "a missing right is no failed run");
}

// spec: ZAM-042, ZAM-035
#[test]
fn a_ticket_that_is_gone_when_its_articles_are_asked_for_is_counted_and_proposes_nothing() {
    let mut rig = Rig::new(3);
    rig.host.zammad.articles_gone.insert(2);
    let r = rig.run();
    assert_eq!((r.new, r.vanished, r.failed), (2, 1, 0), "{r:?}");
    assert!(!rig.proposed_ids().contains(&"2".to_string()));
    assert!(r.clean, "a gone ticket is no failure: the note it has stays");
}

// spec: ZAM-002
#[test]
fn a_refused_token_stops_the_run_with_the_words_of_the_check_and_proposes_nothing() {
    let mut rig = Rig::new(3);
    rig.host.token = "wrong".into();
    let r = rig.run();
    assert!(r.stopped.as_deref().is_some_and(|s| s.contains("refused the token") && s.contains("ticket.agent")), "{r:?}");
    assert!(rig.host.proposals.is_empty() && !r.clean);
    assert_eq!(r.failed, 1);
}

// spec: ZAM-006
#[test]
fn zam_006_a_server_that_cannot_be_reached_stops_the_run_with_its_words() {
    let mut rig = Rig::new(3);
    rig.host.zammad.unreachable = true;
    let r = rig.run();
    assert!(r.stopped.as_deref().is_some_and(|s| s.starts_with("Zammad cannot be reached at this address")), "{r:?}");
    assert!(rig.host.proposals.is_empty());
}

// spec: ZAM-009
#[test]
fn zam_009_what_a_run_reports_names_no_title_no_person_and_no_token() {
    let mut rig = Rig::new(3);
    rig.host.zammad.articles.insert(2, vec![json!({"body": "an article without an id"})]);
    let r = rig.run();
    let shown = format!("{r:?}");
    for secret in ["printers", "Max Mustermann", "Julia", "max@kunde", crate::fake_server::TOKEN] {
        assert!(!shown.contains(secret), "{secret} in {shown}");
    }
    assert!(r.errors[0].starts_with("Ticket 10002"), "numbers and counts only: {:?}", r.errors);
}

// spec: ZAM-053, EXT-101
#[test]
fn zam_053_attachments_are_requests_and_a_big_one_a_link_back_and_a_second_run_asks_for_nothing() {
    let mut rig = Rig::new(1);
    rig.settings.max_file_mb = 1;
    rig.host.zammad.articles.get_mut(&1).unwrap()[0]["attachments"] = json!([{"id": 9, "filename": "a.log", "size": 3}, {"id": 10, "filename": "big.csv", "size": 5_000_000}]);
    rig.host.zammad.attachments.insert((1, 100, 9), b"abc".to_vec());
    let r = rig.run();
    assert_eq!((r.new, r.too_big, r.files), (1, 1, 1), "{r:?}");
    let p = rig.proposal(1);
    assert_eq!(p.files.len(), 1);
    assert_eq!(p.files[0].name, "100-9-a.log", "named as it was before the move");
    assert!(p.files[0].request.to_blob && p.files[0].request.url.ends_with("/api/v1/ticket_attachment/1/100/9"));
    assert_eq!(p.too_big[0].url, "http://127.0.0.1:3000/#ticket/zoom/1");
    assert!(rig.host.zammad.requests().iter().all(|r| !r.contains("ticket_attachment")), "the add-on downloads nothing: the host does, and only for a new or changed section (EXT-101)");
    let mark = rig.host.zammad.requests().len();
    assert_eq!(rig.run().unchanged, 1);
    assert!(rig.requests_since(mark).iter().all(|r| !r.contains("ticket_attachment") && !r.contains("ticket_articles")));
}

// spec: ZAM-039, ZAM-054
#[test]
fn zam_039_the_conflict_copies_and_the_left_out_logos_the_host_reports_are_counted() {
    let mut rig = Rig::new(2);
    rig.host.conflicts = 1;
    rig.host.files_skipped = 2;
    let r = rig.run();
    assert_eq!((r.conflicts, r.logos), (2, 4), "{r:?}");
}

// spec: ZAM-049, ZAM-048
#[test]
fn zam_049_a_ticket_older_than_the_horizon_or_retired_is_not_fetched_and_an_anonymized_note_is_left_alone() {
    let mut rig = Rig::new(5);
    rig.settings.horizon_months = Some(1);
    rig.touch(2, |t| t["updated_at"] = json!("2026-09-01T00:00:00.000Z"));
    rig.host.zammad.tickets[1]["updated_at"] = json!("2026-09-01T00:00:00.000Z");
    // ticket 3 was deleted by the retention, ticket 4 is an anonymized note
    Retired { version: 1, ids: [3].into() }.save(&retired_path(&rig.state())).unwrap();
    rig.host.notes.push(shale_source_protocol::ListedNote {
        keys: vec![
            LayoutKey { key: "zammad-account".into(), value: KeyValue::Text("Work".into()) },
            LayoutKey { key: "zammad-id".into(), value: KeyValue::Number(4.into()) },
            LayoutKey { key: "zammad-anonymized".into(), value: KeyValue::Text("2026-06-01".into()) },
        ],
        created: None,
        modified: None,
    });
    let mark = rig.host.zammad.requests().len();
    let r = rig.run();
    assert_eq!((r.new, r.skipped), (2, 3), "tickets 1 and 5 are proposed; 2 is old, 3 is retired, 4 is anonymized: {r:?}");
    assert_eq!(rig.proposed_ids(), ["1", "5"]);
    assert!(rig.requests_since(mark).iter().all(|q| !q.contains("by_ticket/2") && !q.contains("by_ticket/3") && !q.contains("by_ticket/4")));
    assert!(r.clean);
}

// spec: EXT-096, EXT-003
#[test]
fn ext_096_a_note_too_big_for_one_message_is_proposed_in_parts_and_counts_once() {
    let mut rig = Rig::new(1);
    let body = "ä".repeat(400_000);
    let big = |id: u64| json!({"id": id, "ticket_id": 1, "type": "email", "sender": "Customer", "internal": false, "from": "Max <max@kunde.example>", "content_type": "text/plain", "body": body, "created_at": "2026-11-01T10:00:00.000Z", "attachments": []});
    rig.host.zammad.articles.insert(1, vec![big(1), big(2), big(3)]);
    let r = rig.run();
    assert_eq!((r.new, r.failed), (1, 0), "{r:?}");
    let parts = rig.host.proposals_of(1);
    assert!(parts.len() > 1, "{}", parts.len());
    assert_eq!(parts.iter().map(|p| p.layout.as_ref().unwrap().sections.len()).sum::<usize>(), 3);
}

// spec: EXT-103
#[test]
fn ext_103_the_state_file_is_the_one_the_account_and_the_vault_id_name() {
    let rig = Rig::new(1);
    let a = path_of(rig.dir.path(), "Work", "9f2c4a1b07");
    assert!(a.starts_with(rig.dir.path()) && a.to_string_lossy().ends_with("-9f2c4a1b07.json"));
}
