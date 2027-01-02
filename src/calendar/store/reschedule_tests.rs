//! `CalendarStore::reschedule` and `undo_last` on local calendars: what a move or resize of an
//! event, of one date of a series or of the whole series writes, and how it is undone (CAL-036
//! to CAL-040), and on a calendar of an add-on through the pretend add-on of the store's tests (EXT-195). The same against a real CalDAV server, through the
//! real add-on, is `addon_caldav::env_tests::drag`.

use super::reschedule::content;
use super::Scope;
use crate::calendar::ics::{parse_ics, to_ics, Alarm, Event};
use crate::calendar::store::tests::wait;
use crate::calendar::store::{fake, file_of, CalendarSource, CalendarStore, Occ, SourceKind, CHANGED_IN_FILE, TWO_WITH_ONE_ID};
use std::path::PathBuf;

const H: i64 = 3600;
const DAY: i64 = 86_400;

/// A daily series of six dates at 09:00 UTC (from 10 Nov 2026), the 12th left out, the 13th changed to 10:00, and a note a program of its own keeps.
const SERIES: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:daily\r\nDTSTART:20261110T090000Z\r\nDTEND:20261110T100000Z\r\nRRULE:FREQ=DAILY;COUNT=6\r\nEXDATE:20261112T090000Z\r\nSUMMARY:Daily\r\nLOCATION:Room 4\r\nX-KEEP-ME:yes\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:daily\r\nRECURRENCE-ID:20261113T090000Z\r\nDTSTART:20261113T100000Z\r\nDTEND:20261113T110000Z\r\nSUMMARY:Daily (late)\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:once\r\nDTSTART:20261111T120000Z\r\nDTEND:20261111T130000Z\r\nSUMMARY:Once\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

fn start() -> i64 {
    crate::time::days_from_civil(2026, 11, 10) * DAY + 9 * H
}

fn local(tag: &str) -> (CalendarStore, CalendarSource, PathBuf, test_dir::TestDir) {
    let dir = test_dir::TestDir::new(&format!("calresched-{tag}"));
    let mut store = CalendarStore::new(vec![], dir.to_path_buf());
    let src = store.new_local_source("Home", &[]);
    let file = file_of(&src).unwrap().to_path_buf();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, SERIES).unwrap();
    store.set_sources(vec![src.clone()]);
    (store, src, file, dir)
}

fn stored(file: &std::path::Path) -> Vec<Event> {
    parse_ics(&crate::fsutil::read_to_string(file).unwrap())
}

/// An event's uid, start, end, RRULE, EXDATEs, RECURRENCE-ID and summary.
type Shape = (String, i64, i64, Option<String>, Vec<i64>, Option<i64>, String);

/// What matters of the events for these tests: a write adds a DTSTAMP line, which is not a change of the event.
fn shape(evs: &[Event]) -> Vec<Shape> {
    let mut v: Vec<_> = evs.iter().map(|e| (e.uid.clone(), e.start, e.end, e.rrule.clone(), e.exdates.clone(), e.recurrence_id, e.summary.clone())).collect();
    v.sort();
    v
}

/// The occurrence of `summary` that starts at `at`.
fn occ(store: &CalendarStore, summary: &str, at: i64) -> Occ {
    let day = at.div_euclid(DAY);
    store.occurrences(day - 1, day + 1).into_iter().find(|o| o.start == at && store.event(o).is_some_and(|e| e.summary == summary)).unwrap_or_else(|| panic!("no {summary} at {at}"))
}

/// Run a move to the end, as the window does: the job, then `job_done` and the reload.
fn run(store: &mut CalendarStore, src: &CalendarSource, o: &Occ, start: i64, end: i64, scope: Scope) -> Result<String, String> {
    let job = store.reschedule(&src.id, o, start, end, scope, None)?;
    let r = wait(&job);
    store.job_done(&job, r.is_ok());
    store.after_write(std::slice::from_ref(&src.id));
    r
}

fn undo(store: &mut CalendarStore, src: &CalendarSource) -> Result<String, String> {
    let (job, _) = store.undo_last(None)?;
    let r = wait(&job);
    store.job_done(&job, r.is_ok());
    store.after_write(std::slice::from_ref(&src.id));
    r
}

// spec: CAL-039, CAL-012
#[test]
fn cal_039_a_move_of_a_single_event_changes_its_times_and_nothing_else() {
    let (mut store, src, file, _dir) = local("single");
    let o = occ(&store, "Once", start() + DAY + 3 * H);
    run(&mut store, &src, &o, o.start + DAY + 30 * 60, o.end + DAY + 30 * 60, Scope::All).unwrap();
    let evs = stored(&file);
    let once = evs.iter().find(|e| e.uid == "once").unwrap();
    assert_eq!((once.start, once.end), (o.start + DAY + 30 * 60, o.end + DAY + 30 * 60));
    assert_eq!(evs.len(), 3, "the series is still there: {evs:?}");
    // the series is written as it was, with its own lines
    let text = crate::fsutil::read_to_string(&file).unwrap();
    assert!(text.contains("X-KEEP-ME:yes") && text.contains("EXDATE:20261112T090000Z") && text.contains("RECURRENCE-ID:20261113T090000Z"), "{text}");
}

// spec: CAL-038
#[test]
fn cal_038_this_date_becomes_an_event_of_its_own_and_the_series_stays() {
    let (mut store, src, file, _dir) = local("this");
    let o = occ(&store, "Daily", start() + DAY);
    assert!(store.asks_scope(&o), "a plain date of a series asks");
    run(&mut store, &src, &o, o.start + 2 * H, o.end + 3 * H, Scope::This).unwrap();
    let evs = stored(&file);
    let series = evs.iter().find(|e| e.uid == "daily" && e.rrule.is_some()).unwrap();
    assert_eq!((series.start, series.end, series.exdates.clone()), (start(), start() + H, vec![start() + 2 * DAY]), "the series is as it was");
    let own = evs.iter().find(|e| e.recurrence_id == Some(o.start)).expect("the date has its own copy");
    assert_eq!((own.start, own.end, own.summary.as_str(), own.location.as_str(), own.rrule.clone()), (o.start + 2 * H, o.end + 3 * H, "Daily", "Room 4", None));
    assert!(evs.iter().any(|e| e.recurrence_id == Some(start() + 3 * DAY)), "the date that was changed before is still there");
    assert!(crate::fsutil::read_to_string(&file).unwrap().contains("RECURRENCE-ID:20261111T090000Z"));
    // the dates as they are shown
    let day = start().div_euclid(DAY);
    let shown: Vec<i64> = store.occurrences(day, day + 6).into_iter().filter(|x| store.event(x).is_some_and(|e| e.uid == "daily")).map(|x| x.start).collect();
    assert_eq!(shown, vec![start(), o.start + 2 * H, start() + 3 * DAY + H, start() + 4 * DAY, start() + 5 * DAY]);
}

// spec: CAL-038
#[test]
fn cal_038_all_repeats_move_the_series_with_its_skipped_and_changed_dates() {
    let (mut store, src, file, _dir) = local("all");
    let o = occ(&store, "Daily", start() + 4 * DAY);
    // dragged 30 minutes later and two hours longer
    run(&mut store, &src, &o, o.start + 30 * 60, o.end + 2 * H + 30 * 60, Scope::All).unwrap();
    let evs = stored(&file);
    let series = evs.iter().find(|e| e.rrule.is_some()).unwrap();
    assert_eq!((series.start, series.end), (start() + 30 * 60, start() + 3 * H + 30 * 60));
    assert_eq!(series.exdates, vec![start() + 2 * DAY + 30 * 60], "the skipped date moves along");
    let changed = evs.iter().find(|e| e.recurrence_id.is_some()).unwrap();
    assert_eq!(changed.recurrence_id, Some(start() + 3 * DAY + 30 * 60), "the changed date stays with the date it replaces");
    assert_eq!((changed.start, changed.end), (start() + 3 * DAY + H, start() + 3 * DAY + 2 * H), "and keeps its own time");
    assert!(crate::fsutil::read_to_string(&file).unwrap().contains("X-KEEP-ME:yes"));
    // the length alone: the start of the series stays
    let o = occ(&store, "Daily", start() + 4 * DAY + 30 * 60);
    run(&mut store, &src, &o, o.start, o.end - H, Scope::All).unwrap();
    let series = stored(&file).into_iter().find(|e| e.rrule.is_some()).unwrap();
    assert_eq!((series.start, series.end), (start() + 30 * 60, start() + 2 * H + 30 * 60));
}

// spec: CAL-038
#[test]
fn cal_038_a_date_that_was_changed_before_moves_alone_without_a_question() {
    let (mut store, src, file, _dir) = local("changed");
    let o = occ(&store, "Daily (late)", start() + 3 * DAY + H);
    assert!(!store.asks_scope(&o));
    // the scope given does not matter
    run(&mut store, &src, &o, o.start + DAY, o.end + DAY, Scope::All).unwrap();
    let evs = stored(&file);
    let changed = evs.iter().find(|e| e.recurrence_id.is_some()).unwrap();
    assert_eq!((changed.recurrence_id, changed.start), (Some(start() + 3 * DAY), start() + 4 * DAY + H), "still the copy of the 13th, on the 14th now");
    let series = evs.iter().find(|e| e.rrule.is_some()).unwrap();
    assert_eq!((series.start, series.exdates.clone()), (start(), vec![start() + 2 * DAY]));
}

// spec: CAL-039
#[test]
fn cal_039_a_read_only_calendar_refuses_and_says_why() {
    let (mut store, src, file, _dir) = local("ro");
    store.read_only.insert(src.id.clone());
    let o = occ(&store, "Once", start() + DAY + 3 * H);
    let before = std::fs::read(&file).unwrap();
    assert_eq!(store.why_not_movable(&o).as_deref(), Some("“Home” is read-only, so its events cannot be moved"));
    let e = store.reschedule(&src.id, &o, o.start + H, o.end + H, Scope::All, None).err().unwrap();
    assert!(e.contains("“Home” is read-only"), "{e}");
    assert_eq!(std::fs::read(&file).unwrap(), before, "nothing was written");
    assert!(store.undo_title().is_none(), "and nothing can be undone");
}

// spec: CAL-040
#[test]
fn cal_040_a_move_is_undone_by_writing_the_event_back_as_it_was() {
    let (mut store, src, file, _dir) = local("undo");
    assert_eq!(undo(&mut store, &src).unwrap_err(), "There is nothing to undo");
    let original = stored(&file);
    // a single event
    let o = occ(&store, "Once", start() + DAY + 3 * H);
    run(&mut store, &src, &o, o.start + H, o.end + H, Scope::All).unwrap();
    assert_eq!(store.undo_title(), Some("Once"));
    assert_ne!(shape(&stored(&file)), shape(&original));
    assert_eq!(undo(&mut store, &src).unwrap(), "Undone: “Once” is back as it was");
    assert_eq!(shape(&stored(&file)), shape(&original));
    assert!(store.undo_title().is_none(), "the step is used up");
    // one date of the series: its own copy is gone again
    let o = occ(&store, "Daily", start() + DAY);
    run(&mut store, &src, &o, o.start + H, o.end + H, Scope::This).unwrap();
    assert!(stored(&file).iter().any(|e| e.recurrence_id == Some(o.start)));
    undo(&mut store, &src).unwrap();
    assert_eq!(shape(&stored(&file)), shape(&original));
    // the whole series, moved twice: back in two steps, newest first
    let o = occ(&store, "Daily", start() + 4 * DAY);
    run(&mut store, &src, &o, o.start + H, o.end + H, Scope::All).unwrap();
    let o2 = occ(&store, "Daily", start() + 4 * DAY + H);
    run(&mut store, &src, &o2, o2.start + H, o2.end + 2 * H, Scope::All).unwrap();
    let now = stored(&file);
    assert_eq!(now.iter().find(|e| e.rrule.is_some()).unwrap().start, start() + 2 * H);
    undo(&mut store, &src).unwrap();
    assert_eq!(stored(&file).iter().find(|e| e.rrule.is_some()).unwrap().start, start() + H);
    undo(&mut store, &src).unwrap();
    assert_eq!(shape(&stored(&file)), shape(&original));
}

// spec: CAL-040
#[test]
fn cal_040_a_failed_move_leaves_no_step_and_a_failed_undo_keeps_its_step() {
    let (mut store, src, file, dir) = local("undo-fail");
    // a move whose write fails: the file is a folder now
    let o = occ(&store, "Once", start() + DAY + 3 * H);
    let kept = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert!(run(&mut store, &src, &o, o.start + H, o.end + H, Scope::All).is_err());
    assert!(store.undo_title().is_none(), "nothing was moved, so there is nothing to undo");
    std::fs::remove_dir(&file).unwrap();
    std::fs::write(&file, &kept).unwrap();
    store.reload_local();
    // a good move, then the file becomes a folder: the undo fails and can be tried again
    let o = occ(&store, "Once", start() + DAY + 3 * H);
    run(&mut store, &src, &o, o.start + H, o.end + H, Scope::All).unwrap();
    let moved = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    let e = undo(&mut store, &src).unwrap_err();
    assert!(e.contains("Could not undo the move of “Once” in “Home”"), "{e}");
    assert_eq!(store.undo_title(), Some("Once"), "the step is still there");
    std::fs::remove_dir(&file).unwrap();
    std::fs::write(&file, &moved).unwrap();
    store.reload_local();
    undo(&mut store, &src).unwrap();
    assert_eq!(stored(&file).iter().find(|e| e.uid == "once").unwrap().start, o.start);
    drop(dir);
}

// spec: CAL-040
#[test]
fn cal_040_an_undo_is_refused_when_someone_else_changed_the_event_since_the_move_and_their_change_stays() {
    let (mut store, src, file, _dir) = local("undo-theirs");
    let o = occ(&store, "Once", start() + DAY + 3 * H);
    run(&mut store, &src, &o, o.start + H, o.end + H, Scope::All).unwrap();
    // another program, or a sync, changes the moved event, and the store has loaded their version
    let text = crate::fsutil::read_to_string(&file).unwrap();
    assert!(text.contains("SUMMARY:Once"), "{text}");
    crate::fsutil::write_atomic(&file, text.replace("SUMMARY:Once", "SUMMARY:Theirs").as_bytes()).unwrap();
    store.reload_local();
    let theirs = std::fs::read(&file).unwrap();
    // the line that undoes the fix: remove the `content(&now) != step.after` check of `undo_last`
    let err = undo(&mut store, &src).unwrap_err();
    assert!(err.contains("changed since the move"), "{err}");
    assert_eq!(std::fs::read(&file).unwrap(), theirs, "their change is still in the file");
    assert_eq!(store.undo_title(), Some("Once"), "the step stays");
}

// spec: CAL-040, CAL-049
#[test]
fn cal_040_an_event_with_an_organizer_attendees_and_a_repeat_is_undone_after_it_was_written_and_read_back_and_an_added_attendee_refuses_it() {
    let dir = test_dir::TestDir::new("calresched-people");
    let mut store = CalendarStore::new(vec![], dir.to_path_buf());
    let src = store.new_local_source("Home", &[]);
    let file = file_of(&src).unwrap().to_path_buf();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let meeting = Event {
        uid: "review".into(),
        summary: "Review".into(),
        description: "Bring the mock-ups.".into(),
        location: "Room 2.14".into(),
        organizer: "Ada Lovelace <ada@example.com>".into(),
        attendees: vec!["Grace Hopper <grace@example.com>".into(), "alan@example.com".into(), "Müller, Hans <h@x.de>".into()],
        rrule: Some("FREQ=WEEKLY;COUNT=4".into()),
        start: start(),
        end: start() + H,
        ..Default::default()
    };
    crate::fsutil::write_atomic(&file, crate::calendar::ics::to_ics("Home", std::slice::from_ref(&meeting)).as_bytes()).unwrap();
    store.set_sources(vec![src.clone()]);
    let o = occ(&store, "Review", start());
    // the move is written and read back through the ICS code, and the undo still goes through
    run(&mut store, &src, &o, o.start + H, o.end + H, Scope::All).unwrap();
    assert_eq!(undo(&mut store, &src).unwrap(), "Undone: “Review” is back as it was");
    assert_eq!(stored(&file)[0].start, start());
    // someone adds an attendee after the next move: the undo is refused
    let o = occ(&store, "Review", start());
    run(&mut store, &src, &o, o.start + H, o.end + H, Scope::All).unwrap();
    let mut theirs = stored(&file);
    theirs[0].attendees.push("new@example.com".into());
    crate::fsutil::write_atomic(&file, crate::calendar::ics::to_ics("Home", &theirs).as_bytes()).unwrap();
    store.reload_local();
    let err = undo(&mut store, &src).unwrap_err();
    assert!(err.contains("changed since the move"), "{err}");
    assert!(stored(&file)[0].attendees.contains(&"new@example.com".to_string()));
}

// spec: CAL-040
#[test]
fn cal_040_only_the_last_20_steps_are_kept() {
    let (mut store, src, _file, _dir) = local("undo-cap");
    for n in 0..(super::reschedule::UNDO_STEPS as i64 + 3) {
        let o = occ(&store, "Once", start() + DAY + 3 * H + n * 15 * 60);
        run(&mut store, &src, &o, o.start + 15 * 60, o.end + 15 * 60, Scope::All).unwrap();
    }
    assert_eq!(store.undo.len(), super::reschedule::UNDO_STEPS);
}

// ---- the same on a calendar of an add-on, through the pretend add-on of the store's tests (EXT-195): the version of the event, a change made meanwhile, one date or
// all repeats of a series, and the undo (the cases that run against the real server are `addon_caldav::env_tests::drag`)

/// The resource of the item `uid` of [`SERIES`]: an event of a server has a file of its own.
fn resource(uid: &str) -> String {
    let parts: Vec<Event> = parse_ics(SERIES).into_iter().filter(|e| e.uid == uid).collect();
    crate::calendar::ics::to_ics("", &parts)
}

/// A store with the calendar "Work" of the pretend add-on, which holds the daily series and the single event as one resource each, loaded.
fn addon_store(tag: &str) -> (CalendarStore, CalendarSource, std::sync::Arc<fake::FakeLink>, test_dir::TestDir) {
    let link = fake::link();
    link.add("daily.ics", &resource("daily"));
    link.add("once.ics", &resource("once"));
    let dir = test_dir::TestDir::new(&format!("calresched-{tag}"));
    let mut store = CalendarStore::new(vec![], dir.to_path_buf());
    store.set_link(link.clone());
    let src = CalendarSource { id: "w".into(), name: "Work".into(), color: "#336699".into(), enabled: true, sync_minutes: 15, kind: SourceKind::Addon { addon: "caldav".into(), account: "acct".into(), collection: fake::COLLECTION.into() } };
    store.set_sources(vec![src.clone()]);
    settle(&mut store);
    (store, src, link, dir)
}

/// Polls until the loads have ended (a guard against a hang, DEV-130).
fn settle(store: &mut CalendarStore) {
    crate::ui_test_support::poll_until("the loads end", || {
        store.poll();
        !store.is_loading()
    });
}

fn text_events(link: &fake::FakeLink, id: &str) -> Vec<Event> {
    parse_ics(&link.text(id).unwrap_or_default())
}

// spec: CAL-036, CAL-039, CAL-040, EXT-195
#[test]
fn cal_039_a_move_on_a_calendar_of_an_add_on_is_written_with_the_version_that_was_read_and_undone_with_the_one_it_has_now() {
    let (mut store, src, link, _dir) = addon_store("addon-move");
    let o = occ(&store, "Once", start() + DAY + 3 * H);
    let said = run(&mut store, &src, &o, o.start + H, o.end + H, Scope::All).unwrap();
    assert!(said.starts_with("Saved to"), "{said}");
    settle(&mut store);
    assert!(link.log().iter().any(|l| l == &format!("put id=Some(\"once.ics\") expected=Some({:?}) before=true", fake::version_of(1))), "{:?}", link.log());
    let moved = text_events(&link, "once.ics");
    assert_eq!((moved.len(), moved[0].start), (1, o.start + H), "the event moved and nothing else was written to its resource");
    assert_eq!(text_events(&link, "daily.ics").len(), 2, "the other resources were not touched");
    assert_eq!(store.undo_title(), Some("Once"));
    // the undo names the version the event has now
    assert_eq!(undo(&mut store, &src).unwrap(), "Undone: “Once” is back as it was");
    settle(&mut store);
    assert!(link.log().iter().any(|l| l == &format!("put id=Some(\"once.ics\") expected=Some({:?}) before=true", fake::version_of(2))), "{:?}", link.log());
    assert_eq!(text_events(&link, "once.ics")[0].start, o.start);
    assert!(store.undo_title().is_none(), "the step is used up");
}

// spec: CAL-039, CAL-040, CAL-004, EXT-195
#[test]
fn cal_039_a_change_on_the_server_meanwhile_refuses_a_move_and_an_undo_and_leaves_the_step_to_try_again() {
    let (mut store, src, link, _dir) = addon_store("addon-conflict");
    let o = occ(&store, "Once", start() + DAY + 3 * H);
    // somebody else changes the event after it was read: the move is refused and the server keeps their version
    link.change("once.ics", &resource("once").replace("SUMMARY:Once", "SUMMARY:Theirs"));
    let err = run(&mut store, &src, &o, o.start + H, o.end + H, Scope::All).unwrap_err();
    assert!(err.contains("changed on the server meanwhile"), "{err}");
    settle(&mut store);
    assert_eq!(text_events(&link, "once.ics")[0].summary, "Theirs");
    assert!(store.undo_title().is_none(), "a refused move leaves no step");
    // loaded again, the move goes through; then they change it once more, and the undo is refused, by the server first and, once their version is loaded, by the window
    let o = occ(&store, "Theirs", o.start);
    run(&mut store, &src, &o, o.start + H, o.end + H, Scope::All).unwrap();
    settle(&mut store);
    link.change("once.ics", &fake_text_with(&link, "SUMMARY:Theirs", "SUMMARY:Second thought"));
    let err = undo(&mut store, &src).unwrap_err();
    assert!(err.contains("changed on the server meanwhile"), "{err}");
    assert_eq!(store.undo_title(), Some("Theirs"), "the step is still there");
    // the refusal made the window load their version; an undo that goes through now would write over it without a copy (#1385, CAL-040), so it is refused too
    settle(&mut store);
    let err = undo(&mut store, &src).unwrap_err();
    assert!(err.contains("changed since the move"), "{err}");
    settle(&mut store);
    assert_eq!(text_events(&link, "once.ics")[0].summary, "Second thought", "their change is still on the server");
    assert_eq!(store.undo_title(), Some("Theirs"), "the step is still there");
}

// spec: CAL-040, EXT-195
#[test]
fn cal_040_an_undo_on_a_calendar_of_an_add_on_is_refused_when_a_sync_loaded_someone_elses_change_since_the_move() {
    let (mut store, src, link, _dir) = addon_store("addon-undo-theirs");
    let o = occ(&store, "Once", start() + DAY + 3 * H);
    run(&mut store, &src, &o, o.start + H, o.end + H, Scope::All).unwrap();
    settle(&mut store);
    link.change("once.ics", &fake_text_with(&link, "SUMMARY:Once", "SUMMARY:Theirs"));
    store.sync_now(&src.id);
    settle(&mut store);
    let theirs = link.text("once.ics");
    let puts = link.log().iter().filter(|l| l.starts_with("put")).count();
    let err = undo(&mut store, &src).unwrap_err();
    assert!(err.contains("changed since the move"), "{err}");
    settle(&mut store);
    assert_eq!(link.text("once.ics"), theirs, "their version is still on the server");
    assert_eq!(link.log().iter().filter(|l| l.starts_with("put")).count(), puts, "nothing was sent");
    assert_eq!(store.undo_title(), Some("Once"), "the step stays");
}

/// The text of the resource `once.ics` with a line replaced.
fn fake_text_with(link: &fake::FakeLink, from: &str, to: &str) -> String {
    link.text("once.ics").unwrap_or_default().replace(from, to)
}

// spec: CAL-038, CAL-040, EXT-195
#[test]
fn cal_038_one_date_or_all_repeats_of_a_series_of_an_add_on_are_written_to_its_resource_and_undone() {
    let (mut store, src, link, _dir) = addon_store("addon-series");
    let original = shape(&text_events(&link, "daily.ics"));
    // only this date: the series is as it was, the date has its own copy
    let o = occ(&store, "Daily", start() + DAY);
    assert!(store.asks_scope(&o));
    run(&mut store, &src, &o, o.start + H, o.end + H, Scope::This).unwrap();
    settle(&mut store);
    let parts = text_events(&link, "daily.ics");
    assert!(parts.iter().any(|e| e.recurrence_id == Some(o.start) && e.start == o.start + H), "{parts:?}");
    assert!(parts.iter().any(|e| e.rrule.is_some() && e.start == start()), "the series did not move");
    undo(&mut store, &src).unwrap();
    settle(&mut store);
    assert_eq!(shape(&text_events(&link, "daily.ics")), original);
    // all repeats: the series moves, with its skipped and its changed dates
    let o = occ(&store, "Daily", start() + 4 * DAY);
    run(&mut store, &src, &o, o.start + H, o.end + H, Scope::All).unwrap();
    settle(&mut store);
    let master = text_events(&link, "daily.ics").into_iter().find(|e| e.rrule.is_some()).unwrap();
    assert_eq!(master.start, start() + H);
    undo(&mut store, &src).unwrap();
    settle(&mut store);
    assert_eq!(shape(&text_events(&link, "daily.ics")), original);
}

// spec: CAL-039, EXT-195
#[test]
fn cal_039_a_calendar_of_an_add_on_that_the_account_cannot_change_refuses_a_move_and_says_why() {
    let (mut store, src, link, _dir) = addon_store("addon-ro");
    link.writable.store(false, std::sync::atomic::Ordering::SeqCst);
    store.sync_now(&src.id);
    settle(&mut store);
    let o = occ(&store, "Once", start() + DAY + 3 * H);
    let before = link.text("once.ics");
    assert_eq!(store.why_not_movable(&o).as_deref(), Some("“Work” is read-only, so its events cannot be moved"));
    let e = store.reschedule(&src.id, &o, o.start + H, o.end + H, Scope::All, None).err().unwrap();
    assert!(e.contains("“Work” is read-only"), "{e}");
    assert_eq!(link.text("once.ics"), before, "nothing was written");
}

// ---- what two copies of an event are compared by (CAL-063): what another program changed is not lost, and what only spells the event another way refuses nothing

/// A daily series with a reminder, an invited person and a line of another program.
const PLAN: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:plan\r\nDTSTAMP:20260101T000000Z\r\nDTSTART:20261110T090000Z\r\nDTEND:20261110T100000Z\r\nRRULE:FREQ=DAILY;COUNT=6\r\nSUMMARY:Plan\r\nATTENDEE;CN=Bob;PARTSTAT=NEEDS-ACTION:mailto:bob@example.com\r\nX-MINE:a\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:Plan\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

/// What another program can change that the title and the times do not show: the case, the text it replaces and with what.
const UNSEEN: [(&str, &str, &str); 5] = [
    ("reminder", "TRIGGER:-PT15M", "TRIGGER:-PT30M"),
    ("time zone", "DTSTART:20261110T090000Z", "DTSTART;TZID=Europe/Berlin:20261110T100000"),
    ("extra date", "X-MINE:a", "X-MINE:a\r\nRDATE:20261201T090000Z"),
    ("unknown line", "X-MINE:a", "X-MINE:b"),
    ("accepted answer", "PARTSTAT=NEEDS-ACTION", "PARTSTAT=ACCEPTED"),
];

/// What another writer may do to the file without changing the event.
const HARMLESS: [(&str, &str, &str); 12] = [
    ("order of lines", "SUMMARY:Plan\r\nATTENDEE;CN=Bob;PARTSTAT=NEEDS-ACTION:mailto:bob@example.com\r\nX-MINE:a\r\n", "X-MINE:a\r\nATTENDEE;CN=Bob;PARTSTAT=NEEDS-ACTION:mailto:bob@example.com\r\nSUMMARY:Plan\r\n"),
    ("order of the reminder's lines", "ACTION:DISPLAY\r\nDESCRIPTION:Plan", "DESCRIPTION:Plan\r\nACTION:DISPLAY"),
    ("DTSTAMP", "DTSTAMP:20260101T000000Z", "DTSTAMP:20270101T000000Z"),
    ("LAST-MODIFIED", "X-MINE:a", "X-MINE:a\r\nLAST-MODIFIED:20270101T000000Z"),
    ("SEQUENCE", "X-MINE:a", "X-MINE:a\r\nSEQUENCE:4"),
    ("CREATED", "X-MINE:a", "X-MINE:a\r\nCREATED:20250101T000000Z"),
    ("folding", "SUMMARY:Plan", "SUMMARY:Pl\r\n an"),
    ("case of property names", "SUMMARY:Plan\r\n", "summary:Plan\r\n"),
    ("case of names and addresses", "CN=Bob;PARTSTAT=NEEDS-ACTION:mailto:bob@example.com", "CN=BOB;PARTSTAT=needs-action:MAILTO:Bob@Example.COM"),
    ("default parameters", "PARTSTAT=NEEDS-ACTION", "PARTSTAT=NEEDS-ACTION;ROLE=REQ-PARTICIPANT;RSVP=FALSE;CUTYPE=INDIVIDUAL;SCHEDULE-STATUS=1.1"),
    ("value type", "DTSTART:20261110T090000Z", "DTSTART;VALUE=DATE-TIME:20261110T090000Z"),
    ("trigger spelled another way", "TRIGGER:-PT15M", "TRIGGER:-P0DT0H15M0S"),
];

/// A store with the calendar "Home" holding [`PLAN`].
fn planned(tag: &str) -> (CalendarStore, CalendarSource, PathBuf, test_dir::TestDir) {
    let (mut store, src, file, dir) = local(tag);
    std::fs::write(&file, PLAN).unwrap();
    store.reload_local();
    (store, src, file, dir)
}

/// Another program replaces a text of the file; returns what the file holds then.
fn change_file(file: &std::path::Path, from: &str, to: &str) -> Vec<u8> {
    let text = crate::fsutil::read_to_string(file).unwrap();
    assert!(text.contains(from), "{from} in {text}");
    crate::fsutil::write_atomic(file, text.replace(from, to).as_bytes()).unwrap();
    std::fs::read(file).unwrap()
}

/// A second local calendar "Work" beside `home`, whose file is not there yet.
fn with_work(store: &mut CalendarStore, home: &CalendarSource) -> (CalendarSource, PathBuf) {
    let work = store.new_local_source("Work", std::slice::from_ref(home));
    let file = file_of(&work).unwrap().to_path_buf();
    store.set_sources(vec![home.clone(), work.clone()]);
    (work, file)
}

// spec: CAL-063
#[test]
fn cal_063_a_change_that_is_not_shown_is_not_lost_by_a_save_a_delete_or_a_removed_date() {
    for (case, from, to) in UNSEEN {
        for op in ["save", "delete", "one date"] {
            let (store, src, file, _dir) = planned("63-unseen");
            let loaded = store.find(&src.id, "plan").unwrap();
            let theirs = change_file(&file, from, to);
            let job = match op {
                "save" => {
                    let edited = Event { summary: "Mine".into(), ..loaded.clone() };
                    store.save_event(&src.id, edited, Some((src.id.clone(), loaded)), None)
                }
                "delete" => store.delete_event(&src.id, loaded, None),
                _ => store.delete_occurrence(&src.id, &loaded, start() + DAY, None),
            };
            let err = wait(&job.unwrap()).unwrap_err();
            assert!(err.contains(CHANGED_IN_FILE), "{case}, {op}: {err}");
            assert_eq!(std::fs::read(&file).unwrap(), theirs, "{case}, {op}");
        }
    }
}

// spec: CAL-063, CAL-040
#[test]
fn cal_063_a_change_that_is_not_shown_is_not_lost_by_an_undo() {
    for (case, from, to) in UNSEEN {
        let (mut store, src, file, _dir) = planned("63-undo");
        let o = occ(&store, "Plan", start());
        run(&mut store, &src, &o, o.start, o.end + H, Scope::All).unwrap();
        let theirs = change_file(&file, from, to);
        let err = undo(&mut store, &src).unwrap_err();
        assert!(err.starts_with("Could not undo the move of “Plan”") && err.contains(CHANGED_IN_FILE), "{case}: {err}");
        assert_eq!(std::fs::read(&file).unwrap(), theirs, "{case}");
    }
}

// spec: CAL-063, CAL-062
#[test]
fn cal_063_a_change_that_is_not_shown_keeps_the_event_in_the_calendar_it_is_moved_from() {
    for (case, from, to) in UNSEEN {
        let (mut store, src, file, _dir) = planned("63-move");
        let (work, _) = with_work(&mut store, &src);
        let loaded = store.find(&src.id, "plan").unwrap();
        let theirs = change_file(&file, from, to);
        let job = store.save_event(&work.id, loaded.clone(), Some((src.id.clone(), loaded)), None).unwrap();
        // the new calendar has it; the removal from the old one is refused, and the answer says so
        let said = wait(&job).unwrap_or_else(|e| e);
        assert!(said.contains(CHANGED_IN_FILE), "{case}: {said}");
        assert_eq!(std::fs::read(&file).unwrap(), theirs, "{case}");
    }
}

// spec: CAL-063
#[test]
fn cal_063_another_spelling_of_the_same_event_does_not_refuse_a_save() {
    for (case, from, to) in HARMLESS {
        let (store, src, file, _dir) = planned("63-harmless");
        let loaded = store.find(&src.id, "plan").unwrap();
        change_file(&file, from, to);
        let edited = Event { summary: "Mine".into(), ..loaded.clone() };
        let r = wait(&store.save_event(&src.id, edited, Some((src.id.clone(), loaded)), None).unwrap());
        assert!(r.is_ok(), "{case}: {r:?}");
        assert_eq!(stored(&file)[0].summary, "Mine", "{case}");
    }
}

// spec: CAL-063
#[test]
fn cal_063_a_save_that_failed_goes_through_when_it_is_tried_again_and_nothing_changed() {
    let (store, src, file, _dir) = planned("63-retry");
    let loaded = store.find(&src.id, "plan").unwrap();
    let edited = Event { summary: "Mine".into(), ..loaded.clone() };
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert!(wait(&store.save_event(&src.id, edited.clone(), Some((src.id.clone(), loaded.clone())), None).unwrap()).is_err());
    std::fs::remove_dir(&file).unwrap();
    std::fs::write(&file, PLAN).unwrap();
    wait(&store.save_event(&src.id, edited, Some((src.id.clone(), loaded)), None).unwrap()).unwrap();
    assert_eq!(stored(&file)[0].summary, "Mine");
}

// spec: CAL-063
#[test]
fn cal_063_a_dialog_that_was_open_while_the_calendar_was_loaded_again_does_not_write_over_the_other_change() {
    for (case, from, to) in [("title", "SUMMARY:Plan", "SUMMARY:Theirs"), ("reminder", "TRIGGER:-PT15M", "TRIGGER:-PT30M")] {
        let (mut store, src, file, _dir) = planned("63-open");
        let (work, work_file) = with_work(&mut store, &src);
        // what the dialog began with
        let begun = store.find(&src.id, "plan").unwrap();
        let theirs = change_file(&file, from, to);
        store.reload_local();
        let edited = Event { location: "Mine".into(), ..begun.clone() };
        let err = wait(&store.save_event(&src.id, edited.clone(), Some((src.id.clone(), begun.clone())), None).unwrap()).unwrap_err();
        assert!(err.contains(CHANGED_IN_FILE), "{case}: {err}");
        assert_eq!(std::fs::read(&file).unwrap(), theirs, "{case}");
        let err = store.save_event(&work.id, edited, Some((src.id.clone(), begun)), None).expect_err(case);
        assert!(err.contains(CHANGED_IN_FILE), "{case}: {err}");
        assert_eq!(std::fs::read(&file).unwrap(), theirs, "{case}");
        assert!(!work_file.exists(), "{case}: nothing was written to the other calendar");
    }
}

/// One way the event dialog changes an event, by name.
type Edit = (&'static str, fn(&mut Event));

// spec: CAL-063, CAL-062
#[test]
fn cal_063_what_is_compared_stays_through_a_write_and_a_read_and_a_move_goes_through() {
    let edits: [Edit; 6] = [
        ("as read", |_| {}),
        ("new reminder", |e| e.alarms.push(Alarm::before_start(1800))),
        ("other zone", |e| e.tzid = Some("America/New_York".into())),
        ("another attendee", |e| e.attendees.push("Carl <carl@example.com>".into())),
        ("skipped date", |e| e.exdates.push(e.start + 14 * DAY)),
        ("no source lines", |e| {
            e.src.clear();
            e.zones.clear();
        }),
    ];
    for (case, edit) in edits {
        let mut parts = parse_ics(crate::calendar::ics::tests::RICH);
        edit(parts.iter_mut().find(|e| e.recurrence_id.is_none()).unwrap());
        let once = parse_ics(&to_ics("", &parts));
        assert_eq!(content(&parts), content(&once), "{case}");
        assert_eq!(content(&parts), content(&parse_ics(&to_ics("", &once))), "{case}: a second time");
        let (mut store, src, file, _dir) = local("63-stable");
        std::fs::write(&file, to_ics("Home", &parts)).unwrap();
        store.reload_local();
        let (work, _) = with_work(&mut store, &src);
        let moving = store.find(&src.id, "rich-1").unwrap();
        let said = wait(&store.save_event(&work.id, moving.clone(), Some((src.id.clone(), moving)), None).unwrap()).unwrap();
        assert!(said.starts_with("Moved"), "{case}: {said}");
        assert!(stored(&file).iter().all(|e| e.uid != "rich-1"), "{case}");
    }
}

// spec: CAL-063, CAL-040
#[test]
fn cal_063_a_series_with_a_reminder_and_a_line_of_its_own_is_moved_undone_and_deleted() {
    let (mut store, src, file, _dir) = local("63-series");
    change_file(&file, "X-KEEP-ME:yes\r\n", "X-KEEP-ME:yes\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:Daily\r\nTRIGGER:-PT10M\r\nEND:VALARM\r\n");
    store.reload_local();
    let original = shape(&stored(&file));
    for scope in [Scope::This, Scope::All] {
        let o = occ(&store, "Daily", start() + DAY);
        run(&mut store, &src, &o, o.start + H, o.end + H, scope).unwrap();
        undo(&mut store, &src).unwrap();
        assert_eq!(shape(&stored(&file)), original, "{scope:?}");
    }
    let master = store.find(&src.id, "daily").unwrap();
    wait(&store.delete_occurrence(&src.id, &master, start() + 4 * DAY, None).unwrap()).unwrap();
    store.after_write(std::slice::from_ref(&src.id));
    let master = store.find(&src.id, "daily").unwrap();
    wait(&store.delete_event(&src.id, master, None).unwrap()).unwrap();
    assert!(stored(&file).iter().all(|e| e.uid != "daily"));
}

/// The server adds a line to everything it is given from now on.
fn server_adds_a_line(link: &fake::FakeLink) {
    *link.adds_line.lock().unwrap() = Some("X-SERVER:added".into());
}

/// Move the single event of the server's calendar by an hour and load what the server has then.
fn move_once(store: &mut CalendarStore, src: &CalendarSource, from: i64) {
    let o = occ(store, "Once", from);
    run(store, src, &o, o.start + H, o.end + H, Scope::All).unwrap();
    settle(store);
}

fn puts(link: &fake::FakeLink) -> usize {
    link.log().iter().filter(|l| l.starts_with("put")).count()
}

// spec: CAL-063, CAL-040, EXT-195
#[test]
fn cal_063_a_move_on_a_server_that_adds_lines_is_undone() {
    let (mut store, src, link, _dir) = addon_store("63-adds");
    server_adds_a_line(&link);
    let first = start() + DAY + 3 * H;
    move_once(&mut store, &src, first);
    assert!(link.text("once.ics").unwrap().contains("X-SERVER:added"));
    undo(&mut store, &src).unwrap();
    settle(&mut store);
    assert_eq!(text_events(&link, "once.ics")[0].start, first);
}

// spec: CAL-063, CAL-040, EXT-195
#[test]
fn cal_063_two_moves_on_a_server_that_adds_lines_are_undone_one_after_the_other() {
    let (mut store, src, link, _dir) = addon_store("63-adds-two");
    server_adds_a_line(&link);
    let first = start() + DAY + 3 * H;
    move_once(&mut store, &src, first);
    move_once(&mut store, &src, first + H);
    undo(&mut store, &src).unwrap();
    settle(&mut store);
    assert_eq!(text_events(&link, "once.ics")[0].start, first + H);
    undo(&mut store, &src).unwrap();
    settle(&mut store);
    assert_eq!(text_events(&link, "once.ics")[0].start, first);
}

// spec: CAL-063, CAL-040, EXT-195
#[test]
fn cal_063_an_undo_on_a_server_that_adds_lines_is_refused_after_somebody_elses_change() {
    let (mut store, src, link, _dir) = addon_store("63-adds-theirs");
    server_adds_a_line(&link);
    move_once(&mut store, &src, start() + DAY + 3 * H);
    link.change("once.ics", &fake_text_with(&link, "X-SERVER:added", "X-SERVER:theirs"));
    store.sync_now(&src.id);
    settle(&mut store);
    let (theirs, sent) = (link.text("once.ics"), puts(&link));
    let err = undo(&mut store, &src).unwrap_err();
    assert!(err.contains("changed since the move"), "{err}");
    assert_eq!((link.text("once.ics"), puts(&link)), (theirs, sent), "nothing was sent");
}

// spec: CAL-063, CAL-040, EXT-195
#[test]
fn cal_063_an_undo_is_refused_when_the_server_adds_a_line_and_answers_without_a_version() {
    let (mut store, src, link, _dir) = addon_store("63-adds-silent");
    server_adds_a_line(&link);
    link.no_version.store(true, std::sync::atomic::Ordering::SeqCst);
    move_once(&mut store, &src, start() + DAY + 3 * H);
    let (moved, sent) = (link.text("once.ics"), puts(&link));
    let err = undo(&mut store, &src).unwrap_err();
    assert!(err.contains("changed since the move"), "{err}");
    assert_eq!((link.text("once.ics"), puts(&link)), (moved, sent), "nothing was sent");
}

// spec: CAL-063, CAL-040, EXT-195
#[test]
fn cal_063_an_edit_of_the_same_event_after_the_move_refuses_the_undo() {
    let (mut store, src, link, _dir) = addon_store("63-adds-edit");
    server_adds_a_line(&link);
    move_once(&mut store, &src, start() + DAY + 3 * H);
    let loaded = store.find(&src.id, "once").unwrap();
    let edited = Event { alarms: vec![Alarm::before_start(600)], ..loaded.clone() };
    wait(&store.save_event(&src.id, edited, Some((src.id.clone(), loaded)), None).unwrap()).unwrap();
    store.after_write(std::slice::from_ref(&src.id));
    settle(&mut store);
    let (theirs, sent) = (link.text("once.ics"), puts(&link));
    let err = undo(&mut store, &src).unwrap_err();
    assert!(err.contains("changed since the move"), "{err}");
    assert_eq!((link.text("once.ics"), puts(&link)), (theirs, sent), "nothing was sent");
}

/// Two daily series that differ in their place only; `uid` is their UID line, or nothing (both get the same made-up ID then).
fn twins(uid: &str, second_place: &str) -> String {
    let one = |place: &str| format!("BEGIN:VEVENT\r\n{uid}DTSTART:20261110T090000Z\r\nDTEND:20261110T100000Z\r\nRRULE:FREQ=DAILY;COUNT=3\r\nSUMMARY:Twin\r\nLOCATION:{place}\r\nEND:VEVENT\r\n");
    format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{}{}END:VCALENDAR\r\n", one("Room 1"), one(second_place))
}

/// A store with the calendar "Home" holding `text`, and the first event of the title "Twin".
fn twinned(tag: &str, text: &str) -> (CalendarStore, CalendarSource, PathBuf, Event, test_dir::TestDir) {
    let (mut store, src, file, dir) = local(tag);
    std::fs::write(&file, text).unwrap();
    store.reload_local();
    let o = occ(&store, "Twin", start());
    let loaded = store.event(&o).unwrap().clone();
    (store, src, file, loaded, dir)
}

// spec: CAL-063
#[test]
fn cal_063_two_different_events_with_one_id_in_a_file_are_not_written_over() {
    for (case, uid) in [("one UID", "UID:twin\r\n"), ("no UID", "")] {
        let (mut store, src, file, loaded, _dir) = twinned("63-twins", &twins(uid, "Room 2"));
        let (work, work_file) = with_work(&mut store, &src);
        let before = std::fs::read(&file).unwrap();
        let edited = Event { summary: "Mine".into(), ..loaded.clone() };
        let o = occ(&store, "Twin", start());
        let refused = [
            ("save", store.save_event(&src.id, edited, Some((src.id.clone(), loaded.clone())), None).err()),
            ("drag", store.reschedule(&src.id, &o, o.start, o.end + H, Scope::All, None).err()),
            ("move", store.save_event(&work.id, loaded.clone(), Some((src.id.clone(), loaded.clone())), None).err()),
            ("one date", store.delete_occurrence(&src.id, &loaded, start() + DAY, None).err()),
            ("delete", store.delete_event(&src.id, loaded.clone(), None).err()),
        ];
        for (op, err) in refused {
            assert_eq!(err.as_deref(), Some(TWO_WITH_ONE_ID), "{case}, {op}");
        }
        assert_eq!(std::fs::read(&file).unwrap(), before, "{case}");
        assert!(!work_file.exists(), "{case}: nothing was written to the other calendar");
    }
}

// spec: CAL-063, CAL-040
#[test]
fn cal_063_one_date_of_two_events_with_one_id_is_moved_and_undone_without_losing_one() {
    let (mut store, src, file, _loaded, _dir) = twinned("63-twins-date", &twins("UID:twin\r\n", "Room 2"));
    let places = |file: &std::path::Path| {
        let mut v: Vec<String> = stored(file).into_iter().map(|e| e.location).collect();
        v.sort();
        v
    };
    let o = occ(&store, "Twin", start() + DAY);
    run(&mut store, &src, &o, o.start + H, o.end + H, Scope::This).unwrap();
    assert_eq!(places(&file).len(), 3, "both series and the date that moved");
    undo(&mut store, &src).unwrap();
    assert_eq!(places(&file), ["Room 1", "Room 2"]);
}

// spec: CAL-063
#[test]
fn cal_063_two_identical_events_with_one_id_do_not_refuse_a_save() {
    let (store, src, file, loaded, _dir) = twinned("63-same", &twins("UID:twin\r\n", "Room 1"));
    let edited = Event { summary: "Mine".into(), ..loaded.clone() };
    wait(&store.save_event(&src.id, edited, Some((src.id.clone(), loaded)), None).unwrap()).unwrap();
    assert!(stored(&file).iter().any(|e| e.summary == "Mine"));
}

// spec: CAL-063, EXT-195
#[test]
fn cal_063_one_of_two_events_of_a_server_with_one_id_is_saved_and_moved_alone() {
    let (mut store, src, link, _dir) = addon_store("63-server-twins");
    link.add("twin.ics", &resource("once").replace("SUMMARY:Once", "SUMMARY:Twin"));
    store.sync_now(&src.id);
    settle(&mut store);
    let loaded = store.find(&src.id, "once").unwrap();
    let mine = loaded.href.clone().unwrap();
    let other = if mine == "once.ics" { "twin.ics" } else { "once.ics" };
    let theirs = link.text(other);
    let edited = Event { location: "Mine".into(), ..loaded.clone() };
    wait(&store.save_event(&src.id, edited, Some((src.id.clone(), loaded)), None).unwrap()).unwrap();
    assert!(link.text(&mine).unwrap().contains("LOCATION:Mine"));
    assert_eq!(link.text(other), theirs);
    // loaded anew, so that each has its own address again, and moved to a calendar of this computer
    store.after_write(std::slice::from_ref(&src.id));
    settle(&mut store);
    let (work, _) = with_work(&mut store, &src);
    let loaded = store.find(&src.id, "once").unwrap();
    let mine = loaded.href.clone().unwrap();
    let other = if mine == "once.ics" { "twin.ics" } else { "once.ics" };
    let theirs = link.text(other);
    let said = wait(&store.save_event(&work.id, loaded.clone(), Some((src.id.clone(), loaded)), None).unwrap()).unwrap();
    assert!(said.starts_with("Moved"), "{said}");
    assert_eq!((link.text(&mine), link.text(other)), (None, theirs));
}
