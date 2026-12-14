//! The calendar store over its backends (EXT-195): the store saves, deletes and moves through a pretend add-on with the same results as through a local file;
//! a `conflict`, an `unsure` and a `refused` answer give the words of the dialog (CAL-004, CAL-016, CAL-020); a calendar whose add-on is not there says so and loses
//! nothing (EXT-187). The pretend add-on is `fake.rs`; the real one is the crate of lane C2 (EXT-197), which the host tests through the extension host (`app/calendar_addon_tests.rs`).

use super::fake::{self, version_of, FakeLink, COLLECTION};
use super::{events_of, merged, same_calendar, words, CalendarAccount, Synced, Unavailable, CHANGED_MEANWHILE, ID_TAKEN, MAY_BE_SAVED, NOT_THERE};
use crate::calendar::ics::{self, Event};
use crate::calendar::store::tests::wait;
use crate::calendar::store::{file_of, CalendarSource, CalendarStore, SourceKind, CAL_SYNC, DEFAULT_SYNC_MINUTES};
use serde_json::json;
use shale_source_protocol::{ConflictKind, Envelope, Family, Item, Payload, WriteResult};
use std::sync::Arc;
use std::time::{Duration, Instant};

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

// spec: EXT-195, EXT-192, CAL-001, CAL-004, JOB-001, CAL-002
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
    let (store, _dir) = store_with("conflict", &link);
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
    let batch = Synced { reset: false, upserts: vec![item("b.ics", "b", "B changed", 2), item("d.ics", "d", "D", 1)], deletes: vec!["c.ics".into()], cursor: Some("9".into()) };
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

/// An add-on calendar with an id of its own, of the account `acct` (the pretend server answers for it).
fn source_of(id: &str, account: &str) -> CalendarSource {
    CalendarSource { id: id.into(), name: id.to_uppercase(), kind: SourceKind::Addon { addon: "caldav".into(), account: account.into(), collection: COLLECTION.into() }, ..addon_source() }
}

/// Polls until `done` (a guard against a hang, not a speed limit, DEV-130).
fn until(what: &str, done: impl FnMut() -> bool) {
    crate::ui_test_support::poll_until(what, done);
}

// spec: CAL-002
#[test]
fn cal_002_each_calendar_has_its_own_sync_timer() {
    let mut a = source_of("a", "acct");
    a.sync_minutes = 5;
    let mut b = source_of("b", "acct");
    b.sync_minutes = 30;
    let mut off = source_of("off", "acct");
    off.sync_minutes = 0;
    let dir = test_dir::TestDir::new("cal-backend-timers");
    let mut store = CalendarStore::new(vec![a, b, off], dir.to_path_buf());
    let now = Instant::now();
    assert_eq!(store.due_sources(now).len(), 3, "never loaded: all are due");
    for id in ["a", "b", "off"] {
        store.last_sync.insert(id.into(), now);
    }
    assert!(store.due_sources(now + Duration::from_secs(4 * 60)).is_empty());
    assert_eq!(store.due_sources(now + Duration::from_secs(6 * 60)), vec!["a".to_string()], "only the 5-minute calendar");
    assert_eq!(store.due_sources(now + Duration::from_secs(31 * 60)), vec!["a".to_string(), "b".to_string()], "0 = no automatic sync");
    // old settings files without the field get the default
    let s: CalendarSource = serde_json::from_str(r##"{"id":"x","name":"X","color":"#fff","enabled":true,"type":"caldav","url":"u","username":"","password":""}"##).unwrap();
    assert_eq!(s.sync_minutes, 15);
}

// spec: CAL-002
#[test]
fn cal_002_a_change_during_a_sync_loads_again_and_a_change_of_colour_does_not() {
    let link = fake::link();
    link.hold();
    let dir = test_dir::TestDir::new("cal-backend-again");
    let mut store = CalendarStore::new(vec![], dir.to_path_buf());
    store.set_link(link.clone());
    store.set_sources(vec![source_of("a", "acct")]);
    until("the first load is in the add-on", || link.entered() == 1);
    // saved while the first load is still running: one more load follows it, not one beside it
    store.after_write(&["a".to_string()]);
    assert_eq!(link.entered(), 1, "no second load starts while the first runs");
    link.release();
    until("both loads ended", || {
        store.poll();
        !store.is_loading() && link.syncs() == 2
    });
    // changing only the colour does not load it again
    let mut s = store.sources.clone();
    s[0].color = "#000000".into();
    store.set_sources(s);
    assert!(!store.is_loading());
    assert_eq!(link.syncs(), 2);
}

// spec: CAL-002, CAL-022
#[test]
fn cal_002_a_calendar_that_did_not_change_is_not_sent_again_and_sync_now_loads_everything() {
    let link = fake::link();
    link.add("a.ics", &ics_of("a", "Planning", 1_800_000_000));
    let (mut store, _dir) = store_with("tokens", &link);
    // (the store holds a local calendar and the add-on's: the local one makes no call)
    let tokens = || link.log().into_iter().filter(|l| l.starts_with("sync ")).map(|l| l.contains("token=None")).collect::<Vec<_>>();
    assert_eq!(tokens(), [true], "the first load asks from the start");
    store.refresh_source(ADDON_ID);
    settle(&mut store);
    assert_eq!(tokens(), [true, false], "the next load carries the token the add-on gave");
    assert_eq!(titles(&store, ADDON_ID), ["Planning"]);
    store.sync_now(ADDON_ID);
    settle(&mut store);
    assert_eq!(tokens(), [true, false, true], "Sync now forgets the token and loads everything");
    // the read-only state is taken from the add-on's list of the account's calendars, also when it changes
    link.writable.store(false, std::sync::atomic::Ordering::SeqCst);
    link.change("a.ics", &ics_of("a", "Planning (changed)", 1_800_000_000));
    store.refresh_source(ADDON_ID);
    settle(&mut store);
    assert_eq!(titles(&store, ADDON_ID), ["Planning (changed)"]);
    assert!(store.read_only.contains(ADDON_ID) && store.status[ADDON_ID].contains("read-only"), "{:?}", store.status);
    link.writable.store(true, std::sync::atomic::Ordering::SeqCst);
    link.change("a.ics", &ics_of("a", "Planning (again)", 1_800_000_000));
    store.refresh_source(ADDON_ID);
    settle(&mut store);
    assert!(!store.read_only.contains(ADDON_ID) && !store.status[ADDON_ID].contains("read-only"), "{:?}", store.status);
}

// spec: CAL-032, CAL-002
#[test]
fn cal_032_a_calendar_whose_account_changed_is_loaded_again_from_the_start() {
    let link = fake::link();
    link.add("a.ics", &ics_of("a", "Planning", 1_800_000_000));
    let dir = test_dir::TestDir::new("cal-backend-account");
    let mut store = CalendarStore::new(vec![], dir.to_path_buf());
    store.set_link(link.clone());
    let src = source_of("w", "acct");
    store.set_sources(vec![src.clone()]);
    settle(&mut store);
    assert_eq!(link.syncs(), 1);
    // the same list again (Done without a change): the calendar is not loaded again
    store.set_sources(vec![src.clone()]);
    settle(&mut store);
    assert_eq!(link.syncs(), 1);
    // it is the calendar of another account now: loaded again, and the old token is forgotten
    store.set_sources(vec![source_of("w", "acct2")]);
    settle(&mut store);
    assert_eq!(link.syncs(), 2);
    assert!(link.log().iter().rev().find(|l| l.starts_with("sync")).is_some_and(|l| l.starts_with("sync token=None")), "{:?}", link.log());
}

// spec: CAL-004
#[test]
fn cal_004_a_write_keeps_the_new_version_of_the_event() {
    let link = fake::link();
    link.add("a.ics", &ics_of("a", "Planning", 1_800_000_000));
    let (mut store, _dir) = store_with("version", &link);
    let loaded = store.events[ADDON_ID][0].clone();
    wait(&store.save_event(ADDON_ID, loaded.clone(), Some((ADDON_ID.into(), loaded)), None).unwrap()).unwrap();
    assert!(store.apply_fixes(), "the add-on told the event's new version");
    assert_eq!(store.events[ADDON_ID][0].etag.as_deref(), Some(version_of(2).as_str()));
}

// spec: CAL-012, CAL-007, CAL-004
#[test]
fn cal_012_a_save_through_an_add_on_sends_back_everything_that_was_read() {
    if !crate::time::zone_known("Europe/Berlin") {
        return; // no zoneinfo on this system
    }
    let link = fake::link();
    link.add("rich-1.ics", ics::tests::RICH);
    let (mut store, _dir) = store_with("lossless", &link);
    let series = |store: &CalendarStore| store.events[ADDON_ID].iter().find(|e| e.rrule.is_some()).unwrap().clone();
    let reload = |store: &mut CalendarStore| {
        store.after_write(&[ADDON_ID.to_string()]);
        settle(store);
    };
    let keeps = |text: &str| {
        for keep in [
            "BEGIN:VTIMEZONE",
            "X-LIC-LOCATION:Europe/Berlin",
            "RRULE:FREQ=WEEKLY;BYDAY=MO,WE;WKST=MO",
            "RDATE;TZID=Europe/Berlin:20260110T090000",
            "ATTENDEE;CN=Bob;PARTSTAT=ACCEPTED;ROLE=REQ-PARTICIPANT:mailto:bob@example.com",
            "ACTION:EMAIL",
            "TRIGGER;VALUE=DATE-TIME:20260105T080000Z",
            "X-APPLE-TRAVEL-ADVISORY-BEHAVIOR:AUTOMATIC",
            "CLASS:PRIVATE",
            "STATUS:TENTATIVE",
            "TRANSP:TRANSPARENT",
            "CATEGORIES:Work,Team",
        ] {
            assert!(text.replace("\r\n ", "").contains(keep), "{keep} in {text}");
        }
    };
    // the title of the series changes
    let evs = series(&store);
    let edited = Event { summary: "Daily".into(), ..evs.clone() };
    wait(&store.save_event(ADDON_ID, edited, Some((ADDON_ID.into(), evs)), None).unwrap()).unwrap();
    let first = link.text("rich-1.ics").unwrap();
    keeps(&first);
    assert!(first.contains("SUMMARY:Daily\r\n") && !first.contains("SUMMARY;LANGUAGE=de:Standup"), "{first}");
    assert!(first.contains("RECURRENCE-ID;TZID=Europe/Berlin:20260112T090000") && first.contains("SUMMARY:Standup (late)"), "the changed date came along: {first}");
    reload(&mut store);
    // one date of the series is changed on its own
    let evs = series(&store);
    let day = |d: u32, h: i64| evs.at_wall(crate::time::days_from_civil(2026, 1, d), h * 3600);
    let one = Event { summary: "Standup, long".into(), ..evs.override_at(day(21, 9), day(21, 11)) };
    wait(&store.save_event(ADDON_ID, one.clone(), Some((ADDON_ID.into(), one)), None).unwrap()).unwrap();
    let second = link.text("rich-1.ics").unwrap().replace("\r\n ", "");
    keeps(&second);
    assert!(second.contains("RECURRENCE-ID;TZID=Europe/Berlin:20260121T090000") && second.contains("DTEND;TZID=Europe/Berlin:20260121T110000") && second.contains("SUMMARY:Standup\\, long"), "{second}");
    assert_eq!(second.matches("BEGIN:VEVENT").count(), 3, "the series, the date changed before and the new one");
    reload(&mut store);
    // and one date is removed
    let evs = series(&store);
    wait(&store.delete_occurrence(ADDON_ID, &evs, evs.at_wall(crate::time::days_from_civil(2026, 1, 26), 9 * 3600), None).unwrap()).unwrap();
    let third = link.text("rich-1.ics").unwrap();
    keeps(&third);
    assert!(third.contains("EXDATE;TZID=Europe/Berlin:20260126T090000\r\n") && third.contains("EXDATE;TZID=Europe/Berlin:20260107T090000\r\n"), "{third}");
    reload(&mut store);
    // a series that moves an hour takes its changed dates along
    let evs = series(&store);
    let later = Event { start: evs.start + 3600, end: evs.end + 3600, ..evs.clone() };
    wait(&store.save_event(ADDON_ID, later, Some((ADDON_ID.into(), evs)), None).unwrap()).unwrap();
    let last = link.text("rich-1.ics").unwrap();
    assert!(last.contains("DTSTART;TZID=Europe/Berlin:20260105T100000\r\n") && last.contains("RECURRENCE-ID;TZID=Europe/Berlin:20260112T100000\r\n"), "{last}");
}

// spec: CAL-022
#[test]
fn cal_022_a_refresh_that_fails_shows_the_reason_and_keeps_what_was_loaded() {
    let link = fake::link();
    link.add("a.ics", &ics_of("a", "Before", 1_800_000_000));
    let (mut store, _dir) = store_with("failing", &link);
    assert_eq!(titles(&store, ADDON_ID), ["Before"]);
    assert!(store.status[ADDON_ID].contains("1 events") && store.status[ADDON_ID].contains("synced"), "{:?}", store.status);
    let g = store.generation;
    for why in ["the server refused the user name or password", "the server answered with status 503", "the answer could not be read"] {
        *link.fail_sync.lock().unwrap() = Some(why.to_string());
        store.sync_now(ADDON_ID);
        settle(&mut store);
        assert_eq!(store.status[ADDON_ID], why);
        assert_eq!(titles(&store, ADDON_ID), ["Before"], "{why}: the calendar keeps its events");
    }
    assert!(store.generation >= g);
    // and when the server is back, the next load shows the news
    *link.fail_sync.lock().unwrap() = None;
    link.change("a.ics", &ics_of("a", "After", 1_800_000_000));
    store.sync_now(ADDON_ID);
    settle(&mut store);
    assert_eq!(titles(&store, ADDON_ID), ["After"]);
    assert!(store.status[ADDON_ID].contains("synced"));
}

// spec: CAL-022
#[test]
fn cal_022_a_server_that_cannot_be_reached_is_shown_and_tried_again_on_the_next_timer() {
    let link = fake::link();
    *link.fail_sync.lock().unwrap() = Some("could not connect to the server".into());
    let dir = test_dir::TestDir::new("cal-backend-down");
    let mut store = CalendarStore::new(vec![], dir.to_path_buf());
    store.set_link(link.clone());
    store.set_sources(vec![source_of("w", "acct")]);
    assert!(store.is_loading());
    settle(&mut store);
    assert_eq!(store.status["w"], "could not connect to the server");
    assert!(store.events.get("w").is_none_or(|v| v.is_empty()));
    // not due before the interval, due after it
    assert!(store.due_sources(Instant::now()).is_empty());
    assert_eq!(store.due_sources(Instant::now() + Duration::from_secs(16 * 60)), vec!["w".to_string()]);
}

// spec: JOB-033
#[test]
fn job_033_each_calendar_syncs_as_its_own_task_that_cancel_stops_before_the_events_are_taken_in_and_the_next_run_completes() {
    let link = fake::link();
    // both calendars are held in the add-on, so both tasks certainly run when the list is read
    link.hold();
    let dir = test_dir::TestDir::new("cal-backend-job033");
    let mut store = CalendarStore::new(vec![], dir.to_path_buf());
    store.set_link(link.clone());
    let busy = store.busy.clone();
    store.set_sources(vec![source_of("a", "acct"), source_of("b", "acct")]);
    until("both loads are in the add-on", || link.entered() == 2);
    // both run as tasks of their own, listed at once, with the calendar's name
    let mut labels: Vec<String> = busy.list().into_iter().map(|t| t.label).collect();
    labels.sort();
    assert_eq!(labels, ["Syncing the calendar “A”…", "Syncing the calendar “B”…"]);
    // a second start of the same calendar is refused, and the task is not made twice
    assert!(busy.begin(CAL_SYNC.with("a"), "again").is_none());
    store.refresh_source("a");
    assert_eq!(busy.list().len(), 2);
    // Cancel of one stops only that calendar
    let a = busy.info(&CAL_SYNC.with("a")).unwrap();
    assert!(a.cancellable && busy.cancel(a.id));
    assert!(busy.info(&CAL_SYNC.with("a")).is_some_and(|t| t.cancelling) && !busy.info(&CAL_SYNC.with("b")).is_some_and(|t| t.cancelling));
    link.release();
    idle(&mut store);
    assert!(busy.list().is_empty(), "every task has ended");
    assert_eq!(store.status.get("a").map(String::as_str), Some("sync stopped"));
    assert!(!store.events.contains_key("a"), "a stopped load takes nothing in: the calendar is as it was");
    assert!(store.status["b"].contains("0 events"), "{:?}", store.status);
    // the next run of the stopped calendar completes
    store.sync_now("a");
    idle(&mut store);
    assert!(store.status["a"].contains("0 events") && store.events.contains_key("a"), "{:?}", store.status);
}

/// Polls until the store's loads have ended, and then once more (a guard against a hang, DEV-130).
fn idle(store: &mut CalendarStore) {
    until("the loads end", || {
        store.poll();
        !store.is_loading()
    });
    store.poll();
}

// spec: JOB-033
#[test]
fn job_033_the_timer_starts_a_quiet_sync_that_the_indicator_lists_only_after_two_seconds() {
    let link = fake::link();
    link.hold();
    let dir = test_dir::TestDir::new("cal-backend-job033-quiet");
    let mut store = CalendarStore::new(vec![source_of("a", "acct")], dir.to_path_buf());
    store.set_link(link.clone());
    let busy = store.busy.clone();
    // a calendar that was never loaded is due: `poll` starts it, as the timer does
    store.poll();
    until("the load is in the add-on", || link.entered() == 1);
    assert!(busy.info(&CAL_SYNC.with("a")).is_some(), "it runs, the views and the second-start check see it");
    assert!(busy.list().is_empty(), "but the indicator does not list it yet");
    assert_eq!(busy.list_at(Instant::now() + crate::busy::LISTED_AFTER).len(), 1, "after two seconds it does");
    link.release();
    idle(&mut store);
    assert!(busy.list().is_empty() && store.status["a"].contains("0 events"), "{:?}", store.status);
}

// spec: EXT-196, EXT-187, EXT-199
#[test]
fn ext_196_a_calendar_of_the_old_settings_waits_for_the_add_on_and_says_so_and_nothing_is_asked_of_a_server() {
    let old = CalendarSource {
        id: "old".into(),
        name: "Old".into(),
        color: "#112233".into(),
        enabled: true,
        sync_minutes: 5,
        kind: SourceKind::Caldav { url: "https://dav.example.com/cal/".into(), username: "ada".into(), password: "pw".into() },
    };
    let dir = test_dir::TestDir::new("cal-backend-old");
    let mut store = CalendarStore::new(vec![], dir.to_path_buf());
    // no way to the add-ons yet: the note says what it waits for, with no button
    store.set_sources(vec![old.clone()]);
    let note = store.unavailable("old").expect("a note");
    assert_eq!((note.addon.as_str(), note.button.as_str()), ("caldav", ""));
    assert_eq!(store.status["old"], note.note, "the calendar's line says it too");
    assert!(!store.is_loading(), "nothing runs");
    assert_eq!(store.save_event("old", Event::default(), None, None).err().unwrap(), note.note);
    assert_eq!(store.sources, vec![old.clone()], "the calendar stays in the list as it was");
    // the add-on is installed and on: the move runs at the next start, and the calendar says so
    let link = fake::link();
    store.set_link(link.clone());
    assert_eq!(store.unavailable("old").unwrap().note, note.note);
    // the add-on is off or not installed: its own note and its button (EXT-187)
    *link.down.lock().unwrap() = Some(Unavailable { note: "CalDAV is not installed.".into(), addon: "caldav".into(), button: "Install CalDAV".into() });
    assert_eq!(store.unavailable("old"), Some(Unavailable { note: "CalDAV is not installed.".into(), addon: "caldav".into(), button: "Install CalDAV".into() }));
    assert!(link.log().is_empty(), "no call was made");
}

/// The answer of a task of the busy list (a guard against a hang, DEV-130).
fn answer_of<T: Send + 'static>(job: &crate::busy::Job<Result<T, String>>) -> Result<T, String> {
    let mut answer = None;
    until("the task answers", || match job.try_recv() {
        Ok(r) => {
            answer = Some(r);
            true
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => false,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            answer = Some(Err("the task stopped".to_string()));
            true
        }
    });
    answer.unwrap_or_else(|| Err("no answer".to_string())).and_then(|r| r)
}

// spec: EXT-199
#[test]
fn ext_199_the_calendars_an_account_offers_are_asked_of_its_add_on_as_a_task() {
    let link = fake::link();
    *link.accounts.lock().unwrap() = vec![CalendarAccount { addon: "caldav".into(), addon_name: "CalDAV".into(), account: "acct".into(), name: "Work".into() }];
    let dir = test_dir::TestDir::new("cal-backend-offer");
    let mut store = CalendarStore::new(vec![], dir.to_path_buf());
    let key = crate::busy::Key::new("calendar-offer-test");
    // no way to the add-ons: said in words
    assert!(store.find_calendars(key.clone(), "caldav", "acct", "Looking…".into()).err().unwrap().contains("not available"));
    assert!(store.calendar_accounts().is_empty());
    store.set_link(link.clone());
    assert_eq!(store.calendar_accounts().len(), 1);
    let job = store.find_calendars(key.clone(), "caldav", "acct", "Looking…".into()).unwrap().expect("the task started");
    let offered = answer_of(&job).unwrap();
    assert_eq!(offered, vec![super::Offered { collection: COLLECTION.into(), name: "Work".into(), color: Some("#336699".into()), read_only: false }]);
    assert!(link.log().iter().any(|l| l == "collections"));
    // a read-only calendar is told so
    link.writable.store(false, std::sync::atomic::Ordering::SeqCst);
    let job = store.find_calendars(key.clone(), "caldav", "acct", "Looking…".into()).unwrap().unwrap();
    assert!(answer_of(&job).unwrap()[0].read_only);
    // the add-on is off: no task starts
    *link.down.lock().unwrap() = Some(Unavailable { note: "CalDAV is switched off.".into(), addon: "caldav".into(), button: "Enable".into() });
    assert_eq!(store.find_calendars(key, "caldav", "acct", "Looking…".into()).err().unwrap(), "CalDAV is switched off.");
}

// spec: CAL-049, EXT-195
#[test]
fn cal_049_the_attendees_of_a_saved_event_go_to_the_add_on_as_attendee_lines_with_no_answer() {
    let link = fake::link();
    let (store, _dir) = store_with("attendees", &link);
    let invite = Event { uid: "invite".into(), summary: "Invite".into(), start: 1_800_000_000, end: 1_800_003_600, attendees: vec!["Jane Roe <jane@example.org>".into()], ..Default::default() };
    wait(&store.save_event(ADDON_ID, invite, None, None).unwrap()).unwrap();
    let text = link.text("new-1.ics").expect("the add-on got the event");
    assert!(text.lines().any(|l| l == "ATTENDEE;CN=Jane Roe;PARTSTAT=NEEDS-ACTION:mailto:jane@example.org"), "{text}");
}
