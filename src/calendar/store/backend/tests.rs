//! The calendar store over its backends (EXT-195): the store saves, deletes and moves through a pretend add-on with the same results as through a local file;
//! a `conflict`, an `unsure` and a `refused` answer give the words of the dialog (CAL-004, CAL-016, CAL-020); a calendar whose add-on is not there says so and loses
//! nothing (EXT-187). The pretend add-on is `fake.rs`; the real one is the crate of lane C2 (EXT-197), which the host tests through the extension host (`app/calendar_addon_tests.rs`).

use super::fake::{self, version_of, FakeLink, COLLECTION};
use super::{events_of, merged, same_calendar, words, Synced, Unavailable, CHANGED_MEANWHILE, ID_TAKEN, MAY_BE_SAVED, NOT_THERE};
use crate::calendar::ics::{self, Event};
use crate::calendar::store::tests::wait;
use crate::calendar::store::{file_of, CalendarSource, CalendarStore, SourceKind, DEFAULT_SYNC_MINUTES};
use serde_json::json;
use shale_source_protocol::{ConflictKind, Envelope, Family, Item, Payload, WriteResult};
use std::sync::Arc;

const ADDON_ID: &str = "work-cal";

fn ics_of(uid: &str, summary: &str, start: i64) -> String {
    ics::to_ics("", &[Event { uid: uid.into(), summary: summary.into(), start, end: start + 3600, ..Default::default() }])
}

fn addon_source() -> CalendarSource {
    CalendarSource {
        id: ADDON_ID.into(),
        name: "Work".into(),
        color: "#336699".into(),
        enabled: true,
        sync_minutes: DEFAULT_SYNC_MINUTES,
        kind: SourceKind::Addon { addon: "caldav".into(), account: "acct".into(), collection: COLLECTION.into() },
    }
}

/// A store with the add-on's calendar (and a local one), its link made and the first load done.
fn store_with(tag: &str, link: &Arc<FakeLink>) -> (CalendarStore, test_dir::TestDir) {
    let dir = test_dir::TestDir::new(&format!("cal-backend-{tag}"));
    let mut store = CalendarStore::new(vec![], dir.to_path_buf());
    store.set_link(link.clone());
    let local = store.new_local_source("Home", &[]);
    store.set_sources(vec![local, addon_source()]);
    settle(&mut store);
    (store, dir)
}

/// Polls until no load runs (a guard against a hang, not a speed limit, DEV-130).
fn settle(store: &mut CalendarStore) {
    crate::ui_test_support::poll_until("the loads end", || {
        store.poll();
        !store.is_loading()
    });
}

fn titles(store: &CalendarStore, id: &str) -> Vec<String> {
    let mut v: Vec<String> = store.events.get(id).into_iter().flatten().map(|e| e.summary.clone()).collect();
    v.sort();
    v
}

// spec: EXT-195, EXT-192, CAL-001, CAL-004
#[test]
fn ext_195_a_calendar_of_an_add_on_is_loaded_by_a_sync_and_saved_and_deleted_with_the_version_of_the_event() {
    let link = fake::link();
    link.add("a.ics", &ics_of("a", "Planning", 1_800_000_000));
    let (mut store, _dir) = store_with("crud", &link);
    // the load is a sync of the collection: the events carry the item's id as their address and its version as their tag
    assert_eq!(titles(&store, ADDON_ID), ["Planning"]);
    let loaded = store.events[ADDON_ID][0].clone();
    assert_eq!((loaded.href.as_deref(), loaded.etag.as_deref()), (Some("a.ics"), Some(version_of(1).as_str())));
    assert!(store.status[ADDON_ID].starts_with("1 events"), "{:?}", store.status);
    assert!(!store.read_only.contains(ADDON_ID), "the account may write");
    // a sync with the token the add-on gave it: nothing new, the events stay as they are
    store.refresh_source(ADDON_ID);
    settle(&mut store);
    assert_eq!(titles(&store, ADDON_ID), ["Planning"]);
    assert!(link.log().iter().any(|l| l.starts_with("sync token=Some(")), "{:?}", link.log());
    // a change in place goes as a `put` with the version that was read
    let edited = Event { summary: "Planning (moved)".into(), ..loaded.clone() };
    let said = wait(&store.save_event(ADDON_ID, edited, Some((ADDON_ID.into(), loaded.clone())), None).unwrap()).unwrap();
    assert_eq!(said, "Saved to “Work”");
    assert!(link.log().iter().any(|l| l == &format!("put id=Some(\"a.ics\") expected=Some({:?}) before=true", version_of(1))), "{:?}", link.log());
    store.after_write(&[ADDON_ID.to_string()]);
    settle(&mut store);
    assert_eq!(titles(&store, ADDON_ID), ["Planning (moved)"]);
    assert_eq!(store.events[ADDON_ID][0].etag.as_deref(), Some(version_of(2).as_str()), "the new version of the event is its tag now");
    // a new event is a `put` without an id and without a version
    let made = Event { uid: "b".into(), summary: "Lunch".into(), start: 1_800_100_000, end: 1_800_103_600, ..Default::default() };
    wait(&store.save_event(ADDON_ID, made, None, None).unwrap()).unwrap();
    assert!(link.log().iter().any(|l| l == "put id=None expected=None before=false"), "{:?}", link.log());
    store.after_write(&[ADDON_ID.to_string()]);
    settle(&mut store);
    assert_eq!(titles(&store, ADDON_ID), ["Lunch", "Planning (moved)"]);
    // a delete keeps a copy first (CAL-017) and goes as a `delete` with the version
    let lunch = store.events[ADDON_ID].iter().find(|e| e.uid == "b").unwrap().clone();
    let said = wait(&store.delete_event(ADDON_ID, lunch.clone(), None).unwrap()).unwrap();
    assert!(said.starts_with("Event deleted. A copy is kept in"), "{said}");
    assert!(link.log().iter().any(|l| l.starts_with("delete id=new-1.ics expected=Some(")), "{:?}", link.log());
    store.after_write(&[ADDON_ID.to_string()]);
    settle(&mut store);
    assert_eq!(titles(&store, ADDON_ID), ["Planning (moved)"]);
    assert_eq!(link.ids(), ["a.ics"]);
}

// spec: EXT-195, CAL-003
#[test]
fn ext_195_moving_an_event_between_a_local_file_and_an_add_on_writes_first_and_removes_after() {
    let link = fake::link();
    let (mut store, _dir) = store_with("move", &link);
    let local = store.sources[0].id.clone();
    let e = Event { uid: "u1".into(), summary: "Plan".into(), start: 1_800_000_000, end: 1_800_003_600, ..Default::default() };
    wait(&store.save_event(&local, e.clone(), None, None).unwrap()).unwrap();
    store.after_write(std::slice::from_ref(&local));
    // the add-on refuses the write: the event is still in the local file, and the answer is in the person's words
    link.force(WriteResult::Refused { reason: "this calendar is read-only".into() });
    let err = wait(&store.save_event(ADDON_ID, e.clone(), Some((local.clone(), e.clone())), None).unwrap()).unwrap_err();
    assert_eq!(err, "Could not save to “Work”: this calendar is read-only");
    store.reload_local();
    assert_eq!(titles(&store, &local), ["Plan"], "nothing lost when the new calendar refuses");
    // it works: written to the add-on, then removed from the file
    let said = wait(&store.save_event(ADDON_ID, e.clone(), Some((local.clone(), e)), None).unwrap()).unwrap();
    assert_eq!(said, "Moved to “Work”");
    store.reload_local();
    assert!(titles(&store, &local).is_empty());
    assert_eq!(link.ids().len(), 1);
    // and back: written to the file first, then removed from the add-on with its version
    store.after_write(&[ADDON_ID.to_string()]);
    settle(&mut store);
    let there = store.events[ADDON_ID][0].clone();
    let said = wait(&store.save_event(&local, there.clone(), Some((ADDON_ID.into(), there)), None).unwrap()).unwrap();
    assert_eq!(said, "Moved to “Home”");
    assert!(link.ids().is_empty(), "removed from the add-on");
    let local_file = file_of(&store.sources[0]).unwrap().to_path_buf();
    assert!(local_file.exists());
}

// spec: EXT-195, CAL-004, CAL-016, CAL-020, EXT-084, EXT-192
#[test]
fn ext_195_a_conflict_an_unsure_and_a_refused_answer_give_the_words_of_the_dialog() {
    let done = |v: Option<&str>| json!({"result": "done", "id": "a.ics", "version": v});
    assert_eq!(words(done(Some("\"v9\"")), false).unwrap(), Some(("a.ics".to_string(), Some("\"v9\"".to_string()))));
    assert_eq!(words(done(None), false).unwrap(), Some(("a.ics".to_string(), None)));
    let conflict = |kind: &str| json!({"result": "conflict", "kind": kind});
    assert_eq!(words(conflict("changed"), false).unwrap_err(), CHANGED_MEANWHILE);
    assert!(CHANGED_MEANWHILE.contains("changed on the server meanwhile") && CHANGED_MEANWHILE.contains("refresh the calendar"));
    assert_eq!(words(conflict("gone"), false).unwrap_err(), NOT_THERE);
    assert_eq!(words(conflict("exists"), false).unwrap_err(), ID_TAKEN);
    assert!(ID_TAKEN.contains("same ID already exists"));
    assert!(words(conflict("locked"), false).unwrap_err().contains("locked"), "a kind of conflict this Shale does not know is named");
    // (a delete of an event that is already gone counts as done, CAL-020)
    assert_eq!(words(conflict("gone"), true).unwrap(), None);
    assert_eq!(words(conflict("changed"), true).unwrap_err(), CHANGED_MEANWHILE);
    // the answer was lost: the person is told that it may or may not be done, and why when the add-on says
    assert_eq!(words(json!({"result": "unsure"}), false).unwrap_err(), MAY_BE_SAVED);
    let why = words(json!({"result": "unsure", "reason": "the connection was lost"}), false).unwrap_err();
    assert!(why.starts_with(MAY_BE_SAVED) && why.contains("the connection was lost"), "{why}");
    assert!(MAY_BE_SAVED.contains("may or may not have saved it"));
    // the server said no, in its words
    assert_eq!(words(json!({"result": "refused", "reason": "you don't have permission to write to this calendar"}), false).unwrap_err(), "you don't have permission to write to this calendar");
    // an answer this version does not know, and one that is no answer
    assert!(words(json!({"result": "teleported"}), false).unwrap_err().contains("does not know"));
    assert!(words(json!("yes"), false).unwrap_err().contains("is not one"));
}

// spec: EXT-195, CAL-004, CAL-016, CAL-040
#[test]
fn ext_195_a_save_whose_version_is_not_the_one_read_is_refused_in_the_dialogs_words_and_the_event_stays() {
    let link = fake::link();
    link.add("a.ics", &ics_of("a", "Planning", 1_800_000_000));
    let (mut store, _dir) = store_with("conflict", &link);
    let loaded = store.events[ADDON_ID][0].clone();
    // somebody else changed it on the server meanwhile: the add-on answers `changed`
    let edited = Event { summary: "Mine".into(), ..loaded.clone() };
    link.force(WriteResult::Conflict { kind: ConflictKind::Changed, current_version: Some(version_of(3)) });
    let err = wait(&store.save_event(ADDON_ID, edited.clone(), Some((ADDON_ID.into(), loaded.clone())), None).unwrap()).unwrap_err();
    assert_eq!(err, format!("Could not save to “Work”: {CHANGED_MEANWHILE}"));
    // an event that was not loaded from the server has no address: a save in place says so before anything is sent
    let unknown = Event { href: None, etag: None, ..loaded };
    let sent = link.log().len();
    let err = wait(&store.save_event(ADDON_ID, unknown.clone(), Some((ADDON_ID.into(), unknown)), None).unwrap()).unwrap_err();
    assert!(err.contains("address on the server is unknown"), "{err}");
    assert_eq!(link.log().len(), sent, "nothing was sent");
    // a delete: a failure keeps the copy of the event and says what the server said (CAL-017)
    link.force(WriteResult::Unsure { reason: String::new() });
    let ev = store.events[ADDON_ID][0].clone();
    let err = wait(&store.delete_event(ADDON_ID, ev, None).unwrap()).unwrap_err();
    assert_eq!(err, format!("Could not delete the event from “Work”: {MAY_BE_SAVED}"));
}

// spec: EXT-195, EXT-187
#[test]
fn ext_195_a_calendar_of_an_add_on_that_is_off_or_not_there_says_so_keeps_its_events_and_loses_nothing() {
    // no way to the add-ons at all
    let dir = test_dir::TestDir::new("cal-backend-nolink");
    let mut store = CalendarStore::new(vec![], dir.to_path_buf());
    store.set_sources(vec![addon_source()]);
    store.events.insert(ADDON_ID.into(), vec![Event { uid: "kept".into(), summary: "Kept".into(), ..Default::default() }]);
    store.sync_now(ADDON_ID);
    assert!(store.status[ADDON_ID].contains("not available"), "{:?}", store.status);
    assert_eq!(titles(&store, ADDON_ID), ["Kept"], "the events it had are still there");
    assert!(!store.is_loading(), "nothing runs");
    let why = store.unavailable(ADDON_ID).expect("a note and a place to go");
    assert_eq!(why.addon, "caldav");
    assert!(store.save_event(ADDON_ID, Event::default(), None, None).err().unwrap().contains("not available"));
    // the add-on is switched off: the note is the link's, the row stays in the list and the calendar loads when it is switched on
    let link = fake::link();
    link.add("a.ics", &ics_of("a", "Planning", 1_800_000_000));
    *link.down.lock().unwrap() = Some(Unavailable { note: "CalDAV is switched off.".into(), addon: "caldav".into(), button: "Enable".into() });
    store.set_link(link.clone());
    store.sync_now(ADDON_ID);
    assert_eq!(store.status[ADDON_ID], "CalDAV is switched off.");
    assert_eq!(store.unavailable(ADDON_ID), Some(Unavailable { note: "CalDAV is switched off.".into(), addon: "caldav".into(), button: "Enable".into() }));
    assert_eq!(store.sources.len(), 1, "the calendar is still in the list");
    assert!(link.log().is_empty(), "no call was made");
    *link.down.lock().unwrap() = None;
    assert_eq!(store.unavailable(ADDON_ID), None);
    store.sync_now(ADDON_ID);
    settle(&mut store);
    assert_eq!(titles(&store, ADDON_ID), ["Planning"]);
    // a calendar of a file or a server has no such note
    let local = store.new_local_source("Home", &[]);
    store.set_sources(vec![local.clone()]);
    assert_eq!(store.unavailable(&local.id), None);
}

// spec: EXT-195, EXT-192
#[test]
fn ext_195_a_calendar_the_account_cannot_change_is_read_only_and_a_partial_batch_changes_only_what_it_names() {
    let link = fake::link();
    link.writable.store(false, std::sync::atomic::Ordering::SeqCst);
    link.add("a.ics", &ics_of("a", "Planning", 1_800_000_000));
    let (store, _dir) = store_with("readonly", &link);
    assert!(store.read_only.contains(ADDON_ID), "the permission is the add-on's `collections` answer");
    assert!(store.save_event(ADDON_ID, Event::default(), None, None).err().unwrap().contains("read-only"));
    // a batch that is no reset replaces the items it names and drops the ones it deletes; the others stay
    let item = |id: &str, uid: &str, summary: &str, v: u64| Item {
        id: id.into(),
        collection: COLLECTION.into(),
        family: Family::Icalendar,
        envelope: Envelope { version: Some(version_of(v)), ..Envelope::default() },
        body: None,
        attachments: vec![],
        payload: Some(Payload::Icalendar(ics_of(uid, summary, 1_800_000_000))),
    };
    let current: Vec<Event> = [item("a.ics", "a", "A", 1), item("b.ics", "b", "B", 1), item("c.ics", "c", "C", 1)].iter().flat_map(events_of).collect();
    assert_eq!(current.iter().map(|e| e.href.clone().unwrap()).collect::<Vec<_>>(), ["a.ics", "b.ics", "c.ics"]);
    let batch = Synced { reset: false, upserts: vec![item("b.ics", "b", "B changed", 2), item("d.ics", "d", "D", 1)], deletes: vec!["c.ics".into()], token: Some("9".into()) };
    let now = merged(&current, &batch);
    let mut summaries: Vec<(String, String)> = now.iter().map(|e| (e.href.clone().unwrap(), e.summary.clone())).collect();
    summaries.sort();
    assert_eq!(summaries, [("a.ics".to_string(), "A".to_string()), ("b.ics".to_string(), "B changed".to_string()), ("d.ics".to_string(), "D".to_string())]);
    assert_eq!(now.iter().find(|e| e.uid == "b").and_then(|e| e.etag.clone()), Some(version_of(2)));
    // an item with no iCalendar payload has no events
    let bare = Item { payload: None, ..item("x.ics", "x", "X", 1) };
    assert!(events_of(&bare).is_empty());
}

// spec: EXT-195, EXT-196, EXT-197
#[test]
fn ext_195_a_calendar_address_matches_the_add_ons_id_with_or_without_the_closing_slash() {
    assert!(same_calendar("https://dav.example/cal/work/", "https://dav.example/cal/work"));
    assert!(same_calendar(" https://dav.example/cal/work ", "https://dav.example/cal/work/"));
    assert!(!same_calendar("https://dav.example/cal/work/", "https://dav.example/cal/home/"));
}
