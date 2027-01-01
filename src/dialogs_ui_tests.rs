//! The file list's sort menu and the dialogs that live in other modules (Calendars, Event,
//! Export, Import), driven with real pointer and key events through the app's `modals` and
//! `file_explorer` (the harness is `panels_ui_tests::P`). Every test ends with what a person
//! would see or what is stored: the order of the rows, a calendar in the settings, an event in
//! the calendar's file, a PDF on disk, a note in the vault.
//! (A child module of `panels`, next to `ui_tests`.)

use super::ui_tests::{opened, Show, P};
use super::*;
use crate::calendar::dialog::EventDialog;
use eframe::egui::{Event, Modifiers, PointerButton};
use egui::accesskit::Role;
use std::time::{Duration, Instant};

/// Run frames until `done` holds (jobs run in the background; no fixed waits).
fn until(p: &mut P, show: Show, what: &str, done: impl Fn(&P) -> bool) {
    let end = Instant::now() + test_dir::HANG_GUARD;
    while !done(p) {
        p.frame(show, vec![]);
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The rows of the file list, top to bottom, by name.
fn names(p: &P) -> Vec<String> {
    p.app.visible_tree_rows().into_iter().map(|(r, _)| crate::markdown::strip_md_ext(&r.file_name().unwrap().to_string_lossy()).to_string()).collect()
}

fn set_mtime(path: &Path, secs: u64) {
    // Windows changes the times of a file or folder only through a handle with the right to
    // write its attributes; a read-only handle is refused with "Access is denied".
    #[cfg(windows)]
    let f = {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES};
        // backup semantics: a folder can be opened at all
        std::fs::OpenOptions::new().access_mode(FILE_WRITE_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path).unwrap()
    };
    #[cfg(not(windows))]
    let f = std::fs::File::open(path).unwrap();
    f.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
}

/// Where a test's local calendars go (its own folder: tests run in parallel).
fn own_calendar_dir(p: &mut P, tag: &str) -> test_dir::TestDir {
    let d = test_dir::TestDir::new(&format!("dialogs-cal-{tag}"));
    p.app.calendar.local_dir = d.to_path_buf();
    p.app.calendar.trash_dir = d.join(".trash");
    d
}

fn dialog_rect(p: &P, key: &str) -> Rect {
    let rects = match &p.app.modal {
        Some(modal_) if modal_.as_calendars().is_some() => {
            let d = modal_.as_calendars().unwrap();
            &d.rects
        }
        Some(modal_) if modal_.as_event().is_some() => {
            let d = modal_.as_event().unwrap();
            &d.rects
        }
        Some(Modal::Import(d)) => &d.rects,
        Some(Modal::Export(d)) => &d.rects,
        Some(modal_) if modal_.as_mail_accounts().is_some() => {
            let d = modal_.as_mail_accounts().unwrap();
            &d.rects
        }
        _ => panic!("no dialog with controls is open"),
    };
    rects.iter().find(|(k, _)| k == key).unwrap_or_else(|| panic!("no control {key:?}: {:?}", rects.iter().map(|r| &r.0).collect::<Vec<_>>())).1
}

/// Click into the text box `key` of the open dialog and type `text` (replacing what is there).
fn fill(p: &mut P, key: &str, text: &str) {
    p.look(Show::Modals);
    let r = dialog_rect(p, key);
    p.click_rect(Show::Modals, r, PointerButton::Primary);
    p.select_all(Show::Modals);
    p.type_text(Show::Modals, text);
}

fn click_control(p: &mut P, key: &str) {
    p.look(Show::Modals);
    let r = dialog_rect(p, key);
    p.click_rect(Show::Modals, r, PointerButton::Primary);
}

// spec: VAULT-024
#[test]
fn dialogs_the_sort_menu_orders_the_rows_and_names_the_choice() {
    let mut p = P::with_files("sort", &[("Bravo.md", "b\n"), ("Alpha.md", "a\n"), ("Charlie.md", "c\n"), ("Mango/x.md", "x\n"), ("Apple/y.md", "y\n")]);
    // modified times the test sets itself (folders last: writing into them changes theirs)
    for (f, s) in [("Alpha.md", 3000), ("Bravo.md", 1000), ("Charlie.md", 2000), ("Mango/x.md", 100), ("Apple/y.md", 100), ("Mango", 900), ("Apple", 500)] {
        set_mtime(&p.dir.join(f), s);
    }
    p.app.vault.as_mut().unwrap().rescan();
    p.look(Show::Files);
    assert_eq!(p.app.cfg.file_sort, crate::config::FileSort::NameAsc);
    assert_eq!(names(&p), ["Apple", "Mango", "Alpha", "Bravo", "Charlie"]);
    let painted: Vec<String> = p.painted.iter().map(|(t, _)| t.clone()).filter(|t| ["Apple", "Mango", "Alpha", "Bravo", "Charlie"].contains(&t.as_str())).collect();
    assert_eq!(painted, ["Apple", "Mango", "Alpha", "Bravo", "Charlie"], "the screen shows the rows in that order");
    let choose = |p: &mut P, from: &str, to: &str| {
        p.click(Show::Files, &format!("Sort: {from}"));
        p.click(Show::Files, to);
        // the menu is closed again and the button names the new order
        p.find(Show::Files, None, &format!("Sort: {to}"));
        let radios = p.look(Show::Files).iter().filter(|(r, _, _)| *r == egui::accesskit::Role::RadioButton).count();
        assert_eq!(radios, 0, "the menu closes after a choice");
    };
    choose(&mut p, "File name (A to Z)", "File name (Z to A)");
    assert_eq!(names(&p), ["Mango", "Apple", "Charlie", "Bravo", "Alpha"]);
    choose(&mut p, "File name (Z to A)", "Modified (new to old)");
    assert_eq!(names(&p), ["Mango", "Apple", "Alpha", "Charlie", "Bravo"]);
    choose(&mut p, "Modified (new to old)", "Modified (old to new)");
    assert_eq!(names(&p), ["Apple", "Mango", "Bravo", "Charlie", "Alpha"]);
    assert_eq!(p.app.cfg.file_sort, crate::config::FileSort::ModifiedAsc);
    // the creation times are whatever the file system made: check against them
    let created = |p: &P, n: &str| p.app.vault.as_ref().unwrap().files.iter().find(|f| f.rel == Path::new(&format!("{n}.md"))).and_then(|f| f.created);
    for (to, asc) in [("Created (old to new)", true), ("Created (new to old)", false)] {
        let from = p.app.cfg.file_sort.label().to_string();
        choose(&mut p, &from, to);
        let files: Vec<String> = names(&p).into_iter().filter(|n| n.len() > 4 && n != "Apple" && n != "Mango").collect();
        let mut want = files.clone();
        want.sort_by(|a, b| {
            let (ca, cb) = (created(&p, a), created(&p, b));
            (if asc { ca.cmp(&cb) } else { cb.cmp(&ca) }).then(a.to_lowercase().cmp(&b.to_lowercase()))
        });
        assert_eq!(files, want, "{to}");
    }
    // the files are still all there: a sort changes the view, not the vault
    assert!(["Alpha.md", "Bravo.md", "Charlie.md"].iter().all(|f| p.dir.join(f).is_file()));
}

// spec: NAV-003, VAULT-045, VAULT-046
#[test]
fn dialogs_the_time_sorts_read_the_created_and_modified_properties_before_the_file_times() {
    let note = |c: &str, m: &str| format!("---\ncreated: {c}\nmodified: {m}\n---\nbody\n");
    // the file times say Alpha < Bravo < Charlie; the properties say the opposite for created, and another order for modified
    let mut p = P::with_files(
        "sort-props",
        &[
            ("Alpha.md", &note("2026-03-01T10:00:00Z", "2026-05-01T10:00:00Z")),
            ("Bravo.md", &note("2026-02-01T10:00:00Z", "2026-07-01T10:00:00Z")),
            ("Charlie.md", &note("2026-01-01T10:00:00Z", "2026-06-01T10:00:00Z")),
            ("261117_Delta.md", "no properties, a date prefix\n"),
        ],
    );
    for (f, s) in [("Alpha.md", 1000), ("Bravo.md", 2000), ("Charlie.md", 3000), ("261117_Delta.md", 4000)] {
        set_mtime(&p.dir.join(f), s);
    }
    p.app.vault.as_mut().unwrap().rescan();
    p.look(Show::Files);
    let choose = |p: &mut P, from: &str, to: &str| {
        p.click(Show::Files, &format!("Sort: {from}"));
        p.click(Show::Files, to);
    };
    choose(&mut p, "File name (A to Z)", "Created (old to new)");
    // Delta has no created: its prefix is 2026-11-17, and its file time is a minute after 1970; the prefix wins
    assert_eq!(names(&p), ["Charlie", "Bravo", "Alpha", "261117_Delta"]);
    choose(&mut p, "Created (old to new)", "Modified (new to old)");
    // Delta has no modified: its file time (1970) is the oldest
    assert_eq!(names(&p), ["Bravo", "Charlie", "Alpha", "261117_Delta"]);
}

// spec: CAL-001
#[test]
fn dialogs_calendars_add_a_local_calendar_and_keep_it_with_done() {
    let mut p = P::new("cal-add", &[]);
    let _dir = own_calendar_dir(&mut p, "add");
    assert!(p.app.cfg.calendars.is_empty());
    p.app.open_calendar_settings();
    p.look(Show::Modals);
    fill(&mut p, "local-name", "Garden club");
    p.click(Show::Modals, "Add");
    // listed in the dialog, not yet saved
    assert!(p.shows(Show::Modals, "Local file"));
    assert!(p.app.modal.as_ref().and_then(Modal::as_calendars).is_some_and(|d| d.sources.len() == 1 && d.sources[0].name == "Garden club"));
    assert!(p.app.cfg.calendars.is_empty());
    // Monday and Done: kept
    let monday = p.app.cfg.calendar.week_starts_monday;
    click_control(&mut p, "week-monday");
    p.click(Show::Modals, "Done");
    assert!(p.app.modal.is_none());
    assert_eq!(p.app.cfg.calendar.week_starts_monday, !monday);
    assert_eq!(p.app.cfg.calendars.len(), 1);
    assert_eq!(p.app.cfg.calendars[0].name, "Garden club");
    assert_eq!(p.app.calendar.sources.len(), 1, "the calendar view got it");
    // Cancel throws changes away: remove it in the dialog, cancel, it is still there
    p.app.open_calendar_settings();
    p.click(Show::Modals, "Remove");
    assert!(p.app.modal.as_ref().and_then(Modal::as_calendars).is_some_and(|d| d.sources.is_empty()));
    p.click(Show::Modals, "Cancel");
    assert!(p.app.modal.is_none());
    assert_eq!(p.app.cfg.calendars.len(), 1);
    // and Esc closes it like Cancel
    p.app.open_calendar_settings();
    p.look(Show::Modals);
    p.key(Show::Modals, Key::Escape);
    assert!(p.app.modal.is_none() && p.app.cfg.calendars.len() == 1);
}

// spec: CAL-001, CAL-010, EXT-199
#[test]
fn dialogs_calendars_sample_events_are_written_and_a_caldav_account_is_made_in_its_add_on_with_the_list_kept() {
    let mut p = P::new("cal-sample", &[]);
    let _dir = own_calendar_dir(&mut p, "sample");
    p.app.open_calendar_settings();
    fill(&mut p, "local-name", "Samples");
    p.click(Show::Modals, "Add with sample events");
    // saved right away, with events in the calendar's file
    assert_eq!(p.app.cfg.calendars.len(), 1);
    let src = p.app.cfg.calendars[0].clone();
    let file = crate::calendar::store::file_of(&src).unwrap().to_path_buf();
    let in_file = crate::calendar::ics::parse_ics(&std::fs::read_to_string(&file).unwrap());
    assert!(!in_file.is_empty());
    assert_eq!(p.app.calendar.events.get(&src.id).map(Vec::len), Some(in_file.len()));
    let said = format!("Added {} sample events around today.", in_file.len());
    assert!(p.shows(Show::Modals, &said), "{said}");
    // CalDAV is an add-on: with no account the dialog says so, and offers the way to make one
    assert!(p.shows(Show::Modals, "CalDAV is an add-on that ships with Shale"));
    // a calendar added here and not saved yet is kept when the dialog is left for the page of the add-on
    fill(&mut p, "local-name", "Not saved yet");
    p.click(Show::Modals, "Add");
    assert!(p.app.modal.as_ref().and_then(Modal::as_calendars).is_some_and(|d| d.sources.len() == 2));
    assert_eq!(p.app.cfg.calendars.len(), 1);
    click_control(&mut p, "add-account");
    assert!(p.app.modal.as_ref().and_then(Modal::as_calendars).is_none(), "the dialog is closed");
    assert!(matches!(p.app.modal, Some(Modal::Settings { .. })), "the settings of the add-ons are open");
    assert_eq!(p.app.cfg.calendars.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Samples", "Not saved yet"], "what the dialog held is kept");
}

fn walk_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk_files(&p));
        } else {
            out.push(p);
        }
    }
    out
}

/// A vault with one local calendar of this test's own, ready for the Event dialog.
fn with_calendar(tag: &str) -> (P, CalendarSource, test_dir::TestDir) {
    let mut p = P::new(tag, &[]);
    let dir = own_calendar_dir(&mut p, tag);
    let src = p.app.calendar.new_local_source(&format!("Calendar {tag}"), &[]);
    p.app.cfg.calendars = vec![src.clone()];
    p.app.calendar.set_sources(vec![src.clone()]);
    (p, src, dir)
}

use crate::calendar::store::CalendarSource;

const START: i64 = 1_800_000_000;

fn stored(src: &CalendarSource) -> Vec<crate::calendar::ics::Event> {
    std::fs::read_to_string(crate::calendar::store::file_of(src).unwrap()).map(|t| crate::calendar::ics::parse_ics(&t)).unwrap_or_default()
}

// spec: CAL-005
#[test]
fn dialogs_event_new_event_is_typed_saved_and_changed() {
    let (mut p, src, _dir) = with_calendar("evt-new");
    p.app.calendar_action(crate::calendar::ui::CalAction::NewEventAt(START));
    p.look(Show::Modals);
    assert!(p.app.modal.as_ref().and_then(Modal::as_event).is_some_and(|d| d.calendar == src.id));
    // the title box has the keyboard from the start
    p.type_text(Show::Modals, "Dentist");
    fill(&mut p, "location", "Main street 4");
    p.click(Show::Modals, "Save");
    until(&mut p, Show::Modals, "the event is saved", |p| p.app.modal.is_none());
    let evs = stored(&src);
    assert_eq!(evs.len(), 1);
    let e = &evs[0];
    assert_eq!((e.summary.as_str(), e.location.as_str(), e.start, e.end), ("Dentist", "Main street 4", START, START + 1800));
    assert!(p.app.calendar.events.get(&src.id).is_some_and(|v| v.iter().any(|x| x.summary == "Dentist")));
    assert_eq!(p.app.cal.last_event_calendar.as_deref(), Some(src.id.as_str()));
    assert!(!p.app.toasts.is_empty(), "the save says so");
    // change it: same event, new title
    let sid = src.id.clone();
    p.app.modal = Some(Modal::event(EventDialog::edit(sid, evs[0].clone())));
    p.look(Show::Modals);
    assert!(p.shows(Show::Modals, "Save"));
    fill(&mut p, "title", "Dentist (moved)");
    p.click(Show::Modals, "Save");
    until(&mut p, Show::Modals, "the change is saved", |p| p.app.modal.is_none());
    let evs2 = stored(&src);
    assert_eq!(evs2.len(), 1, "changed, not added");
    assert_eq!((evs2[0].uid.as_str(), evs2[0].summary.as_str()), (evs[0].uid.as_str(), "Dentist (moved)"));
}

// spec: CAL-005, CAL-031
#[test]
fn dialogs_event_cancel_and_a_wrong_date_store_nothing() {
    let (mut p, src, _dir) = with_calendar("evt-bad");
    p.app.calendar_action(crate::calendar::ui::CalAction::NewEventAt(START));
    p.look(Show::Modals);
    p.type_text(Show::Modals, "Never saved");
    p.click(Show::Modals, "Cancel");
    assert!(p.app.modal.is_none());
    assert!(stored(&src).is_empty());
    // a date that does not exist: the dialog stays and says what is wrong
    p.app.calendar_action(crate::calendar::ui::CalAction::NewEventAt(START));
    p.look(Show::Modals);
    p.type_text(Show::Modals, "Wrong day");
    fill(&mut p, "start-date", "2027-02-31");
    p.click(Show::Modals, "Save");
    p.look(Show::Modals);
    let Some(d) = p.app.modal.as_ref().and_then(Modal::as_event) else { panic!("the dialog closed") };
    let error = d.error.clone().expect("an error is shown");
    assert!(p.shows(Show::Modals, &error), "{error}");
    assert!(stored(&src).is_empty());
    // fixed: it saves
    fill(&mut p, "start-date", "2027-02-20");
    // the end moved with the start (CAL-031); an end typed before the start is refused
    let Some(d) = p.app.modal.as_ref().and_then(Modal::as_event) else { panic!("the dialog closed") };
    assert_eq!(d.end_date, "2027-02-20");
    fill(&mut p, "end-date", "2027-02-19");
    p.click(Show::Modals, "Save");
    assert!(p.shows(Show::Modals, "The event must end after it starts"));
    assert!(stored(&src).is_empty());
    fill(&mut p, "end-date", "2027-02-20");
    p.click(Show::Modals, "Save");
    until(&mut p, Show::Modals, "the event is saved", |p| p.app.modal.is_none());
    let evs = stored(&src);
    assert_eq!((evs.len(), evs[0].summary.as_str()), (1, "Wrong day"));
    // with no calendar at all, "new event" opens the calendar settings instead
    p.app.cfg.calendars.clear();
    p.app.calendar.set_sources(vec![]);
    p.app.calendar_action(crate::calendar::ui::CalAction::NewEventAt(START));
    assert!(p.app.modal.as_ref().and_then(Modal::as_calendars).is_some_and(|d| d.sources.is_empty()));
}

/// The event dialog for a new event at `START`, with the title typed.
fn new_event_dialog(p: &mut P) {
    p.app.calendar_action(crate::calendar::ui::CalAction::NewEventAt(START));
    p.look(Show::Modals);
    p.type_text(Show::Modals, "Moves");
}

fn event_fields(p: &P) -> (String, String, String, String) {
    let Some(d) = p.app.modal.as_ref().and_then(Modal::as_event) else { panic!("the dialog closed") };
    (d.start_date.clone(), d.start_time.clone(), d.end_date.clone(), d.end_time.clone())
}

// spec: CAL-031
#[test]
fn dialogs_event_the_end_follows_a_typed_start_date_and_time_and_is_saved_so() {
    let (mut p, src, _dir) = with_calendar("evt-follow");
    new_event_dialog(&mut p);
    let (sd, st, ed, et) = event_fields(&p);
    assert_eq!(sd, ed);
    // a later start date moves the end date, not the time
    fill(&mut p, "start-date", "2030-05-09");
    assert_eq!(event_fields(&p), ("2030-05-09".into(), st.clone(), "2030-05-09".into(), et.clone()));
    // a changed start time moves the end time (30 minutes stay), across midnight too
    fill(&mut p, "start-time", "23:45");
    assert_eq!(event_fields(&p), ("2030-05-09".into(), "23:45".into(), "2030-05-10".into(), "00:15".into()));
    // an end typed by hand is the new length, and the next start change keeps it
    fill(&mut p, "end-time", "01:45");
    fill(&mut p, "start-date", "2030-06-01");
    assert_eq!(event_fields(&p), ("2030-06-01".into(), "23:45".into(), "2030-06-02".into(), "01:45".into()));
    // an end that does not read as a time is left alone
    fill(&mut p, "end-time", "9:");
    fill(&mut p, "start-time", "10:00");
    assert_eq!(event_fields(&p).3, "9:");
    fill(&mut p, "end-time", "11:00");
    p.click(Show::Modals, "Save");
    until(&mut p, Show::Modals, "the event is saved", |p| p.app.modal.is_none());
    let evs = stored(&src);
    assert_eq!(evs.len(), 1);
    let day = |y, m, d| crate::time::days_from_civil(y, m, d);
    assert_eq!((evs[0].start, evs[0].end), (crate::time::local_to_utc(day(2030, 6, 1), 36_000), crate::time::local_to_utc(day(2030, 6, 2), 39_600)));
}

// spec: CAL-031
#[test]
fn dialogs_event_an_all_day_event_keeps_its_days_when_the_start_moves() {
    let (mut p, src, _dir) = with_calendar("evt-follow-day");
    new_event_dialog(&mut p);
    click_control(&mut p, "all-day");
    fill(&mut p, "start-date", "2030-05-09");
    fill(&mut p, "end-date", "2030-05-11");
    fill(&mut p, "start-date", "2030-05-20");
    let (_, _, ed, _) = event_fields(&p);
    assert_eq!(ed, "2030-05-22", "three days stay three days");
    p.click(Show::Modals, "Save");
    until(&mut p, Show::Modals, "the event is saved", |p| p.app.modal.is_none());
    let evs = stored(&src);
    assert_eq!(evs.len(), 1);
    let day = crate::time::days_from_civil(2030, 5, 20);
    assert!(evs[0].all_day);
    assert_eq!((evs[0].start, evs[0].end), (day * 86_400, (day + 3) * 86_400));
}

// spec: PDF-001
#[test]
fn dialogs_export_writes_the_pdf_where_asked_and_says_when_it_cannot() {
    let mut p = P::new("export", &[]);
    p.app.open_export_dialog(Path::new("Start here.md"));
    p.look(Show::Modals);
    let target = p.dir.join("exports/Start here.pdf");
    assert!(matches!(&p.app.modal, Some(Modal::Export(d)) if Path::new(&d.path) == target));
    // the choices are the dialog's: landscape and a page size go into the file
    p.click(Show::Modals, "Landscape");
    assert!(matches!(&p.app.modal, Some(Modal::Export(d)) if d.opts.landscape));
    p.click(Show::Modals, "Export");
    until(&mut p, Show::Modals, "the export has saved the PDF", |p| p.app.modal.is_none());
    let pdf = std::fs::read(&target).unwrap();
    assert!(pdf.starts_with(b"%PDF"), "a PDF file");
    assert!(p.app.toasts.iter().any(|(t, _)| t.starts_with("Exported to") && t.contains("Start here.pdf")), "{:?}", p.app.toasts);
    // spec: NOTIF-182 (the file is named, not the folders of this computer)
    assert!(p.app.toasts.iter().filter(|(t, _)| t.starts_with("Exported to")).all(|(t, _)| !t.contains(&std::env::temp_dir().display().to_string())), "{:?}", p.app.toasts);
    // a place that can't be written: the dialog stays with the reason
    std::fs::write(p.dir.join("in-the-way"), "a file").unwrap();
    p.app.open_export_dialog(Path::new("Notes and links.md"));
    p.look(Show::Modals);
    if let Some(Modal::Export(d)) = &mut p.app.modal {
        d.path = p.dir.join("in-the-way/out.pdf").to_string_lossy().into_owned();
    }
    p.click(Show::Modals, "Export");
    until(&mut p, Show::Modals, "the export has failed to save", |p| matches!(&p.app.modal, Some(Modal::Export(d)) if d.error.is_some()));
    let Some(Modal::Export(d)) = &p.app.modal else { panic!("the dialog closed") };
    let error = d.error.clone().expect("an error");
    assert!(error.contains("Could not create the folder"), "{error}");
    assert!(p.shows(Show::Modals, &error));
    // no place at all
    if let Some(Modal::Export(d)) = &mut p.app.modal {
        d.path.clear();
    }
    p.click(Show::Modals, "Export");
    until(&mut p, Show::Modals, "the export has said where to save", |p| matches!(&p.app.modal, Some(Modal::Export(d)) if d.error.as_deref() == Some("Choose where to save the PDF")));
    assert!(p.shows(Show::Modals, "Choose where to save the PDF"));
    // Cancel
    p.click(Show::Modals, "Cancel");
    assert!(p.app.modal.is_none() && !p.dir.join("in-the-way/out.pdf").exists());
}

// spec: DATA-016
#[test]
fn data_016_press_export_again_replaces_the_file_that_was_asked_about_once_and_no_other() {
    let mut p = P::new("export-replace", &[]);
    let (target, bystander) = (p.dir.join("exports/Start here.pdf"), p.dir.join("exports/Notes and links.pdf"));
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, b"the first one, annotated").unwrap();
    std::fs::write(&bystander, b"another note's export").unwrap();
    p.app.open_export_dialog(Path::new("Start here.md"));
    p.look(Show::Modals);
    // the first press asks and starts nothing
    p.click(Show::Modals, "Export");
    let Some(Modal::Export(d)) = &p.app.modal else { panic!("the dialog closed") };
    assert!(d.error.as_deref().is_some_and(|e| e.contains("is there already") && e.contains("Press Export again")), "{:?}", d.error);
    assert!(!d.note_working());
    assert_eq!(std::fs::read(&target).unwrap(), b"the first one, annotated");
    // the second press replaces it
    p.click(Show::Modals, "Export");
    until(&mut p, Show::Modals, "the export has replaced the file", |p| p.app.modal.is_none());
    let replaced = std::fs::read(&target).unwrap();
    assert!(replaced.starts_with(b"%PDF"), "the file asked about is the new PDF");
    assert_eq!(std::fs::read(&bystander).unwrap(), b"another note's export", "no other file was touched");
    assert!(std::fs::read_dir(p.dir.join("exports")).unwrap().count() == 2, "no numbered copy was made");
    // the answer was used once: the next export asks again, and the file stays
    p.app.open_export_dialog(Path::new("Start here.md"));
    p.look(Show::Modals);
    p.click(Show::Modals, "Export");
    let Some(Modal::Export(d)) = &p.app.modal else { panic!("the dialog closed") };
    assert!(d.error.as_deref().is_some_and(|e| e.contains("is there already")), "{:?}", d.error);
    assert_eq!(std::fs::read(&target).unwrap(), replaced);
}

// spec: PDF-019, PDF-034, PDF-037, JOB-040
#[test]
fn pdf_019_the_export_dialog_says_which_fonts_the_note_gets_and_why_one_is_not_used() {
    let mut p = P::new("export-fonts", &[("Fonty.md", "---\nprint-font: Zzz Missing Face\nprint-font-mono: fonts/Mono.ttf\n---\nText\n")]);
    crate::fonts::test_fonts::Spec::new("Vault Serif", 400, false).write(&p.dir, "fonts/VaultSerif.ttf");
    crate::fonts::test_fonts::Spec::new("Tiny Mono", 400, false).write(&p.dir, "fonts/Mono.ttf");
    p.app.vdata.settings.print_font = "Vault Serif".into();
    p.app.vault.as_mut().unwrap().rescan();
    p.app.open_export_dialog(Path::new("Fonty.md"));
    // the scan is a task: the dialog says so until the fonts are in, then what the note gets
    until(&mut p, Show::Modals, "the fonts are looked up and the dialog says which it uses", |p| matches!(&p.app.modal, Some(Modal::Export(d)) if d.fonts.as_ref().is_some_and(|f| !f.pending && !f.line.is_empty())));
    let Some(Modal::Export(d)) = &p.app.modal else { panic!("the dialog closed") };
    let fonts = d.fonts.clone().unwrap();
    assert_eq!(fonts.line, "text Vault Serif (vault, VaultSerif.ttf, bold and italic imitated) (from the vault's settings), code Tiny Mono (vault, Mono.ttf, bold and italic imitated) (from the note)");
    assert_eq!(fonts.warnings.len(), 1, "{:?}", fonts.warnings);
    assert!(fonts.warnings[0].starts_with("`print-font`: the font “Zzz Missing Face” was not found; using Vault Serif"), "{:?}", fonts.warnings);
    assert!(p.shows(Show::Modals, &fonts.warnings[0]) && p.shows(Show::Modals, "Fonts"), "the dialog shows the line and the warning");
    assert!(!p.app.busy.is_running(&crate::fonts::scan::FONT_SCAN) && !p.app.busy_jobs().contains(&"the font scan"));
    // a note without font properties and a vault without a setting: nothing to say
    p.app.vdata.settings.print_font.clear();
    p.app.open_export_dialog(Path::new("Start here.md"));
    until(&mut p, Show::Modals, "the fonts line is made", |p| matches!(&p.app.modal, Some(Modal::Export(d)) if d.fonts.is_some()));
    let Some(Modal::Export(d)) = &p.app.modal else { panic!("the dialog closed") };
    assert!(d.fonts.as_ref().is_some_and(|f| f.line.is_empty() && f.warnings.is_empty() && !f.pending));
    assert!(d.font_fields.values.iter().all(String::is_empty), "the fields are empty: the note says nothing");
    assert!(!p.shows(Show::Modals, "Looking up fonts..."));
}

// spec: PDF-039, PDF-019, PDF-037, JOB-040
#[test]
fn pdf_039_the_export_dialog_has_font_fields_that_start_with_the_note_offer_the_found_families_and_say_what_is_missing() {
    let mut p =
        P::new("export-font-fields", &[("Fonty.md", "---\nprint-font: Vault Serif\nprint-font-sans: Zzz Missing Face\n---\nText\n"), ("Book/Book.md", "---\nprint-font: Vault Serif\n---\n# Book\n"), ("Book/Chapter.md", "# Chapter\n")]);
    crate::fonts::test_fonts::Spec::new("Vault Serif", 400, false).write(&p.dir, "fonts/VaultSerif.ttf");
    crate::fonts::test_fonts::Spec::new("Tiny Mono", 400, false).write(&p.dir, "fonts/Mono.ttf");
    p.app.vdata.settings.print_font_mono = "Tiny Mono".into();
    p.app.vault.as_mut().unwrap().rescan();
    p.app.open_export_dialog(Path::new("Fonty.md"));
    // until the scan is in the list says so, then it offers the families of the vault
    p.look(Show::Modals);
    let Some(Modal::Export(d)) = &p.app.modal else { panic!("the dialog opened") };
    assert_eq!(d.font_fields.values, ["Vault Serif", "Zzz Missing Face", ""], "the fields start with what the note says");
    assert!(d.font_fields.loaded && d.font_values().is_some());
    assert_eq!(d.font_fields.hints[2], "Tiny Mono", "an empty field says what applies: the vault's font");
    until(&mut p, Show::Modals, "the scan is in", |p| matches!(&p.app.modal, Some(Modal::Export(d)) if d.fonts.as_ref().is_some_and(|f| !f.pending && !f.warnings.is_empty())));
    let Some(Modal::Export(d)) = &p.app.modal else { panic!("the dialog closed") };
    assert!(d.font_fields.list.names.iter().any(|n| n == "Vault Serif") && d.font_fields.list.names.iter().any(|n| n == "Tiny Mono"), "{:?}", d.font_fields.list.names);
    // a value that cannot be used is said under the fields, and the dialog shows it
    let warning = d.fonts.as_ref().unwrap().warnings[0].clone();
    assert!(warning.starts_with("`print-font-sans`: the font “Zzz Missing Face” was not found"), "{warning}");
    assert!(p.shows(Show::Modals, &warning));
    // a family is picked from the list ...
    click_control(&mut p, "font:headings:list");
    p.look(Show::Modals);
    click_control(&mut p, "font:headings:pick:Tiny Mono");
    let Some(Modal::Export(d)) = &p.app.modal else { panic!("the dialog closed") };
    assert_eq!(d.font_fields.values[1], "Tiny Mono");
    // ... and the line follows the field: the headings now come from the field, which is the note's entry
    until(&mut p, Show::Modals, "the line is made again", |p| matches!(&p.app.modal, Some(Modal::Export(d)) if d.fonts.as_ref().is_some_and(|f| f.warnings.is_empty() && f.line.contains("headings Tiny Mono"))));
    // ... a typed name is a value too, and a missing one is the warning of PDF-037
    fill(&mut p, "font:code", "Nowhere Mono");
    until(
        &mut p,
        Show::Modals,
        "the missing code font is said",
        |p| matches!(&p.app.modal, Some(Modal::Export(d)) if d.fonts.as_ref().is_some_and(|f| f.warnings.iter().any(|w| w.starts_with("`print-font-mono`: the font “Nowhere Mono” was not found")))),
    );
    // the exported PDF uses the fields, not the properties: with the text field cleared it is Ubuntu Light
    let out = p.dir.join("out/fonty.pdf");
    if let Some(Modal::Export(d)) = &mut p.app.modal {
        d.font_fields.values[0].clear();
        d.path = out.to_string_lossy().into_owned();
    }
    p.click(Show::Modals, "Export");
    until(&mut p, Show::Modals, "the export is done", |p| p.app.modal.is_none() && out.is_file());
    let pdf = std::fs::read(&out).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("UbuntuLight") && !text.contains("VaultSerif"), "the fields, not the properties, set the fonts");
    // a folder's dialog has the fields too and starts with its top note's values (BOOK-022)
    p.app.open_export_folder_dialog(Path::new("Book"));
    p.look(Show::Modals);
    let Some(Modal::Export(d)) = &p.app.modal else { panic!("the dialog opened") };
    assert_eq!(d.font_fields.values, ["Vault Serif", "", ""]);
    assert!(d.rects.iter().any(|(k, _)| k == "font:text"), "a folder's dialog has the font fields");
}

// spec: IMP-002, IMP-056
#[test]
fn dialogs_import_makes_the_notes_and_stays_open_on_a_wrong_folder() {
    let mut p = P::new("import", &[]);
    let outside = test_dir::TestDir::new("dialogs-outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("Meeting notes.txt"), "# Meeting\n\nText from outside\n").unwrap();
    std::fs::write(outside.join("More.txt"), "# More\n").unwrap();
    let (items, notes) = crate::import::items_from_paths(&[outside.join("Meeting notes.txt")]);
    p.app.open_import(items, notes, None);
    p.look(Show::Modals);
    assert!(p.shows(Show::Modals, "Import 1 item"));
    // a folder that can't be used: the dialog stays and says so
    fill(&mut p, "folder", "../outside");
    p.click(Show::Modals, "Import 1 item");
    assert!(matches!(&p.app.modal, Some(Modal::Import(d)) if d.error.is_some()));
    let msg = match &p.app.modal {
        Some(Modal::Import(d)) => d.error.clone().unwrap(),
        _ => unreachable!(),
    };
    assert!(p.shows(Show::Modals, &msg), "{msg}");
    // another file added by its path
    fill(&mut p, "add-path", &outside.join("More.txt").to_string_lossy());
    click_control(&mut p, "add");
    assert!(p.shows(Show::Modals, "Import 2 items"));
    // a new folder, a tag and Import: both notes are in the vault, the dialog is gone
    fill(&mut p, "folder", "Imported/Inbox");
    fill(&mut p, "tags", "from-outside");
    p.click(Show::Modals, "Import 2 items");
    // two notes: the summary says what was made (IMP-056); Close ends it
    assert!(matches!(&p.app.modal, Some(Modal::ImportSummary(s)) if s.notes.len() == 2));
    assert!(p.shows(Show::Modals, "Imported 2 notes"));
    p.click(Show::Modals, "Close");
    assert!(p.app.modal.is_none());
    let a = p.dir.join("Imported/Inbox");
    let mut made: Vec<String> = std::fs::read_dir(&a).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    made.sort();
    assert_eq!(made.len(), 2, "{made:?}");
    let text = std::fs::read_to_string(a.join(&made[1])).unwrap() + std::fs::read_to_string(a.join(&made[0])).unwrap().as_str();
    assert!(text.contains("tags: [from-outside]") && text.contains("[[z_media/") && text.contains("Meeting notes.txt]]"), "{text}");
    // the files themselves were copied into the vault's media folder
    let copies: Vec<PathBuf> = walk_files(&p.dir.join("z_media")).into_iter().filter(|f| f.to_string_lossy().ends_with("Meeting notes.txt")).collect();
    assert_eq!(copies.len(), 1);
    assert_eq!(std::fs::read_to_string(&copies[0]).unwrap(), "# Meeting\n\nText from outside\n");
    assert!(p.app.toasts.iter().any(|(t, _)| t.contains("Imported 2 notes into “Imported/Inbox”")), "{:?}", p.app.toasts);
    assert_eq!(p.app.vdata.state.last_own_folder, "Imported/Inbox");
    assert_eq!(p.app.vdata.state.recent_tags.first().map(String::as_str), Some("from-outside"));
    assert!(p.app.tree.expanded.contains(Path::new("Imported/Inbox")) && p.app.tree.expanded.contains(Path::new("Imported")));
    let acts = p.actions();
    assert!(acts.iter().any(|a| matches!(a, Action::Rescan)));
    assert!(opened(&acts).is_empty(), "the summary opens nothing by itself");
    // Cancel makes nothing
    let (items, notes) = crate::import::items_from_paths(&[outside.join("More.md")]);
    p.app.open_import(items, notes, None);
    p.click(Show::Modals, "Cancel");
    assert!(p.app.modal.is_none());
    assert_eq!(std::fs::read_dir(&a).unwrap().count(), 2);
}

// spec: DRAW-012
#[test]
fn dialogs_convert_again_makes_a_second_drawing_and_open_uses_the_first() {
    let mut p = P::with_files("convert-again", &[("Maps/Map.canvas", crate::app::tests::CANVAS), ("Ideas.md", "# Ideas\n")]);
    let canvas = Path::new("Maps/Map.canvas");
    let first = p.app.convert_canvas(canvas, false).expect("the first conversion");
    assert_eq!(first, Path::new("Maps/Map.excalidraw.md"));
    p.app.drawings.remove(canvas);
    p.app.open(Path::new("Ideas.md"), false);
    // the canvas is opened again: the question names the copy made before
    p.app.open(canvas, false);
    assert!(matches!(&p.app.modal, Some(Modal::ConvertCanvas { existing: Some(e), .. }) if *e == first));
    assert!(p.shows(Show::Modals, "It was converted before: “Maps/Map.excalidraw.md”."));
    // "Open the drawing" opens the copy, no second one
    p.click(Show::Modals, "Open the drawing");
    assert!(p.app.modal.is_none());
    let acts = p.actions();
    assert!(matches!(acts.as_slice(), [Action::Open { rel, .. }] if *rel == first), "{} actions", acts.len());
    // "Convert again" asks for another drawing from the canvas as it is now
    p.app.open(canvas, false);
    p.click(Show::Modals, "Convert again");
    assert!(p.app.modal.is_none());
    let acts = p.actions();
    let [Action::ConvertCanvas { rel, new_tab }] = acts.as_slice() else { panic!("{} actions", acts.len()) };
    assert_eq!(rel, canvas);
    let second = p.app.convert_canvas(rel, *new_tab).expect("the second conversion");
    assert_ne!(second, first);
    assert!(p.dir.join(&first).is_file() && p.dir.join(&second).is_file(), "both drawings exist");
    assert_eq!(std::fs::read_to_string(p.dir.join(canvas)).unwrap(), crate::app::tests::CANVAS, "the canvas is never changed");
}

// spec: MAIL-040
#[test]
fn dialogs_mail_accounts_wrong_entries_are_explained_and_a_good_one_is_saved() {
    let mut p = P::new("mail-accounts", &[]);
    p.app.open_mail_settings();
    p.look(Show::Modals);
    click_control(&mut p, "md:add");
    // nothing typed: the first thing missing is named, and nothing is saved
    click_control(&mut p, "md:done");
    assert!(p.shows(Show::Modals, "Every account needs a server (host name)."));
    assert!(p.app.cfg.mail_accounts.is_empty() && p.app.modal.is_some());
    fill(&mut p, "md:host", "127.0.0.1");
    click_control(&mut p, "md:done");
    assert!(p.shows(Show::Modals, "needs a user name."));
    fill(&mut p, "md:user", "ada");
    fill(&mut p, "md:port", "99999");
    click_control(&mut p, "md:done");
    assert!(p.shows(Show::Modals, "the port must be a number between 1 and 65535."));
    fill(&mut p, "md:port", "1993");
    fill(&mut p, "md:minutes", "often");
    click_control(&mut p, "md:done");
    assert!(p.shows(Show::Modals, "“Sync every” must be a whole number of minutes"));
    assert!(p.app.cfg.mail_accounts.is_empty());
    // the rest is right: saved
    fill(&mut p, "md:minutes", "7");
    if p.app.modal.as_ref().and_then(Modal::as_mail_accounts).is_some_and(|d| !d.mark_read) {
        click_control(&mut p, "md:mark-read");
    }
    fill(&mut p, "md:mark-read-secs", "5");
    fill(&mut p, "md:undo-secs", "0");
    click_control(&mut p, "md:done");
    assert!(p.app.modal.is_none(), "closed");
    assert_eq!(p.app.cfg.mail_accounts.len(), 1);
    let a = &p.app.cfg.mail_accounts[0];
    assert_eq!((a.host.as_str(), a.user.as_str(), a.port), ("127.0.0.1", "ada", 1993));
    assert_eq!((p.app.cfg.mail_sync_minutes, p.app.cfg.mail_mark_read, p.app.cfg.mail_mark_read_secs, p.app.cfg.mail_undo_secs), (7, true, 5, 0));
    // Cancel keeps the account, removing it and saying Done takes it away (the mail on disk stays)
    p.app.open_mail_settings();
    p.look(Show::Modals);
    click_control(&mut p, "md:remove");
    click_control(&mut p, "md:cancel");
    assert!(p.app.modal.is_none() && p.app.cfg.mail_accounts.len() == 1);
    p.app.open_mail_settings();
    p.look(Show::Modals);
    click_control(&mut p, "md:remove");
    click_control(&mut p, "md:done");
    assert!(p.app.modal.is_none() && p.app.cfg.mail_accounts.is_empty());
    assert!(p.app.toasts.iter().any(|(t, _)| t.starts_with("The account was removed.")), "{:?}", p.app.toasts);
}

// ---- the buttons in a footer below the scrolling content (NAV-028)

/// The dialog `id` is open in a window much shorter than it: it stays inside the window, every
/// footer button (by its label) is inside the dialog and the window, and the content scrolls:
/// the control `last` (the last of it) is below the dialog at first and in it after scrolling.
fn footer_in_a_short_window(p: &mut P, height: f32, id: &str, last: &str, buttons: &[&str]) {
    p.size = Vec2::new(900.0, height);
    p.look(Show::Modals);
    let screen = Rect::from_min_size(Pos2::ZERO, p.size);
    let dialog = p.dialog_area(id);
    assert!(screen.contains_rect(dialog), "{id}: the dialog {dialog:?} is not inside the window");
    let mut fold = f32::MAX;
    for b in buttons {
        let r = p.find(Show::Modals, Some(Role::Button), b);
        assert!(dialog.contains_rect(r) && screen.contains_rect(r), "{id}: {b:?} at {r:?} is outside the dialog {dialog:?}");
        fold = fold.min(r.top());
    }
    // what is above the footer is what the person sees of the content
    let seen = |r: Rect| dialog.contains_rect(r) && r.bottom() <= fold;
    let r = p.find(Show::Modals, None, last);
    assert!(!seen(r), "{id}: {last:?} at {r:?} should be below the short dialog {dialog:?} at first");
    let over = dialog.center();
    p.frame(Show::Modals, vec![Event::PointerMoved(over)]);
    for _ in 0..40 {
        p.frame(Show::Modals, vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, -400.0), modifiers: Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel }]);
    }
    let r = p.find(Show::Modals, None, last);
    assert!(seen(r), "{id}: {last:?} at {r:?} did not scroll into the dialog {dialog:?} above the footer at {fold}");
    // the buttons did not move with the content
    for b in buttons {
        let r = p.find(Show::Modals, Some(Role::Button), b);
        assert!(dialog.contains_rect(r), "{id}: {b:?} at {r:?} left the dialog {dialog:?} after scrolling");
    }
}

// spec: NAV-028
#[test]
fn nav_028_mail_accounts_keep_done_and_cancel_in_view_in_a_short_window() {
    let mut p = P::new("footer-mail", &[]);
    p.app.open_mail_settings();
    p.look(Show::Modals);
    click_control(&mut p, "md:add");
    footer_in_a_short_window(&mut p, 420.0, "mail-accounts", "Encryption (OpenPGP and S/MIME)", &["Done", "Cancel"]);
    // a real click on the footer's Cancel works
    p.click(Show::Modals, "Cancel");
    assert!(p.app.modal.is_none());
}

// spec: NAV-028
#[test]
fn nav_028_calendars_keep_done_refresh_and_cancel_in_view_in_a_short_window() {
    let mut p = P::new("footer-cal", &[]);
    let _dir = own_calendar_dir(&mut p, "footer");
    p.app.open_calendar_settings();
    footer_in_a_short_window(&mut p, 420.0, "calendars", "Weeks start on Monday", &["Done", "Refresh now", "Cancel"]);
    p.click(Show::Modals, "Done");
    assert!(p.app.modal.is_none());
}

// spec: NAV-028
#[test]
fn nav_028_import_keeps_import_and_cancel_in_view_in_a_short_window() {
    let mut p = P::new("footer-import", &[]);
    let outside = test_dir::TestDir::new("dialogs-footer-outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("One.md"), "# One\n").unwrap();
    let (items, notes) = crate::import::items_from_paths(&[outside.join("One.md")]);
    p.app.open_import(items, notes, None);
    p.look(Show::Modals);
    // a wrong folder gives an error line: the footer grows and stays in view
    fill(&mut p, "folder", "../outside");
    p.click(Show::Modals, "Import 1 item");
    assert!(matches!(&p.app.modal, Some(Modal::Import(d)) if d.error.is_some()));
    footer_in_a_short_window(&mut p, 300.0, "import", "Drag messages from your mail program, events from a calendar (also Shale's own), or any files onto the window to add more.", &["Import 1 item", "Cancel"]);
    p.click(Show::Modals, "Cancel");
    assert!(p.app.modal.is_none());
}

// spec: NAV-028
#[test]
fn nav_028_data_usage_keeps_refresh_and_the_clear_question_in_view_in_a_short_window() {
    let mut p = P::new("footer-usage", &[]);
    p.app.open_data_usage();
    let id = crate::data_usage::CacheId::MAIL_INDEX;
    p.app.usage.confirm = Some(id);
    let yes = format!("Yes, {}", id.clear_label().to_lowercase());
    let last = crate::data_usage::CacheId::all().last().expect("caches").name();
    footer_in_a_short_window(&mut p, 420.0, "data-usage", last, &["Refresh", &yes, "Cancel"]);
    // the answer works from the footer: Cancel drops the question, the dialog stays
    p.click(Show::Modals, "Cancel");
    assert!(p.app.usage.confirm.is_none() && matches!(p.app.modal, Some(Modal::DataUsage)));
    assert!(!p.shows(Show::Modals, &yes));
}

// spec: NAV-028
#[test]
fn nav_028_event_dialog_keeps_save_and_cancel_in_view_in_a_short_window() {
    let (mut p, src, _dir) = with_calendar("footer-evt");
    new_event_dialog(&mut p);
    footer_in_a_short_window(&mut p, 320.0, "event", "Time zone", &["Save", "Cancel"]);
    // a real click on the footer's Save saves the event typed above, and closes the dialog
    assert!(stored(&src).is_empty());
    p.click(Show::Modals, "Save");
    until(&mut p, Show::Modals, "the event is saved", |p| p.app.modal.is_none());
    let evs = stored(&src);
    assert_eq!((evs.len(), evs[0].summary.as_str()), (1, "Moves"));
    // and Cancel closes it without saving
    new_event_dialog(&mut p);
    footer_in_a_short_window(&mut p, 320.0, "event", "Time zone", &["Save", "Cancel"]);
    p.click(Show::Modals, "Cancel");
    assert!(p.app.modal.is_none());
    assert_eq!(stored(&src).len(), 1);
}

// spec: NAV-028
#[test]
fn nav_028_event_dialog_saves_with_ctrl_enter_and_a_date_picker_in_a_short_window() {
    let (mut p, src, _dir) = with_calendar("footer-evt-keys");
    new_event_dialog(&mut p);
    p.size = Vec2::new(900.0, 320.0);
    // a date picker of the content still works in the short dialog, and moves the end with it
    click_control(&mut p, "pick:start-date");
    let month = event_fields(&p).0[..7].to_string();
    click_control(&mut p, &format!("pick-day:{month}-20"));
    let (start, start_time, end, _) = event_fields(&p);
    assert_eq!((start, end), (format!("{month}-20"), format!("{month}-20")));
    // Ctrl+Enter saves, wherever the keyboard is
    assert!(stored(&src).is_empty());
    let key = |pressed| Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Modifiers::COMMAND };
    p.look(Show::Modals);
    p.frame(Show::Modals, vec![Event::ModifiersChanged(Modifiers::COMMAND), key(true)]);
    p.frame(Show::Modals, vec![key(false), Event::ModifiersChanged(Modifiers::NONE)]);
    until(&mut p, Show::Modals, "the event is saved", |p| p.app.modal.is_none());
    let evs = stored(&src);
    assert_eq!(evs.len(), 1);
    assert_eq!(evs[0].summary, "Moves");
    let day = crate::time::days_from_civil(month[..4].parse().unwrap(), month[5..].parse().unwrap(), 20);
    let (hh, mm): (i64, i64) = (start_time[..2].parse().unwrap(), start_time[3..].parse().unwrap());
    assert_eq!(evs[0].start, crate::time::local_to_utc(day, hh * 3600 + mm * 60), "saved on the day that was picked");
}

// spec: NAV-028
#[test]
fn nav_028_event_dialog_shows_a_running_save_in_the_footer_and_stays_open_until_it_is_done() {
    let (mut p, src, _dir) = with_calendar("footer-evt-saving");
    new_event_dialog(&mut p);
    // a save that has not finished: the dialog holds it, like the one `Save` starts
    let job: crate::calendar::store::Job = std::sync::Arc::new(std::sync::Mutex::new(None));
    let Some(d) = p.app.modal.as_mut().and_then(Modal::as_event_mut) else { panic!("no dialog") };
    d.job = Some(job.clone());
    p.size = Vec2::new(900.0, 320.0);
    p.look(Show::Modals);
    let dialog = p.dialog_area("event");
    let saving = p.find(Show::Modals, None, &format!("Saving to “{}”…", src.name));
    let save = p.find(Show::Modals, Some(Role::Button), "Save");
    assert!(dialog.contains_rect(saving) && dialog.contains_rect(save), "the line {saving:?} and Save {save:?} are in the footer of the short dialog {dialog:?}");
    // Esc and a click outside do not close it while the save runs; the buttons do not answer
    p.key(Show::Modals, Key::Escape);
    p.click_rect(Show::Modals, Rect::from_center_size(Pos2::new(5.0, 5.0), Vec2::splat(4.0)), PointerButton::Primary);
    p.click_rect(Show::Modals, save, PointerButton::Primary);
    assert!(p.app.modal.as_ref().and_then(Modal::as_event).is_some_and(|d| d.is_saving()));
    assert!(stored(&src).is_empty());
    // the save is done: the dialog closes and says so
    *job.lock().unwrap() = Some(Ok("Saved “Moves”".into()));
    until(&mut p, Show::Modals, "the dialog closes", |p| p.app.modal.is_none());
    assert!(p.app.toasts.iter().any(|(t, _)| t == "Saved “Moves”"), "{:?}", p.app.toasts);
    assert_eq!(p.app.cal.last_event_calendar.as_deref(), Some(src.id.as_str()));
}

// spec: NAV-028
#[test]
fn nav_028_feed_accounts_keep_sign_in_and_close_in_view_in_a_short_window() {
    let mut p = P::new("footer-social", &[]);
    p.app.open_social_accounts();
    footer_in_a_short_window(&mut p, 300.0, "social-accounts", crate::social::mastodon::SCOPE_NOTICE, &["Sign in", "Close"]);
    // a real click on the footer's Sign in checks the input and says what is missing, in the footer
    p.click(Show::Modals, "Sign in");
    let Some(d) = p.app.modal.as_ref().and_then(Modal::as_social) else { panic!("the dialog closed") };
    let error = d.error.clone().expect("an error");
    assert!(error.contains("server"), "{error}");
    assert!(p.shows(Show::Modals, &error));
    // the error took a line of the footer: the buttons are still inside the dialog
    let dialog = p.dialog_area("social-accounts");
    for b in ["Sign in", "Close"] {
        let r = p.find(Show::Modals, Some(Role::Button), b);
        assert!(dialog.contains_rect(r), "{b:?} at {r:?} is outside the dialog {dialog:?}");
    }
    // Close closes it
    p.click(Show::Modals, "Close");
    assert!(p.app.modal.is_none());
}

// spec: NAV-028
#[test]
fn nav_028_export_to_pdf_keeps_export_and_cancel_in_view_in_a_short_window() {
    let mut p = P::new("footer-export", &[]);
    p.app.open_export_dialog(Path::new("Start here.md"));
    footer_in_a_short_window(&mut p, 300.0, "export-pdf", "Open the PDF after exporting", &["Export", "Cancel"]);
    // a real click on the footer's Export writes the PDF and closes the dialog
    let target = p.dir.join("exports/Start here.pdf");
    assert!(!target.exists());
    p.click(Show::Modals, "Export");
    until(&mut p, Show::Modals, "the export has saved the PDF", |p| p.app.modal.is_none());
    assert!(std::fs::read(&target).unwrap().starts_with(b"%PDF"));
    // Cancel closes it without writing
    p.app.open_export_dialog(Path::new("Notes and links.md"));
    p.click(Show::Modals, "Cancel");
    assert!(p.app.modal.is_none() && !p.dir.join("exports/Notes and links.pdf").exists());
}

/// The most that may lie between the last line of a dialog's content and its footer's buttons:
/// the separator with an item gap (NAV-042) on each side, and the line gap of the last line. It
/// was 20 points before the raster (4-point item gaps, no line gap).
const FOOTER_GAP_MAX: f32 = 30.0;

// spec: NAV-028
#[test]
fn nav_028_import_has_no_empty_band_between_its_content_and_its_footer() {
    let mut p = P::new("band-import", &[]);
    let outside = test_dir::TestDir::new("dialogs-band-outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("One.md"), "# One\n").unwrap();
    let (items, notes) = crate::import::items_from_paths(&[outside.join("One.md")]);
    p.app.open_import(items, notes, None);
    // the dialog fits the window: from the first frames on, the last line of the content is
    // followed by the footer's separator and the buttons, nothing more (the content is measured
    // taller in the first frames, and the window must not keep that size)
    for n in 0..12 {
        p.look(Show::Modals);
        let last = p.find(Show::Modals, None, "Drag messages from your mail program, events from a calendar (also Shale's own), or any files onto the window to add more.");
        let import = p.find(Show::Modals, Some(Role::Button), "Import 1 item");
        let gap = import.top() - last.bottom();
        assert!(gap < FOOTER_GAP_MAX, "frame {n}: {gap} px between the last line {last:?} and the buttons {import:?}");
    }
    // and the content is not a pixel taller than the room it has, so it does not scroll (and
    // shows no scroll bar): a turn of the wheel moves nothing
    let top = p.find(Show::Modals, None, "Drag messages from your mail program, events from a calendar (also Shale's own), or any files onto the window to add more.").top();
    let over = p.dialog_area("import").center();
    p.frame(Show::Modals, vec![Event::PointerMoved(over)]);
    for _ in 0..5 {
        p.frame(Show::Modals, vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, -50.0), modifiers: Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel }]);
    }
    let after = p.find(Show::Modals, None, "Drag messages from your mail program, events from a calendar (also Shale's own), or any files onto the window to add more.").top();
    assert_eq!(top, after, "the content scrolled");
}

// spec: NAV-028
#[test]
fn nav_028_import_opened_again_with_one_item_has_no_empty_band_left_from_many() {
    let mut p = P::new("band-import-again", &[]);
    let outside = test_dir::TestDir::new("dialogs-band-again-outside");
    std::fs::create_dir_all(&outside).unwrap();
    let many: Vec<_> = (0..12)
        .map(|i| {
            let f = outside.join(format!("Note {i}.md"));
            std::fs::write(&f, format!("# Note {i}\n")).unwrap();
            f
        })
        .collect();
    let (items, mut notes) = crate::import::items_from_paths(&many);
    // a line for each thing that could not be read makes the dialog tall
    notes.extend((0..12).map(|i| format!("Skipped file {i}")));
    p.app.open_import(items, notes, None);
    p.look(Show::Modals);
    p.look(Show::Modals);
    let tall = p.dialog_area("import");
    // closed, and a while later opened again with one item: the dialog comes back where it was
    // left, but not as tall as it was with the many lines
    p.app.modal = None;
    for _ in 0..5 {
        p.look(Show::Modals);
    }
    let (items, notes) = crate::import::items_from_paths(&[many[0].clone()]);
    p.app.open_import(items, notes, None);
    let last_line = "Drag messages from your mail program, events from a calendar (also Shale's own), or any files onto the window to add more.";
    for n in 0..12 {
        p.look(Show::Modals);
        let last = p.find(Show::Modals, None, last_line);
        let import = p.find(Show::Modals, Some(Role::Button), "Import 1 item");
        let gap = import.top() - last.bottom();
        assert!(gap < FOOTER_GAP_MAX, "frame {n}: {gap} px between the last line {last:?} and the buttons {import:?} (the dialog was {tall:?} with many lines)");
    }
    let short = p.dialog_area("import");
    assert!(short.height() < tall.height() - 100.0, "{tall:?} with many lines, {short:?} with one");
    assert_eq!(short.min, tall.min, "it comes back where it was");
}

/// A handbook of the BOOK convention in a vault, with a note beside it.
const BOOK_FILES: &[(&str, &str)] = &[
    ("Handbook/index.md", "---\ntitle: The Handbook\n---\nStart with [[Getting started]].\n"),
    ("Handbook/Getting started.md", "# Getting started\n\n## First steps\n\nDo things.\n"),
    ("Handbook/Writing/Lists.md", "## Bullets\n\n- one\n"),
    ("Handbook/Draft.md", "---\nexport: false\n---\nsecret\n"),
    ("Top.md", "beside the handbook\n"),
];

// spec: BOOK-010, BOOK-013
#[test]
fn book_010_the_menus_of_a_folder_and_of_the_vault_open_the_dialog_for_the_book() {
    let mut p = P::with_files("book-menus", BOOK_FILES);
    p.app.tree.expanded.clear();
    let r = p.row("Handbook");
    p.click_rect(Show::Files, r, PointerButton::Secondary);
    p.actions();
    p.click(Show::Files, "Export to PDF…");
    let a = p.actions();
    assert!(matches!(a.as_slice(), [Action::ExportFolder(f)] if f == Path::new("Handbook")), "{} actions", a.len());
    p.app.actions = a;
    p.app.process_actions();
    let Some(Modal::Export(d)) = &p.app.modal else { panic!("the export dialog opens") };
    assert!(d.book.is_some() && !d.drawing && d.tex.is_some() && !d.latex(), "on the built-in engine, with the choice of a LaTeX template (BOOK-013)");
    assert_eq!(Path::new(&d.path), p.dir.join("exports/Handbook.pdf"), "<vault>/exports/<folder name>.pdf");
    // the menu of the vault, at the empty place under the tree
    p.app.modal = None;
    p.frame(Show::Files, vec![]);
    p.click_rect(Show::Files, Rect::from_center_size(Pos2::new(60.0, 2000.0), Vec2::new(8.0, 8.0)), PointerButton::Secondary);
    p.actions();
    p.click(Show::Files, "Export to PDF…");
    let a = p.actions();
    assert!(matches!(a.as_slice(), [Action::ExportFolder(f)] if f.as_os_str().is_empty()), "{} actions", a.len());
    p.app.actions = a;
    p.app.process_actions();
    let Some(Modal::Export(d)) = &p.app.modal else { panic!("the export dialog opens") };
    let vault_name = p.dir.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(Path::new(&d.path), p.dir.join("exports").join(format!("{vault_name}.pdf")), "for the vault: its name");
    assert!(d.book.as_ref().is_some_and(|b| b.plan.is_ok()));
}

// spec: BOOK-010, BOOK-013
#[test]
fn book_010_the_dialog_has_the_options_of_a_book_and_the_reading_order_to_check() {
    let mut p = P::with_files("book-order", BOOK_FILES);
    p.app.open_export_folder_dialog(Path::new("Handbook"));
    assert!(p.shows(Show::Modals, "Export the folder “Handbook” to PDF"));
    for text in ["Title page", "Table of contents", "Each note on a new page", "Page numbers"] {
        assert!(p.shows(Show::Modals, text), "{text}");
    }
    assert!(p.shows(Show::Modals, "Engine") && p.shows(Show::Modals, "LaTeX template"), "the engine choice of BOOK-013");
    assert!(!p.shows(Show::Modals, "Getting started"), "the reading order is folded");
    p.click(Show::Modals, "Reading order");
    // the tree as numbered, a note that is left out greyed and without a number
    for line in ["1  Getting started", "2  Writing", "2.1  Lists", "Draft  (left out: export: false)"] {
        assert!(p.shows(Show::Modals, line), "{line}");
    }
    // the box "Each note on a new page" is on, and a click turns it off; so does Title page
    let Some(Modal::Export(d)) = &p.app.modal else { panic!() };
    assert!(d.opts.new_page_each && d.opts.title && d.opts.toc);
    p.click(Show::Modals, "Each note on a new page");
    p.click(Show::Modals, "Title page");
    let Some(Modal::Export(d)) = &p.app.modal else { panic!() };
    assert!(!d.opts.new_page_each && !d.opts.title);
}

// spec: BOOK-010
#[test]
fn book_010_export_runs_as_a_job_and_saves_the_book_where_asked() {
    let mut p = P::with_files("book-job", BOOK_FILES);
    p.app.open_export_folder_dialog(Path::new("Handbook"));
    p.look(Show::Modals);
    p.click(Show::Modals, "Export");
    let target = p.dir.join("exports/Handbook.pdf");
    until(&mut p, Show::Modals, "the book is exported and the dialog closes", |p| p.app.modal.is_none());
    let bytes = std::fs::read(&target).unwrap();
    assert!(bytes.starts_with(b"%PDF") && String::from_utf8_lossy(&bytes).contains("/Type /Outlines"), "a PDF with bookmarks");
    assert!(p.app.toasts.iter().any(|(t, _)| t.starts_with("Exported to") && t.contains("Handbook.pdf")), "{:?}", p.app.toasts);
    // spec: NOTIF-182 (the file is named, not the folders of this computer)
    assert!(p.app.toasts.iter().filter(|(t, _)| t.starts_with("Exported to")).all(|(t, _)| !t.contains(&std::env::temp_dir().display().to_string())), "{:?}", p.app.toasts);
    assert!(p.app.vault.as_ref().unwrap().exists("exports/Handbook.pdf", None), "the export shows up in the vault");
    // a place that cannot be written: the dialog stays with the reason
    std::fs::write(p.dir.join("in-the-way"), "a file").unwrap();
    p.app.open_export_folder_dialog(Path::new("Handbook"));
    p.look(Show::Modals);
    if let Some(Modal::Export(d)) = &mut p.app.modal {
        d.path = p.dir.join("in-the-way/out.pdf").to_string_lossy().into_owned();
    }
    p.click(Show::Modals, "Export");
    until(&mut p, Show::Modals, "the failure is shown", |p| matches!(&p.app.modal, Some(Modal::Export(d)) if d.error.is_some()));
    let Some(Modal::Export(d)) = &p.app.modal else { panic!("the dialog closed") };
    assert!(d.error.as_deref().unwrap().contains("Could not create the folder"), "{:?}", d.error);
    assert!(d.book.as_ref().is_some_and(|b| !b.working()), "the job has ended");
}

// spec: BOOK-010
#[test]
fn book_010_a_folder_without_notes_says_so_and_cannot_be_exported() {
    let mut p = P::with_files("book-none", &[("Empty/pic.png", "x"), ("Top.md", "x\n")]);
    p.app.open_export_folder_dialog(Path::new("Empty"));
    assert!(p.shows(Show::Modals, "“Empty” has no notes to export"));
    p.click(Show::Modals, "Export");
    assert!(matches!(&p.app.modal, Some(Modal::Export(d)) if !d.book.as_ref().unwrap().working()), "Export is disabled: no job");
    assert!(!p.dir.join("exports").exists());
    p.click(Show::Modals, "Cancel");
    assert!(p.app.modal.is_none());
}

// spec: BOARD-030, BOARD-031
#[test]
fn board_030_the_export_of_a_board_note_opens_the_dialog_of_the_board_and_saves_the_pdf_where_asked() {
    let mut p = P::with_files("board-export", &[("Board.md", "---\ntype: board\n---\n## Todo\nquery: status:todo\n"), ("Alpha.md", "---\nstatus: todo\n---\nalphabody\n"), ("Ideas.md", "# Ideas\n\nA plain note.\n")]);
    // a note that is no board has the dialog of a note
    p.app.open_export_dialog(Path::new("Ideas.md"));
    assert!(matches!(&p.app.modal, Some(Modal::Export(d)) if d.book.is_none()));
    p.app.modal = None;
    p.app.open_export_dialog(Path::new("Board.md"));
    p.look(Show::Modals);
    assert!(p.shows(Show::Modals, "Export the board “Board” to PDF"));
    let Some(Modal::Export(d)) = &p.app.modal else { panic!("the export dialog opens") };
    assert!(d.book.as_ref().is_some_and(|b| b.board && b.plan.is_ok()) && d.tex.is_some() && !d.latex(), "the built-in engine until the person chooses LaTeX (BOARD-031)");
    assert_eq!(Path::new(&d.path), p.dir.join("exports/Board.pdf"));
    assert!(p.shows(Show::Modals, "LaTeX template"), "the engine choice (BOARD-031)");
    p.click(Show::Modals, "Reading order");
    for line in ["1  Todo", "1.1  Alpha"] {
        assert!(p.shows(Show::Modals, line), "{line}");
    }
    p.click(Show::Modals, "Export");
    until(&mut p, Show::Modals, "the board is exported and the dialog closes", |p| p.app.modal.is_none());
    let bytes = std::fs::read(p.dir.join("exports/Board.pdf")).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(bytes.starts_with(b"%PDF") && text.contains("/MediaBox [0 0 842.00 595.00]") && text.contains("/MediaBox [0 0 595.00 842.00]"), "landscape pages for the board, portrait for the notes");
}

// spec: DOCX-001
#[test]
fn docx_001_the_menu_of_a_note_in_the_file_tree_opens_the_word_dialog_and_other_files_have_no_entry() {
    let mut p = P::with_files("docx-menu", &[("Ideas.md", "# Ideas\n\nA plain note.\n"), ("Sketch.excalidraw.md", "x"), ("Pic.png", "x"), ("Box/inside.md", "x\n")]);
    p.app.tree.expanded.clear();
    let r = p.row("Ideas");
    p.click_rect(Show::Files, r, PointerButton::Secondary);
    p.actions();
    assert!(p.shows(Show::Files, "Export to PDF…") && p.shows(Show::Files, "Export to Word…"));
    p.click(Show::Files, "Export to Word…");
    let a = p.actions();
    assert!(matches!(a.as_slice(), [Action::ExportDocx(r)] if r == Path::new("Ideas.md")), "{} actions", a.len());
    p.app.actions = a;
    p.app.process_actions();
    let Some(Modal::ExportDocx(d)) = &p.app.modal else { panic!("the Word dialog opens") };
    assert_eq!((Path::new(&d.path), d.rel.as_path(), d.toc, d.original.is_none()), (p.dir.join("exports/Ideas.docx").as_path(), Path::new("Ideas.md"), true, true), "<vault>/exports/<note name>.docx");
    assert!(p.shows(Show::Modals, "Export “Ideas” to Word") && p.shows(Show::Modals, "Table of contents") && p.shows(Show::Modals, "Open the file afterwards") && !p.shows(Show::Modals, "Use the original Word file as the template"));
    // a drawing has the PDF entry, a picture, a folder and the vault have none for Word
    p.app.modal = None;
    for (row, pdf) in [("Sketch", true), ("Pic.png", false)] {
        let r = p.row(row);
        p.click_rect(Show::Files, r, PointerButton::Secondary);
        p.actions();
        assert_eq!(p.shows(Show::Files, "Export to PDF…"), pdf, "{row}");
        assert!(!p.shows(Show::Files, "Export to Word…"), "{row}");
        p.frame(Show::Files, vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        p.look(Show::Files);
    }
    let r = p.row("Box");
    p.click_rect(Show::Files, r, PointerButton::Secondary);
    p.actions();
    assert!(p.shows(Show::Files, "Export to PDF…") && !p.shows(Show::Files, "Export to Word…"), "a folder is a book of PDFs only");
    // the dialog is only for notes: a drawing, a picture and a note that is not there open none
    p.app.modal = None;
    for rel in ["Sketch.excalidraw.md", "Pic.png", "Missing.md"] {
        p.app.open_docx_export_dialog(Path::new(rel));
        assert!(p.app.modal.is_none(), "{rel}");
    }
}

// spec: DOCX-001, SEC-094
#[test]
fn docx_001_the_dialog_takes_the_contents_box_of_the_pdf_dialog_and_the_original_of_the_source_property() {
    let mut p =
        P::with_files("docx-opens", &[("A.md", "---\nprint-toc: false\n---\n# A\n"), ("Imports/Old.docx", "x"), ("B.md", "---\nsource: \"[[Imports/Old.docx]]\"\n---\n# B\n"), ("C.md", "---\nsource: \"[[Imports/Gone.docx]]\"\n---\n# C\n")]);
    p.app.open_docx_export_dialog(Path::new("A.md"));
    let Some(Modal::ExportDocx(d)) = &p.app.modal else { panic!() };
    assert!(!d.toc, "print-toc: false, as the PDF dialog has it (PDF-008, PDF-013)");
    p.app.open_docx_export_dialog(Path::new("B.md"));
    {
        let Some(Modal::ExportDocx(d)) = &p.app.modal else { panic!() };
        assert!(d.toc && d.use_original && d.original.as_deref() == Some(Path::new("Imports/Old.docx")));
    }
    assert!(p.shows(Show::Modals, "Use the original Word file as the template"));
    assert!(p.shows(Show::Modals, "Template: Imports/Old.docx"), "the file name is shown plainly (SEC-094)");
    p.app.open_docx_export_dialog(Path::new("C.md"));
    let Some(Modal::ExportDocx(d)) = &p.app.modal else { panic!() };
    assert!(d.original.is_none() && !d.use_original, "the original is gone: no box");
    assert!(!p.shows(Show::Modals, "Use the original Word file as the template"));
}

// spec: DOCX-001
#[test]
fn docx_001_without_pandoc_the_dialog_says_so_and_export_does_nothing() {
    let mut p = P::with_files("docx-nopandoc", &[("Ideas.md", "# Ideas\n")]);
    p.app.cfg.pandoc_path = p.dir.join("no-such-pandoc").to_string_lossy().into_owned();
    p.app.open_docx_export_dialog(Path::new("Ideas.md"));
    assert!(p.shows(Show::Modals, "pandoc was not found (Settings → Import)"));
    p.click(Show::Modals, "Export");
    assert!(matches!(&p.app.modal, Some(Modal::ExportDocx(d)) if !d.working() && d.error.is_none()), "no job, no error");
    assert!(!p.dir.join("exports").exists());
    // the Word import's setting is not needed: it is off by default
    assert!(!p.app.cfg.docx_import);
    p.click(Show::Modals, "Cancel");
    assert!(p.app.modal.is_none());
}

// spec: DOCX-002
#[test]
fn docx_002_export_runs_as_a_job_saves_the_file_where_asked_scans_the_vault_and_closes() {
    if crate::import::docx::locate("").is_none() {
        eprintln!("skipping: pandoc is not installed here");
        return;
    }
    let mut p = P::with_files("docx-run", &[("Report.md", "---\nprint-paper: Letter\n---\n# Report\n\nHello **world** from the saved note.\n"), ("Other.md", "x\n")]);
    p.app.open(Path::new("Report.md"), false);
    // typing that is not saved yet is exported too
    p.app.notes.get_mut(Path::new("Report.md")).unwrap().text.push_str("\nAnd unsaved typing.\n");
    p.app.open_docx_export_dialog(Path::new("Report.md"));
    p.look(Show::Modals);
    let target = p.dir.join("exports/Report.docx");
    assert!(matches!(&p.app.modal, Some(Modal::ExportDocx(d)) if Path::new(&d.path) == target));
    p.click(Show::Modals, "Export");
    until(&mut p, Show::Modals, "the file is exported and the dialog closes", |p| p.app.modal.is_none());
    let bytes = std::fs::read(&target).unwrap();
    let files = crate::unpack::read_zip_files(&bytes).unwrap();
    let doc = String::from_utf8(files.into_iter().find(|(n, _)| n == "word/document.xml").unwrap().1).unwrap();
    assert!(doc.contains("Hello") && doc.contains("unsaved typing") && doc.contains("<w:pgSz w:w=\"12240\" w:h=\"15840\"/>"), "{doc}");
    assert!(p.app.toasts.iter().any(|(t, _)| t.starts_with("Exported to") && t.contains("Report.docx")), "{:?}", p.app.toasts);
    // spec: NOTIF-182 (the file is named, not the folders of this computer)
    assert!(p.app.toasts.iter().filter(|(t, _)| t.starts_with("Exported to")).all(|(t, _)| !t.contains(&std::env::temp_dir().display().to_string())), "{:?}", p.app.toasts);
    assert!(p.app.vault.as_ref().unwrap().exists("exports/Report.docx", None), "the vault is scanned again: the file shows up");
    // the box Open the file afterwards opens it with the system's program
    let opener = crate::opener::FakeXdgOpen::install();
    p.app.open_docx_export_dialog(Path::new("Report.md"));
    p.look(Show::Modals);
    if let Some(Modal::ExportDocx(d)) = &mut p.app.modal {
        d.path = p.dir.join("exports/Again.docx").to_string_lossy().into_owned();
    }
    p.click(Show::Modals, "Open the file afterwards");
    p.click(Show::Modals, "Export");
    until(&mut p, Show::Modals, "the second export is done", |p| p.app.modal.is_none());
    let calls = opener.calls(1);
    assert!(calls[0].last().is_some_and(|f| f.ends_with("Again.docx")), "{calls:?}");
    // a place that cannot be written: the dialog stays with the reason, nothing is written
    std::fs::write(p.dir.join("in-the-way"), "a file").unwrap();
    p.app.open_docx_export_dialog(Path::new("Other.md"));
    p.look(Show::Modals);
    if let Some(Modal::ExportDocx(d)) = &mut p.app.modal {
        d.path = p.dir.join("in-the-way/out.docx").to_string_lossy().into_owned();
    }
    p.click(Show::Modals, "Export");
    until(&mut p, Show::Modals, "the failure is shown", |p| matches!(&p.app.modal, Some(Modal::ExportDocx(d)) if d.error.is_some()));
    let Some(Modal::ExportDocx(d)) = &p.app.modal else { panic!("the dialog closed") };
    assert!(d.error.as_deref().unwrap().contains("Could not create the folder") && !d.working(), "{:?}", d.error);
    // no place at all
    if let Some(Modal::ExportDocx(d)) = &mut p.app.modal {
        d.path = "  ".into();
    }
    p.click(Show::Modals, "Export");
    assert!(p.shows(Show::Modals, "Choose where to save the Word file"));
    p.click(Show::Modals, "Cancel");
    assert!(p.app.modal.is_none() && !p.dir.join("in-the-way/out.docx").exists());
}

// spec: DOCX-002
#[cfg(unix)]
#[test]
fn docx_002_a_pandoc_that_fails_leaves_the_dialog_open_with_its_first_error_line_and_writes_nothing() {
    let mut p = P::with_files("docx-fail", &[("Ideas.md", "# Ideas\n")]);
    let fake = p.dir.join("fake-pandoc");
    crate::test_exec::write_script(&fake, "#!/bin/sh\necho 'pandoc: it cannot do that' >&2\nexit 2\n");
    p.app.cfg.pandoc_path = fake.to_string_lossy().into_owned();
    p.app.open_docx_export_dialog(Path::new("Ideas.md"));
    assert!(p.shows(Show::Modals, &format!("pandoc: {}", fake.display())), "the line says where pandoc was found");
    p.click(Show::Modals, "Export");
    until(&mut p, Show::Modals, "the failure is shown", |p| matches!(&p.app.modal, Some(Modal::ExportDocx(d)) if d.error.is_some()));
    let Some(Modal::ExportDocx(d)) = &p.app.modal else { panic!() };
    assert_eq!(d.error.as_deref(), Some("pandoc has no default reference document: pandoc: it cannot do that"));
    assert!(!d.working() && !p.dir.join("exports").exists(), "nothing is written, not even the folder");
    assert!(p.shows(Show::Modals, "pandoc has no default reference document"));
    // Cancel while it works stops it, a second Cancel closes the dialog
    std::fs::write(&fake, "#!/bin/sh\nsleep 30\n").unwrap();
    p.click(Show::Modals, "Export");
    assert!(matches!(&p.app.modal, Some(Modal::ExportDocx(d)) if d.working()));
    p.click(Show::Modals, "Cancel");
    assert!(matches!(&p.app.modal, Some(Modal::ExportDocx(d)) if !d.working()), "the first Cancel stops the export");
    p.click(Show::Modals, "Cancel");
    assert!(p.app.modal.is_none());
}

/// A mail note of a thread, as an import writes it.
fn thread_note(id: &str, date: &str, root: &str) -> String {
    format!("---\ntype: email\nsubject: \"{id}\"\nfrom: \"Ann <ann@x.example>\"\ndate: {date}\nmessage-id: \"<{id}@h>\"\nthread-id: \"<{root}@h>\"\n---\n\n# {id}\n")
}

fn mail_items(raw: Vec<u8>) -> Vec<crate::import::Item> {
    vec![crate::import::eml_item(raw, None)]
}

/// The notes of the folder whose name has `part`.
fn made_in(p: &P, folder: &str, part: &str) -> Vec<String> {
    std::fs::read_dir(p.dir.join(folder)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(part)).collect()
}

// spec: IMP-068, IMP-069
#[test]
fn imp_068_a_reply_shows_continues_with_a_tick_box_and_the_folder_follows_unless_a_path_is_typed() {
    use crate::thread_tests::{eml, D17};
    let mut p = P::with_files("continues", &[("addons/Mail/Project/2026/11/2026-11-16 Plan.md", &thread_note("a", "2026-11-16 12:00", "a")), ("Other/Else.md", "# Else\n")]);
    p.app.open_import(mail_items(eml("b@h", D17, "Re: Plan", Some("a@h"), &["a@h"])), vec![], None);
    p.look(Show::Modals);
    assert!(p.shows(Show::Modals, "Continues") && p.shows(Show::Modals, "[[2026-11-16 Plan]]"));
    let Some(Modal::Import(d)) = &p.app.modal else { panic!("no dialog") };
    assert_eq!(d.folder, "Project", "the folder of the matched note below the mail folder, without its year and month (IMP-069, IMP-006)");
    assert!(d.items[0].continues.as_ref().is_some_and(|c| c.on), "ticked");
    // a path typed by hand wins, also when the tick box is clicked afterwards
    fill(&mut p, "folder", "Other");
    click_control(&mut p, "continues:0");
    click_control(&mut p, "continues:0");
    let Some(Modal::Import(d)) = &p.app.modal else { panic!() };
    assert_eq!((d.folder.as_str(), d.items[0].continues.as_ref().unwrap().on), ("Other", true));
    // unticked: the note is written with its ids but no link, and the old note is not touched
    click_control(&mut p, "continues:0");
    p.click(Show::Modals, "Import 1 item");
    assert!(p.app.modal.is_none());
    let made = made_in(&p, "addons/Mail/Other/2026/11", "Re");
    assert_eq!(made.len(), 1, "{made:?}");
    let text = std::fs::read_to_string(p.dir.join("addons/Mail/Other/2026/11").join(&made[0])).unwrap();
    assert!(text.contains("thread-id: \"<a@h>\"") && !text.contains("previous:"), "{text}");
    assert!(!std::fs::read_to_string(p.dir.join("addons/Mail/Project/2026/11/2026-11-16 Plan.md")).unwrap().contains("next:"));
}

// spec: IMP-069
#[test]
fn imp_069_a_folder_that_was_dropped_on_wins_over_the_matched_folder() {
    use crate::thread_tests::{eml, D17};
    let mut p = P::with_files("continues-zone", &[("addons/Mail/Project/2026/11/2026-11-16 Plan.md", &thread_note("a", "2026-11-16 12:00", "a")), ("Other/Else.md", "# Else\n")]);
    p.app.open_import(mail_items(eml("b@h", D17, "Re: Plan", Some("a@h"), &["a@h"])), vec![], Some((PathBuf::from("addons/Mail/Other"), None)));
    let Some(Modal::Import(d)) = &p.app.modal else { panic!("no dialog") };
    assert_eq!(d.folder, "Other");
    assert!(d.items[0].continues.is_some(), "it still offers the continuation");
}

// spec: IMP-071
#[test]
fn imp_071_an_older_mail_asks_to_keep_the_thread_in_date_order_and_leave_the_chain_changes_nothing() {
    use crate::thread_tests::{eml, D17};
    let files = [("addons/Mail/2026/11/2026-11-16 A.md", thread_note("a", "2026-11-16 12:00", "a")), ("addons/Mail/2026/11/2026-11-18 C.md", thread_note("c", "2026-11-18 12:00", "a"))];
    let mut p = P::with_files("older", &[(files[0].0, &files[0].1), (files[1].0, &files[1].1)]);
    p.app.open_import(mail_items(eml("b@h", D17, "Middle", Some("a@h"), &["a@h"])), vec![], None);
    p.look(Show::Modals);
    assert!(p.shows(Show::Modals, "Keep the thread in date order? This changes the previous and next of 2 notes."));
    // Leave the chain: written without links, the two notes are as they were
    click_control(&mut p, "continues-leave:0");
    p.click(Show::Modals, "Import 1 item");
    assert!(p.app.modal.is_none());
    let made = made_in(&p, "addons/Mail/2026/11", "Middle");
    assert_eq!(made.len(), 1, "{made:?}");
    let t = std::fs::read_to_string(p.dir.join("addons/Mail/2026/11").join(&made[0])).unwrap();
    assert!(!t.contains("previous:") && !t.contains("next:"), "{t}");
    for (f, text) in &files {
        assert_eq!(&std::fs::read_to_string(p.dir.join(f)).unwrap(), text, "{f} is untouched");
    }
}

// spec: IMP-071
#[test]
fn imp_071_update_puts_the_older_mail_in_its_place_and_saves_open_notes_first() {
    use crate::thread_tests::{eml, D17};
    let files = [("addons/Mail/2026/11/2026-11-16 A.md", thread_note("a", "2026-11-16 12:00", "a")), ("addons/Mail/2026/11/2026-11-18 C.md", thread_note("c", "2026-11-18 12:00", "a"))];
    let mut p = P::with_files("update", &[(files[0].0, &files[0].1), (files[1].0, &files[1].1)]);
    // the note after it is open with an edit that is not saved
    p.app.open(Path::new("addons/Mail/2026/11/2026-11-18 C.md"), false);
    let doc = p.app.notes.get_mut(Path::new("addons/Mail/2026/11/2026-11-18 C.md")).unwrap();
    doc.text.push_str("\nMy own words.\n");
    doc.dirty = true;
    p.app.open_import(mail_items(eml("b@h", D17, "Middle", Some("a@h"), &["a@h"])), vec![], None);
    p.look(Show::Modals);
    assert!(p.shows(Show::Modals, "Update"));
    p.click(Show::Modals, "Import 1 item");
    assert!(p.app.modal.is_none());
    let b = made_in(&p, "addons/Mail/2026/11", "Middle")[0].trim_end_matches(".md").to_string();
    let a = std::fs::read_to_string(p.dir.join(files[0].0)).unwrap();
    let c = std::fs::read_to_string(p.dir.join(files[1].0)).unwrap();
    assert!(a.contains(&format!("next: \"[[{b}]]\"")), "{a}");
    assert!(c.contains(&format!("previous: \"[[{b}]]\"")) && c.contains("My own words."), "the edit was saved first and kept: {c}");
    // the open buffer shows what is on disk now
    assert_eq!(p.app.notes[Path::new("addons/Mail/2026/11/2026-11-18 C.md")].text, c);
    assert!(!p.app.notes[Path::new("addons/Mail/2026/11/2026-11-18 C.md")].dirty);
}

// spec: IMP-074
#[test]
fn imp_074_an_item_that_continues_another_item_of_the_import_says_so_and_the_question_is_asked_once() {
    use crate::thread_tests::{eml, D16, D17, D18, D19};
    let mut p = P::with_files("batch-dialog", &[("Mail/2026-11-16 Plan.md", &thread_note("a", "2026-11-16 12:00", "a")), ("Mail/2026-11-19 Last.md", &thread_note("d", "2026-11-19 12:00", "a"))]);
    let items = [eml("b@h", D17, "Between", Some("a@h"), &["a@h"]), eml("c@h", D18, "Then", Some("b@h"), &["a@h", "b@h"])].into_iter().map(|r| crate::import::eml_item(r, None)).collect();
    p.app.open_import(items, vec![], None);
    p.look(Show::Modals);
    // the second item continues the first, named by its title; the first continues the note of the vault
    assert!(p.shows(Show::Modals, "(in this import)"), "the item of the import is named");
    assert!(p.shows(Show::Modals, "[[2026-11-16 Plan]]"));
    assert!(p.shows(Show::Modals, "Keep the thread in date order? This changes the previous and next of 2 notes."));
    let keys = |p: &P, key: &str| match &p.app.modal {
        Some(Modal::Import(d)) => d.rects.iter().any(|(k, _)| k == key),
        _ => false,
    };
    assert!(keys(&p, "continues-update:0") && !keys(&p, "continues-update:1"), "asked on the first item only");
    // a batch of its own: no note of the vault, no question
    let mut q = P::with_files("batch-dialog-own", &[("Other/Else.md", "# Else\n")]);
    let items = [eml("a@h", D16, "Root", None, &[]), eml("b@h", D19, "Reply", Some("a@h"), &["a@h"])].into_iter().map(|r| crate::import::eml_item(r, None)).collect();
    q.app.open_import(items, vec![], None);
    assert!(q.shows(Show::Modals, "Root (in this import)"));
    assert!(!q.shows(Show::Modals, "Keep the thread in date order?"));
    // in-batch continues is text, no choice
    assert!(!keys(&q, "continues-pick:1") && keys(&q, "continues:1"));
    // Include off on the first item: the second stops naming it and its line goes away
    click_control(&mut q, "include:0");
    assert!(!q.shows(Show::Modals, "Root (in this import)"), "an excluded item is not named");
    assert!(!keys(&q, "continues:1"), "nothing left to continue: no line");
    click_control(&mut q, "include:0");
    assert!(q.shows(Show::Modals, "Root (in this import)") && keys(&q, "continues:1"));
}

/// A calendar of its own and a vault with two people in the address book "Adressbuch" (CAL-048).
fn with_people(tag: &str) -> (P, CalendarSource, test_dir::TestDir) {
    let hans = "---\ntype: person\nemail: \"hans@arch.example\"\n---\n\n# Hans Müller\n\n- **E-mail:** hans@arch.example\n";
    let berta = "---\ntype: person\n---\n\n# Berta Frei\n\n- **E-mail:** berta@amt.example\n";
    let mut p = P::with_files(tag, &[("Adressbuch/Hans Müller.md", hans), ("Adressbuch/Berta Frei.md", berta)]);
    let dir = own_calendar_dir(&mut p, tag);
    let src = p.app.calendar.new_local_source(&format!("Calendar {tag}"), &[]);
    p.app.cfg.calendars = vec![src.clone()];
    p.app.calendar.set_sources(vec![src.clone()]);
    (p, src, dir)
}

/// The attendee chips of the open event dialog: name, address, and whether the person is new.
fn chips(p: &P) -> Vec<(String, String, bool)> {
    let Some(d) = p.app.modal.as_ref().and_then(Modal::as_event) else { panic!("the dialog closed") };
    d.attendees.chips.iter().map(|c| (c.name.clone(), c.address.clone(), c.origin == crate::calendar::attendees::Origin::New)).collect()
}

/// Type `text` into the attendees field and press Enter.
fn invite(p: &mut P, text: &str) {
    click_control(p, "attendee-input");
    p.type_text(Show::Modals, text);
    p.key(Show::Modals, egui::Key::Enter);
}

// spec: CAL-048, CAL-049, CAL-050, CAL-051
#[test]
fn cal_048_a_known_person_is_picked_a_new_one_is_typed_and_save_writes_both_and_makes_the_note_of_the_new_one_only() {
    let (mut p, src, _dir) = with_people("evt-people");
    p.app.calendar_action(crate::calendar::ui::CalAction::NewEventAt(START));
    p.look(Show::Modals);
    p.type_text(Show::Modals, "Planning");
    // a part of a known name: the list offers the person (name and address), and Enter takes the highlighted row
    click_control(&mut p, "attendee-input");
    p.type_text(Show::Modals, "hans");
    p.look(Show::Modals);
    dialog_rect(&p, "attendee-suggest:0");
    p.key(Show::Modals, egui::Key::Enter);
    assert_eq!(chips(&p), [("Hans Müller".to_string(), "hans@arch.example".to_string(), false)]);
    // a name with an address that no book has: a new person
    invite(&mut p, "Jane Roe <jane@example.org>");
    assert_eq!(chips(&p)[1], ("Jane Roe".to_string(), "jane@example.org".to_string(), true), "marked as new");
    p.click(Show::Modals, "Save");
    until(&mut p, Show::Modals, "the event is saved", |p| p.app.modal.is_none());
    let evs = stored(&src);
    assert_eq!(evs[0].attendees, ["Hans Müller <hans@arch.example>", "Jane Roe <jane@example.org>"]);
    // the person note of Jane is in the own address book, with the address; Hans got none
    let book = p.dir.join("Adressbuch");
    let mut files: Vec<String> = std::fs::read_dir(&book).unwrap().map(|f| f.unwrap().file_name().to_string_lossy().into_owned()).collect();
    files.sort();
    assert_eq!(files, ["Berta Frei.md", "Hans Müller.md", "Jane Roe.md"]);
    let note = std::fs::read_to_string(book.join("Jane Roe.md")).unwrap();
    assert!(note.contains("jane@example.org") && note.contains("type: person"), "{note}");
    assert!(p.app.toasts.iter().any(|(m, _)| *m == crate::i18n::tr_count("event-people-added", 1)), "{:?}", p.app.toasts);
}

// spec: TPL-082, CAL-051
#[test]
fn cal_051_the_meeting_note_links_every_attendee_of_an_event_made_in_the_dialog() {
    let (mut p, src, _dir) = with_people("evt-people-note");
    p.app.calendar_action(crate::calendar::ui::CalAction::NewEventAt(START));
    p.look(Show::Modals);
    invite(&mut p, "berta@amt.example");
    invite(&mut p, "Jane Roe <jane@example.org>");
    p.click(Show::Modals, "Save");
    until(&mut p, Show::Modals, "the event is saved", |p| p.app.modal.is_none());
    let uid = stored(&src)[0].uid.clone();
    let m = p.app.calendar.find_meeting(&uid, None).expect("the event is in the calendar");
    let none = crate::i18n::tr("tpl-event-reply-none");
    assert_eq!(p.app.event_values(&m).attendees, [format!("[[Berta Frei]] ({none})"), format!("[[Jane Roe]] ({none})")]);
}

// spec: CAL-048, CAL-051
#[test]
fn cal_048_a_chip_is_removed_with_its_cross_and_what_is_typed_when_saving_is_not_lost() {
    let (mut p, src, _dir) = with_people("evt-people-del");
    p.app.calendar_action(crate::calendar::ui::CalAction::NewEventAt(START));
    p.look(Show::Modals);
    invite(&mut p, "hans");
    invite(&mut p, "Max Muster <max@example.org>");
    assert_eq!(chips(&p).len(), 2);
    click_control(&mut p, "attendee-del:1");
    assert_eq!(chips(&p).len(), 1, "Max is out again");
    // typed, no Enter: Save takes it as an attendee
    click_control(&mut p, "attendee-input");
    p.type_text(Show::Modals, "Eva Neu <eva@example.org>");
    p.click(Show::Modals, "Save");
    until(&mut p, Show::Modals, "the event is saved", |p| p.app.modal.is_none());
    assert_eq!(stored(&src)[0].attendees, ["Hans Müller <hans@arch.example>", "Eva Neu <eva@example.org>"]);
    assert!(p.dir.join("Adressbuch").join("Eva Neu.md").exists() && !p.dir.join("Adressbuch").join("Max Muster.md").exists());
}

// spec: CAL-060
#[test]
fn cal_060_a_group_is_picked_with_the_keyboard_and_save_writes_its_members_with_an_address() {
    // the break: in `event_people` give no `groups`
    let (mut p, src, _dir) = with_people("evt-people-group");
    std::fs::write(p.dir.join("Adressbuch").join("Carl.md"), "---\ntype: person\n---\n\n# Carl\n").unwrap();
    std::fs::write(p.dir.join("Adressbuch").join("Planners.md"), "---\ntype: group\nmembers:\n  - \"[[Hans Müller]]\"\n  - \"[[Carl]]\"\n---\n").unwrap();
    p.app.vault.as_mut().unwrap().rescan();
    p.app.calendar_action(crate::calendar::ui::CalAction::NewEventAt(START));
    p.look(Show::Modals);
    p.type_text(Show::Modals, "Planning");
    invite(&mut p, "planners");
    assert_eq!(chips(&p), [("Hans Müller".to_string(), "hans@arch.example".to_string(), false), ("Carl".to_string(), String::new(), false)]);
    p.click(Show::Modals, "Save");
    until(&mut p, Show::Modals, "the event is saved", |p| p.app.modal.is_none());
    assert_eq!(stored(&src)[0].attendees, ["Hans Müller <hans@arch.example>"]);
}

// spec: CAL-060
#[test]
fn cal_060_a_group_member_gets_the_address_of_the_properties_and_not_one_that_the_text_mentions() {
    // the break: in `own_addresses` give every address of the note as the person's
    let (mut p, src, _dir) = with_people("evt-people-mentioned");
    let book = p.dir.join("Adressbuch");
    for (name, own) in [("Ann", "office@x.example"), ("Bob", "office@x.example")] {
        std::fs::write(book.join(format!("{name}.md")), format!("---\ntype: person\nemail: \"{own}\"\n---\n\nIntroduced by carol@example.org\n")).unwrap();
    }
    std::fs::write(book.join("Planners.md"), "---\ntype: group\nmembers:\n  - \"[[Ann]]\"\n  - \"[[Bob]]\"\n  - \"[[Berta Frei]]\"\n---\n").unwrap();
    p.app.vault.as_mut().unwrap().rescan();
    p.app.calendar_action(crate::calendar::ui::CalAction::NewEventAt(START));
    p.look(Show::Modals);
    p.type_text(Show::Modals, "Planning");
    invite(&mut p, "planners");
    p.click(Show::Modals, "Save");
    until(&mut p, Show::Modals, "the event is saved", |p| p.app.modal.is_none());
    // Berta's note has her address in the text only, as older notes do
    assert_eq!(stored(&src)[0].attendees, ["Ann <office@x.example>", "Berta Frei <berta@amt.example>"]);
}

// spec: CAL-060
#[test]
fn cal_060_save_writes_the_addresses_of_two_contacts_of_one_name_from_two_books() {
    // the break: in `holder` also match a chip by the member's name
    use crate::vault_state::AddressBook;
    let (mut p, src, _dir) = with_people("evt-people-namesakes");
    std::fs::create_dir_all(p.dir.join("Work")).unwrap();
    for (folder, address) in [("Adressbuch", "anna@home.example"), ("Work", "anna@work.example")] {
        std::fs::write(p.dir.join(folder).join("Anna.md"), format!("---\ntype: person\nemail: \"{address}\"\n---\n")).unwrap();
    }
    // each link by its path: both notes are called Anna
    std::fs::write(p.dir.join("Adressbuch").join("Planners.md"), "---\ntype: group\nmembers:\n  - \"[[Adressbuch/Anna]]\"\n  - \"[[Work/Anna]]\"\n---\n").unwrap();
    let book = |name: &str, folder: &str| AddressBook { name: name.into(), folder: folder.into(), ..Default::default() };
    p.app.vdata.settings.address_books = vec![book("Home", "Adressbuch"), book("Work", "Work")];
    p.app.vault.as_mut().unwrap().rescan();
    p.app.calendar_action(crate::calendar::ui::CalAction::NewEventAt(START));
    p.look(Show::Modals);
    p.type_text(Show::Modals, "Planning");
    invite(&mut p, "planners");
    assert_eq!(chips(&p).len(), 2);
    p.click(Show::Modals, "Save");
    until(&mut p, Show::Modals, "the event is saved", |p| p.app.modal.is_none());
    assert_eq!(stored(&src)[0].attendees, ["Anna <anna@home.example>", "Anna <anna@work.example>"]);
}

// spec: CAL-052
#[test]
fn cal_052_without_an_own_address_book_nobody_is_suggested_no_note_is_made_and_the_toast_says_so() {
    use crate::vault_state::{AddressBook, BookKind};
    let (mut p, src, _dir) = with_people("evt-people-nobook");
    p.app.vdata.settings.address_books = vec![AddressBook { name: "Support".into(), folder: "Support".into(), kind: BookKind::Zammad, ..Default::default() }];
    p.app.calendar_action(crate::calendar::ui::CalAction::NewEventAt(START));
    p.look(Show::Modals);
    click_control(&mut p, "attendee-input");
    p.type_text(Show::Modals, "hans");
    p.look(Show::Modals);
    let d = p.app.modal.as_ref().and_then(Modal::as_event).unwrap();
    assert!(d.attendees.suggestions().is_empty() && d.attendees.people.as_ref().is_some_and(|x| !x.has_book), "no book, no suggestions");
    p.key(Show::Modals, egui::Key::Enter);
    assert_eq!(chips(&p), [("hans".to_string(), String::new(), true)], "a name with nothing known of it is new");
    invite(&mut p, "Max Muster <max@example.org>");
    p.click(Show::Modals, "Save");
    until(&mut p, Show::Modals, "the event is saved", |p| p.app.modal.is_none());
    assert_eq!(stored(&src)[0].attendees, ["Max Muster <max@example.org>"], "a name with no address is no attendee of the event");
    assert!(!p.dir.join("Adressbuch").join("Max Muster.md").exists() && !p.dir.join("Support").exists());
    assert!(p.app.toasts.iter().any(|(m, _)| *m == crate::i18n::tr_count("event-people-no-book", 2)), "{:?}", p.app.toasts);
}
