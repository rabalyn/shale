//! The CalDAV add-on against the real server of the local container environment (`tests/caldav-env/`, CALENV-001, CALENV-002, EXT-198,
//! DEV-005, DEV-011, #1023): Radicale behind TLS with a seeded user and calendars. Every case runs twice, each time through the host's own
//! connection service (the grant of the server, the login added there, the redirects and the retries of EXT-084) against the same seeded
//! stack: first **in process** over the in-process transport, then, on Linux, through the **real helper `shale-source-caldav` as a child
//! process in the sandbox** (Landlock and seccomp, the launch path of the app: `ProcessLauncher`), which has no network at all. The tests are
//! ignored unless asked for, because they need the containers:
//!
//! ```text
//! tests/caldav-env/caldav-env.sh up
//! cargo build -p shale-addon-caldav        # the helper and its manifest (`.forgejo/scripts/env-tests.sh` does it for the suite)
//! cargo test -- --ignored addon_caldav::env_tests --test-threads=1
//! ```
//!
//! Trust: the server's certificate is made by `setup-certs.sh`; here it is trusted as an extra authority by test code only
//! (`http_curl::TEST_CA`, handed to curl as `--cacert`). The production client has no such switch (CALENV-002).
//!
//! The cases of the calendar store over the add-on are in `store` and `drag` (below). The tests share one server, so they take turns (`TURN`). Every event they make has a unique UID starting with `caldav-env-`; each test
//! removes what it made, and the next test first removes what a failed earlier run left. The seeded events are only read.

use super::rig::{Mode, Rig};
use crate::http_curl::TEST_CA;
use crate::time as t;
use shale_ical::{parse_ics, to_ics, Event};
use shale_source_protocol::{ConflictKind, DeleteParams, Item, Payload, PutParams, WriteResult};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

const SERVER: &str = "https://localhost:15232/";
const USER: &str = "shale";
const PASSWORD: &str = "shale-test-pw";
const SCRATCH_PREFIX: &str = "caldav-env-";
const CALENDARS: [&str; 3] = ["work", "private", "moves"];
const HELP: &str = "Start the environment first: tests/caldav-env/caldav-env.sh up";
const REFUSED: &str = "the server refused the user name or password";

static TURN: Mutex<()> = Mutex::new(());

fn cal(name: &str) -> String {
    format!("{SERVER}{USER}/{name}/")
}

fn ca_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("caldav-env").join("certs").join("ca.crt")
}

/// The events of an item, as the host reads its payload.
fn events(item: &Item) -> Vec<Event> {
    match &item.payload {
        Some(Payload::Icalendar(text)) => parse_ics(text),
        other => panic!("an item of a calendar carries iCalendar text: {other:?}"),
    }
}

fn text_of(item: &Item) -> String {
    match &item.payload {
        Some(Payload::Icalendar(text)) => text.clone(),
        other => panic!("an item of a calendar carries iCalendar text: {other:?}"),
    }
}

/// Everything in a calendar, whatever its date: a reload by hand loads the whole window.
fn load(rig: &mut Rig, name: &str) -> Vec<Item> {
    let from = rig.changes.len();
    rig.sync(&cal(name), None, true).unwrap_or_else(|e| panic!("could not load {name}: {e:?}. {HELP}"));
    assert!(rig.since(from)[0].reset, "a reload drops what the host held");
    rig.items_since(from)
}

fn with_uid(items: &[Item], uid: &str) -> Vec<Item> {
    items.iter().filter(|i| events(i).iter().any(|e| e.uid == uid)).cloned().collect()
}

fn one(rig: &mut Rig, name: &str, uid: &str) -> Item {
    let mut found = with_uid(&load(rig, name), uid);
    assert_eq!(found.len(), 1, "{name} should hold exactly one resource of {uid}");
    found.remove(0)
}

fn unique_uid(tag: &str) -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    format!("{SCRATCH_PREFIX}{tag}-{}-{nanos}@shale.test", COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

/// The text of a new one-hour event three days from now, as the host serialises it.
fn new_event(uid: &str, summary: &str) -> String {
    let start = (t::today() + 3) * 86_400 + 10 * 3600;
    to_ics("", &[Event { uid: uid.into(), summary: summary.into(), start, end: start + 3600, ..Default::default() }])
}

fn create(rig: &mut Rig, name: &str, text: &str) -> WriteResult {
    rig.put(&PutParams { collection: cal(name), id: None, payload: Payload::Icalendar(text.into()), expected_version: None, before: None }).expect("the add-on answers")
}

fn change(rig: &mut Rig, name: &str, id: &str, text: &str, version: Option<&str>, before: Option<&str>) -> WriteResult {
    rig.put(&PutParams { collection: cal(name), id: Some(id.into()), payload: Payload::Icalendar(text.into()), expected_version: version.map(str::to_string), before: before.map(str::to_string) }).expect("the add-on answers")
}

fn remove(rig: &mut Rig, name: &str, id: &str, version: Option<&str>, before: Option<&str>) -> WriteResult {
    rig.delete(&DeleteParams { collection: cal(name), id: id.into(), expected_version: version.map(str::to_string), before: before.map(str::to_string) }).expect("the add-on answers")
}

fn done(r: WriteResult) -> (String, Option<String>) {
    match r {
        WriteResult::Done { id, version } => (id, version),
        other => panic!("the write should be done: {other:?}"),
    }
}

/// Removes the events a test made (`caldav-env-…`), in process; `strict`: a server that does not answer is a failure that names the stack.
fn remove_scratch(strict: bool) {
    let mut rig = Rig::new(Mode::InProcess, "scratch", SERVER, USER, PASSWORD);
    for name in CALENDARS {
        let from = rig.changes.len();
        match rig.sync(&cal(name), None, true) {
            Ok(_) => {}
            Err(e) if strict => panic!("could not load {name}: {e:?}. {HELP}"),
            Err(_) => continue,
        }
        for item in rig.items_since(from) {
            if events(&item).iter().any(|e| e.uid.starts_with(SCRATCH_PREFIX)) {
                let _ = rig.delete(&DeleteParams { collection: cal(name), id: item.id.clone(), expected_version: item.envelope.version.clone(), before: Some(text_of(&item)) });
            }
        }
    }
}

/// One test at a time; trusts the test CA; removes what an earlier run left, and what this test made when it ends (also when it fails).
struct Env {
    _turn: MutexGuard<'static, ()>,
}

impl Env {
    fn start() -> Env {
        crate::env_lock::hold(); // the machine-wide lock of the podman stacks (DEV-034)
        let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let ca = ca_path();
        assert!(ca.exists(), "no {}. {HELP}", ca.display());
        *TEST_CA.lock().unwrap() = Some(ca);
        remove_scratch(true);
        Env { _turn: turn }
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        *TEST_CA.lock().unwrap() = Some(ca_path());
        remove_scratch(false);
        *TEST_CA.lock().unwrap() = None;
    }
}

/// Makes the tests of a case: `<name>::in_process` and, on Linux, `<name>::in_the_sandbox`. The name carries the spec row.
macro_rules! both {
    ($name:ident) => {
        mod $name {
            use super::*;

            // spec: CALENV-002, EXT-198
            #[test]
            #[ignore = "needs the containers: tests/caldav-env/caldav-env.sh up"]
            fn in_process() {
                crate::env_lock::hold(); // the machine-wide lock of the podman stacks (DEV-034)
                super::$name(Mode::InProcess);
            }

            // spec: CALENV-002, EXT-107, EXT-198
            #[cfg(target_os = "linux")]
            #[test]
            #[ignore = "needs the containers: tests/caldav-env/caldav-env.sh up and cargo build -p shale-addon-caldav"]
            fn in_the_sandbox() {
                crate::env_lock::hold(); // the machine-wide lock of the podman stacks (DEV-034)
                super::$name(Mode::Sandbox);
            }
        }
    };
}

// the calendar store over the add-on (the views, saving, moving, the drag and the undo, the stop of a sync): the cases of `calendar::env_tests` that moved here
// with the removal of the host's CalDAV client (EXT-199)
mod drag;
mod store;

// spec: CALENV-001, CALENV-002, EXT-198
fn discovers_and_loads_the_seeded_calendars(mode: Mode) {
    let _env = Env::start();
    let mut rig = Rig::new(mode, "discover", SERVER, USER, PASSWORD);
    // discovery from the bare server address (it goes through /.well-known/caldav and its redirect)
    let mut found = rig.collections().unwrap_or_else(|e| panic!("discovery: {e:?}. {HELP}"));
    found.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(found.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Moves", "Private", "Work"], "{found:?}");
    assert!(found.iter().all(|c| c.caps.write && c.url.as_deref().is_some_and(|u| u.starts_with(SERVER))), "{found:?}");
    assert_eq!(found.iter().find(|c| c.name == "Work").unwrap().color.as_deref(), Some("#1971c2"));
    assert_eq!(rig.check().unwrap()[0], "The server offers 3 calendars.");

    let work = load(&mut rig, "work");
    let all: Vec<(Item, Event)> = work.iter().flat_map(|i| events(i).into_iter().map(move |e| (i.clone(), e))).collect();
    let seed = |uid: &str| -> Vec<&(Item, Event)> { all.iter().filter(|(_, e)| e.uid == format!("seed-{uid}@shale.test")).collect() };
    assert_eq!(all.iter().filter(|(_, e)| e.uid.starts_with("seed-")).map(|(_, e)| e.uid.as_str()).collect::<std::collections::BTreeSet<_>>().len(), 6, "{:?}", all.iter().map(|(_, e)| &e.summary).collect::<Vec<_>>());
    // single events, with their address and version tag
    let (item, standup) = seed("standup")[0];
    assert_eq!((standup.summary.as_str(), standup.location.as_str(), standup.end - standup.start), ("Standup", "Room 1", 1800));
    assert!(item.id.starts_with(&cal("work")) && item.envelope.version.is_some(), "{}", item.id);
    assert_eq!(seed("umlaut")[0].1.summary, "Übergabe: Café & Größe");
    // an event with a reminder
    assert_eq!(seed("reminder")[0].1.alarms.iter().map(|a| a.before).collect::<Vec<_>>(), [Some(900)]);
    // an all-day event
    let allday = &seed("allday")[0].1;
    assert!(allday.all_day && allday.end - allday.start == 86_400, "{allday:?}");
    // a repeating event with a skipped date and a changed one: both parts are in one resource, so in one item
    let weekly = seed("weekly");
    assert_eq!(weekly.len(), 2, "{weekly:?}");
    let master = &weekly.iter().find(|(_, e)| e.recurrence_id.is_none()).expect("master").1;
    let (moved_item, moved) = weekly.iter().find(|(_, e)| e.recurrence_id.is_some()).map(|(i, e)| (i, e)).expect("changed date");
    assert!(master.rrule.as_deref().is_some_and(|r| r.contains("WEEKLY")) && master.exdates.len() == 1, "{master:?}");
    assert_eq!((moved.summary.as_str(), moved.start - moved.recurrence_id.unwrap()), ("Weekly sync (moved)", 2 * 3600));
    assert_eq!(weekly[0].0.id, moved_item.id);

    let private: Vec<String> = load(&mut rig, "private").iter().flat_map(events).map(|e| e.summary).collect();
    assert!(private.contains(&"Doctor".to_string()) && private.contains(&"Birthday".to_string()), "{private:?}");
    assert!(load(&mut rig, "moves").iter().flat_map(events).all(|e| !e.uid.starts_with("seed-")), "the calendar for moves starts empty");

    // the tags of the calendar are the token: with it the next sync fetches nothing
    let token = rig.changes.iter().rev().find(|c| c.collection == cal("work")).and_then(|c| c.new_token.clone()).expect("a token for the calendar");
    let from = rig.changes.len();
    let again = rig.sync(&cal("work"), Some(&token), false).unwrap();
    assert_eq!(again.counts.map(|c| c.unchanged), Some(1));
    assert_eq!(rig.changes.len(), from, "nothing was sent");
}
both!(discovers_and_loads_the_seeded_calendars);

// spec: CALENV-002, EXT-198
fn creates_edits_and_deletes_an_event(mode: Mode) {
    let _env = Env::start();
    let mut rig = Rig::new(mode, "crud", SERVER, USER, PASSWORD);
    let uid = unique_uid("crud");
    let (id, version) = done(create(&mut rig, "work", &new_event(&uid, "Created by Shale")));
    assert!(id.starts_with(&cal("work")) && id.ends_with(".ics"), "{id}");
    let version = version.expect("Radicale sends a version tag for everything");
    let item = one(&mut rig, "work", &uid);
    assert_eq!((item.id.as_str(), item.envelope.version.as_deref()), (id.as_str(), Some(version.as_str())));
    assert_eq!(events(&item)[0].summary, "Created by Shale");
    // changed in place, naming the version that was read
    let (same, newer) = done(change(&mut rig, "work", &id, &new_event(&uid, "Edited by Shale"), Some(&version), None));
    assert_eq!(same, id);
    assert_ne!(newer.as_deref(), Some(version.as_str()), "a write has a new version");
    let item = one(&mut rig, "work", &uid);
    assert_eq!((events(&item)[0].summary.as_str(), item.envelope.version, item.id.as_str()), ("Edited by Shale", newer.clone(), id.as_str()));
    // a second event with the same UID cannot be created over it
    assert_eq!(create(&mut rig, "work", &new_event(&uid, "Again")), WriteResult::Conflict { kind: ConflictKind::Exists, current_version: None });
    // removed
    done(remove(&mut rig, "work", &id, newer.as_deref(), None));
    assert!(with_uid(&load(&mut rig, "work"), &uid).is_empty());
}
both!(creates_edits_and_deletes_an_event);

// spec: CALENV-002, EXT-198
fn edits_and_removes_one_date_of_a_repeating_event(mode: Mode) {
    let _env = Env::start();
    let mut rig = Rig::new(mode, "repeat", SERVER, USER, PASSWORD);
    let uid = unique_uid("repeat");
    let start = (t::today() + 3) * 86_400 + 10 * 3600;
    let master = Event { uid: uid.clone(), summary: "Daily".into(), start, end: start + 3600, rrule: Some("FREQ=DAILY;COUNT=5".into()), ..Default::default() };
    let moved = Event { uid: uid.clone(), summary: "Daily (moved)".into(), start: start + 86_400 + 7200, end: start + 86_400 + 10_800, recurrence_id: Some(start + 86_400), ..Default::default() };
    let (id, version) = done(create(&mut rig, "work", &to_ics("", &[master.clone(), moved.clone()])));
    let item = one(&mut rig, "work", &uid);
    assert_eq!(events(&item).len(), 2, "the repeat and its changed date are one resource");
    // one date is skipped: the same resource is written again with an EXDATE
    let skipped = Event { exdates: vec![start + 2 * 86_400], ..master };
    let (_, newer) = done(change(&mut rig, "work", &id, &to_ics("", &[skipped, moved]), version.as_deref(), None));
    let item = one(&mut rig, "work", &uid);
    let master = events(&item).into_iter().find(|e| e.recurrence_id.is_none()).expect("master");
    assert_eq!(master.exdates, [start + 2 * 86_400]);
    done(remove(&mut rig, "work", &id, newer.as_deref(), None));
    assert!(with_uid(&load(&mut rig, "work"), &uid).is_empty());
}
both!(edits_and_removes_one_date_of_a_repeating_event);

// spec: CALENV-002, EXT-198
fn a_change_on_the_server_meanwhile_is_not_overwritten(mode: Mode) {
    let _env = Env::start();
    let mut rig = Rig::new(mode, "conflict", SERVER, USER, PASSWORD);
    let uid = unique_uid("conflict");
    let (id, v1) = done(create(&mut rig, "work", &new_event(&uid, "Original")));
    let read = one(&mut rig, "work", &uid);
    let read_text = text_of(&read);

    // somebody else changes the event after it was read
    let (_, v2) = done(change(&mut rig, "work", &id, &new_event(&uid, "Changed by somebody else"), v1.as_deref(), Some(&read_text)));
    assert_ne!(v1, v2);

    // our save with the old version is refused (HTTP 412), the answer names the version now, and the server keeps their version
    let mine = new_event(&uid, "Changed by me");
    assert_eq!(change(&mut rig, "work", &id, &mine, v1.as_deref(), Some(&read_text)), WriteResult::Conflict { kind: ConflictKind::Changed, current_version: v2.clone() });
    assert_eq!(events(&one(&mut rig, "work", &uid))[0].summary, "Changed by somebody else");
    // so is a delete with the old version
    assert!(matches!(remove(&mut rig, "work", &id, v1.as_deref(), Some(&read_text)), WriteResult::Conflict { kind: ConflictKind::Changed, .. }));
    assert_eq!(events(&one(&mut rig, "work", &uid))[0].summary, "Changed by somebody else");

    // without any version (a server that sends none): the event is compared with what was read (CAL-016)
    assert!(matches!(change(&mut rig, "work", &id, &mine, None, Some(&read_text)), WriteResult::Conflict { kind: ConflictKind::Changed, .. }));
    assert!(matches!(remove(&mut rig, "work", &id, None, Some(&read_text)), WriteResult::Conflict { kind: ConflictKind::Changed, .. }));
    assert_eq!(events(&one(&mut rig, "work", &uid))[0].summary, "Changed by somebody else");
    // …and it goes through when the server still has what was read
    let current = text_of(&one(&mut rig, "work", &uid));
    done(change(&mut rig, "work", &id, &new_event(&uid, "Changed by me, knowing theirs"), None, Some(&current)));
    assert_eq!(events(&one(&mut rig, "work", &uid))[0].summary, "Changed by me, knowing theirs");
    let current = one(&mut rig, "work", &uid);
    done(remove(&mut rig, "work", &id, None, Some(&text_of(&current))));
    assert!(with_uid(&load(&mut rig, "work"), &uid).is_empty());

    // an event somebody deleted meanwhile is not brought back by a save
    let (id, version) = done(create(&mut rig, "work", &new_event(&uid, "Again")));
    let read = one(&mut rig, "work", &uid);
    done(remove(&mut rig, "work", &id, version.as_deref(), Some(&text_of(&read))));
    let back = change(&mut rig, "work", &id, &new_event(&uid, "Back"), version.as_deref(), Some(&text_of(&read)));
    assert!(!matches!(back, WriteResult::Done { .. }), "{back:?}");
    assert!(with_uid(&load(&mut rig, "work"), &uid).is_empty());
}
both!(a_change_on_the_server_meanwhile_is_not_overwritten);

// spec: TPL-097, CALENV-002
fn a_change_of_only_a_reply_moves_no_stamp_by_itself(mode: Mode) {
    let _env = Env::start();
    let mut rig = Rig::new(mode, "partstat", SERVER, USER, PASSWORD);
    let uid = unique_uid("partstat");
    // the times inside the loaded window, as the host writes them
    let times: String = new_event(&uid, "Reply").lines().filter(|l| l.starts_with("DTSTART") || l.starts_with("DTEND")).map(|l| format!("{l}\r\n")).collect();
    // what another program writes: the stamps as it sets them, and one reply
    let text = |stamps: &str, reply: &str| {
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Other//EN\r\nBEGIN:VEVENT\r\nUID:{uid}\r\nDTSTAMP:20260101T000000Z\r\n{stamps}{times}SUMMARY:Reply\r\nORGANIZER:mailto:ada@shale.test\r\nATTENDEE;CN=Bob;PARTSTAT={reply}:mailto:bob@shale.test\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n")
    };
    // the lines of the stored resource that start with one of the names
    let stamps_of = |item: &Item| text_of(item).replace("\r\n ", "").lines().filter(|l| l.starts_with("SEQUENCE") || l.starts_with("LAST-MODIFIED") || l.starts_with("ATTENDEE")).map(str::to_string).collect::<Vec<_>>().join("|");
    let old = "SEQUENCE:2\r\nLAST-MODIFIED:20251201T080000Z\r\n";
    let (id, v1) = done(create(&mut rig, "work", &text(old, "NEEDS-ACTION")));
    let first = stamps_of(&one(&mut rig, "work", &uid));
    let (_, v2) = done(change(&mut rig, "work", &id, &text(old, "ACCEPTED"), v1.as_deref(), None));
    let second = stamps_of(&one(&mut rig, "work", &uid));
    assert!(first.contains("NEEDS-ACTION") && second.contains("PARTSTAT=ACCEPTED"), "{first} / {second}");
    for stamp in ["SEQUENCE:2", "LAST-MODIFIED:20251201T080000Z"] {
        assert!(first.contains(stamp) && second.contains(stamp), "Radicale keeps what was written: {second}");
    }
    // and it adds none to an event that has none
    let (_, v3) = done(change(&mut rig, "work", &id, &text("", "DECLINED"), v2.as_deref(), None));
    let bare = stamps_of(&one(&mut rig, "work", &uid));
    assert!(bare.contains("PARTSTAT=DECLINED") && !bare.contains("LAST-MODIFIED") && !bare.contains("SEQUENCE"), "{bare}");
    done(remove(&mut rig, "work", &id, v3.as_deref(), None));
}
both!(a_change_of_only_a_reply_moves_no_stamp_by_itself);

fn what_changed_since_the_token_comes_as_changes_and_a_removed_event_is_named(mode: Mode) {
    let _env = Env::start();
    let mut rig = Rig::new(mode, "changes", SERVER, USER, PASSWORD);
    let (gone_uid, new_uid) = (unique_uid("gone"), unique_uid("new"));
    let (gone_id, gone_version) = done(create(&mut rig, "moves", &new_event(&gone_uid, "Will be removed")));
    let before = load(&mut rig, "moves");
    assert_eq!(with_uid(&before, &gone_uid).len(), 1);
    let token = rig.changes.last().and_then(|c| c.new_token.clone()).expect("a token");
    // other clients: one event is added and one removed
    let (new_id, _) = done(create(&mut rig, "moves", &new_event(&new_uid, "Added since")));
    done(remove(&mut rig, "moves", &gone_id, gone_version.as_deref(), None));
    let from = rig.changes.len();
    rig.sync(&cal("moves"), Some(&token), false).unwrap();
    let batches = rig.since(from);
    assert!(batches.iter().all(|c| !c.reset), "Radicale knows sync-collection: only what changed is sent");
    assert_eq!(batches.iter().flat_map(|c| c.upserts.iter().map(|i| i.id.clone())).collect::<Vec<_>>(), [new_id]);
    assert_eq!(batches.iter().flat_map(|c| c.deletes.clone()).collect::<Vec<_>>(), [gone_id]);
    assert!(batches.last().and_then(|c| c.new_token.clone()).is_some_and(|t| t != token), "the token moves on");
}
both!(what_changed_since_the_token_comes_as_changes_and_a_removed_event_is_named);

// spec: CALENV-002, EXT-198
fn a_wrong_login_is_an_error_and_changes_nothing(mode: Mode) {
    let _env = Env::start();
    let mut bad = Rig::new(mode, "badpw", SERVER, USER, "not-the-password");
    assert_eq!(bad.collections().unwrap_err().message, REFUSED);
    assert_eq!(bad.sync(&cal("work"), None, true).unwrap_err().message, REFUSED);
    let uid = unique_uid("badpw");
    assert_eq!(create(&mut bad, "work", &new_event(&uid, "Must not appear")), WriteResult::Refused { reason: REFUSED.into() });
    // another user name with the right password is refused as well
    let mut other = Rig::new(mode, "other", SERVER, "somebody", PASSWORD);
    assert_eq!(other.sync(&cal("work"), None, true).unwrap_err().message, REFUSED);
    // nothing was made, and the seeded event is still there
    let mut good = Rig::new(mode, "good", SERVER, USER, PASSWORD);
    let work = load(&mut good, "work");
    assert!(with_uid(&work, &uid).is_empty());
    assert_eq!(with_uid(&work, "seed-standup@shale.test").len(), 1);
}
both!(a_wrong_login_is_an_error_and_changes_nothing);

// spec: CALENV-002, CALENV-003, EXT-198
fn the_certificate_and_the_address_are_checked(mode: Mode) {
    let _env = Env::start();
    let mut rig = Rig::new(mode, "tls", SERVER, USER, PASSWORD);
    // with the test CA trusted (as the other tests do) the server answers
    assert!(rig.collections().is_ok());
    // production trust: without the test CA the certificate is refused and nothing is sent
    *TEST_CA.lock().unwrap() = None;
    let err = rig.collections().unwrap_err().message;
    assert!(err.to_lowercase().contains("certificate"), "{err}");
    let err = rig.sync(&cal("work"), None, true).unwrap_err().message;
    assert!(err.to_lowercase().contains("certificate"), "{err}");
    *TEST_CA.lock().unwrap() = Some(ca_path());
    // plain http to another server is refused by the add-on before anything is sent
    let mut plain = Rig::new(mode, "plain", "http://dav.example.com/", USER, PASSWORD);
    assert!(plain.collections().unwrap_err().message.contains("only https://"));
    // a calendar on another server than the account's is not asked for
    let err = rig.sync("https://dav.example.com/shale/work/", None, true).unwrap_err();
    assert_eq!(err.code, shale_source_protocol::framing::INVALID_PARAMS);
}
both!(the_certificate_and_the_address_are_checked);
