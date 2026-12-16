//! The tests of the sync on the fake host (ZAM-013 to ZAM-040, ZAM-049, EXT-103, EXT-105, EXT-109): the pretend server answers the
//! `http/request` of the add-on, the fake host keeps what it proposes as the note's identity, list keys and dates that `vault/list` then
//! shows, as the real host does. What the host writes into a note (the merge, the files, the folders) has its own tests.

use super::*;
use crate::clock::parse_iso_utc;
use crate::fake_host::FakeHost;
use crate::query::Query;
use crate::state::{path_of, TypeRun};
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
    /// the time of the next run
    now: i64,
    /// the host speaks the families: the people get contact notes (ZAM-061)
    contacts: bool,
    /// the run is one the person started by hand (ZAM-059)
    manual: bool,
    /// the proposals the host accepted and did not write, named to the run (EXT-289)
    pending: Vec<PendingProposal>,
}

/// The start of the first run of a seed in the tests: the server's clock of the pretend Zammad.
fn first_start() -> i64 {
    crate::clock::parse_http_date("Sat, 28 Nov 2026 17:28:00 GMT").unwrap()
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
        Rig { host, dir: test_dir::TestDir::new("zammad-sync"), settings, zone: Zone::utc(), ticks: 0, now: run_time(), contacts: false, manual: false, pending: Vec::new() }
    }

    fn state(&self) -> PathBuf {
        self.dir.path().join("state.json")
    }

    fn run_with(&mut self, confirmed: bool) -> RunResult {
        let state = self.state();
        run(&mut self.host, &Run { account: "Work", settings: &self.settings, state_path: &state, zone: &self.zone, confirmed, manual: self.manual, now: self.now, contacts: self.contacts, pending: &self.pending })
    }

    fn run(&mut self) -> RunResult {
        self.run_with(true)
    }

    /// A run one hour later, as the schedule has it, whose `confirmed` the test names.
    fn run_with_later(&mut self, confirmed: bool) -> RunResult {
        self.now += 3600;
        self.run_with(confirmed)
    }

    /// A run `hours` later, as the host's schedule has it.
    fn run_later(&mut self, hours: i64) -> RunResult {
        self.now += hours * 3600;
        self.run()
    }

    /// A rig whose host negotiated the families: the people of the tickets get contact notes and the tickets link to them.
    fn with_contacts(n: u64) -> Rig {
        Rig { contacts: true, ..Rig::new(n) }
    }

    /// The Zammad users of the contact proposals, in the order they were made.
    fn contact_ids(&self) -> Vec<String> {
        self.host.contact_proposals().iter().map(|p| p.id.clone()).collect()
    }

    /// The text of a key of the last contact proposal of a user.
    fn contact_text(&self, id: u64, key: &str) -> String {
        match self.host.last_contact(id).and_then(|p| p.keys.iter().find(|k| k.key == key)).map(|k| &k.value) {
            Some(KeyValue::Text(t)) => t.clone(),
            Some(KeyValue::Bool(b)) => b.to_string(),
            other => panic!("contact {id} {key}: {other:?}"),
        }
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
        self.host.ticket_proposals().iter().map(|p| p.id.clone()).collect()
    }

    fn value(&self, id: u64, key: &str) -> Option<&KeyValue> {
        self.proposal(id).keys.iter().chain(&self.proposal(id).late_keys).find(|k| k.key == key).map(|k| &k.value)
    }

    /// The requests since `from`, but the one that reads the list of the states, which every run makes once (ZAM-059).
    fn requests_since(&self, from: usize) -> Vec<String> {
        self.host.zammad.requests().iter().skip(from).filter(|r| !r.contains("/ticket_states")).cloned().collect()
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
    assert!(rig.host.progress.iter().all(|p| p.key == "sync:Work" && p.cancellable));
    // the state: the query is seeded and its point is the server's start time
    let st = AccountState::load(&rig.state());
    assert_eq!(st.queries["all"], QueryState { seeded: true, last_id: 0, last_ok: crate::clock::parse_http_date("Sat, 28 Nov 2026 17:28:00 GMT").unwrap(), text: Some("*".into()), from: 0, ..QueryState::default() });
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
    assert!(rig.requests_since(0).iter().all(|q| q.contains("only_total_count")), "only the count was asked for (and the list of the states)");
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
    assert_eq!(st.queries["all"], QueryState { seeded: false, last_id: 4, last_ok: 0, text: Some("*".into()), from: 0, repeat: false, seed_start: Some(first_start()) });
    rig.host.cancel_at_step = None;
    rig.host.cancelled = false;
    let mark = rig.host.zammad.requests().len();
    let r = rig.run();
    assert_eq!((r.new, r.unchanged), (6, 4), "the rest; the first four are looked at again (they changed after the seed began, #1099) and are as the notes have them: {r:?}");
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
    assert!(!AccountState::load(&rig.state()).queries.get("all").is_some_and(|q| q.seeded || q.last_ok != 0 || q.last_id != 0), "no point recorded");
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
    assert_eq!(st.queries["all"], QueryState { seeded: false, last_id: 1, last_ok: 0, text: Some("*".into()), from: 0, repeat: false, seed_start: Some(first_start()) }, "the cursor stops before the ticket that failed");
    rig.host.zammad.articles.remove(&2);
    let r = rig.run();
    assert_eq!((r.new, r.unchanged, r.clean), (1, 3, true), "after the failed one: 2 is new; 1, 3 and 4 are as the notes have them (the seed looks at what changed since it began, #1099): {r:?}");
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

// spec: ZAM-124, ZAM-031, ZAM-032
#[test]
fn zam_124_the_age_limit_is_in_the_search_text_of_the_seed_the_count_and_the_run() {
    let mut rig = Rig::new(6);
    for id in 1..=3 {
        rig.host.zammad.tickets[id - 1]["updated_at"] = json!("2026-09-01T00:00:00.000Z");
    }
    rig.settings.max_age_days = 30;
    rig.settings.ask_above = 2;
    let cutoff = parse_iso_utc("2026-10-29T18:00:00Z").unwrap();
    let limited = query::since("*", cutoff);
    // the question counts what would be fetched: the three tickets of the window, not all six
    let r = rig.run_with(false);
    assert_eq!(r.ask, Some(3), "{r:?}");
    let asked = rig.requests_since(0);
    assert!(asked.iter().any(|q| q.contains("only_total_count") && q.contains(&crate::client::encode(&limited))), "{asked:?}");
    assert!(rig.host.proposals.is_empty(), "nothing is fetched before the yes");
    // the seed asks the same text and fetches only those
    let mark = rig.host.zammad.requests().len();
    let r = rig.run();
    assert_eq!((r.new, r.skipped, r.clean), (3, 0, true), "{r:?}");
    assert_eq!(rig.proposed_ids(), ["4", "5", "6"]);
    assert!(rig.requests_since(mark).iter().any(|q| q.contains(&crate::client::encode(&limited))), "{:?}", rig.requests_since(mark));
    // a window that moves: two days later with a limit of one day, the incremental run asks from the limit on, not from the last run
    rig.settings.max_age_days = 1;
    rig.touch(5, |t| t["title"] = json!("changed before the window"));
    let mark = rig.host.zammad.requests().len();
    let r = rig.run_later(48);
    let from = rig.now - 86_400;
    assert!(rig.requests_since(mark).iter().any(|q| q.contains(&crate::client::encode(&query::since("*", from)))), "{:?}", rig.requests_since(mark));
    assert_eq!((r.new, r.changed), (0, 0), "the change lies before the window: {r:?}");
    // nothing that exists is changed or removed by the limit
    assert_eq!(rig.host.notes.len(), 3);
}

// spec: ZAM-124, ZAM-049
#[test]
fn zam_124_the_narrower_of_the_age_limit_and_the_horizon_wins() {
    let mut rig = Rig::new(3);
    rig.host.zammad.tickets[0]["updated_at"] = json!("2026-10-01T00:00:00.000Z");
    rig.host.zammad.tickets[1]["updated_at"] = json!("2026-11-20T00:00:00.000Z");
    // the window of one month alone (2026-10-28): tickets 2 and 3
    rig.settings.horizon_months = Some(1);
    let r = rig.run();
    assert_eq!(r.new, 2, "{r:?}");
    assert!(rig.requests_since(0).iter().any(|q| q.contains(&crate::client::encode(&query::since("*", parse_iso_utc("2026-10-28T18:00:00Z").unwrap())))));
    // a wider limit of the account changes nothing: the narrower, the window, wins
    let mut rig = Rig::new(3);
    rig.host.zammad.tickets[0]["updated_at"] = json!("2026-10-01T00:00:00.000Z");
    rig.host.zammad.tickets[1]["updated_at"] = json!("2026-11-20T00:00:00.000Z");
    rig.settings.horizon_months = Some(1);
    rig.settings.max_age_days = 400;
    assert_eq!(rig.run().new, 2);
    // a narrower limit of the account wins over the window: five days leave only ticket 3
    let mut rig = Rig::new(3);
    rig.host.zammad.tickets[0]["updated_at"] = json!("2026-10-01T00:00:00.000Z");
    rig.host.zammad.tickets[1]["updated_at"] = json!("2026-11-20T00:00:00.000Z");
    rig.settings.horizon_months = Some(1);
    rig.settings.max_age_days = 5;
    let r = rig.run();
    assert_eq!(r.new, 1, "{r:?}");
    assert_eq!(rig.proposed_ids(), ["3"]);
    assert!(rig.requests_since(0).iter().any(|q| q.contains(&crate::client::encode(&query::since("*", parse_iso_utc("2026-11-23T18:00:00Z").unwrap())))));
}

// spec: ZAM-124, ZAM-049, ZAM-019
#[test]
fn zam_124_a_ticket_older_than_the_limit_that_a_server_delivers_anyway_is_skipped_and_its_note_is_left_alone() {
    let mut rig = Rig::new(3);
    assert_eq!(rig.run().new, 3);
    let before = rig.host.proposals.len();
    // a server that takes the range in the search text and does not apply it: ticket 1 comes back although it is older than the limit
    rig.host.zammad.ignore_range = true;
    rig.host.zammad.tickets[0]["updated_at"] = json!("2020-01-01T00:00:00.000Z");
    rig.settings.max_age_days = 30;
    let mark = rig.host.zammad.requests().len();
    let r = rig.run_later(1);
    assert_eq!((r.skipped, r.changed, r.new, r.unchanged, r.clean), (1, 0, 0, 2, true), "{r:?}");
    assert_eq!(rig.host.proposals.len(), before, "no note is proposed again, the old one included");
    assert!(rig.requests_since(mark).iter().all(|q| !q.contains("by_ticket/1?") && !q.contains("by_ticket/1/")), "{:?}", rig.requests_since(mark));
    // the fetch window does the same
    rig.settings.max_age_days = 0;
    rig.settings.horizon_months = Some(1);
    let r = rig.run_later(1);
    assert_eq!((r.skipped, r.changed), (1, 0), "{r:?}");
}

/// A query of the rig's account: its name and search text.
fn q(name: &str, text: &str) -> Query {
    Query { name: name.into(), text: text.into(), paused: false }
}

// spec: ZAM-125, ZAM-031, ZAM-034
#[test]
fn zam_125_a_changed_query_text_runs_completely_once() {
    let mut rig = Rig::new(6);
    rig.settings.queries = vec![q("vpn", "tags:vpn")];
    assert_eq!(rig.run().new, 2, "tickets 3 and 6");
    // the person edits the text under the same name: the question is asked as for a first sync, with the count of the new text
    rig.settings.queries = vec![q("vpn", "*")];
    rig.settings.ask_above = 3;
    let r = rig.run_with(false);
    assert_eq!(r.ask, Some(6), "{r:?}");
    assert_eq!(rig.proposed_ids(), ["3", "6"], "nothing was fetched before the yes");
    // the yes: the seed path, so the two tickets that are notes already are as they are, and the other four come
    let mark = rig.host.zammad.requests().len();
    let r = rig.run();
    assert_eq!((r.new, r.unchanged, r.clean), (4, 2, true), "{r:?}");
    assert!(rig.requests_since(mark).iter().all(|q| !q.contains("updated_at")), "a seed asks the text as it is: {:?}", rig.requests_since(mark));
    let st = AccountState::load(&rig.state());
    assert_eq!((st.queries["vpn"].seeded, st.queries["vpn"].text.as_deref()), (true, Some("*")));
    // once: the next run is incremental again
    let mark = rig.host.zammad.requests().len();
    let r = rig.run_later(1);
    assert_eq!((r.new, r.changed), (0, 0), "{r:?}");
    assert!(rig.requests_since(mark).iter().any(|q| q.contains("updated_at")), "{:?}", rig.requests_since(mark));
    // a change of the spaces around the text is no change of the query
    rig.settings.queries = vec![q("vpn", "  *  ")];
    let mark = rig.host.zammad.requests().len();
    rig.run_later(1);
    assert!(rig.requests_since(mark).iter().any(|q| q.contains("updated_at")));
}

// spec: ZAM-125, ZAM-124
#[test]
fn zam_125_a_widened_or_removed_limit_runs_completely_once_and_a_narrowed_one_does_not() {
    let mut rig = Rig::new(4);
    for id in 1..=2 {
        rig.host.zammad.tickets[id - 1]["updated_at"] = json!("2026-10-01T00:00:00.000Z");
    }
    rig.settings.max_age_days = 30;
    assert_eq!(rig.run().new, 2, "tickets 3 and 4 are in the window of 30 days (2026-10-29)");
    // narrowed: no full run, the incremental search from the last start
    rig.settings.max_age_days = 10;
    let mark = rig.host.zammad.requests().len();
    let last_ok = AccountState::load(&rig.state()).queries["all"].last_ok;
    let r = rig.run_later(1);
    assert_eq!((r.new, r.unchanged), (0, 2), "{r:?}");
    assert!(rig.requests_since(mark).iter().any(|q| q.contains(&crate::client::encode(&query::since("*", last_ok - 86_400)))), "{:?}", rig.requests_since(mark));
    // widened to 60 days (2026-09-29, a day later): ticket 1 and 2 come, the others are as they are; first the question, with the count of the wider text
    rig.settings.max_age_days = 60;
    rig.settings.ask_above = 1;
    let r = rig.run_with(false);
    assert_eq!(r.ask, Some(4), "{r:?}");
    let mark = rig.host.zammad.requests().len();
    let r = rig.run();
    assert_eq!((r.new, r.unchanged, r.clean), (2, 2, true), "{r:?}");
    assert!(rig.requests_since(mark).iter().any(|q| q.contains(&crate::client::encode(&query::since("*", rig.now - 60 * 86_400)))), "{:?}", rig.requests_since(mark));
    // once: the same limit is incremental again, and so is a narrower one
    let mark = rig.host.zammad.requests().len();
    rig.settings.max_age_days = 20;
    let r = rig.run_later(1);
    assert_eq!((r.new, r.unchanged), (0, 2), "{r:?}");
    assert!(rig.requests_since(mark).iter().all(|q| !q.contains("only_total_count")), "no question: nothing runs completely");
    // removed: the whole query once more (the text is asked as it is), and then it is incremental
    rig.settings.max_age_days = 0;
    let mark = rig.host.zammad.requests().len();
    let r = rig.run_later(1);
    assert_eq!((r.new, r.unchanged), (0, 4), "{r:?}");
    assert!(rig.requests_since(mark).iter().any(|q| q.contains("tickets/search") && !q.contains("updated_at")), "{:?}", rig.requests_since(mark));
    let mark = rig.host.zammad.requests().len();
    rig.run_later(1);
    assert!(rig.requests_since(mark).iter().any(|q| q.contains("updated_at")));
}

// spec: ZAM-125
#[test]
fn zam_125_a_state_file_from_before_has_no_text_and_causes_no_full_run() {
    let mut rig = Rig::new(4);
    rig.run();
    // the file as the first versions wrote it: no text, no reach
    let ok = AccountState::load(&rig.state()).queries["all"].last_ok;
    std::fs::write(rig.state(), serde_json::to_vec(&json!({"version": 1, "queries": {"all": {"seeded": true, "last_id": 0, "last_ok": ok}}, "contacts_ok": 0, "contacts_full": 0, "state_types": "done"})).unwrap()).unwrap();
    // the account has an age limit that the file never knew: that alone is no reason for a full run
    rig.settings.max_age_days = 30;
    let mark = rig.host.zammad.requests().len();
    let r = rig.run_later(1);
    assert_eq!((r.new, r.changed, r.unchanged), (0, 0, 4), "the incremental run found the four as the notes have them: {r:?}");
    assert!(rig.requests_since(mark).iter().any(|q| q.contains(&crate::client::encode(&query::since("*", ok - 86_400)))), "{:?}", rig.requests_since(mark));
    let st = AccountState::load(&rig.state());
    assert_eq!((st.queries["all"].text.as_deref(), st.queries["all"].from), (Some("*"), rig.now - 30 * 86_400), "the current text and limit are the known ones now");
    // a widened limit now is a full run
    rig.settings.max_age_days = 90;
    let mark = rig.host.zammad.requests().len();
    let r = rig.run_later(1);
    assert_eq!(r.unchanged, 4, "{r:?}");
    assert!(rig.requests_since(mark).iter().any(|q| q.contains("tickets/search") && !q.contains("only_total_count") && q.contains(&crate::client::encode(&query::since("*", rig.now - 90 * 86_400)))));
    // a seed that stopped keeps its cursor when the file knows where the seed began
    let mut rig = Rig::new(4);
    std::fs::write(rig.state(), serde_json::to_vec(&json!({"version": 1, "queries": {"all": {"seeded": false, "last_id": 2, "last_ok": 0, "seed_start": first_start() + 10 * 86_400}}, "state_types": "running"})).unwrap()).unwrap();
    let r = rig.run();
    assert_eq!((r.new, rig.proposed_ids()), (2, vec!["3".to_string(), "4".to_string()]), "the cursor of the file is kept: {r:?}");
    // a file from before the start of a seed was kept has no point to go on from: the seed starts over, so no change is missed (#1099)
    let mut rig = Rig::new(4);
    std::fs::write(rig.state(), serde_json::to_vec(&json!({"version": 1, "queries": {"all": {"seeded": false, "last_id": 2, "last_ok": 0}}, "state_types": "running"})).unwrap()).unwrap();
    let r = rig.run();
    assert_eq!((r.new, rig.proposed_ids()), (4, ["1", "2", "3", "4"].map(String::from).to_vec()), "{r:?}");
}

// spec: ZAM-125, ZAM-031
#[test]
fn zam_125_a_seed_that_stopped_starts_over_when_its_text_changes_again() {
    let mut rig = Rig::new(10);
    rig.host.cancel_at_step = Some("4 of 10".into());
    let r = rig.run();
    assert!(r.cancelled && r.new == 4, "{r:?}");
    assert_eq!(AccountState::load(&rig.state()).queries["all"].last_id, 4);
    // the text changes while the seed is half done: the cursor belongs to the old text, so the new one starts at the beginning
    rig.host.cancel_at_step = None;
    rig.host.cancelled = false;
    rig.settings.queries = vec![q("all", "state.name:closed")];
    let r = rig.run();
    assert_eq!((r.new, r.unchanged), (3, 2), "the five closed tickets, from the first (2 and 4 are notes already; with the old cursor they would not even be looked at): {r:?}");
    assert_eq!(rig.proposed_ids().last().map(String::as_str), Some("10"));
    let st = AccountState::load(&rig.state());
    assert_eq!((st.queries["all"].seeded, st.queries["all"].last_id, st.queries["all"].text.as_deref()), (true, 0, Some("state.name:closed")));
    // and when the text is the same, the cursor is used as before (the test of ZAM-031)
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
    assert_eq!((r.new, r.skipped), (2, 2), "tickets 1 and 5 are proposed; 2 is old and the search does not deliver it, 3 is retired, 4 is anonymized: {r:?}");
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

/// A reference to the contact of a Zammad user of the account `Work`, as the add-on sends it (EXT-113).
fn link(id: u64, name: &str) -> shale_source_protocol::NoteLink {
    let key = |k: &str, value: KeyValue| LayoutKey { key: k.into(), value };
    shale_source_protocol::NoteLink { label: name.into(), family: Some("contact".into()), keys: vec![key("zammad-account", KeyValue::Text("Work".into())), key("zammad-user-id", KeyValue::Number(id.into()))] }
}

/// A reference that names no family: the label as text.
fn label(name: &str) -> shale_source_protocol::NoteLink {
    shale_source_protocol::NoteLink { label: name.into(), family: None, keys: vec![] }
}

// spec: ZAM-056, ZAM-061, EXT-112, EXT-113
#[test]
fn zam_056_the_contact_of_a_person_is_proposed_before_the_ticket_that_names_them() {
    let mut rig = Rig::with_contacts(3);
    let r = rig.run();
    assert_eq!((r.new, r.failed, r.contacts), (3, 0, 2), "{r:?}: one contact for Max and one for Julia, however many tickets name them");
    assert_eq!(rig.contact_ids(), ["7", "5"], "in the order the first ticket is read: the owner, then the customer");
    // the order of the proposals across families is the order the host writes them in (EXT-112): a contact before the first ticket that names it
    let at = |family: bool, id: &str| rig.host.proposals.iter().position(|p| p.family.is_some() == family && p.id == id).unwrap_or_else(|| panic!("no proposal {id}"));
    assert!(at(true, "5") < at(false, "1") && at(true, "7") < at(false, "1"), "the contacts come before the ticket that names them");
    assert!(rig.host.proposals.iter().take_while(|p| p.family.is_some()).count() == 2, "and after them the tickets");
    // the ticket's people are references by user id, not by name
    assert_eq!(rig.value(1, "customer"), Some(&KeyValue::Link(link(5, "Max Mustermann"))));
    assert_eq!(rig.value(1, "owner"), Some(&KeyValue::Link(link(7, "Julia Agent"))));
    assert_eq!(rig.value(1, "people"), Some(&KeyValue::Links(vec![link(5, "Max Mustermann"), link(7, "Julia Agent")])), "the author of the article is Max, found by his name in the header; he is named once");
    assert!(rig.host.proposals.iter().filter(|p| p.family.is_some()).all(|p| p.layout.as_ref().is_some_and(|l| l.sections.is_empty() && l.files.is_empty())));
    // what is kept of a ticket's people for the retention names the users (ZAM-048)
    let store = PeopleStore::load(&crate::state::people_path(&rig.state()));
    assert_eq!(store.tickets["1"].users, Some(vec![5, 7]));
    // a run that proposes no ticket proposes no contact: the person's own deletion of a note is not undone
    let mark = rig.host.proposals.len();
    rig.run();
    assert_eq!(rig.host.proposals.len(), mark);
}

// spec: ZAM-056, EXT-113
#[test]
fn zam_056_a_stranger_a_robot_an_unreadable_user_and_the_system_user_stay_text_and_each_person_is_linked_by_user_id() {
    let mut rig = Rig::with_contacts(1);
    // the customer is a robot, the owner the system user; the article is by Zammad user 9 (Lena, with a name that another user has too) and by 11
    // (whom the token may not read), and a mail by a stranger
    rig.host.zammad.users.insert(9, json!({"id": 9, "firstname": "Lena", "lastname": "Twin", "login": "lena", "email": "lena@kunde.example"}));
    rig.host.zammad.users.insert(10, json!({"id": 10, "firstname": "Lena", "lastname": "Twin", "login": "lena2", "email": "lena2@kunde.example"}));
    rig.host.zammad.users.insert(8, json!({"id": 8, "firstname": "", "lastname": "", "name": "Robot", "login": "noreply@kunde.example", "email": "noreply@kunde.example"}));
    let t = &mut rig.host.zammad.tickets[0];
    t["customer_id"] = json!(8);
    t["owner_id"] = json!(1);
    let article = |id: u64, from: &str, by: u64| json!({"id": id, "ticket_id": 1, "type": "email", "sender": "Customer", "internal": false, "from": from, "content_type": "text/plain", "body": "x", "created_at": "2026-11-01T11:00:00.000Z", "created_by_id": by, "attachments": []});
    rig.host.zammad.articles.get_mut(&1).unwrap().clear();
    for a in [article(100, "Lena Twin <lena@kunde.example>", 9), article(101, "Lena Twin <lena2@kunde.example>", 10), article(102, "Stranger <x@example.org>", 1), article(103, "Robot <noreply@kunde.example>", 8)] {
        rig.host.zammad.add_article(1, a);
    }
    rig.run();
    assert_eq!(rig.contact_ids(), ["9", "10"], "a contact for each person who is one: no robot, no system user");
    assert_eq!(rig.value(1, "customer"), Some(&KeyValue::Link(label("Robot"))), "a robot stays text: a link with no family");
    assert_eq!(rig.value(1, "owner"), Some(&text_value("")), "the system user is no person");
    assert_eq!(
        rig.value(1, "people"),
        Some(&KeyValue::Links(vec![label("Robot"), link(9, "Lena Twin"), link(10, "Lena Twin"), label("Stranger")])),
        "two people with one name each get their own link by user id; a stranger and a robot are text"
    );
    // a user the token may not read stays text, and the ticket still goes out
    let mut rig = Rig::with_contacts(1);
    rig.host.zammad.forbid_users = true;
    let r = rig.run();
    assert_eq!((r.new, r.contacts, r.lacked.as_slice()), (1, 0, ["users".to_string()].as_slice()), "{r:?}");
    assert!(rig.host.contact_proposals().is_empty() && rig.value(1, "customer").is_none(), "the note keeps the name it has: the key is not in the proposal");
}

fn text_value(s: &str) -> KeyValue {
    KeyValue::Text(s.into())
}

// spec: ZAM-062, ZAM-061
#[test]
fn zam_062_a_change_in_zammad_that_moves_no_ticket_reaches_the_contact_by_one_search_and_a_deactivated_user_stays() {
    let mut rig = Rig::with_contacts(2);
    rig.host.zammad.users.get_mut(&5).unwrap()["updated_at"] = json!("2026-11-01T10:00:00.000Z");
    rig.host.zammad.users.get_mut(&7).unwrap()["updated_at"] = json!("2026-11-02T10:00:00.000Z");
    // a user the vault has no contact note for (nobody was named by a ticket): not made by the pass
    rig.host.zammad.users.insert(9, json!({"id": 9, "name": "Unnamed Person", "login": "u9", "updated_at": "2026-11-28T17:00:00.000Z"}));
    rig.run();
    assert_eq!(rig.contact_ids(), ["7", "5"]);
    assert!(rig.requests_since(0).iter().all(|r| !r.contains("users/search")), "the first run of a device reads nothing more: the tickets just named everyone");
    assert_eq!(rig.requests_since(0).iter().filter(|r| r.contains("users/5") || r.contains("users/7")).count(), 2, "each user once");
    assert_eq!(AccountState::load(&rig.state()).contacts_ok, run_time(), "the pass has a point");
    // Julia's phone changes and she is deactivated; no ticket moves
    {
        let u = rig.host.zammad.users.get_mut(&7).unwrap();
        u["phone"] = json!("+49 30 999");
        u["active"] = json!(false);
        u["updated_at"] = json!("2026-11-28T17:30:00.000Z");
    }
    let (before, mark) = (rig.host.proposals.len(), rig.host.zammad.requests().len());
    let r = rig.run_later(1);
    assert_eq!((r.new, r.changed, r.unchanged, r.contacts), (0, 0, 2, 1), "{r:?}");
    let asked = rig.requests_since(mark);
    assert_eq!(asked.iter().filter(|q| q.contains("users/search")).count(), 1, "one search: {asked:?}");
    assert!(asked[asked.iter().position(|q| q.contains("users/search")).unwrap()].contains("updated_at%3A%5B2026-11-27T18%3A00%3A00Z%20TO%20%2A%5D"), "the point of the last pass less the margin of a day: {asked:?}");
    assert!(asked.iter().all(|q| !q.contains("users/7") && !q.contains("users/5") && !q.contains("users/9")), "never one request per contact: {asked:?}");
    assert_eq!(rig.host.proposals.len(), before + 1, "the contact of the changed user that has a note, and nothing else");
    assert_eq!((rig.contact_text(7, "phone"), rig.contact_text(7, "zammad-active")), ("+49 30 999".to_string(), "false".to_string()), "a deactivated user stays, with its flag");
    assert_eq!(AccountState::load(&rig.state()).contacts_ok, rig.now);
}

// spec: ZAM-062
#[test]
fn zam_062_a_run_that_finds_no_changed_user_reads_no_list_of_the_contacts() {
    let mut rig = Rig::with_contacts(2);
    rig.run();
    let mark = rig.host.calls.len();
    let r = rig.run_later(1);
    assert!(!r.failed_run(), "{r:?}");
    let contact_lists = |rig: &Rig, from: usize| rig.host.calls[from..].iter().filter(|(m, p)| m == "vault/list" && p["family"] == "contact").count();
    assert_eq!(contact_lists(&rig, mark), 0, "nothing changed: no scan of the contacts folder");
    assert_eq!(AccountState::load(&rig.state()).contacts_ok, rig.now, "the pass still has its point");
    // a changed user: the list is read once, to learn which users have a note
    rig.host.zammad.users.get_mut(&7).unwrap()["updated_at"] = json!("2026-11-28T17:30:00.000Z");
    let mark = rig.host.calls.len();
    rig.run_later(1);
    assert_eq!(contact_lists(&rig, mark), 1, "one list for the whole pass");
}

// spec: ZAM-062
#[test]
fn zam_062_a_server_that_refuses_the_search_gets_the_contacts_one_by_one_at_most_once_a_day() {
    let mut rig = Rig::with_contacts(2);
    rig.host.zammad.users_search_refused = true;
    rig.run();
    // a contact the tickets do not name: it is brought up to date by the pass only
    rig.host.add_contact("Work", 8);
    rig.host.zammad.users.insert(8, json!({"id": 8, "firstname": "Hans", "lastname": "Dritter", "login": "hans", "phone": "030 111"}));
    let state = AccountState::load(&rig.state());
    assert_eq!((state.contacts_ok, state.contacts_full), (run_time(), run_time()), "the first run of a device does the pass");
    let mark = rig.host.zammad.requests().len();
    rig.run_later(1);
    let asked = rig.requests_since(mark);
    assert!(asked.iter().any(|q| q.contains("users/search")), "it tries the search: {asked:?}");
    assert!(asked.iter().all(|q| !q.contains("users/8")), "the one-by-one pass ran an hour ago: {asked:?}");
    let mark = rig.host.zammad.requests().len();
    rig.run_later(25);
    let asked = rig.requests_since(mark);
    assert_eq!(asked.iter().filter(|q| q.contains("users/8")).count(), 1, "a day later every known contact the run did not read: {asked:?}");
    assert_eq!(rig.contact_text(8, "phone"), "030 111");
    assert_eq!(AccountState::load(&rig.state()).contacts_full, rig.now);
    // a user that is gone (404) keeps the note: no proposal, no error
    rig.host.zammad.users_gone.insert(8);
    let before = rig.host.proposals.len();
    let r = rig.run_later(25);
    assert!(!r.failed_run(), "{r:?}");
    assert_eq!(rig.host.proposals.len(), before + 2, "Max and Julia are read again, Hans is gone: his note stays as it is");
    assert!(rig.host.contact_notes.iter().any(|n| n.keys.iter().any(|k| k.value == KeyValue::Number(8.into()))));
    // a token that may not read users changes nothing
    rig.host.zammad.forbid_users = true;
    let before = rig.host.proposals.len();
    let r = rig.run_later(25);
    assert_eq!((rig.host.proposals.len(), r.lacked.as_slice()), (before, ["users".to_string()].as_slice()), "{r:?}");
}

// spec: ZAM-062, ZAM-056
#[test]
fn zam_062_the_system_user_and_a_robot_get_no_contact_and_stay_text_in_the_ticket() {
    let mut rig = Rig::with_contacts(1);
    rig.host.zammad.users.insert(8, json!({"id": 8, "name": "Robot", "login": "robot", "email": "no-reply@kunde.example"}));
    rig.host.zammad.users.insert(9, json!({"id": 9, "name": "Notification Bot", "login": "mailer-daemon@kunde.example"}));
    let t = &mut rig.host.zammad.tickets[0];
    t["owner_id"] = json!(1);
    t["customer_id"] = json!(8);
    rig.host.zammad.articles.get_mut(&1).unwrap()[0]["created_by_id"] = json!(9);
    let r = rig.run();
    assert_eq!((r.new, r.contacts), (1, 0), "{r:?}");
    assert!(rig.host.contact_proposals().is_empty(), "no contact for the system user, a robot by its address or a robot by its login");
    assert_eq!(rig.value(1, "customer"), Some(&KeyValue::Link(label("Robot"))));
    assert!(rig.host.zammad.requests().iter().all(|q| !q.contains("users/1?")), "the system user is not asked for");
    assert_eq!(PeopleStore::load(&crate::state::people_path(&rig.state())).tickets["1"].users, Some(vec![]), "no contact, so the ticket keeps none alive");
}

// spec: ZAM-062, ZAM-060
#[test]
fn zam_062_a_contact_the_person_deleted_is_not_made_again_by_the_pass_and_without_the_features_no_contact_is_written() {
    let mut rig = Rig::with_contacts(1);
    rig.host.zammad.users.get_mut(&5).unwrap()["updated_at"] = json!("2026-11-01T10:00:00.000Z");
    rig.run();
    assert_eq!(rig.contact_ids(), ["7", "5"]);
    // the person deletes the note of Max; Zammad changes him: the pass proposes only for users that have a note
    rig.host.contact_notes.retain(|n| n.keys.iter().all(|k| k.value != KeyValue::Number(5.into())));
    {
        let u = rig.host.zammad.users.get_mut(&5).unwrap();
        u["phone"] = json!("1");
        u["updated_at"] = json!("2026-11-28T17:30:00.000Z");
    }
    let before = rig.host.proposals.len();
    rig.run_later(1);
    assert_eq!(rig.host.proposals.len(), before, "a note the person deleted is not made again until a ticket names the person");
    // a host that did not negotiate the families: no contact, no call of the family, the people are text
    let mut plain = Rig::new(2);
    plain.host.zammad.users.get_mut(&5).unwrap()["updated_at"] = json!("2026-11-28T17:30:00.000Z");
    let r = plain.run();
    assert_eq!((r.new, r.contacts), (2, 0), "{r:?}");
    plain.run_later(1);
    assert!(plain.host.contact_proposals().is_empty() && plain.host.proposals.iter().all(|p| p.family.is_none()));
    assert!(plain.host.calls.iter().all(|(m, p)| m != "vault/list" || p.get("family").is_none()), "no `family` is sent to a host that has not negotiated it");
    assert!(plain.host.zammad.requests().iter().all(|q| !q.contains("users/search")));
    assert_eq!(plain.value(1, "customer"), Some(&text_value("Max Mustermann")), "text, as before");
    assert_eq!(plain.value(1, "people"), Some(&KeyValue::List(vec!["Max Mustermann".into(), "Julia Agent".into()])));
}

// ---------------------------------------------------------------- ZAM-059: the type of the state

const TYPE: &str = "zammad-state-type";

/// The value of the key of a ticket's last proposal as text, none when the proposal has no such key.
fn state_type(rig: &Rig, id: u64) -> Option<String> {
    match rig.value(id, TYPE) {
        Some(KeyValue::Text(t)) => Some(t.clone()),
        None => None,
        other => panic!("{other:?}"),
    }
}

fn ticket_states_requests(rig: &Rig) -> usize {
    rig.host.zammad.requests().iter().filter(|r| r.contains("/ticket_states")).count()
}

// spec: ZAM-059
#[test]
fn zam_059_every_state_type_maps_to_open_pending_or_closed_and_an_unknown_one_writes_no_key_and_the_list_is_read_once() {
    let mut rig = Rig::new(8);
    // the six states of Zammad, a state the list does not know and a ticket without a state id
    for (i, state_id) in [json!(1), json!(2), json!(3), json!(4), json!(5), json!(6), json!(99)].into_iter().enumerate() {
        rig.host.zammad.tickets[i]["state_id"] = state_id;
    }
    // (no state id: the server sends one only for the states it knows by name)
    rig.host.zammad.tickets[7]["state"] = json!("mystery");
    let r = rig.run();
    assert_eq!((r.new, r.failed), (8, 0), "{r:?}");
    let got: Vec<Option<String>> = (1..=8).map(|id| state_type(&rig, id)).collect();
    assert_eq!(got, ["open", "open", "pending", "closed", "closed", "pending"].map(|s| Some(s.to_string())).into_iter().chain([None, None]).collect::<Vec<_>>());
    assert_eq!(ticket_states_requests(&rig), 1, "the list is read once for the whole run: {:?}", rig.host.zammad.requests());
    // the key stands after `state` in the proposal, where the note shows it
    let keys: Vec<&str> = rig.proposal(1).keys.iter().map(|k| k.key.as_str()).collect();
    assert_eq!(&keys[6..9], ["state", TYPE, "priority"]);
    // an incremental run sends it too, with the ticket that changed
    rig.touch(7, |t| t["state_id"] = json!(5));
    rig.run_later(1);
    assert_eq!(state_type(&rig, 7).as_deref(), Some("closed"));
    assert_eq!(ticket_states_requests(&rig), 2, "once per run");
}

// spec: ZAM-059
#[test]
fn zam_059_a_list_that_cannot_be_read_keeps_the_value_of_the_note_and_the_full_run_stays_owed() {
    for case in ["403", "500", "garbage", "no states"] {
        let mut rig = Rig::new(3);
        match case {
            "403" => rig.host.zammad.states_status = Some(403),
            "500" => rig.host.zammad.states_status = Some(500),
            "garbage" => rig.host.zammad.states = json!({"states": "none"}),
            _ => rig.host.zammad.states = json!([{"id": 1, "state_type_id": 77}]),
        }
        let r = rig.run();
        assert_eq!((r.new, r.failed, r.clean), (3, 0, true), "{case}: the run goes on without the key: {r:?}");
        assert!((1..=3).all(|id| state_type(&rig, id).is_none()), "{case}: a proposal without the key leaves the note's value");
        let st = AccountState::load(&rig.state());
        assert_eq!(st.state_types, TypeRun::Todo, "{case}: still owed");
        // an incremental run of a changed ticket does not send it either
        rig.touch(2, |t| t["title"] = json!("Changed"));
        rig.run_later(1);
        assert!(state_type(&rig, 2).is_none(), "{case}");
    }
}

// spec: ZAM-059, ZAM-034
#[test]
fn zam_059_the_first_run_that_can_read_the_list_proposes_every_note_without_the_key_although_its_ticket_is_unchanged_and_then_never_again() {
    let mut rig = Rig::new(3);
    rig.host.zammad.states_status = Some(403);
    rig.run();
    assert_eq!(rig.proposed_ids().len(), 3);
    rig.host.zammad.states_status = None;
    let (proposed, mark) = (rig.host.proposals.len(), rig.host.zammad.requests().len());
    let r = rig.run_later(1);
    assert_eq!((r.new, r.changed, r.unchanged, r.failed, r.clean), (0, 3, 0, 0, true), "{r:?}");
    assert_eq!(rig.host.proposals.len(), proposed + 3, "one proposal each, with updated_at as it was");
    for id in 1..=3 {
        let p = rig.host.last_proposal(id).unwrap();
        assert_eq!(state_type(&rig, id).as_deref(), Some(if id % 2 == 0 { "closed" } else { "open" }));
        assert!(p.sections.is_empty() && p.files.is_empty(), "only the keys change, the text of the note stays as it is (ZAM-039)");
    }
    assert!(rig.requests_since(mark).iter().all(|q| !q.contains("by_ticket") && !q.contains("api/v1/tags")), "no article is read again: {:?}", rig.requests_since(mark));
    assert_eq!(AccountState::load(&rig.state()).state_types, TypeRun::Done, "recorded when it was through");
    // the full run is done: a note with the key is not proposed, and the run is incremental again
    let (proposed, mark) = (rig.host.proposals.len(), rig.host.zammad.requests().len());
    let r = rig.run_later(1);
    assert_eq!((r.changed, r.unchanged), (0, 3), "the search finds the three as the notes have them, now with the key: {r:?}");
    assert_eq!(rig.host.proposals.len(), proposed);
    assert!(rig.requests_since(mark).iter().any(|q| q.contains("updated_at")), "{:?}", rig.requests_since(mark));
    // the first seed of an account is the full run
    let mut fresh = Rig::new(2);
    fresh.run();
    assert_eq!(AccountState::load(&fresh.state()).state_types, TypeRun::Done);
    assert!((1..=2).all(|id| state_type(&fresh, id).is_some()));
}

// spec: ZAM-059, ZAM-125
#[test]
fn zam_059_a_state_file_from_before_runs_completely_once_for_the_key() {
    let mut rig = Rig::new(3);
    rig.run();
    // the state of an older version has no `state_types`: the queries were seeded long ago
    let mut old: serde_json::Value = serde_json::from_slice(&std::fs::read(rig.state()).unwrap()).unwrap();
    old.as_object_mut().unwrap().remove("state_types");
    std::fs::write(rig.state(), old.to_string()).unwrap();
    // the notes of the host lack the key
    for n in &mut rig.host.notes {
        n.keys.retain(|k| k.key != TYPE);
    }
    let mark = rig.host.zammad.requests().len();
    let r = rig.run_later(1);
    assert_eq!((r.changed, r.unchanged), (3, 0), "{r:?}");
    assert!(rig.requests_since(mark).iter().all(|q| !q.contains("updated_at")), "a full run asks the text as it is: {:?}", rig.requests_since(mark));
    assert_eq!(AccountState::load(&rig.state()).state_types, TypeRun::Done);
}

// spec: ZAM-059, ZAM-031
#[test]
fn zam_059_a_full_run_that_was_stopped_goes_on_after_its_cursor_and_ends_once() {
    let mut rig = Rig::new(10);
    rig.host.zammad.states_status = Some(500);
    rig.run();
    rig.host.zammad.states_status = None;
    let before = rig.host.proposals.len();
    rig.host.cancel_at_step = Some("4 of 10".into());
    let r = rig.run_later(1);
    assert!(r.cancelled && !r.clean, "{r:?}");
    assert_eq!(r.changed, 4);
    let st = AccountState::load(&rig.state());
    assert_eq!((st.state_types, st.queries["all"].seeded, st.queries["all"].last_id), (TypeRun::Running, false, 4), "{st:?}");
    rig.host.cancel_at_step = None;
    rig.host.cancelled = false;
    let r = rig.run_later(1);
    assert_eq!((r.changed, r.unchanged, r.clean), (6, 4, true), "the rest; the first four have the key and are as the notes have them: {r:?}");
    assert_eq!(rig.host.proposals.len() - before, 10, "each note once");
    let st = AccountState::load(&rig.state());
    assert_eq!((st.state_types, st.queries["all"].seeded), (TypeRun::Done, true));
    // a full run that finished without the list is still owed
    let mut rig = Rig::new(2);
    rig.host.zammad.states_status = Some(403);
    rig.run();
    let mut st = AccountState::load(&rig.state());
    st.state_types = TypeRun::Running;
    st.queries.get_mut("all").unwrap().seeded = false;
    st.save(&rig.state()).unwrap();
    rig.run_later(1);
    assert_eq!(AccountState::load(&rig.state()).state_types, TypeRun::Todo, "the list was not readable, so nothing was given a key");
}

// spec: ZAM-059, ZAM-031
#[test]
fn zam_059_a_full_run_over_the_limit_asks_once_and_a_no_leaves_the_normal_runs_working() {
    let mut rig = Rig::new(5);
    rig.settings.ask_above = 3;
    rig.host.zammad.states_status = Some(403);
    rig.run();
    rig.host.zammad.states_status = None;
    let proposed = rig.host.proposals.len();
    // the question, with the count of the tickets the run would go through
    let r = rig.run_with(false);
    assert_eq!(r.ask, Some(5), "{r:?}");
    assert_eq!(rig.host.proposals.len(), proposed, "nothing was written before the yes");
    assert_eq!(AccountState::load(&rig.state()).state_types, TypeRun::Asked);
    assert!(AccountState::load(&rig.state()).queries["all"].seeded, "the query is as it was: the normal runs go on");
    // the no: the host does not call again with a yes. The next runs ask nothing and are incremental; they send the key with what changed
    rig.touch(2, |t| t["title"] = json!("Changed"));
    let mark = rig.host.zammad.requests().len();
    let r = rig.run_with_later(false);
    assert_eq!((r.ask, r.changed, r.unchanged, r.clean), (None, 1, 4, true), "{r:?}");
    assert!(rig.requests_since(mark).iter().any(|q| q.contains("updated_at")), "{:?}", rig.requests_since(mark));
    assert_eq!(state_type(&rig, 2).as_deref(), Some("closed"));
    assert_eq!(AccountState::load(&rig.state()).state_types, TypeRun::Asked, "a no is not forgotten");
    // a yes later runs it
    let r = rig.run_with_later(true);
    assert_eq!((r.ask, r.changed, r.clean), (None, 4, true), "ticket 2 has the key now: {r:?}");
    assert_eq!(AccountState::load(&rig.state()).state_types, TypeRun::Done);
    // under the limit nothing is asked
    let mut small = Rig::new(2);
    small.host.zammad.states_status = Some(403);
    small.run();
    small.host.zammad.states_status = None;
    assert_eq!(small.run_with_later(false).ask, None);
}

// spec: ZAM-059, ZAM-048, ZAM-039
#[test]
fn zam_059_an_anonymized_note_stays_as_it_is_and_a_full_run_changes_only_the_keys_of_a_note() {
    let mut rig = Rig::new(3);
    rig.host.zammad.states_status = Some(403);
    rig.run();
    rig.host.zammad.states_status = None;
    // ticket 2's note is anonymized since: the sync never rewrites it
    let note = rig.host.notes.iter_mut().find(|n| n.keys.iter().any(|k| k.key == "zammad-id" && k.value == KeyValue::Number(2.into()))).unwrap();
    note.keys.push(LayoutKey { key: "zammad-anonymized".into(), value: KeyValue::Text("2026-06-01".into()) });
    let before = rig.host.proposals_of(2).len();
    let r = rig.run_later(1);
    assert_eq!((r.changed, r.skipped, r.clean), (2, 1, true), "{r:?}");
    assert_eq!(rig.host.proposals_of(2).len(), before, "no proposal for the anonymized note: it stays without the key and counts as unknown");
    assert_eq!(AccountState::load(&rig.state()).state_types, TypeRun::Done);
    // the proposal of the full run holds no section, no file and no title the person could have changed: the keys of the sync's own part
    let p = rig.host.last_proposal(1).unwrap();
    assert!(p.sections.is_empty() && p.files.is_empty() && p.too_big.is_empty());
}

// spec: ZAM-031, #1099
#[test]
fn zam_031_a_ticket_that_changes_below_the_cursor_while_a_stopped_seed_waits_is_in_the_note_after_the_resume() {
    let mut rig = Rig::new(10);
    rig.host.cancel_at_step = Some("4 of 10".into());
    let r = rig.run();
    assert!(r.cancelled && r.new == 4, "{r:?}");
    // ticket 2 lies below the cursor and changes while the seed waits; the person goes on two days later
    rig.touch(2, |t| t["title"] = json!("Changed while it waited"));
    rig.host.cancel_at_step = None;
    rig.host.cancelled = false;
    rig.host.zammad.date = "Mon, 30 Nov 2026 17:28:00 GMT".into();
    let r = rig.run_later(48);
    assert_eq!((r.new, r.changed, r.clean), (6, 1, true), "{r:?}");
    assert_eq!(rig.proposal(2).title, "Changed while it waited", "the note has the change");
    // the seed ends at the start of its first run, not of the one that finished it, so what changes next is found too
    let st = AccountState::load(&rig.state());
    assert_eq!((st.queries["all"].seeded, st.queries["all"].last_ok, st.queries["all"].seed_start), (true, first_start(), None));
    rig.touch(3, |t| t["title"] = json!("Changed after"));
    rig.host.zammad.date = "Mon, 30 Nov 2026 19:00:00 GMT".into();
    let r = rig.run_later(2);
    assert_eq!(r.changed, 1, "{r:?}");
    assert_eq!(rig.proposal(3).title, "Changed after");
}

// spec: ZAM-059, ZAM-031
#[test]
fn zam_059_the_full_run_does_not_bring_back_a_note_the_person_deleted_but_a_first_seed_fetches_every_ticket() {
    let mut rig = Rig::new(4);
    rig.host.zammad.states_status = Some(403);
    rig.run();
    rig.host.zammad.states_status = None;
    // the person deleted the note of ticket 2; a ticket 5 is new and old, and found by a query that was complete before
    rig.host.notes.retain(|n| !n.keys.iter().any(|k| k.key == "zammad-id" && k.value == KeyValue::Number(2.into())));
    rig.host.zammad.add_ticket(5, "Ticket 5 about printers", "open", "2026-11-28T08:00:00.000Z", &[]);
    rig.host.zammad.tickets[4]["created_at"] = json!("2026-11-01T10:00:00.000Z");
    // (tickets 2 and 5 were last changed before the window of an incremental run, which starts a day before the last good run)
    rig.host.zammad.tickets[1]["updated_at"] = json!("2026-11-20T08:00:00.000Z");
    rig.host.zammad.tickets[4]["updated_at"] = json!("2026-11-20T08:00:00.000Z");
    // a day and a half after the last good run: the tickets are older than what an incremental run would have asked for
    rig.host.zammad.date = "Mon, 30 Nov 2026 17:28:00 GMT".into();
    let before = rig.host.proposals.len();
    let r = rig.run_later(48);
    assert_eq!((r.changed, r.new, r.skipped, r.clean), (3, 0, 2, true), "tickets 1, 3 and 4 get the key; 2 (deleted) and 5 (no note, older than the window) stay as they are: {r:?}");
    assert_eq!(rig.host.proposals.len() - before, 3);
    assert_eq!(AccountState::load(&rig.state()).state_types, TypeRun::Done);
    // a query that is new (a first seed) fetches every ticket it finds, a deleted note included
    rig.settings.queries.push(q("second", "*"));
    let r = rig.run_later(1);
    assert_eq!(r.new, 2, "tickets 2 and 5 have no note, and the new query fetches them: {r:?}");
    // when the host cannot list the notes, "no note" is not known: nothing is skipped, and the run is owed again
    let mut rig = Rig::new(3);
    rig.host.zammad.states_status = Some(403);
    rig.run();
    rig.host.zammad.states_status = None;
    rig.host.refuse.insert(methods::VAULT_LIST.into(), RpcError::new(INTERNAL_ERROR, "no list"));
    rig.host.zammad.date = "Mon, 30 Nov 2026 17:28:00 GMT".into();
    let r = rig.run_later(48);
    assert_eq!((r.skipped, r.new + r.changed), (0, 3), "{r:?}");
    assert_eq!(AccountState::load(&rig.state()).state_types, TypeRun::Todo, "not counted as done");
}

// spec: ZAM-059, ZAM-031
#[test]
fn zam_059_a_resumed_full_run_does_not_ask_again_and_sync_now_asks_again_after_a_no_and_a_yes_runs_it() {
    let mut rig = Rig::new(6);
    rig.settings.ask_above = 3;
    rig.host.zammad.states_status = Some(403);
    rig.run();
    rig.host.zammad.states_status = None;
    // the question, a yes, a stop in the middle
    assert_eq!(rig.run_with(false).ask, Some(6));
    rig.host.cancel_at_step = Some("2 of 6".into());
    let r = rig.run_later(1);
    assert!(r.cancelled && r.ask.is_none(), "{r:?}");
    assert_eq!(AccountState::load(&rig.state()).state_types, TypeRun::Running);
    // the next scheduled run goes on without a question
    rig.host.cancel_at_step = None;
    rig.host.cancelled = false;
    let r = rig.run_with_later(false);
    assert_eq!((r.ask, r.clean), (None, true), "{r:?}");
    assert_eq!(AccountState::load(&rig.state()).state_types, TypeRun::Done);
    // after a no, a scheduled run asks nothing and "Sync now" asks again
    let mut rig = Rig::new(6);
    rig.settings.ask_above = 3;
    rig.host.zammad.states_status = Some(403);
    rig.run();
    rig.host.zammad.states_status = None;
    assert_eq!(rig.run_with(false).ask, Some(6));
    assert_eq!(rig.run_with_later(false).ask, None, "scheduled: the normal run");
    rig.manual = true;
    assert_eq!(rig.run_with_later(false).ask, Some(6), "by hand: the question again");
    assert_eq!(AccountState::load(&rig.state()).state_types, TypeRun::Asked);
    let r = rig.run_with_later(true);
    assert_eq!((r.ask, r.changed, r.clean), (None, 6, true), "the yes runs it: {r:?}");
    assert_eq!(AccountState::load(&rig.state()).state_types, TypeRun::Done);
    // a first seed above the limit still asks, whatever the state of the full run
    let mut fresh = Rig::new(6);
    fresh.settings.ask_above = 3;
    assert_eq!(fresh.run_with(false).ask, Some(6));
}

// spec: ZAM-059
#[test]
fn zam_059_a_full_run_in_the_middle_that_cannot_read_the_list_is_owed_again_at_once_and_does_not_end_as_done() {
    let mut rig = Rig::new(6);
    rig.host.zammad.states_status = Some(403);
    rig.run();
    rig.host.zammad.states_status = None;
    rig.host.cancel_at_step = Some("2 of 6".into());
    rig.run_later(1);
    assert_eq!(AccountState::load(&rig.state()).state_types, TypeRun::Running);
    rig.host.cancel_at_step = None;
    rig.host.cancelled = false;
    rig.host.zammad.states_status = Some(500);
    let r = rig.run_later(1);
    assert!(r.clean, "{r:?}");
    assert_eq!(AccountState::load(&rig.state()).state_types, TypeRun::Todo);
    // the next run that can read the list begins again and gives every note its key
    rig.host.zammad.states_status = None;
    let r = rig.run_later(1);
    assert_eq!((r.changed, r.unchanged, r.clean), (4, 2, true), "tickets 1 and 2 got the key in the run that stopped: {r:?}");
    assert_eq!(AccountState::load(&rig.state()).state_types, TypeRun::Done);
}

// spec: ZAM-059, ZAM-031
#[test]
fn zam_059_an_interrupted_full_run_above_the_limit_does_not_ask_again_when_the_list_cannot_be_read() {
    let mut rig = Rig::new(6);
    rig.settings.ask_above = 3;
    rig.host.zammad.states_status = Some(403);
    rig.run();
    rig.host.zammad.states_status = None;
    assert_eq!(rig.run_with(false).ask, Some(6));
    rig.host.cancel_at_step = Some("2 of 6".into());
    let r = rig.run_later(1);
    assert!(r.cancelled && r.ask.is_none(), "{r:?}");
    rig.host.cancel_at_step = None;
    rig.host.cancelled = false;
    rig.host.zammad.states_status = Some(403);
    let r = rig.run_with_later(false);
    assert_eq!((r.ask, r.clean), (None, true), "{r:?}");
    assert_eq!(AccountState::load(&rig.state()).state_types, TypeRun::Todo);
}

fn pending_ticket(id: &str) -> PendingProposal {
    PendingProposal { family: None, id: id.into() }
}

fn pending_contact(id: &str) -> PendingProposal {
    PendingProposal { family: Some(crate::people::FAMILY.into()), id: id.into() }
}

// spec: EXT-289
#[test]
fn ext_289_a_ticket_the_host_names_as_pending_is_proposed_again_in_full_though_the_note_has_its_updated_at_and_no_query_finds_it() {
    let mut rig = Rig::new(3);
    rig.run();
    let first = rig.host.proposals_of(2).len();
    let (of_1, of_3) = (rig.host.proposals_of(1).len(), rig.host.proposals_of(3).len());
    assert!(first >= 1);
    // a later run: the sync point moves on, so the next incremental run asks for nothing that is older than it
    rig.host.zammad.date = "Wed, 02 Dec 2026 10:00:00 GMT".into();
    let r = rig.run_later(1);
    assert_eq!((r.unchanged, rig.host.proposals_of(2).len()), (3, first), "nothing is named: nothing is proposed again: {r:?}");
    // the host names ticket 2: the search finds no ticket now, the ticket is asked for by its id and proposed in full, and nothing else is
    rig.host.zammad.date = "Thu, 03 Dec 2026 10:00:00 GMT".into();
    rig.pending = vec![pending_ticket("2")];
    let mark = rig.host.zammad.requests().len();
    let r = rig.run_later(1);
    assert!(!r.failed_run() && r.stopped.is_none(), "{r:?}");
    assert_eq!((r.changed, r.unchanged), (1, 0), "{r:?}");
    assert_eq!(rig.host.proposals_of(2).len(), 2 * first, "every part of the note is proposed again");
    assert_eq!((rig.host.proposals_of(1).len(), rig.host.proposals_of(3).len()), (of_1, of_3));
    let asked = rig.requests_since(mark);
    assert!(asked.iter().any(|q| q.contains("tickets/2?expand=true")), "the ticket is asked for by its id: {asked:?}");
    assert_eq!(rig.value(2, "zammad-queries"), Some(&KeyValue::List(vec!["all".into()])), "the queries of its note stay");
    // a ticket the server no longer has is not proposed again and is no failure: the host drops it after a clean run
    rig.pending = vec![pending_ticket("2"), pending_ticket("99")];
    let before = rig.host.proposals.len();
    let r = rig.run_later(1);
    assert!(!r.failed_run() && r.clean, "{r:?}");
    assert_eq!(rig.host.proposals.len(), before + first, "ticket 2 again, and nothing for ticket 99");
}

// spec: EXT-289
#[test]
fn ext_289_a_ticket_found_by_a_query_and_named_pending_is_proposed_once_and_a_ticket_older_than_the_limit_is_still_proposed() {
    let mut rig = Rig::new(2);
    rig.run();
    let first = rig.host.proposals_of(1).len();
    rig.touch(1, |t| t["title"] = json!("Ticket 1 changed"));
    rig.pending = vec![pending_ticket("1")];
    let r = rig.run_later(1);
    assert_eq!((r.changed, r.unchanged), (1, 1), "{r:?}");
    assert_eq!(rig.host.proposals_of(1).len(), 2 * first, "one proposal of its parts, not two");
    // the age limit would leave the ticket out; a proposal the host accepted is not lost for it
    rig.settings.max_age_days = 1;
    rig.now = parse_iso_utc("2027-06-01T00:00:00Z").unwrap();
    rig.pending = vec![pending_ticket("2")];
    let before = rig.host.proposals_of(2).len();
    let r = rig.run();
    assert_eq!(rig.host.proposals_of(2).len(), before * 2, "{r:?}");
}

// spec: EXT-289
#[test]
fn ext_289_a_contact_the_host_names_as_pending_is_proposed_again_and_one_that_is_gone_is_not() {
    let mut rig = Rig::with_contacts(2);
    rig.run();
    assert_eq!(rig.contact_ids(), ["7", "5"]);
    let before = rig.run_later(1);
    assert!(!before.failed_run(), "{before:?}");
    let known = rig.contact_ids();
    rig.pending = vec![pending_contact("5"), pending_contact("8")];
    rig.host.zammad.users_gone.insert(8);
    let r = rig.run_later(1);
    assert!(!r.failed_run(), "{r:?}");
    let now = rig.contact_ids();
    assert_eq!((now.len(), now.last().map(String::as_str)), (known.len() + 1, Some("5")), "contact 5 again, nothing for the user that is gone: {now:?}");
    // a host that did not negotiate the families has no contacts to propose
    let mut plain = Rig::new(2);
    plain.run();
    plain.pending = vec![pending_contact("5")];
    plain.run_later(1);
    assert!(plain.host.contact_proposals().is_empty());
}

// spec: EXT-289
#[test]
fn ext_289_a_pending_entry_of_another_family_or_with_an_id_that_is_no_number_is_left_alone() {
    let (tickets, contacts) = pending_ids(&[pending_ticket("4"), pending_ticket("x"), pending_contact("9"), PendingProposal { family: Some("other".into()), id: "5".into() }, pending_contact(" 6 ")]);
    assert_eq!((tickets.into_iter().collect::<Vec<_>>(), contacts.into_iter().collect::<Vec<_>>()), (vec![4], vec![6, 9]));
}
