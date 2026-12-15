//! `CalendarStore::reschedule` and `undo_last` on local calendars: what a move or resize of an
//! event, of one date of a series or of the whole series writes, and how it is undone (CAL-036
//! to CAL-040), and on a calendar of an add-on through the pretend add-on of the store's tests (EXT-195). The same against a real CalDAV server, through the
//! real add-on, is `addon_caldav::env_tests::drag`.

use super::Scope;
use crate::calendar::ics::{parse_ics, Event};
use crate::calendar::store::tests::wait;
use crate::calendar::store::{fake, file_of, CalendarSource, CalendarStore, Occ, SourceKind};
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
    assert_eq!(store.undo_title(), Some("Second thought"), "the step is still there");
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
