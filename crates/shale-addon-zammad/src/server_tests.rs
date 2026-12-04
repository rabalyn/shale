//! The tests of the helper's side of the protocol (EXT-106, EXT-109): `serve` over the in-process pipe, which carries the same lines as the
//! helper's stdio (EXT-008), against the fake host that answers what the add-on asks of it, as the host-side suite will run it.

use super::*;
use crate::fake_host::FakeHost;
use crate::fake_server::TOKEN;
use crate::state::{path_of, AccountState};
use serde_json::json;
use shale_source_protocol::framing::Message;
use shale_source_protocol::transport::{in_process, PipeEndpoint};
use shale_source_protocol::{Usage, UsagePruned};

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

    fn settings() -> Value {
        json!({"url": "http://127.0.0.1:3000", "queries": [{"name": "all", "text": "*", "paused": false}]})
    }

    fn sync(&mut self, confirmed: bool, settings: Value) -> Result<Value, RpcError> {
        self.call("sync", json!({"account": "Work", "collection": "tickets", "vault": VAULT, "time_zone": "CET-1CEST,M3.5.0,M10.5.0/3", "confirmed": confirmed, "settings": settings}))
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
    assert_eq!(theirs.features, feature::V1_1.map(String::from));
    // an older host that lists nothing of 1.1: the add-on does not sync (it needs the layout, the retirement and the state) and says why
    let n = w.hello(&Hello::new(vec![ProtocolVersion::CURRENT], &[])).unwrap();
    assert_eq!((n.version, n.features.len()), (ProtocolVersion::CURRENT, 0));
    let e = w.sync(true, Wire::settings()).unwrap_err();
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
    let answer = w.sync(true, Wire::settings()).unwrap();
    assert_eq!(serde_json::from_value::<SyncResult>(answer).unwrap(), SyncResult::default());
    assert_eq!(w.host.proposals.len(), 4);
    let p = w.host.last_proposal(1).unwrap();
    assert_eq!(p.sections[0].heading, "Max Mustermann, 2026-11-01 11:00, mail", "the zone of the host: Central European time");
    assert_eq!(p.month, "2026-11");
    // every request the add-on made to the host is one of the protocol's
    for (method, _) in &w.host.calls {
        assert!(methods::ALL.contains(&method.as_str()), "{method}");
    }
    assert!(w.host.progress.iter().all(|p| p.key == "sync-Work"));
    // the state is in the add-on's own folder, named by the account and the opaque vault id
    let state = path_of(w.dir.path(), "Work", VAULT);
    assert!(AccountState::load(&state).queries["all"].seeded, "{}", state.display());
    assert!(Accounts::read(w.dir.path()).accounts.contains_key("Work"));
    // (the second run proposes nothing)
    let before = w.host.proposals.len();
    w.sync(true, Wire::settings()).unwrap();
    assert_eq!(w.host.proposals.len(), before);
}

// spec: EXT-105, ZAM-031
#[test]
fn ext_105_a_seed_over_the_limit_answers_with_the_question_and_writes_nothing_until_the_host_calls_again_with_a_yes() {
    let mut w = Wire::new(3, "2026-11-28T08:00:00.000Z");
    let mut settings = Wire::settings();
    settings["ask_above"] = json!(2);
    let answer: SyncResult = serde_json::from_value(w.sync(false, settings.clone()).unwrap()).unwrap();
    assert_eq!(answer.needs_confirm, Some(NeedsConfirm { count: 3, what: Some("tickets".into()) }));
    assert!(!answer.more && w.host.proposals.is_empty());
    let answer: SyncResult = serde_json::from_value(w.sync(true, settings).unwrap()).unwrap();
    assert_eq!(answer, SyncResult::default());
    assert_eq!(w.host.proposals.len(), 3);
}

// spec: EXT-015, ZAM-030
#[test]
fn ext_015_a_tasks_cancel_that_arrives_while_a_sync_runs_ends_it_after_the_ticket_it_is_at() {
    let mut w = Wire::new(5, "2026-11-28T08:00:00.000Z");
    w.end.send(&Message::request(100, "sync", json!({"account": "Work", "collection": "tickets", "vault": VAULT, "confirmed": true, "settings": Wire::settings()}))).unwrap();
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
                    w.end.send(&Message::request(101, "tasks/cancel", json!({"key": "sync-Work"}))).unwrap();
                }
            }
        }
    };
    assert_eq!(serde_json::from_value::<SyncResult>(outcome.unwrap()).unwrap(), SyncResult::default(), "a cancelled run is no failure");
    assert_eq!(w.host.proposals.len(), 3, "the tickets before the one the run was at, and that one");
    let state = AccountState::load(&path_of(w.dir.path(), "Work", VAULT));
    assert_eq!((state.queries["all"].seeded, state.queries["all"].last_id), (false, 3), "the cursor: the next run goes on after it");
    // the helper is still there
    assert_eq!(w.call(methods::PING, json!(null)).unwrap(), json!({}));
}

// spec: EXT-094, EXT-104
#[test]
fn ext_094_a_sync_needs_the_settings_the_vault_id_and_an_address_the_token_may_go_to_and_says_so() {
    let mut w = Wire::new(1, "2026-11-28T08:00:00.000Z");
    let e = w.call("sync", json!({"account": "Work", "collection": "tickets", "vault": VAULT})).unwrap_err();
    assert_eq!(e.code, INVALID_PARAMS);
    assert!(e.message.contains("settings"), "{e}");
    let e = w.call("sync", json!({"account": "Work", "collection": "tickets", "settings": Wire::settings()})).unwrap_err();
    assert!(e.code == INVALID_PARAMS && e.message.contains("vault id"), "{e}");
    let e = w.sync(true, json!({"url": "http://zammad.example.com", "queries": [{"name": "a", "text": "*"}]})).unwrap_err();
    assert!(e.code == INTERNAL_ERROR && e.message.contains("https"), "{e}");
    let e = w.sync(true, json!({"url": "https://zammad.example.com"})).unwrap_err();
    assert!(e.message.contains("no query"), "{e}");
    assert!(w.host.proposals.is_empty());
    // a token that Zammad refuses is the words of the check, and a failed ticket is an error with its number only
    w.host.token = "wrong".into();
    let e = w.sync(true, Wire::settings()).unwrap_err();
    assert!(e.message.contains("refused the token"), "{e}");
}

// spec: ZAM-032
#[test]
fn zam_032_a_run_with_a_failed_ticket_is_an_error_of_the_sync_and_what_was_proposed_stays() {
    let mut w = Wire::new(3, "2026-11-28T08:00:00.000Z");
    w.host.zammad.articles.insert(2, vec![json!({"body": "an article without an id"})]);
    let e = w.sync(true, Wire::settings()).unwrap_err();
    assert!(e.message.starts_with("Ticket 10002:"), "{e}");
    assert_eq!(w.host.proposals.len(), 2);
}

// spec: ZAM-002, ZAM-014, ZAM-015
#[test]
fn zam_002_the_check_the_example_queries_and_the_preview_are_actions_that_answer_with_the_servers_words() {
    let mut w = Wire::new(12, "2026-11-28T08:00:00.000Z");
    let invoke = |w: &mut Wire, action: &str, params: Value| w.call("invoke", json!({"account": "Work", "action": action, "params": params}));
    let settings = json!({"settings": Wire::settings()});
    let checked = invoke(&mut w, "check", settings.clone()).unwrap();
    assert_eq!((checked["login"].as_str(), checked["can_read_tickets"].as_bool(), checked["search_index"].as_bool()), (Some("julia"), Some(true), Some(true)));
    assert_eq!(checked["lines"][0], "Signed in as Julia Agent (julia), roles: Agent.");
    let examples = invoke(&mut w, "examples", settings.clone()).unwrap();
    assert_eq!(examples["examples"].as_array().unwrap().len(), 7);
    assert!(examples["examples"].as_array().unwrap().iter().any(|e| e["text"] == "owner.login:\"julia\""));
    let preview = invoke(&mut w, "preview", json!({"settings": Wire::settings(), "text": "tags:vpn"})).unwrap();
    assert_eq!(preview, json!({"total": 4, "titles": ["Ticket 3 about printers", "Ticket 6 about printers", "Ticket 9 about printers", "Ticket 12 about printers"]}));
    let e = invoke(&mut w, "preview", json!({"settings": Wire::settings(), "text": "BAD("})).unwrap_err();
    assert!(e.message.contains("Unable to parse the search query"), "{e}");
    assert_eq!(invoke(&mut w, "preview", settings.clone()).unwrap_err().code, INVALID_PARAMS, "a preview needs a text");
    assert_eq!(invoke(&mut w, "explode", settings).unwrap_err().code, INVALID_PARAMS);
    assert_eq!(invoke(&mut w, "check", json!({})).unwrap_err().code, INVALID_PARAMS, "no settings");
    w.host.token = "wrong".into();
    let e = invoke(&mut w, "check", json!({"settings": Wire::settings()})).unwrap_err();
    assert!(e.message.contains("refused the token"), "{e}");
    assert!(w.host.proposals.is_empty() && w.host.zammad.requests().iter().all(|r| r.starts_with("GET ")));
}

// spec: EXT-102, EXT-058
#[test]
fn ext_102_the_usage_lists_an_account_with_its_retention_and_the_prune_retires_the_old_notes_through_the_host() {
    let mut w = Wire::new(3, "2020-01-01T00:00:00.000Z");
    assert!(serde_json::from_value::<Vec<Usage>>(w.call(methods::USAGE, json!(null)).unwrap()).unwrap().is_empty(), "no account served yet");
    w.sync(true, Wire::settings()).unwrap();
    let rows: Vec<Usage> = serde_json::from_value(w.call(methods::USAGE, json!(null)).unwrap()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].id.as_str(), rows[0].retention), ("tickets:Work", true));
    assert!(rows[0].bytes > 0);
    // the host's cleanup asks; the add-on decides and asks the host to trash
    let done: UsagePruned = serde_json::from_value(w.call(methods::USAGE_PRUNE, json!({"id": "tickets:Work", "months": 6, "action": "delete"})).unwrap()).unwrap();
    assert_eq!(done.retired, 3);
    assert_eq!(w.host.retired.len(), 3);
    assert!(w.host.notes.is_empty());
    // a bad request is refused before anything is done
    assert_eq!(w.call(methods::USAGE_PRUNE, json!({"id": "tickets:Work", "months": 0, "action": "delete"})).unwrap_err().code, INVALID_PARAMS);
    assert_eq!(w.call(methods::USAGE_PRUNE, json!({"id": "tickets:Work", "months": 6, "action": "shred"})).unwrap_err().code, INVALID_PARAMS);
    let e = w.call(methods::USAGE_PRUNE, json!({"id": "tickets:Other", "months": 6, "action": "delete"})).unwrap_err();
    assert!(e.message.contains("has not served"), "{e}");
}

// spec: ZAM-010, EXT-058
#[test]
fn zam_010_clearing_the_cache_of_an_account_drops_its_state_and_forgets_it_and_the_notes_stay() {
    let mut w = Wire::new(2, "2026-11-28T08:00:00.000Z");
    w.sync(true, Wire::settings()).unwrap();
    let state = path_of(w.dir.path(), "Work", VAULT);
    assert!(state.exists());
    assert_eq!(w.call(methods::USAGE_CLEAR, json!({"id": "tickets:Work"})).unwrap(), json!({}));
    assert!(!state.exists());
    assert!(Accounts::read(w.dir.path()).accounts.is_empty());
    assert_eq!(w.host.notes.len(), 2, "the notes are the host's and stay");
    assert_eq!(w.call(methods::USAGE_CLEAR, json!({"id": "somewhere"})).unwrap_err().code, INVALID_PARAMS);
    assert!(!w.host.calls.iter().any(|(m, _)| m == "vault/retire"));
}

// spec: EXT-094
#[test]
fn ext_094_no_message_between_the_helper_and_the_host_carries_the_token() {
    let mut w = Wire::new(2, "2026-11-28T08:00:00.000Z");
    w.sync(true, Wire::settings()).unwrap();
    let all = format!("{:?}", w.host.calls);
    assert!(!all.contains(TOKEN));
}
