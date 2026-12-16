//! What the calendar store does when writing fails or the world changes under it: local calendar
//! files that cannot be written or are gone, and one date of a repeating event. (The refresh of a
//! calendar of an add-on after errors and changes on the server is in `store/backend/tests.rs`, CAL-022.)
//!
//! The failures are made with the file system's own refusals that hold for root as well (a folder
//! where the file should be, a file where the folder should be), not with permission bits, which
//! root ignores (the CI container runs as root).

use crate::calendar::ics::Event;
use crate::calendar::store::tests::wait;
use crate::calendar::store::{file_of, CalendarSource, CalendarStore, SourceKind};
use std::path::{Path, PathBuf};

/// A fresh folder of its own (tests run in parallel).
fn tmp(tag: &str) -> test_dir::TestDir {
    test_dir::TestDir::new(&format!("calfail-{tag}"))
}

const DAILY: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:daily\r\nDTSTART:20261110T090000Z\r\nDTEND:20261110T093000Z\r\nRRULE:FREQ=DAILY;COUNT=5\r\nSUMMARY:Daily\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
const DAY: i64 = 86_400;

/// A local calendar holding `ics`, loaded into a store.
fn local_with(tag: &str, ics: &str) -> (CalendarStore, CalendarSource, PathBuf, test_dir::TestDir) {
    let dir = tmp(tag);
    let mut store = CalendarStore::new(vec![], dir.to_path_buf());
    let src = store.new_local_source("Home", &[]);
    let file = file_of(&src).unwrap().to_path_buf();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, ics).unwrap();
    store.set_sources(vec![src.clone()]);
    (store, src, file, dir)
}

fn event() -> Event {
    Event { uid: "e1".into(), summary: "Dentist".into(), start: 1_800_000_000, end: 1_800_003_600, ..Default::default() }
}

fn trash_count(dir: &Path) -> usize {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|d| std::fs::read_dir(d.path()).map(|r| r.count()).unwrap_or(0)).sum()
}

// spec: CAL-021
#[test]
fn a_local_save_that_cannot_write_says_so_and_changes_nothing() {
    // the calendar's file is a folder
    let (mut store, src, file, _dir) = local_with("save-dir", "");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    let err = wait(&store.save_event(&src.id, event(), None, None).unwrap()).unwrap_err();
    assert!(err.starts_with("Could not save to “Home”") && err.contains("could not read"), "{err}");
    store.reload_local();
    assert!(store.events.get(&src.id).is_none_or(|v| v.is_empty()) && file.is_dir(), "nothing was written over the folder");
    assert!(store.status[&src.id].contains("could not read"), "the calendar shows why it is empty: {:?}", store.status);
    // the folder of the file is a file
    let blocked_dir = tmp("save-blocked");
    let blocked = blocked_dir.join("not-a-folder");
    std::fs::write(&blocked, "x").unwrap();
    let src2 = CalendarSource { kind: SourceKind::Local { file: blocked.join("cal.ics") }, ..src.clone() };
    store.set_sources(vec![src2]);
    let err = wait(&store.save_event(&src.id, event(), None, None).unwrap()).unwrap_err();
    assert!(err.starts_with("Could not save to “Home”"), "{err}");
    assert_eq!(std::fs::read_to_string(&blocked).unwrap(), "x");
    // the calendar was taken out of the settings meanwhile
    let err = store.save_event("gone", event(), None, None).err().unwrap();
    assert!(err.contains("no longer configured"), "{err}");
}

// spec: CAL-021
#[test]
fn a_local_save_after_the_file_vanished_creates_it_again() {
    let (store, src, file, _dir) = local_with("save-vanished", DAILY);
    std::fs::remove_file(&file).unwrap();
    wait(&store.save_event(&src.id, event(), None, None).unwrap()).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("SUMMARY:Dentist") && !text.contains("Daily"), "only what Shale has now is written: {text}");
    // moving from a calendar that cannot be written: the new one has it, the answer says the old still has it
    let (mut store, src, _, _dir) = local_with("move-fail", "");
    let from = store.new_local_source("Old", std::slice::from_ref(&src));
    let from_file = file_of(&from).unwrap().to_path_buf();
    std::fs::create_dir_all(from_file.parent().unwrap()).unwrap();
    std::fs::write(&from_file, "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:e1\r\nDTSTART:20270115T080000Z\r\nSUMMARY:Dentist\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n").unwrap();
    store.set_sources(vec![src.clone(), from.clone()]);
    let old = store.find(&from.id, "e1").unwrap();
    std::fs::remove_file(&from_file).unwrap();
    std::fs::create_dir(&from_file).unwrap();
    let msg = wait(&store.save_event(&src.id, old.clone(), Some((from.id.clone(), old)), None).unwrap()).unwrap();
    assert!(msg.starts_with('⚠') && msg.contains("could not remove it from “Old”") && msg.contains("in both calendars"), "{msg}");
    store.reload_local();
    assert!(store.find(&src.id, "e1").is_some(), "the new calendar has it");
}

// spec: CAL-021
#[test]
fn a_local_delete_that_cannot_write_says_so() {
    let (mut store, src, file, _dir) = local_with("delete-dir", "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:e1\r\nDTSTART:20270115T080000Z\r\nSUMMARY:Dentist\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
    let e = store.find(&src.id, "e1").unwrap();
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    let err = wait(&store.delete_event(&src.id, e, None).unwrap()).unwrap_err();
    assert!(err.starts_with("Could not delete the event from “Home”"), "{err}");
    // read-only and unknown calendars are refused before a job starts
    store.read_only.insert(src.id.clone());
    assert!(store.delete_event(&src.id, event(), None).err().unwrap().contains("read-only"));
    assert!(store.delete_event("gone", event(), None).err().unwrap().contains("no longer configured"));
}

// spec: CAL-021
#[test]
fn a_local_delete_after_the_file_vanished_refuses() {
    let (mut store, src, file, _dir) = local_with("delete-vanished", "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:e1\r\nDTSTART:20270115T080000Z\r\nSUMMARY:Dentist\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
    let e = store.find(&src.id, "e1").unwrap();
    std::fs::remove_file(&file).unwrap();
    let err = wait(&store.delete_event(&src.id, e, None).unwrap()).unwrap_err();
    assert!(err.starts_with("Could not delete the event from “Home”") && err.contains("the calendar file is gone"), "{err}");
    assert!(!file.exists(), "the file was not written again");
    assert_eq!(trash_count(&store.trash_dir), 0);
    store.reload_local();
    assert!(store.events[&src.id].is_empty(), "the calendar is shown as it now is");
}

// spec: CAL-007, CAL-021
#[test]
fn deleting_one_date_of_a_repeating_event_leaves_the_others() {
    let (mut store, src, file, _dir) = local_with("one-of-five", DAILY);
    let master = store.find(&src.id, "daily").unwrap();
    let third = master.start + 2 * DAY;
    let msg = wait(&store.delete_occurrence(&src.id, &master, third, None).unwrap()).unwrap();
    assert!(msg.starts_with("This date was removed"), "{msg}");
    store.reload_local();
    let from = master.start.div_euclid(DAY) - 1;
    let days: Vec<i64> = store.occurrences(from, from + 10).iter().map(|o| o.start_day() - master.start.div_euclid(DAY)).collect();
    assert_eq!(days, vec![0, 1, 3, 4], "five days, the third one is gone");
    // the same date again does not write it twice
    let master = store.find(&src.id, "daily").unwrap();
    wait(&store.delete_occurrence(&src.id, &master, third, None).unwrap()).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap().matches("EXDATE").count(), 1);
    assert_eq!(trash_count(&store.trash_dir), 2, "each removal keeps a copy first");
    // the first date and the last one too
    wait(&store.delete_occurrence(&src.id, &master, master.start, None).unwrap()).unwrap();
    store.reload_local();
    let master = store.find(&src.id, "daily").unwrap();
    wait(&store.delete_occurrence(&src.id, &master, master.start + 4 * DAY, None).unwrap()).unwrap();
    store.reload_local();
    let days: Vec<i64> = store.occurrences(from, from + 10).iter().map(|o| o.start_day() - master.start.div_euclid(DAY)).collect();
    assert_eq!(days, vec![1, 3]);
}

// spec: CAL-007, CAL-021
#[test]
fn deleting_one_date_that_is_only_a_changed_copy_removes_the_copy() {
    // a file with the changed date but without its series (another program removed the series)
    let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:daily\r\nRECURRENCE-ID:20261111T090000Z\r\nDTSTART:20261111T100000Z\r\nDTEND:20261111T103000Z\r\nSUMMARY:Daily (late)\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let (mut store, src, file, _dir) = local_with("override-only", ics);
    let copy = store.find(&src.id, "daily").unwrap();
    assert!(copy.recurrence_id.is_some());
    wait(&store.delete_occurrence(&src.id, &copy, copy.start, None).unwrap()).unwrap();
    store.reload_local();
    assert!(store.events[&src.id].is_empty(), "the copy is gone");
    assert!(!std::fs::read_to_string(&file).unwrap().contains("Daily"));
    assert_eq!(trash_count(&store.trash_dir), 1);
}

// spec: CAL-021
#[test]
fn deleting_one_date_when_the_file_cannot_be_written_or_has_vanished() {
    // the file became a folder: an error, and the copy of the series is still kept
    let (store, src, file, _dir) = local_with("date-dir", DAILY);
    let master = store.find(&src.id, "daily").unwrap();
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    let err = wait(&store.delete_occurrence(&src.id, &master, master.start + DAY, None).unwrap()).unwrap_err();
    assert!(err.starts_with("Could not remove the date from “Home”"), "{err}");
    assert_eq!(trash_count(&store.trash_dir), 1);
    // the folder of the trash is a file: nothing is written and the answer says so
    let (mut store, src, file, _dir) = local_with("date-trash", DAILY);
    let master = store.find(&src.id, "daily").unwrap();
    let blocked_dir = tmp("date-trash-blocked");
    let blocked = blocked_dir.join("trash");
    std::fs::write(&blocked, "x").unwrap();
    store.trash_dir = blocked;
    let err = wait(&store.delete_occurrence(&src.id, &master, master.start + DAY, None).unwrap()).unwrap_err();
    assert!(err.contains("nothing was deleted"), "{err}");
    assert!(!std::fs::read_to_string(&file).unwrap().contains("EXDATE"), "the file was not changed");
    // the file vanished after loading: the delete is refused, nothing is written or kept
    let (mut store, src, file, _dir) = local_with("date-vanished", DAILY);
    let master = store.find(&src.id, "daily").unwrap();
    std::fs::remove_file(&file).unwrap();
    let err = wait(&store.delete_occurrence(&src.id, &master, master.start + DAY, None).unwrap()).unwrap_err();
    assert!(err.starts_with("Could not remove the date from “Home”") && err.contains("the calendar file is gone"), "{err}");
    assert!(!file.exists(), "the file was not written again");
    assert_eq!(trash_count(&store.trash_dir), 0);
    store.reload_local();
    assert!(store.events[&src.id].is_empty(), "the calendar is shown as it now is");
    // refused before a job starts
    let (mut store, src, _, _dir) = local_with("date-ro", DAILY);
    let master = store.find(&src.id, "daily").unwrap();
    store.read_only.insert(src.id.clone());
    assert!(store.delete_occurrence(&src.id, &master, master.start, None).err().unwrap().contains("read-only"));
    assert!(store.delete_occurrence("gone", &master, master.start, None).err().unwrap().contains("no longer configured"));
}
