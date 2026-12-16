//! The tests of the helper's side of the protocol (EXT-197, EXT-198): `serve` over the in-process pipe, which carries the same lines as
//! the helper's stdio (EXT-008), against the fake host that answers what the add-on asks of it, as the host-side suite will run it.

use super::*;
use crate::fake_host::{record, FakeHost};
use crate::fake_server::{ics, SERVER};
use serde_json::json;
use shale_source_protocol::framing::{INTERNAL_ERROR, METHOD_NOT_FOUND, NO_COMMON_VERSION};
use shale_source_protocol::transport::{in_process, PipeEndpoint};
use shale_source_protocol::{negotiate, Changes, ConflictKind, Negotiated, ProtocolVersion, WriteResult};

const CAL: &str = "/calendars/ada/work/";

// spec: EXT-252, EXT-254
#[test]
fn ext_254_caldav_conforms() {
    use shale_addon_sdk::conformance::{assert_conforms, Helper, Subject};
    use shale_addon_sdk::retry::RetryPolicy;
    let mut manifest: shale_source_protocol::Manifest = toml::from_str(crate::MANIFEST).expect("manifest.toml is a manifest");
    // the packaging names the targets; the file does not
    manifest.targets.push("x86_64-unknown-linux-gnu".into());
    assert_conforms(&Subject { id: crate::ID.into(), start: Box::new(|| Helper::serving(CalDav)), manifest, retry: RetryPolicy::DEFAULT });
}

/// The host's side of a connection to a helper that runs on its own thread.
struct Wire {
    end: PipeEndpoint,
    host: FakeHost,
    next: i64,
}

impl Wire {
    /// A server with one calendar `work` that holds the events `a` and `b`.
    fn new() -> Wire {
        let (end, mut helper_end) = in_process();
        std::thread::spawn(move || {
            serve(&mut helper_end).unwrap();
        });
        let mut host = FakeHost::with_calendar();
        host.dav().write(CAL, "a.ics", &ics("a", "Lunch", "20261113"));
        host.dav().write(CAL, "b.ics", &ics("b", "Dinner", "20261114"));
        Wire { end, host, next: 0 }
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.next += 1;
        self.host.request_over(&mut self.end, self.next, method, params)
    }

    fn calendar() -> String {
        format!("{SERVER}{CAL}")
    }

    fn sync(&mut self, collection: &str, token: Option<&str>) -> Result<Value, RpcError> {
        let mut p = json!({"account": "Work", "collection": collection, "record": record()});
        if let Some(t) = token {
            p["token"] = json!(t);
        }
        self.call("sync", p)
    }

    fn invoke(&mut self, action: &str, params: Value) -> Result<Value, RpcError> {
        self.call("invoke", json!({"account": "Work", "action": action, "params": params, "record": record()}))
    }

    fn hello(&mut self, ours: &Hello) -> Result<Negotiated, RpcError> {
        let theirs: Hello = serde_json::from_value(self.call(methods::HELLO, serde_json::to_value(ours).unwrap())?).unwrap();
        negotiate(ours, &theirs).map_err(|e| RpcError::new(NO_COMMON_VERSION, e.to_string()))
    }

    /// The host that speaks everything the add-on needs.
    fn full_hello(&mut self) -> Negotiated {
        let ours = Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1)], &[feature::ITEM_VERSIONS, feature::ITEM_WRITE, feature::COLLECTION_DISCOVERY, feature::ACCOUNT_SCHEMA, feature::HTTP_READ]);
        self.hello(&ours).unwrap()
    }
}

// spec: EXT-004, EXT-197
#[test]
fn ext_197_the_hello_names_the_add_on_speaks_1_0_and_1_1_and_lists_the_features_of_the_move() {
    let mut w = Wire::new();
    let n = w.full_hello();
    assert_eq!(n.version, ProtocolVersion::new(1, 1));
    assert_eq!(n.features, ["item-versions", "item-write", "collection-discovery", "account-schema", "http-read"].map(String::from), "what both sides list, in the order of the host");
    let theirs: Hello = serde_json::from_value(w.call(methods::HELLO, serde_json::to_value(Hello::new(vec![ProtocolVersion::new(1, 1)], &[])).unwrap()).unwrap()).unwrap();
    let info = theirs.extension.as_ref().expect("who it is");
    assert_eq!((info.id.as_str(), info.version.as_str()), ("caldav", env!("CARGO_PKG_VERSION")));
    assert_eq!(info.manifest_hash.len(), 64);
    theirs.validate().unwrap();
    for f in NEEDED {
        assert!(theirs.features.iter().any(|x| x == f), "{f}");
    }
    // an older host that lists none of it: the add-on does not sync and does not write, and says why
    w.hello(&Hello::new(vec![ProtocolVersion::CURRENT], &[])).unwrap();
    let e = w.sync(&Wire::calendar(), None).unwrap_err();
    assert_eq!(e.code, INTERNAL_ERROR);
    assert!(e.message.contains("does not speak what the CalDAV add-on needs"), "{e}");
    assert!(w.invoke(ACTION_COLLECTIONS, json!({})).unwrap_err().message.contains("does not speak"));
    assert!(w.host.sent().is_empty());
    assert_eq!(w.hello(&Hello::new(vec![ProtocolVersion::new(2, 0)], &[])).unwrap_err().code, NO_COMMON_VERSION);
}

#[test]
fn the_helper_answers_a_ping_and_refuses_what_it_does_not_know_with_error_values() {
    let mut w = Wire::new();
    assert_eq!(w.call(methods::PING, json!(null)).unwrap(), json!({}));
    assert_eq!(w.call("secret/get", json!(null)).unwrap_err().code, METHOD_NOT_FOUND);
    assert_eq!(w.call(methods::SYNC, json!("nonsense")).unwrap_err().code, INVALID_PARAMS);
    assert_eq!(w.call(methods::HELLO, json!(5)).unwrap_err().code, INVALID_PARAMS);
    assert_eq!(w.invoke("teleport", json!({})).unwrap_err().code, INVALID_PARAMS);
    assert_eq!(w.call(methods::USAGE, json!(null)).unwrap(), json!([]), "no cache of its own");
    assert_eq!(w.call(methods::USAGE_CLEAR, json!({"id": "x"})).unwrap(), json!({}));
    assert_eq!(w.call(methods::PING, json!(null)).unwrap(), json!({}), "still serving");
}

// spec: EXT-192, EXT-197
#[test]
fn ext_197_the_action_collections_answers_the_calendars_with_their_colour_address_and_write_right() {
    let mut w = Wire::new();
    w.host.dav().calendar(CAL).color = Some("#1971c2".into());
    w.host.dav().add_calendar("holidays").read_only = true;
    w.full_hello();
    let result: CollectionsResult = serde_json::from_value(w.invoke(ACTION_COLLECTIONS, json!({})).unwrap()).unwrap();
    result.validate().unwrap();
    let c = &result.collections;
    assert_eq!(c.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["work", "holidays"]);
    assert_eq!((c[0].id.as_str(), c[0].url.as_deref(), c[0].color.as_deref(), c[0].kind.clone(), c[0].account.as_str()), (Wire::calendar().as_str(), Some(Wire::calendar().as_str()), Some("#1971c2"), CollectionKind::Calendar, "Work"));
    assert_eq!((c[0].caps.read, c[0].caps.write, c[0].caps.create), (true, true, true));
    assert_eq!((c[1].caps.read, c[1].caps.write, c[1].caps.create), (true, false, false), "read-only: the host does not offer to write there");
    // the answer needs the account's record: it has the server
    let e = w.call("invoke", json!({"account": "Work", "action": ACTION_COLLECTIONS, "params": {}})).unwrap_err();
    assert_eq!(e.code, INVALID_PARAMS);
    // a server that fails is words
    w.host.dav().script("PROPFIND", "", crate::fake_server::Reply::Status(401, Vec::new(), String::new()));
    let e = w.invoke(ACTION_COLLECTIONS, json!({})).unwrap_err();
    assert_eq!(e.message, "the server refused the user name or password");
}

// spec: CAL-019, EXT-197
#[test]
fn the_check_of_the_account_says_how_many_calendars_there_are_and_which() {
    let mut w = Wire::new();
    w.host.dav().add_calendar("holidays").read_only = true;
    let v = w.invoke("check", json!({})).unwrap();
    assert_eq!(v["calendars"], 2);
    assert_eq!(v["lines"], json!(["The server offers 2 calendars.", "work", "holidays (read-only)"]));
    assert_eq!(v["summary"], "The server offers 2 calendars.\nwork\nholidays (read-only)");
    let mut w = Wire::new();
    assert_eq!(w.invoke("check", json!({})).unwrap()["lines"][0], "The server offers 1 calendar.");
}

// spec: CAL-002, EXT-011, EXT-197
#[test]
fn ext_197_a_sync_over_the_wire_sends_the_items_as_changes_and_the_token_spares_the_next_fetch() {
    let mut w = Wire::new();
    w.full_hello();
    let done: SyncResult = serde_json::from_value(w.sync(&Wire::calendar(), None).unwrap()).unwrap();
    assert!(!done.more && done.needs_confirm.is_none());
    assert_eq!(done.counts.as_ref().map(|c| (c.new, c.gone, c.unchanged, c.failed)), Some((2, 0, 0, 0)));
    assert_eq!(w.host.changes.len(), 1);
    let c: &Changes = &w.host.changes[0];
    assert!(c.reset && c.upserts.len() == 2 && c.new_token.is_some());
    // every request the add-on made to the host is one of the protocol's
    for (method, _) in &w.host.calls {
        assert!(methods::ALL.contains(&method.as_str()), "{method}");
    }
    let token = c.new_token.clone().unwrap();
    let before = w.host.changes.len();
    let again: SyncResult = serde_json::from_value(w.sync(&Wire::calendar(), Some(&token)).unwrap()).unwrap();
    assert_eq!(again.counts.map(|c| c.unchanged), Some(1));
    assert_eq!(w.host.changes.len(), before, "nothing was sent");
    // a sync of a calendar on another server is refused before anything is asked of it
    let sent = w.host.sent().len();
    let e = w.sync("https://elsewhere.example/cal/", None).unwrap_err();
    assert_eq!(e.code, INVALID_PARAMS);
    assert_eq!(w.host.sent().len(), sent);
    // no record, no account
    let e = w.call("sync", json!({"account": "Work", "collection": Wire::calendar()})).unwrap_err();
    assert_eq!(e.code, INVALID_PARAMS);
}

// spec: EXT-105, EXT-197, EXT-199
#[test]
fn ext_197_the_sync_of_all_calendars_is_a_quick_empty_answer_that_asks_nothing_of_the_server() {
    let mut w = Wire::new();
    let done: SyncResult = serde_json::from_value(w.sync("*", None).unwrap()).unwrap();
    assert_eq!(done.counts, Some(SyncCounts::default()));
    assert!(w.host.changes.is_empty() && w.host.sent().is_empty(), "no calendar was loaded and no request went out");
}

// spec: CAL-004, EXT-192, EXT-197
#[test]
fn ext_197_put_and_delete_over_the_wire_answer_with_the_typed_result() {
    let mut w = Wire::new();
    w.full_hello();
    let text = ics("c", "Brunch", "20261115");
    // create
    let v = w.invoke(ACTION_PUT, json!({"collection": Wire::calendar(), "payload": {"type": "icalendar", "data": text}})).unwrap();
    let created: WriteResult = serde_json::from_value(v.clone()).unwrap();
    assert_eq!(created, WriteResult::Done { id: format!("{SERVER}{CAL}c.ics"), version: Some("\"e3\"".into()) });
    assert_eq!(v["result"], "done");
    created.validate().unwrap();
    // a change of the version that was read is a conflict, in the words of the protocol
    let id = format!("{SERVER}{CAL}a.ics");
    let v = w.invoke(ACTION_PUT, json!({"collection": Wire::calendar(), "id": id, "expected_version": "\"stale\"", "payload": {"type": "icalendar", "data": text}})).unwrap();
    assert_eq!(serde_json::from_value::<WriteResult>(v).unwrap(), WriteResult::Conflict { kind: ConflictKind::Changed, current_version: Some("\"e1\"".into()) });
    // delete
    let v = w.invoke(ACTION_DELETE, json!({"collection": Wire::calendar(), "id": id, "expected_version": "\"e1\""})).unwrap();
    assert_eq!(serde_json::from_value::<WriteResult>(v).unwrap(), WriteResult::Done { id: id.clone(), version: None });
    assert!(w.host.dav().text_of(CAL, "a.ics").is_none());
    // a refusal is a result, a failed connection an error
    w.host.dav().calendar(CAL).read_only = true;
    let v = w.invoke(ACTION_PUT, json!({"collection": Wire::calendar(), "payload": {"type": "icalendar", "data": ics("d", "D", "20261116")}})).unwrap();
    assert!(matches!(serde_json::from_value::<WriteResult>(v).unwrap(), WriteResult::Refused { .. }));
    w.host.dav().script("PUT", "", crate::fake_server::Reply::Fail("could not connect to the server".into()));
    assert!(w.invoke(ACTION_PUT, json!({"collection": Wire::calendar(), "payload": {"type": "icalendar", "data": ics("e", "E", "20261117")}})).unwrap_err().message.contains("could not connect"));
}

// spec: EXT-192
#[test]
fn a_write_the_protocol_does_not_allow_is_invalid_params_and_nothing_is_sent() {
    let mut w = Wire::new();
    // an empty collection, a new item that names a version, a text that is empty, a payload of another kind
    for params in [
        json!({"collection": "", "payload": {"type": "icalendar", "data": "BEGIN:VCALENDAR"}}),
        json!({"collection": Wire::calendar(), "expected_version": "v", "payload": {"type": "icalendar", "data": "BEGIN:VCALENDAR"}}),
        json!({"collection": Wire::calendar(), "payload": {"type": "icalendar", "data": "  "}}),
        json!({"collection": Wire::calendar(), "payload": {"type": "post", "data": {}}}),
        json!("nonsense"),
    ] {
        assert_eq!(w.invoke(ACTION_PUT, params).unwrap_err().code, INVALID_PARAMS);
    }
    assert_eq!(w.invoke(ACTION_DELETE, json!({"collection": Wire::calendar(), "id": ""})).unwrap_err().code, INVALID_PARAMS);
    assert!(w.host.sent().is_empty());
}

// spec: EXT-104
#[test]
fn the_removal_of_an_account_asks_nothing_of_the_server_and_needs_no_record() {
    let mut w = Wire::new();
    let v = w.call("invoke", json!({"account": "Work", "action": methods::ACCOUNT_REMOVED})).unwrap();
    assert_eq!(v, json!({}));
    assert!(w.host.sent().is_empty());
}

// spec: EXT-194
#[test]
fn the_address_of_the_calendars_replaces_the_server_of_the_login_when_it_is_given() {
    use crate::account::Settings;
    let mut r = record();
    assert_eq!(Settings::of(Some(&r)).unwrap().entered, SERVER);
    r.values.insert("address".into(), json!("  https://dav.example/dav/  "));
    assert_eq!(Settings::of(Some(&r)).unwrap().entered, "https://dav.example/dav/");
    r.values.insert("address".into(), json!(""));
    assert_eq!(Settings::of(Some(&r)).unwrap().entered, SERVER);
    r.url = String::new();
    assert!(Settings::of(Some(&r)).unwrap_err().contains("choose a login"));
    assert!(Settings::of(None).unwrap_err().contains("no `record`"));
}
