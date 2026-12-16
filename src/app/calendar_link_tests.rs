//! The calendar store's way to the add-ons over the extension host (EXT-195, EXT-194): a pretend add-on of the extension testkit that sends `changes` for a
//! `sync` and answers `put`, reached through [`HostLink`] and the runner of the host: the account's record (the login's address, id and name, never the
//! password), the batches put together, the typed answer, and the notes of an add-on that is off or not installed (EXT-187).

use super::calendar_link::HostLink;
use crate::busy::Cancel;
use crate::calendar::store::AddonLink;
use crate::extension::accounts::testkit::{source, Script};
use crate::extension::app::runs::{Launch, Runner, Table};
use crate::extension::launch::InProcessLauncher;
use crate::logins::Login;
use serde_json::{json, Map, Value};
use shale_source_protocol::{methods, Manifest};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const CAL: &str = "https://dav.link195.example/cal/work/";
const ICS: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nDTSTART:20261112T130000Z\r\nDTEND:20261112T140000Z\r\nSUMMARY:Planning\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

fn manifest() -> Manifest {
    serde_json::from_value(json!({
        "id": "caldav", "version": "0.1.0", "protocol": {"min": "1.0", "max": "1.1"}, "families": ["icalendar"],
        "credential": {"field": "login", "scheme": "basic", "user_field": "login"},
        "account_schema": {"fields": [{"id": "login", "label": "Login", "kind": "login", "required": true}, {"id": "address", "label": "Address", "kind": "text"}]}
    }))
    .unwrap()
}

/// A runner over a table with the add-on `caldav`, on or off, and one account that names a login; the pretend add-on is `script`.
fn runner(script: &Arc<Script>, on: bool) -> Runner {
    let script = Arc::clone(script);
    let launch: Launch = Arc::new(move |_id, _helper, _caps| {
        let script = Arc::clone(&script);
        Ok(Box::new(InProcessLauncher::new(move |end| source("caldav", &script, end))))
    });
    runner_of(manifest(), launch, on)
}

/// The same over the add-on that `launch` starts, with its `manifest`.
fn runner_of(manifest: Manifest, launch: Launch, on: bool) -> Runner {
    let table = Arc::new(Mutex::new(Table::default()));
    {
        let mut t = table.lock().unwrap();
        t.set_installed(1, || BTreeMap::from([("caldav".to_string(), (PathBuf::from("shale-source-caldav"), manifest))]));
        t.set_enabled(&if on { vec!["caldav".to_string()] } else { vec![] });
        let mut addons = Map::new();
        let mut account = crate::extension::accounts::Account::new(&Default::default());
        account.id = "acct".into();
        account.name = "Work".into();
        account.values.insert("login".into(), json!("link195"));
        account.values.insert("address".into(), json!(CAL));
        crate::extension::accounts::model::upsert(&mut addons, "caldav", account);
        t.set_accounts(&addons, &[Login { id: "link195".into(), name: "Work server".into(), url: "https://dav.link195.example".into(), user: "ada".into() }]);
    }
    Runner::new(table, launch, crate::userdirs::temp_dir().join("shale-link195"))
}

fn script(features: &[&'static str]) -> Arc<Script> {
    let s = Script::new(features);
    let item = json!({"id": format!("{CAL}a.ics"), "collection": CAL, "family": "icalendar", "envelope": {"version": "\"e1\""}, "payload": {"type": "icalendar", "data": ICS}});
    s.changes.lock().unwrap().push_back(vec![json!({"account": "acct", "collection": CAL, "upserts": [item], "reset": true, "new_token": "t1"})]);
    s.invoke_answers.lock().unwrap().insert("put".into(), json!({"result": "done", "id": format!("{CAL}a.ics"), "version": "\"e2\""}));
    s
}

const FEATURES: [&str; 6] = ["credential-stored", "account-schema", "sync-confirm", "item-versions", "item-write", "collection-discovery"];

// spec: EXT-195, EXT-194, EXT-192
#[test]
fn ext_195_a_sync_through_the_host_gives_the_batches_and_the_add_on_is_told_the_login_and_never_the_password() {
    assert!(crate::logins::store("link195", "pw-link195").is_ok());
    let s = script(&FEATURES);
    let link = HostLink(runner(&s, true));
    let mut call = link.call("caldav", "acct").expect("a call");
    let synced = call.sync(CAL, None, &Cancel::default()).expect("a sync");
    assert!(synced.reset && synced.deletes.is_empty() && synced.cursor.as_deref() == Some("t1"));
    assert_eq!(synced.upserts.len(), 1);
    assert_eq!((synced.upserts[0].id.as_str(), synced.upserts[0].envelope.version.as_deref()), (format!("{CAL}a.ics").as_str(), Some("\"e1\"")));
    // the typed answer of a write comes back as it is
    let answer = call.invoke("put", json!({"collection": CAL, "payload": {"type": "icalendar", "data": ICS}})).expect("an answer");
    assert_eq!(answer["result"], "done");
    // what the add-on got: the account's record with the login's id, name and address; no password anywhere
    let asked: Vec<Value> = s.seen(methods::SYNC);
    let record = &asked[0]["record"];
    assert_eq!((record["url"].as_str(), record["login"].as_str(), record["login_name"].as_str(), record["address"].as_str()), (Some("https://dav.link195.example"), Some("link195"), Some("Work server"), Some(CAL)), "{record}");
    assert_eq!(asked[0]["token"], Value::Null);
    assert!(!s.everything().contains("pw-link195"), "the add-on never sees the password");
    crate::logins::clear("link195");
}

// spec: EXT-195, EXT-192
#[test]
fn ext_195_an_add_on_that_does_not_list_the_item_features_is_refused_in_words_and_a_stop_ends_the_call() {
    let old = script(&["credential-stored", "account-schema", "sync-confirm"]);
    let link = HostLink(runner(&old, true));
    let mut call = link.call("caldav", "acct").unwrap();
    let err = call.sync(CAL, None, &Cancel::default()).unwrap_err();
    assert!(err.contains("do not fit"), "{err}");
    // a stop before anything runs is the store's own word for it
    let s = script(&FEATURES);
    let cancel = Cancel::default();
    cancel.cancel();
    let mut stopped = HostLink(runner(&s, true)).call("caldav", "acct").unwrap();
    assert_eq!(stopped.sync(CAL, None, &cancel).unwrap_err(), crate::calendar::store::STOPPED);
}

// spec: EXT-195, EXT-192, EXT-197
#[test]
fn ext_195_the_real_caldav_add_on_takes_the_syncs_and_the_writes_of_the_calendars_calls() {
    // the pretend add-on above takes any host; the real one refuses a host that does not announce all it needs (#1454). Nothing here asks a server: the sync of
    // `*` has nothing to do, and an action the add-on does not know is refused only after it took the host
    let launch: Launch = Arc::new(|_id, _helper, _caps| {
        Ok(Box::new(InProcessLauncher::new(|mut end| {
            let _ = shale_addon_caldav::server::serve(&mut end);
        })))
    });
    let link = HostLink(runner_of(toml::from_str(shale_addon_caldav::MANIFEST).unwrap(), launch, true));
    let mut call = link.call("caldav", "acct").expect("a call");
    let synced = call.sync("*", None, &Cancel::default()).expect("the add-on takes the sync");
    assert!(synced.upserts.is_empty() && synced.deletes.is_empty() && !synced.reset);
    let err = call.invoke("no-such-action", json!({})).unwrap_err();
    assert!(err.contains("no action"), "the add-on takes the call and refuses only the action: {err}");
}

// spec: EXT-195, EXT-187
#[test]
fn ext_195_an_add_on_that_is_off_or_not_installed_gives_a_note_and_a_button_and_no_call() {
    let s = script(&FEATURES);
    let off = HostLink(runner(&s, false));
    let err = off.call("caldav", "acct").err().expect("no call");
    assert!(err.contains("switched off"), "{err}");
    let why = off.unavailable("caldav").expect("a note");
    assert!(why.note.contains("switched off") && why.button.contains("enable") && why.addon == "caldav", "{why:?}");
    let on = HostLink(runner(&s, true));
    assert!(on.unavailable("caldav").is_none());
    let missing = on.unavailable("nobody").expect("a note for an add-on that is not installed");
    assert!(missing.note.contains("not installed") && missing.button.contains("install"), "{missing:?}");
    assert!(on.call("nobody", "acct").err().unwrap().contains("not installed"));
    assert!(on.call("caldav", "gone").err().unwrap().contains("not there any more"));
    assert!(s.seen(methods::SYNC).is_empty() && s.seen(methods::INVOKE).is_empty(), "nothing was started or asked");
}

// spec: EXT-199, EXT-195
#[test]
fn ext_199_the_accounts_the_settings_of_the_calendars_list_are_those_of_the_add_ons_that_offer_calendars_and_are_on() {
    let s = script(&FEATURES);
    let on = HostLink(runner(&s, true)).accounts();
    assert_eq!(on.len(), 1, "{on:?}");
    assert_eq!((on[0].addon.as_str(), on[0].account.as_str(), on[0].name.as_str()), ("caldav", "acct", "Work"));
    assert!(!on[0].addon_name.is_empty());
    assert!(HostLink(runner(&s, false)).accounts().is_empty(), "an add-on that is off offers nothing to look in");
}
