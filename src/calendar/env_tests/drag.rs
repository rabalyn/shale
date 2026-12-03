//! Moving and resizing events by dragging, written back to the real CalDAV server of the test
//! environment (CAL-036 to CAL-040): the version tag, a change made meanwhile, one date or all
//! repeats of a series, and the undo.

use super::*;
use crate::calendar::store::{Occ, Scope};

/// The occurrence of the event `uid` that starts at `start`, as the loaded store shows it.
fn occurrence(store: &CalendarStore, uid: &str, start: i64) -> Occ {
    let day = start.div_euclid(86_400);
    store.occurrences(day - 1, day + 1).into_iter().find(|o| o.start == start && store.event(o).is_some_and(|e| e.uid == uid)).unwrap_or_else(|| {
        // what the store holds, so a failure in a full run says whether the load missed the event or moved it
        let stored: Vec<_> = store.events.values().flatten().filter(|e| e.uid == uid).map(|e| (e.start, e.end, e.summary.clone(), e.etag.clone())).collect();
        let starts: Vec<i64> = store.occurrences(day - 1, day + 1).iter().map(|o| o.start).collect();
        panic!("no occurrence of {uid} at {start}: stored {stored:?}, occurrences that day {starts:?}, loading {}, status {:?}", store.is_loading(), store.status)
    })
}

/// A move or resize of the calendar views, written to the server, ended and loaded again (as the window does). The step can be undone when it worked.
fn drag(store: &mut CalendarStore, id: &str, o: &Occ, start: i64, end: i64, scope: Scope) -> Result<String, String> {
    let job = store.reschedule(id, o, start, end, scope, None)?;
    let r = finish(store, &job, &[id]);
    store.job_done(&job, r.is_ok());
    r
}

fn undo(store: &mut CalendarStore, id: &str) -> Result<String, String> {
    let (job, sid) = store.undo_last(None)?;
    assert_eq!(sid, id);
    let r = finish(store, &job, &[id]);
    store.job_done(&job, r.is_ok());
    r
}

// spec: CALENV-002, CAL-036, CAL-037, CAL-039, CAL-040
#[test]
#[ignore = "needs the containers: tests/caldav-env/caldav-env.sh up"]
fn caldav_env_a_dragged_event_is_written_with_its_version_tag_and_undone() {
    let _env = Env::start();
    let (a, name) = (acct("work"), "work");
    let mut e = new_event("drag", "Dragged");
    e.description = "keep me".into();
    e.alarms = vec![crate::calendar::ics::Alarm::before_start(600)];
    dav::put_event(&cal(name), &a, std::slice::from_ref(&e), None, &[]).expect("create");
    let (_dir, mut store) = store("drag");
    load(&mut store);
    let first = find_one(name, &e.uid);

    // moved: a new time, the same address, a new version tag, and nothing else lost
    let o = occurrence(&store, &e.uid, e.start);
    let msg = drag(&mut store, name, &o, e.start + 2 * 3600, e.end + 2 * 3600, Scope::All).expect("move");
    assert!(msg.starts_with("Saved to"), "{msg}");
    let moved = find_one(name, &e.uid);
    assert_eq!((moved.start, moved.end, moved.href.clone()), (e.start + 2 * 3600, e.end + 2 * 3600, first.href.clone()));
    assert!(moved.etag.is_some() && moved.etag != first.etag, "{:?} {:?}", first.etag, moved.etag);
    assert_eq!((moved.description.as_str(), moved.alarms.len()), ("keep me", 1), "everything else is kept");
    assert_eq!(store.undo_title(), Some("Dragged"));

    // resized: the end only
    let o = occurrence(&store, &e.uid, moved.start);
    drag(&mut store, name, &o, moved.start, moved.end + 1800, Scope::All).expect("resize");
    let resized = find_one(name, &e.uid);
    assert_eq!((resized.start, resized.end), (moved.start, moved.end + 1800));

    // undone, newest first: the length, then the move; the server has what it had
    assert_eq!(undo(&mut store, name).unwrap(), "Undone: “Dragged” is back as it was");
    assert_eq!(find_one(name, &e.uid).end, moved.end);
    undo(&mut store, name).expect("undo the move");
    let back = find_one(name, &e.uid);
    assert_eq!((back.start, back.end, back.description.as_str(), back.alarms.len()), (e.start, e.end, "keep me", 1));
    assert!(store.undo_title().is_none());
    assert_eq!(undo(&mut store, name).unwrap_err(), "There is nothing to undo");
}

// spec: CALENV-002, CAL-039, CAL-040
#[test]
#[ignore = "needs the containers: tests/caldav-env/caldav-env.sh up"]
fn caldav_env_a_change_on_the_server_meanwhile_refuses_a_drag_and_an_undo() {
    let _env = Env::start();
    let (a, name) = (acct("work"), "work");
    let e = new_event("drag-conflict", "Contested");
    let (href, _) = dav::put_event(&cal(name), &a, std::slice::from_ref(&e), None, &[]).expect("create");
    let (_dir, mut store) = store("drag-conflict");
    load(&mut store);
    let read = find_one(name, &e.uid);

    // somebody else changes the event after it was read: the drag is refused and the server keeps their version
    let mut theirs = read.clone();
    theirs.summary = "Changed by somebody else".into();
    dav::put_event(&cal(name), &a, std::slice::from_ref(&theirs), Some((&href, read.etag.as_deref())), std::slice::from_ref(&read)).expect("their edit");
    let o = occurrence(&store, &e.uid, e.start);
    let err = drag(&mut store, name, &o, e.start + 3600, e.end + 3600, Scope::All).unwrap_err();
    assert!(err.contains("changed on the server meanwhile"), "{err}");
    let now = find_one(name, &e.uid);
    assert_eq!((now.summary.as_str(), now.start), ("Changed by somebody else", e.start), "nothing of ours was written");
    assert!(store.undo_title().is_none(), "a refused drag leaves no step");

    // loaded again, the drag goes through; then they change it once more, and the undo is refused too, and can be tried again
    load(&mut store);
    let o = occurrence(&store, &e.uid, e.start);
    drag(&mut store, name, &o, e.start + 3600, e.end + 3600, Scope::All).expect("move after loading");
    let ours = find_one(name, &e.uid);
    let mut theirs = ours.clone();
    theirs.description = "second thought".into();
    dav::put_event(&cal(name), &a, std::slice::from_ref(&theirs), Some((&href, ours.etag.as_deref())), std::slice::from_ref(&ours)).expect("their second edit");
    let err = undo(&mut store, name).unwrap_err();
    assert!(err.contains("changed on the server meanwhile"), "{err}");
    assert_eq!(find_one(name, &e.uid).start, e.start + 3600, "the server keeps their version");
    assert_eq!(store.undo_title(), Some("Changed by somebody else"), "the step is still there");
    // after loading their version, the undo works
    load(&mut store);
    undo(&mut store, name).expect("undo after loading");
    let back = find_one(name, &e.uid);
    assert_eq!((back.start, back.description.as_str()), (e.start, ""), "the event is as it was before the move");
}

// spec: CALENV-002, CAL-038
#[test]
#[ignore = "needs the containers: tests/caldav-env/caldav-env.sh up"]
fn caldav_env_a_dragged_date_of_a_repeating_event_is_its_own_copy_or_moves_the_series() {
    let _env = Env::start();
    let (a, name) = (acct("work"), "work");
    let mut series = new_event("drag-series", "Daily drag");
    series.rrule = Some("FREQ=DAILY;COUNT=5".into());
    dav::put_event(&cal(name), &a, std::slice::from_ref(&series), None, &[]).expect("create the series");
    let (_dir, mut store) = store("drag-series");
    load(&mut store);
    let day = 86_400;
    let third = series.start + 2 * day;

    // only this date: the series is as it was, the date has its own copy (RECURRENCE-ID) with the new time
    let o = occurrence(&store, &series.uid, third);
    assert!(store.asks_scope(&o));
    drag(&mut store, name, &o, third + 2 * 3600, third + 3 * 3600 + 1800, Scope::This).expect("move one date");
    let parts = find(name, &series.uid);
    assert_eq!(parts.len(), 2, "{parts:?}");
    let master = parts.iter().find(|p| p.recurrence_id.is_none()).unwrap();
    assert_eq!((master.start, master.end, master.rrule.as_deref(), master.exdates.len()), (series.start, series.end, Some("FREQ=DAILY;COUNT=5"), 0));
    let own = parts.iter().find(|p| p.recurrence_id.is_some()).unwrap();
    assert_eq!((own.recurrence_id, own.start, own.end), (Some(third), third + 2 * 3600, third + 3 * 3600 + 1800));
    // that date is an event of its own now: it moves alone and is not asked
    let o = occurrence(&store, &series.uid, third + 2 * 3600);
    assert!(!store.asks_scope(&o));
    // undone: one part again
    undo(&mut store, name).expect("undo");
    assert_eq!(find(name, &series.uid).len(), 1);

    // all repeats: the series moves, every date with it
    let o = occurrence(&store, &series.uid, series.start + day);
    drag(&mut store, name, &o, o.start + 1800, o.end + 1800, Scope::All).expect("move the series");
    let master = find_one(name, &series.uid);
    assert_eq!((master.start, master.end, master.rrule.as_deref()), (series.start + 1800, series.end + 1800, Some("FREQ=DAILY;COUNT=5")));
    let day0 = series.start.div_euclid(day);
    let starts: Vec<i64> = store.occurrences(day0 - 1, day0 + 6).into_iter().filter(|x| store.event(x).is_some_and(|e| e.uid == series.uid)).map(|x| x.start).collect();
    assert_eq!(starts, (0..5).map(|n| series.start + 1800 + n * day).collect::<Vec<_>>(), "all five dates moved");
    undo(&mut store, name).expect("undo the series");
    let back = find_one(name, &series.uid);
    assert_eq!((back.start, back.end), (series.start, series.end));
}
