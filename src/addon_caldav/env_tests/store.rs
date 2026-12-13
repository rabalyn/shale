//! The calendar store against the real server of the local container environment, through the add-on (CALENV-002, EXT-195, EXT-198, #1023): the store
//! reaches Radicale the way the window does, over its backend seam (`AddonLink`), with the CalDAV add-on behind it, in process and as the real helper in the
//! sandbox. These are the cases that `calendar::env_tests` had for the store (the views of a loaded calendar, saving, moving and deleting, one date of a
//! repeat, the attendees, the stop of a sync, the dataflow diagrams of DEV-028) and that moved here with the removal of the host's CalDAV client (EXT-199);
//! the cases of the add-on's own protocol are in `super`. Ignored unless the stack is up, like the rest:
//!
//! ```text
//! tests/caldav-env/caldav-env.sh up
//! cargo build -p shale-addon-caldav
//! cargo test -- --ignored addon_caldav::env_tests --test-threads=1
//! ```

use super::*;
use crate::addon_caldav::rig::ACCOUNT;
use crate::busy::Cancel;
use crate::calendar::store::{AddonCall, AddonLink, CalendarAccount, CalendarSource, CalendarStore, Job, SourceKind, Synced, Unavailable, DEFAULT_SYNC_MINUTES, STOPPED};
use serde_json::Value;
use std::sync::{Arc, Mutex};

/// The add-on's rig, shared by the store's jobs and the test (which reads and seeds the server through it).
pub(super) type Shared = Arc<Mutex<Rig>>;

pub(super) fn with<R>(rig: &Shared, f: impl FnOnce(&mut Rig) -> R) -> R {
    f(&mut rig.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The store's way to the add-on of the rig (EXT-195): every call takes the rig for the time of one request.
struct RigLink(Shared);

struct RigCall(Shared);

impl AddonLink for RigLink {
    fn call(&self, addon: &str, account: &str) -> Result<Box<dyn AddonCall>, String> {
        assert_eq!((addon, account), (shale_addon_caldav::ID, ACCOUNT), "the store asks for the account of the calendar");
        Ok(Box::new(RigCall(Arc::clone(&self.0))))
    }

    fn accounts(&self) -> Vec<CalendarAccount> {
        vec![CalendarAccount { addon: shale_addon_caldav::ID.into(), addon_name: "CalDAV".into(), account: ACCOUNT.into(), name: ACCOUNT.into() }]
    }

    fn unavailable(&self, _addon: &str) -> Option<Unavailable> {
        None
    }
}

impl AddonCall for RigCall {
    fn sync(&mut self, collection: &str, token: Option<&str>, cancel: &Cancel) -> Result<Synced, String> {
        if cancel.is_cancelled() {
            return Err(STOPPED.into());
        }
        let synced = with(&self.0, |rig| {
            let from = rig.changes.len();
            rig.sync(collection, token, false).map_err(|e| e.message)?;
            let mut synced = Synced { cursor: token.map(str::to_string), ..Synced::default() };
            for c in rig.since(from) {
                if c.reset {
                    synced.reset = true;
                    synced.upserts.clear();
                    synced.deletes.clear();
                }
                synced.upserts.retain(|i| !c.upserts.iter().any(|u| u.id == i.id));
                synced.upserts.extend(c.upserts.clone());
                synced.deletes.extend(c.deletes.clone());
                if let Some(t) = &c.new_token {
                    synced.cursor = Some(t.clone());
                }
            }
            Ok::<Synced, String>(synced)
        })?;
        // a stop that came while the request ran drops its answer
        if cancel.is_cancelled() {
            return Err(STOPPED.into());
        }
        Ok(synced)
    }

    fn invoke(&mut self, action: &str, params: Value) -> Result<Value, String> {
        with(&self.0, |rig| rig.invoke(action, params)).map_err(|e| e.message)
    }
}

fn source(name: &str) -> CalendarSource {
    let kind = SourceKind::Addon { addon: shale_addon_caldav::ID.into(), account: ACCOUNT.into(), collection: cal(name) };
    CalendarSource { id: name.into(), name: name[..1].to_uppercase() + &name[1..], color: "#1971c2".into(), enabled: true, sync_minutes: DEFAULT_SYNC_MINUTES, kind }
}

/// A store with the three seeded calendars (not loaded yet) and the add-on of a rig behind it.
pub(super) fn store(tag: &str, mode: Mode) -> (test_dir::TestDir, CalendarStore, Shared) {
    let rig: Shared = Arc::new(Mutex::new(Rig::new(mode, tag, SERVER, USER, PASSWORD)));
    let dir = test_dir::TestDir::new(&format!("calenv-{tag}"));
    let mut store = CalendarStore::new(CALENDARS.iter().map(|n| source(n)).collect(), dir.to_path_buf());
    store.set_link(Arc::new(RigLink(Arc::clone(&rig))));
    (dir, store, rig)
}

/// Load every calendar of the store from the server and wait until it is done.
pub(super) fn load_store(store: &mut CalendarStore) {
    store.refresh_remote();
    crate::ui_test_support::poll_until("the calendars load", || {
        store.poll();
        !store.is_loading()
    });
}

/// A job that ended, the calendars it wrote to loaded again (as the window does).
pub(super) fn finish(store: &mut CalendarStore, job: &Job, ids: &[&str]) -> Result<String, String> {
    let r = crate::calendar::store::tests::wait(job);
    let ids: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
    store.after_write(&ids);
    load_store(store);
    r
}

/// A new one-hour event three days from now.
pub(super) fn event(tag: &str, summary: &str) -> Event {
    let start = (t::today() + 3) * 86_400 + 10 * 3600;
    Event { uid: unique_uid(tag), summary: summary.into(), start, end: start + 3600, ..Default::default() }
}

/// What the server holds of `uid` in a calendar: every part of it, with its address and version as the host reads them.
pub(super) fn find(rig: &Shared, name: &str, uid: &str) -> Vec<Event> {
    let items = with(rig, |r| with_uid(&load(r, name), uid));
    items.into_iter().flat_map(|i| events(&i).into_iter().map(move |e| Event { href: Some(i.id.clone()), etag: i.envelope.version.clone(), ..e })).collect()
}

pub(super) fn find_one(rig: &Shared, name: &str, uid: &str) -> Event {
    let mut v = find(rig, name, uid);
    assert_eq!(v.len(), 1, "{name} should hold exactly one part of {uid}: {v:?}");
    v.remove(0)
}

/// Seeds an event (or a series with its changed dates) on the server: its address and version.
pub(super) fn seed(rig: &Shared, name: &str, parts: &[Event]) -> (String, Option<String>) {
    done(with(rig, |r| create(r, name, &to_ics("", parts))))
}

// spec: CALENV-001, CALENV-002, DEV-028, EXT-195
fn the_store_shows_the_seeded_calendars_with_the_repeat_expanded(mode: Mode) {
    let _env = Env::start();
    let (_dir, mut store, _rig) = store("load", mode);
    let forest = crate::dataflow::record(|| {
        load_store(&mut store);
        let today = t::today();
        let occ = store.occurrences(today - 30, today + 60);
        let weekly: Vec<_> = occ.iter().filter(|o| store.event(o).unwrap().uid == "seed-weekly@shale.test").collect();
        assert_eq!(weekly.len(), 5, "6 weekly dates, one skipped, one of them changed but still there");
        assert_eq!(weekly.iter().filter(|o| store.event(o).unwrap().summary == "Weekly sync (moved)").count(), 1);
        assert!(store.status["work"].contains("events") && !store.read_only.contains("work"), "{:?}", store.status);
        // a calendar that did not change is not sent again: the next load carries the token and brings nothing
        let before = store.generation;
        store.refresh_source("work");
        crate::ui_test_support::poll_until("the load ends", || {
            store.poll();
            !store.is_loading()
        });
        assert!(store.status["work"].contains("synced") && store.occurrences(today - 30, today + 60).len() == occ.len());
        assert!(store.generation >= before);
    });
    crate::dataflow::verify_flow(&forest, "caldav_load", &crate::dataflow::doc("caldav-load.md"));
}
both!(the_store_shows_the_seeded_calendars_with_the_repeat_expanded);

// spec: CALENV-002, DEV-028, EXT-195
fn saving_and_deleting_through_the_store_write_with_the_version_that_was_read(mode: Mode) {
    let _env = Env::start();
    let (_dir, mut store, rig) = store("crud", mode);
    let forest = crate::dataflow::record(|| {
        load_store(&mut store);
        let mut e = event("crud", "Created by the test");
        e.description = "first".into();
        e.alarms = vec![crate::calendar::ics::Alarm::before_start(600)];
        let job = store.save_event("private", e.clone(), None, None).expect("job");
        assert!(finish(&mut store, &job, &["private"]).expect("create").starts_with("Saved to"));
        let on_server = find_one(&rig, "private", &e.uid);
        assert_eq!((on_server.summary.as_str(), on_server.description.as_str(), on_server.start, on_server.end), ("Created by the test", "first", e.start, e.end));
        assert_eq!(on_server.alarms.iter().map(|x| x.before).collect::<Vec<_>>(), [Some(600)]);
        // edit in place: the same UID, the same address, a new version
        let loaded = store.find("private", &e.uid).expect("loaded");
        assert_eq!((loaded.href.clone(), loaded.etag.clone()), (on_server.href.clone(), on_server.etag.clone()), "the store holds the address and the version the server has");
        let edited = Event { summary: "Edited by the test".into(), description: "second".into(), ..loaded.clone() };
        let job = store.save_event("private", edited, Some(("private".into(), loaded)), None).expect("job");
        finish(&mut store, &job, &["private"]).expect("edit");
        let after = find_one(&rig, "private", &e.uid);
        assert_eq!((after.summary.as_str(), after.description.as_str(), after.href.clone()), ("Edited by the test", "second", on_server.href.clone()));
        assert!(after.etag.is_some() && after.etag != on_server.etag, "{:?} {:?}", on_server.etag, after.etag);
        assert_eq!(after.alarms.len(), 1, "the reminder was kept");
        // delete with the current version; a copy is kept (CAL-017)
        let job = store.delete_event("private", store.find("private", &e.uid).unwrap(), None).expect("job");
        let said = finish(&mut store, &job, &["private"]).expect("delete");
        assert!(said.starts_with("Event deleted. A copy is kept in"), "{said}");
        assert!(find(&rig, "private", &e.uid).is_empty());
    });
    crate::dataflow::verify_flow(&forest, "caldav_put", &crate::dataflow::doc("caldav-edit.md"));
    crate::dataflow::verify_flow(&forest, "caldav_delete", &crate::dataflow::doc("caldav-edit.md"));
}
both!(saving_and_deleting_through_the_store_write_with_the_version_that_was_read);

// spec: CALENV-002, CAL-007, EXT-195
fn edits_and_removes_one_date_of_a_repeating_event_through_the_store(mode: Mode) {
    let _env = Env::start();
    let (_dir, mut store, rig) = store("dates", mode);
    let mut series = event("series", "Daily test");
    series.rrule = Some("FREQ=DAILY;COUNT=5".into());
    let (id, version) = seed(&rig, "work", std::slice::from_ref(&series));
    let master = find_one(&rig, "work", &series.uid);
    // change the third date only: stored as its own copy beside the series, in the same resource
    let third = master.start + 2 * 86_400;
    let mut changed = master.override_at(third + 1800, third + 1800 + 3600);
    changed.recurrence_id = Some(third);
    changed.summary = "Daily test (third, later)".into();
    let before = with(&rig, |r| text_of(&one(r, "work", &series.uid)));
    done(with(&rig, |r| change(r, "work", &id, &to_ics("", &[changed, master.clone()]), version.as_deref(), Some(&before))));
    let parts = find(&rig, "work", &series.uid);
    assert_eq!(parts.len(), 2, "{parts:?}");
    let own = parts.iter().find(|p| p.recurrence_id.is_some()).unwrap();
    assert_eq!((own.summary.as_str(), own.recurrence_id, own.start), ("Daily test (third, later)", Some(third), third + 1800));
    // remove the first date through the calendar store: the series gets an excluded date, the changed date stays
    load_store(&mut store);
    let ev = store.find("work", &series.uid).expect("the series is loaded");
    assert!(ev.recurrence_id.is_none());
    let job = store.delete_occurrence("work", &ev, ev.start, None).expect("job");
    let msg = finish(&mut store, &job, &["work"]).expect("remove one date");
    assert!(msg.contains("This date was removed"), "{msg}");
    let parts = find(&rig, "work", &series.uid);
    assert_eq!(parts.len(), 2, "{parts:?}");
    assert_eq!(parts.iter().find(|p| p.recurrence_id.is_none()).unwrap().exdates, [series.start]);
    assert!(parts.iter().any(|p| p.recurrence_id == Some(third)));
}
both!(edits_and_removes_one_date_of_a_repeating_event_through_the_store);

// spec: CALENV-002, CAL-003, DEV-028, EXT-195
fn moving_an_event_to_another_calendar_writes_first_removes_after_and_keeps_a_copy(mode: Mode) {
    let _env = Env::start();
    let (_dir, mut store, rig) = store("move", mode);
    let e = event("move", "Moving test");
    seed(&rig, "work", std::slice::from_ref(&e));
    let forest = crate::dataflow::record(|| {
        load_store(&mut store);
        let original = store.find("work", &e.uid).expect("loaded");
        // moved: written to the new calendar first, then removed from the old one; a copy is kept (CAL-017)
        let moved = Event { summary: "Moving test (moved)".into(), ..original.clone() };
        let job = store.save_event("moves", moved, Some(("work".into(), original)), None).expect("job");
        let msg = finish(&mut store, &job, &["work", "moves"]).expect("move");
        assert!(msg.starts_with("Moved to"), "{msg}");
        assert!(find(&rig, "work", &e.uid).is_empty(), "gone from the old calendar");
        assert_eq!(find_one(&rig, "moves", &e.uid).summary, "Moving test (moved)");
        assert!(store.find("moves", &e.uid).is_some() && store.find("work", &e.uid).is_none());
        let kept = std::fs::read_dir(store.trash_dir.join(crate::today::today_string())).expect("the trash copy").count();
        assert!(kept >= 1);
    });
    crate::dataflow::verify_flow(&forest, "caldav_move", &crate::dataflow::doc("caldav-edit.md"));
    // deleted through the store
    let job = store.delete_event("moves", store.find("moves", &e.uid).unwrap(), None).expect("job");
    assert!(finish(&mut store, &job, &["moves"]).expect("delete").starts_with("Event deleted"));
    assert!(find(&rig, "moves", &e.uid).is_empty());
}
both!(moving_an_event_to_another_calendar_writes_first_removes_after_and_keeps_a_copy);

// spec: CAL-044, CAL-045, CALENV-002
fn the_attendees_and_the_stamp_of_an_event_come_back_from_the_server(mode: Mode) {
    let _env = Env::start();
    let (_dir, mut store, rig) = store("meeting", mode);
    let mut e = event("meeting", "Meeting note test");
    e.attendees = vec!["Jane Doe <jane@example.com>".into(), "bob@example.com".into()];
    e.organizer = "Ada <ada@example.com>".into();
    seed(&rig, "private", std::slice::from_ref(&e));
    load_store(&mut store);
    let on_server = store.find("private", &e.uid).expect("loaded");
    let people = crate::calendar::meeting::attendees(&on_server);
    assert_eq!(people.iter().map(|p| p.address.as_str()).collect::<Vec<_>>(), ["jane@example.com", "bob@example.com"], "{people:?}");
    assert!(people.iter().all(|p| p.reply == crate::calendar::meeting::Reply::NoAnswer), "an invitation nobody answered");
    assert_eq!(crate::calendar::meeting::stamp(&on_server), "", "a new event has neither SEQUENCE nor LAST-MODIFIED: the stamp is empty");
    // a change is stamped with LAST-MODIFIED, and the server gives it back: that is what Update from event compares
    let moved = Event { location: "Room 2".into(), ..on_server.clone() };
    let job = store.save_event("private", moved, Some(("private".into(), on_server)), None).expect("job");
    finish(&mut store, &job, &["private"]).expect("edit");
    let stamp = crate::calendar::meeting::stamp(&store.find("private", &e.uid).expect("loaded again"));
    assert!(stamp.starts_with('/') && stamp.len() > 1, "the changed event's stamp is its LAST-MODIFIED: {stamp:?}");
    let job = store.delete_event("private", store.find("private", &e.uid).unwrap(), None).expect("job");
    finish(&mut store, &job, &["private"]).expect("delete");
}
both!(the_attendees_and_the_stamp_of_an_event_come_back_from_the_server);

/// The answer of a task of the busy list (a guard against a hang, DEV-130).
fn answer_of<T: Send + 'static>(job: &crate::busy::Job<Result<T, String>>) -> Result<T, String> {
    let mut answer = None;
    crate::ui_test_support::poll_until("the task answers", || match job.try_recv() {
        Ok(r) => {
            answer = Some(r.and_then(|r| r));
            true
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => false,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            answer = Some(Err("the task stopped".to_string()));
            true
        }
    });
    answer.unwrap_or_else(|| Err("no answer".to_string()))
}

// spec: CAL-010, JOB-034, EXT-199
fn the_settings_of_the_calendars_find_the_calendars_of_the_account_through_its_add_on(mode: Mode) {
    let _env = Env::start();
    let (_dir, store, _rig) = store("find", mode);
    assert_eq!(store.calendar_accounts().len(), 1);
    let job = store.find_calendars(crate::calendar::dialog::DISCOVER, shale_addon_caldav::ID, ACCOUNT, "Looking…".into()).expect("a link").expect("a task");
    let mut found = answer_of(&job).unwrap_or_else(|e| panic!("discovery: {e}. {HELP}"));
    found.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(found.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Moves", "Private", "Work"], "{found:?}");
    assert!(found.iter().all(|c| !c.read_only && c.collection.starts_with(SERVER)), "{found:?}");
    assert_eq!(found.iter().find(|c| c.name == "Work").unwrap().color.as_deref(), Some("#1971c2"));
}
both!(the_settings_of_the_calendars_find_the_calendars_of_the_account_through_its_add_on);

// spec: JOB-033, JOB-034, CALENV-002
fn a_sync_of_the_stack_is_a_task_and_a_stop_leaves_the_calendar_as_it_was_or_fully_loaded(mode: Mode) {
    let _env = Env::start();
    // a stop that is there before the first request: no request, the stop is the answer
    let (_dir, mut store, rig) = store("job033", mode);
    let stopped = Cancel::default();
    stopped.cancel();
    assert_eq!(RigCall(Arc::clone(&rig)).sync(&cal("work"), None, &stopped).unwrap_err(), STOPPED);
    // the same call with a live token loads and finds the seeded events
    let synced = RigCall(Arc::clone(&rig)).sync(&cal("work"), None, &Cancel::default()).expect("load");
    assert!(synced.reset && synced.upserts.iter().any(|i| events(i).iter().any(|e| e.uid.starts_with("seed-"))));
    // through the store: every calendar is a task of its own; Cancel for all of them lands on either side of a safe point, and either way a calendar is as it
    // was or fully loaded, the tasks are gone and the next sync completes
    let busy = store.busy.clone();
    store.refresh_remote();
    let tasks = busy.list();
    assert!(tasks.len() <= 3 && tasks.iter().all(|t| t.cancellable && t.label.starts_with("Syncing the calendar “")), "{tasks:?}");
    for t in &tasks {
        busy.cancel(t.id);
    }
    crate::ui_test_support::poll_until("the calendars stopped or finished", || {
        store.poll();
        !store.is_loading()
    });
    store.poll();
    assert!(busy.list().is_empty());
    for id in CALENDARS {
        let status = store.status.get(id).map(String::as_str).unwrap_or_default();
        match store.events.get(id) {
            None => assert_eq!(status, "sync stopped", "{id}"),
            Some(_) => assert!(status.contains("events"), "{id}: {status}"),
        }
    }
    for id in CALENDARS {
        store.sync_now(id);
    }
    load_store(&mut store);
    assert!(CALENDARS.iter().all(|id| store.status[*id].contains("events") && store.events.contains_key(*id)), "{:?}", store.status);
}
both!(a_sync_of_the_stack_is_a_task_and_a_stop_leaves_the_calendar_as_it_was_or_fully_loaded);

// Radicale itself only redirects on its own host (`/.well-known/caldav`), so the other host is a tiny local server that answers every request with a redirect
// to the real Radicale: `127.0.0.1:<port>` is the account's server, `localhost:15232` the host it is sent on to.
// spec: SEC-066, CALENV-002
fn a_redirect_to_another_host_asks_first_and_then_goes_on_without_the_login(mode: Mode) {
    let _env = Env::start();
    let (base, helper) = crate::http_curl::tests::mock_http_with(2, |_, _, _, _| (302, format!("Location: {SERVER}{USER}/work/\r\n"), String::new()));
    let key = crate::http_curl::Origin::parse(&base).unwrap().label();
    let mut rig = Rig::new(mode, "redirect", &format!("{base}/"), USER, PASSWORD);
    // no answer yet: the request (a PROPFIND with a body) stops at the redirect, names the new host, and asks; a request with a body is
    // never sent on to another host, so the question has no standing "allow redirects" (the old test used a GET)
    let err = rig.collections().unwrap_err().message;
    assert!(err.contains("localhost:15232"), "{err}");
    let q = crate::connector_hosts::pending().expect("the question is posted");
    assert_eq!((q.key.as_str(), q.to.host.as_str(), q.to.port, q.with_body), (key.as_str(), "localhost", 15232, true));
    // even with the host allowed for redirects the data of the request does not go there: it asks again, and the login never reaches
    // Radicale (a 401 from it would be REFUSED)
    crate::connector_hosts::allow_redirects(&key, &q.to).unwrap();
    let again = rig.collections().unwrap_err().message;
    assert!(again.contains("localhost:15232") && again != REFUSED, "{again}");
    crate::connector_hosts::forget(&key).unwrap();
    crate::connector_hosts::resolve_all();
    helper.join().unwrap();
}
both!(a_redirect_to_another_host_asks_first_and_then_goes_on_without_the_login);
