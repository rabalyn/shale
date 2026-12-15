//! The tests of the helper's side of the protocol (EXT-106, EXT-109): `serve` over the in-process pipe, which carries the same lines as the
//! helper's stdio (EXT-008), against the fake host that answers what the add-on asks of it, as the host-side suite will run it.

use super::*;
use crate::fake_host::FakeHost;
use crate::fake_server::TOKEN;
use crate::state::{path_of, AccountState};
use serde_json::{json, Value};
use shale_addon_sdk::host::Host;
use shale_source_protocol::framing::{Message, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND, NO_COMMON_VERSION};
use shale_source_protocol::transport::{in_process, PipeEndpoint};
use shale_source_protocol::{feature, methods, negotiate, Hello, NeedsConfirm, Negotiated, ProtocolVersion, SyncCounts, SyncResult, Usage, UsagePruned};

const VAULT: &str = "9f2c4a1b07";

/// The host's side of a connection to a helper that runs on its own thread.
struct Wire {
    end: PipeEndpoint,
    host: FakeHost,
    dir: test_dir::TestDir,
    next: i64,
}

impl Wire {
    /// `n` tickets in Zammad (every third tagged `vpn`, created 2026-11-01, updated `updated`).
    fn new(n: u64, updated: &str) -> Wire {
        let dir = test_dir::TestDir::new("zammad-server");
        let (end, mut helper_end) = in_process();
        let data = dir.path().to_path_buf();
        std::thread::spawn(move || {
            serve(&mut helper_end, &data).unwrap();
        });
        let mut host = FakeHost::new();
        for id in 1..=n {
            host.zammad.add_ticket(id, &format!("Ticket {id} about printers"), "open", updated, if id % 3 == 0 { &["vpn"] } else { &[] });
            host.zammad.tickets[id as usize - 1]["owner_id"] = json!(7);
            host.zammad.tickets[id as usize - 1]["created_at"] = json!("2026-11-01T10:00:00.000Z");
            host.zammad.add_article(
                id,
                json!({"id": id * 100, "ticket_id": id, "type": "email", "sender": "Customer", "internal": false, "from": "Max Mustermann <max@kunde.example>", "content_type": "text/plain", "body": format!("Hello {id}"), "created_at": "2026-11-01T10:00:00.000Z", "attachments": []}),
            );
        }
        host.zammad.users.insert(7, json!({"id": 7, "firstname": "Julia", "lastname": "Agent", "login": "julia"}));
        Wire { end, host, dir, next: 0 }
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.next += 1;
        self.host.request_over(&mut self.end, self.next, method, params)
    }

    /// The account as the host sends it: its own fields and the values of the manifest's schema, no secret (EXT-104).
    fn record() -> Value {
        json!({"name": "Work", "url": "http://127.0.0.1:3000", "folder": "Zammad-Tickets", "queries": [{"name": "all", "text": "*", "paused": false}]})
    }

    fn sync(&mut self, confirmed: bool, record: Value) -> Result<Value, RpcError> {
        self.call("sync", json!({"account": "Work", "collection": "*", "vault": VAULT, "time_zone": "CET-1CEST,M3.5.0,M10.5.0/3", "confirmed": confirmed, "record": record}))
    }

    fn invoke(&mut self, action: &str, params: Value) -> Result<Value, RpcError> {
        self.call("invoke", json!({"account": "Work", "action": action, "params": params, "record": Wire::record()}))
    }

    fn prune(&mut self, months: u32, action: &str) -> Result<Value, RpcError> {
        self.call(methods::USAGE_PRUNE, json!({"id": "tickets", "months": months, "action": action, "account": "Work", "vault": VAULT, "record": Wire::record()}))
    }

    fn hello(&mut self, ours: &Hello) -> Result<Negotiated, RpcError> {
        let theirs: Hello = serde_json::from_value(self.call(methods::HELLO, serde_json::to_value(ours).unwrap())?).unwrap();
        negotiate(ours, &theirs).map_err(|e| RpcError::new(NO_COMMON_VERSION, e.to_string()))
    }
}

// spec: EXT-004, EXT-106
#[test]
fn ext_106_the_hello_names_the_add_on_speaks_1_0_and_1_1_and_lists_the_features_of_1_1() {
    let mut w = Wire::new(0, "2026-11-28T08:00:00.000Z");
    let n = w.hello(&Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1)], &feature::V1_1)).unwrap();
    assert_eq!(n.version, ProtocolVersion::new(1, 1));
    assert_eq!(n.features, feature::V1_1.map(String::from));
    let theirs: Hello = serde_json::from_value(w.call(methods::HELLO, serde_json::to_value(Hello::new(vec![ProtocolVersion::new(1, 1)], &[])).unwrap()).unwrap()).unwrap();
    assert_eq!(theirs.extension.as_ref().map(|e| e.id.as_str()), Some("zammad"));
    assert_eq!(theirs.features, feature::V1_1.iter().chain([&feature::SYNC_PENDING]).map(|f| f.to_string()).collect::<Vec<_>>(), "the features of 1.1 and `sync-pending` (EXT-289)");
    // an older host that lists nothing of 1.1: the add-on does not sync (it needs the layout, the retirement and the state) and says why
    let n = w.hello(&Hello::new(vec![ProtocolVersion::CURRENT], &[])).unwrap();
    assert_eq!((n.version, n.features.len()), (ProtocolVersion::CURRENT, 0));
    let e = w.sync(true, Wire::record()).unwrap_err();
    assert_eq!(e.code, INTERNAL_ERROR);
    assert!(e.message.contains("protocol 1.1"), "{e}");
    assert!(w.host.proposals.is_empty());
    let e = w.hello(&Hello::new(vec![ProtocolVersion::new(2, 0)], &[])).unwrap_err();
    assert_eq!(e.code, NO_COMMON_VERSION);
}

#[test]
fn the_helper_answers_a_ping_and_refuses_what_it_does_not_know_with_error_values() {
    let mut w = Wire::new(0, "2026-11-28T08:00:00.000Z");
    assert_eq!(w.call(methods::PING, json!(null)).unwrap(), json!({}));
    assert_eq!(w.call("secret/get", json!(null)).unwrap_err().code, METHOD_NOT_FOUND);
    assert_eq!(w.call(methods::SYNC, json!("nonsense")).unwrap_err().code, INVALID_PARAMS);
    assert_eq!(w.call(methods::HELLO, json!(5)).unwrap_err().code, INVALID_PARAMS);
    assert_eq!(w.call(methods::PING, json!(null)).unwrap(), json!({}), "still serving");
}

// spec: EXT-103, EXT-099, EXT-105, EXT-106
#[test]
fn ext_106_a_sync_over_the_wire_proposes_the_notes_in_the_hosts_zone_and_keeps_its_state_in_the_data_folder_by_vault_id() {
    let mut w = Wire::new(4, "2026-11-28T08:00:00.000Z");
    let answer = w.sync(true, Wire::record()).unwrap();
    let done = serde_json::from_value::<SyncResult>(answer).unwrap();
    assert!(!done.more && done.needs_confirm.is_none(), "{done:?}");
    assert_eq!(done.counts.map(|c| (c.new, c.failed)), Some((4, 0)), "the run says what it did (ZAM-035)");
    assert_eq!(w.host.proposals.len(), 4);
    let p = w.host.last_proposal(1).unwrap();
    assert_eq!(p.sections[0].heading, "Max Mustermann, 2026-11-01 11:00, mail", "the zone of the host: Central European time");
    assert_eq!(p.month, "2026-11");
    // every request the add-on made to the host is one of the protocol's
    for (method, _) in &w.host.calls {
        assert!(methods::ALL.contains(&method.as_str()), "{method}");
    }
    assert!(w.host.progress.iter().all(|p| p.key == "sync:Work"));
    // the state is in the add-on's own folder, named by the account and the opaque vault id
    let state = path_of(w.dir.path(), "Work", VAULT);
    assert!(AccountState::load(&state).queries["all"].seeded, "{}", state.display());
    // (the second run proposes nothing)
    let before = w.host.proposals.len();
    w.sync(true, Wire::record()).unwrap();
    assert_eq!(w.host.proposals.len(), before);
}

// spec: EXT-105, ZAM-031
#[test]
fn ext_105_a_seed_over_the_limit_answers_with_the_question_and_writes_nothing_until_the_host_calls_again_with_a_yes() {
    let mut w = Wire::new(3, "2026-11-28T08:00:00.000Z");
    let mut record = Wire::record();
    record["ask_above"] = json!(2);
    let answer: SyncResult = serde_json::from_value(w.sync(false, record.clone()).unwrap()).unwrap();
    assert_eq!(answer.needs_confirm, Some(NeedsConfirm { count: 3, what: Some("tickets".into()) }));
    assert!(!answer.more && w.host.proposals.is_empty());
    let answer: SyncResult = serde_json::from_value(w.sync(true, record).unwrap()).unwrap();
    assert!(!answer.more && answer.needs_confirm.is_none(), "{answer:?}");
    assert_eq!(answer.counts.map(|c| c.new), Some(3));
    assert_eq!(w.host.proposals.len(), 3);
}

// spec: EXT-015, ZAM-030
#[test]
fn ext_015_a_tasks_cancel_that_arrives_while_a_sync_runs_ends_it_after_the_ticket_it_is_at() {
    let mut w = Wire::new(5, "2026-11-28T08:00:00.000Z");
    w.end.send(&Message::request(100, "sync", json!({"account": "Work", "collection": "tickets", "vault": VAULT, "confirmed": true, "record": Wire::record()}))).unwrap();
    let outcome = loop {
        match w.end.recv().unwrap().unwrap() {
            Message::Response(r) if r.id == shale_source_protocol::framing::Id::Number(100) => break r.outcome,
            Message::Response(_) => {}
            Message::Request(r) => {
                let reply = match w.host.call(&r.method, r.params) {
                    Ok(v) => Message::ok(r.id, v),
                    Err(e) => Message::err(r.id, e),
                };
                w.end.send(&reply).unwrap();
            }
            Message::Notification(n) => {
                let step = n.params["step"].as_str().map(String::from);
                w.host.notify(&n.method, n.params);
                // the person presses Cancel while the third ticket is about to be fetched
                if step.as_deref() == Some("2 of 5") {
                    w.end.send(&Message::request(101, "tasks/cancel", json!({"key": "sync:Work"}))).unwrap();
                }
            }
        }
    };
    let done = serde_json::from_value::<SyncResult>(outcome.unwrap()).unwrap();
    assert!(!done.more && done.needs_confirm.is_none(), "a cancelled run is no failure: {done:?}");
    assert_eq!(done.counts.map(|c| (c.new, c.failed)), Some((3, 0)), "and says what it did before it stopped");
    assert_eq!(w.host.proposals.len(), 3, "the tickets before the one the run was at, and that one");
    let state = AccountState::load(&path_of(w.dir.path(), "Work", VAULT));
    assert_eq!((state.queries["all"].seeded, state.queries["all"].last_id), (false, 3), "the cursor: the next run goes on after it");
    // the helper is still there
    assert_eq!(w.call(methods::PING, json!(null)).unwrap(), json!({}));
}

// spec: EXT-094, EXT-104
#[test]
fn ext_094_a_sync_needs_the_record_the_vault_id_and_an_address_the_token_may_go_to_and_says_so() {
    let mut w = Wire::new(1, "2026-11-28T08:00:00.000Z");
    let e = w.call("sync", json!({"account": "Work", "collection": "tickets", "vault": VAULT})).unwrap_err();
    assert_eq!(e.code, INVALID_PARAMS);
    assert!(e.message.contains("record"), "{e}");
    let e = w.call("sync", json!({"account": "Work", "collection": "tickets", "record": Wire::record()})).unwrap_err();
    assert!(e.code == INVALID_PARAMS && e.message.contains("vault id"), "{e}");
    let e = w.sync(true, json!({"url": "http://zammad.example.com", "queries": [{"name": "a", "text": "*"}]})).unwrap_err();
    assert!(e.code == INTERNAL_ERROR && e.message.contains("https"), "{e}");
    let e = w.sync(true, json!({"url": "https://zammad.example.com"})).unwrap_err();
    assert!(e.message.contains("no query"), "{e}");
    assert!(w.host.proposals.is_empty());
    // a token that Zammad refuses is the words of the check, and a failed ticket is an error with its number only
    w.host.token = "wrong".into();
    let e = w.sync(true, Wire::record()).unwrap_err();
    assert!(e.message.contains("refused the token"), "{e}");
}

// spec: ZAM-032
#[test]
fn zam_032_a_run_with_a_failed_ticket_is_an_error_of_the_sync_and_what_was_proposed_stays() {
    let mut w = Wire::new(3, "2026-11-28T08:00:00.000Z");
    w.host.zammad.articles.insert(2, vec![json!({"body": "an article without an id"})]);
    let e = w.sync(true, Wire::record()).unwrap_err();
    assert!(e.message.starts_with("Ticket 10002:"), "{e}");
    assert_eq!(w.host.proposals.len(), 2);
}

// spec: ZAM-002, ZAM-014, ZAM-015
#[test]
fn zam_002_the_check_the_example_queries_and_the_preview_are_actions_that_answer_with_the_servers_words() {
    let mut w = Wire::new(12, "2026-11-28T08:00:00.000Z");
    let checked = w.invoke("check", json!({})).unwrap();
    assert_eq!((checked["login"].as_str(), checked["can_read_tickets"].as_bool(), checked["search_index"].as_bool()), (Some("julia"), Some(true), Some(true)));
    assert_eq!(checked["lines"][0], "Signed in as Julia Agent (julia), roles: Agent.");
    let examples = w.invoke("examples", json!({})).unwrap();
    assert_eq!(examples["examples"].as_array().unwrap().len(), 7);
    assert!(examples["examples"].as_array().unwrap().iter().any(|e| e["text"] == "owner.login:\"julia\""));
    assert_eq!((examples["records"]["list"].as_str(), &examples["records"]["items"]), (Some("queries"), &examples["examples"]), "the host's button puts these records into the list of queries");
    let preview = w.invoke("preview", json!({"text": "tags:vpn"})).unwrap();
    assert_eq!(preview["total"], 4);
    assert_eq!(preview["titles"], json!(["Ticket 3 about printers", "Ticket 6 about printers", "Ticket 9 about printers", "Ticket 12 about printers"]));
    assert_eq!(preview["summary"], "4 tickets match. First: Ticket 3 about printers; Ticket 6 about printers; Ticket 9 about printers; Ticket 12 about printers.");
    let e = w.invoke("preview", json!({"text": "BAD("})).unwrap_err();
    assert!(e.message.contains("Unable to parse the search query"), "{e}");
    assert_eq!(w.invoke("preview", json!({})).unwrap_err().code, INVALID_PARAMS, "a preview needs a text");
    assert_eq!(w.invoke("explode", json!({})).unwrap_err().code, INVALID_PARAMS);
    assert_eq!(w.call("invoke", json!({"account": "Work", "action": "check"})).unwrap_err().code, INVALID_PARAMS, "no record of the account");
    w.host.token = "wrong".into();
    let e = w.invoke("check", json!({})).unwrap_err();
    assert!(e.message.contains("refused the token"), "{e}");
    assert!(w.host.proposals.is_empty() && w.host.zammad.requests().iter().all(|r| r.starts_with("GET ")));
}

// spec: EXT-102, EXT-058, EXT-104
#[test]
fn ext_102_the_usage_row_has_the_retention_flag_and_the_prune_names_the_account_and_the_vault_and_retires_through_the_host() {
    let mut w = Wire::new(3, "2020-01-01T00:00:00.000Z");
    let row = |w: &mut Wire| serde_json::from_value::<Vec<Usage>>(w.call(methods::USAGE, json!(null)).unwrap()).unwrap();
    let rows = row(&mut w);
    assert_eq!((rows.len(), rows[0].id.as_str(), rows[0].retention, rows[0].bytes), (1, "tickets", true, 0), "one cache, whatever accounts are served");
    w.sync(true, Wire::record()).unwrap();
    assert!(row(&mut w)[0].bytes > 0);
    // the host's cleanup names the account and the vault; the add-on decides and asks the host to trash
    let done: UsagePruned = serde_json::from_value(w.prune(6, "delete").unwrap()).unwrap();
    assert_eq!(done.retired, 3);
    assert_eq!(w.host.retired.len(), 3);
    assert!(w.host.notes.is_empty());
    // a bad request is refused before anything is done
    assert_eq!(w.prune(0, "delete").unwrap_err().code, INVALID_PARAMS);
    assert_eq!(w.prune(6, "shred").unwrap_err().code, INVALID_PARAMS);
    let no_account = w.call(methods::USAGE_PRUNE, json!({"id": "tickets", "months": 6, "action": "delete", "vault": VAULT})).unwrap_err();
    assert!(no_account.code == INVALID_PARAMS && no_account.message.contains("no account"), "{no_account}");
    let no_vault = w.call(methods::USAGE_PRUNE, json!({"id": "tickets", "months": 6, "action": "delete", "account": "Work"})).unwrap_err();
    assert!(no_vault.code == INVALID_PARAMS && no_vault.message.contains("no vault"), "{no_vault}");
    let other = w.call(methods::USAGE_PRUNE, json!({"id": "tickets:Work", "months": 6, "action": "delete", "account": "Work", "vault": VAULT})).unwrap_err();
    assert_eq!(other.code, INVALID_PARAMS);
}

// spec: ZAM-048, EXT-102
#[test]
fn zam_048_an_anonymize_over_the_wire_needs_no_zammad_because_the_sync_kept_the_people() {
    let mut w = Wire::new(2, "2020-01-01T00:00:00.000Z");
    w.sync(true, Wire::record()).unwrap();
    w.host.zammad.requests.clear();
    w.host.zammad.unreachable = true;
    let done: UsagePruned = serde_json::from_value(w.prune(6, "anonymize").unwrap()).unwrap();
    assert_eq!(done.retired, 2);
    assert!(w.host.zammad.requests.is_empty(), "Zammad was not asked");
    assert!(w.host.retired.iter().all(|r| r.mode == shale_source_protocol::RetireMode::Replace && r.replace_pairs.iter().any(|p| p[0] == "Max Mustermann")));
}

// spec: EXT-058, ZAM-031, EXT-102
#[test]
fn ext_058_clearing_the_cache_drops_the_cursors_so_the_next_run_is_a_seed_and_only_the_cache_it_names() {
    let mut w = Wire::new(2, "2026-11-28T08:00:00.000Z");
    w.sync(true, Wire::record()).unwrap();
    let state = path_of(w.dir.path(), "Work", VAULT);
    assert!(state.exists());
    assert_eq!(w.call(methods::USAGE_CLEAR, json!({"id": "tickets"})).unwrap(), json!({}));
    assert!(!state.exists());
    assert_eq!(w.host.notes.len(), 2, "the notes are the host's and stay");
    assert_eq!(w.call(methods::USAGE_CLEAR, json!({"id": "tickets:Work"})).unwrap_err().code, INVALID_PARAMS, "a cache this add-on does not have");
    assert!(!w.host.calls.iter().any(|(m, _)| m == "vault/retire"));
    // the next run is a seed again: it proposes nothing new, the host's notes are as they were
    let before = w.host.proposals.len();
    let r: SyncResult = serde_json::from_value(w.sync(true, Wire::record()).unwrap()).unwrap();
    assert_eq!(r.counts.unwrap().unchanged, 2);
    assert_eq!(w.host.proposals.len(), before);
}

// spec: ZAM-010, EXT-104
#[test]
fn zam_010_when_the_host_says_the_account_was_removed_the_add_on_drops_its_state_its_retired_ids_and_its_people_and_the_notes_stay() {
    let mut w = Wire::new(2, "2026-11-28T08:00:00.000Z");
    w.sync(true, Wire::record()).unwrap();
    let state = path_of(w.dir.path(), "Work", VAULT);
    crate::state::Retired { version: 1, ids: [9].into() }.save(&crate::state::retired_path(&state)).unwrap();
    assert!(state.exists() && crate::state::people_path(&state).exists());
    // (no record is needed: the account is gone)
    assert_eq!(w.call("invoke", json!({"account": "Work", "action": shale_source_protocol::methods::ACCOUNT_REMOVED})).unwrap(), json!({}));
    assert!(!state.exists() && !crate::state::retired_path(&state).exists() && !crate::state::people_path(&state).exists());
    assert_eq!(w.host.notes.len(), 2, "the notes are the host's and stay");
    assert!(!w.host.calls.iter().any(|(m, _)| m == "vault/retire"));
    // another account keeps its state
    w.call("invoke", json!({"account": "Home", "action": "account_removed"})).unwrap();
    assert_eq!(w.call(methods::PING, json!(null)).unwrap(), json!({}));
}

// spec: ZAM-035, EXT-105
#[test]
fn zam_035_the_answer_of_a_sync_carries_the_counts_of_the_run_and_the_rights_it_lacked_also_when_it_failed() {
    let mut w = Wire::new(4, "2026-11-28T08:00:00.000Z");
    w.host.zammad.forbid_tags = true;
    let r: SyncResult = serde_json::from_value(w.sync(true, Wire::record()).unwrap()).unwrap();
    let c = r.counts.unwrap();
    assert_eq!((c.new, c.changed, c.unchanged, c.gone, c.failed, c.files), (4, 0, 0, 0, 0, 0));
    assert_eq!(c.lacked, ["tags"]);
    let again: SyncResult = serde_json::from_value(w.sync(true, Wire::record()).unwrap()).unwrap();
    assert_eq!(again.counts.unwrap().unchanged, 4);
    // a run with a failed ticket is an error, and its data holds the counts
    let mut w = Wire::new(3, "2026-11-28T08:00:00.000Z");
    w.host.zammad.articles.insert(2, vec![json!({"body": "an article without an id"})]);
    w.host.zammad.articles_gone.insert(3);
    let e = w.sync(true, Wire::record()).unwrap_err();
    let counts: SyncCounts = serde_json::from_value(e.data.unwrap()).unwrap();
    assert_eq!((counts.new, counts.failed, counts.gone), (1, 1, 1));
    assert!(!serde_json::to_string(&counts).unwrap().contains("printers"), "no title in it (ZAM-009)");
}

// spec: EXT-105
#[test]
fn ext_105_the_collection_the_scheduler_sends_is_a_star_and_means_every_query_of_the_account() {
    let mut w = Wire::new(3, "2026-11-28T08:00:00.000Z");
    let r = w.call("sync", json!({"account": "Work", "collection": "*", "vault": VAULT, "confirmed": true, "record": Wire::record()})).unwrap();
    assert_eq!(serde_json::from_value::<SyncResult>(r).unwrap().counts.unwrap().new, 3);
    assert_eq!(w.host.proposals.len(), 3);
    // any other name runs the same: the add-on has no collections of its own
    let mut w = Wire::new(2, "2026-11-28T08:00:00.000Z");
    w.call("sync", json!({"account": "Work", "collection": "tickets", "vault": VAULT, "confirmed": true, "record": Wire::record()})).unwrap();
    assert_eq!(w.host.proposals.len(), 2);
}

// spec: ZAM-015, ZAM-124, ZAM-049
#[test]
fn zam_015_the_preview_answers_with_a_sentence_and_counts_what_a_sync_would_fetch() {
    // two tickets that nobody touched since 2020, one from today
    let mut w = Wire::new(3, "2020-01-01T00:00:00.000Z");
    w.host.zammad.tickets[2]["updated_at"] = json!(crate::clock::iso_utc(crate::clock::now()).replace('Z', ".000Z"));
    assert_eq!(w.invoke("preview", json!({"text": "*"})).unwrap()["summary"].as_str().unwrap().split(' ').next(), Some("3"), "no limit: all three");
    // the age limit of the account is in the search text, so the count is the one of the sync
    let mut record = Wire::record();
    record["max_age_days"] = json!(30);
    let answer = w.call("invoke", json!({"account": "Work", "action": "preview", "params": {"text": "*"}, "record": record})).unwrap();
    assert_eq!((answer["total"].as_u64(), answer["titles"].as_array().map(Vec::len)), (Some(1), Some(1)), "{answer}");
    assert_eq!(answer["summary"], "1 ticket matches. First: Ticket 3 about printers.");
    // the global fetch window comes with the row action's params; the narrower of the two wins
    let wide = w.call("invoke", json!({"account": "Work", "action": "preview", "params": {"text": "*", "horizon_months": 1}, "record": Wire::record()})).unwrap();
    assert_eq!(wide["total"], 1, "the fetch window alone");
    // nothing found, and a text that is empty
    assert_eq!(w.invoke("preview", json!({"text": "tags:nothing"})).unwrap()["summary"], "No ticket matches.");
    let e = w.invoke("preview", json!({"text": "  "})).unwrap_err();
    assert_eq!((e.code, e.message.as_str()), (INVALID_PARAMS, "Type the search of the query first."));
}

// spec: ZAM-049, EXT-104
#[test]
fn zam_049_the_horizon_travels_in_the_sync_params_and_a_ticket_older_than_it_is_left_alone() {
    let mut w = Wire::new(2, "2020-01-01T00:00:00.000Z");
    let r = w.call("sync", json!({"account": "Work", "collection": "*", "vault": VAULT, "confirmed": true, "record": Wire::record(), "horizon_months": 6})).unwrap();
    let c = serde_json::from_value::<SyncResult>(r).unwrap().counts.unwrap();
    assert_eq!((c.new, c.skipped), (0, 0), "the search asks for the window, so the old tickets are never delivered (ZAM-124)");
    assert!(w.host.proposals.is_empty());
    assert!(w.host.zammad.requests().iter().any(|q| q.contains("updated_at%3A%5B")), "the horizon is in the search text: {:?}", w.host.zammad.requests());
}

// spec: EXT-004
#[test]
fn ext_004_the_hello_carries_the_hash_of_the_manifest() {
    let mut w = Wire::new(0, "2026-11-28T08:00:00.000Z");
    let theirs: Hello = serde_json::from_value(w.call(methods::HELLO, serde_json::to_value(Hello::new(vec![ProtocolVersion::new(1, 1)], &feature::V1_1)).unwrap()).unwrap()).unwrap();
    let hash = theirs.extension.unwrap().manifest_hash;
    assert_eq!(hash.len(), 64);
    assert_eq!(hash, state::sha256_hex(crate::MANIFEST));
}

// spec: EXT-094
#[test]
fn ext_094_no_message_between_the_helper_and_the_host_carries_the_token() {
    let mut w = Wire::new(2, "2026-11-28T08:00:00.000Z");
    w.sync(true, Wire::record()).unwrap();
    let all = format!("{:?}", w.host.calls);
    assert!(!all.contains(TOKEN));
}

// spec: EXT-252, EXT-254
#[test]
fn ext_254_zammad_conforms() {
    use shale_addon_sdk::conformance::{assert_conforms, Helper, Subject};
    use shale_addon_sdk::retry::RetryPolicy;
    let mut manifest: shale_source_protocol::Manifest = toml::from_str(crate::MANIFEST).expect("manifest.toml is a manifest");
    // the packaging names the targets; the file does not
    manifest.targets.push("x86_64-unknown-linux-gnu".into());
    let dir = test_dir::TestDir::new("zammad-conformance");
    let data_dir = dir.path().to_path_buf();
    let subject = Subject { id: crate::ID.to_string(), start: Box::new(move || Helper::serving(Zammad { data_dir: data_dir.clone() })), manifest, retry: RetryPolicy::DEFAULT };
    assert_conforms(&subject);
}
