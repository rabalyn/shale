//! The source "calendar reminders" (NOTIF-081 to NOTIF-086) and what it needs of the bus.

use super::calendar::{reminders, LATE_SECS};
use super::*;
use crate::app::{Action, Options, ShaleApp};
use crate::calendar::ics::{Alarm, Event};
use crate::calendar::store::CalendarStore;
use crate::ui_test_support::Headless;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

/// A start well in the future of any pinned clock; a timed event at this UTC second.
const START: i64 = 1_800_000_000;

/// A store with one local calendar "Home" holding `events`.
fn store(dir: &std::path::Path, events: Vec<Event>) -> CalendarStore {
    let mut s = CalendarStore::new(vec![], dir.to_path_buf());
    let src = s.new_local_source("Home", &[]);
    s.events.insert(src.id.clone(), events);
    s.sources = vec![src];
    s.generation += 1;
    s
}

fn event(uid: &str, summary: &str, start: i64, before: &[i64]) -> Event {
    Event { uid: uid.into(), summary: summary.into(), start, end: start + 1800, alarms: before.iter().map(|b| Alarm::before_start(*b)).collect(), ..Default::default() }
}

fn titles(r: &[Incoming]) -> Vec<String> {
    r.iter().map(|i| i.title.clone().unwrap_or_default()).collect()
}

// spec: NOTIF-081
#[test]
fn notif_081_an_occurrence_with_an_alarm_posts_at_its_start_minus_the_before() {
    let d = test_dir::TestDir::new("notify-cal-081");
    let s = store(&d, vec![event("u1", "Dentist", START, &[900])]);
    let early = reminders(&s, START - 901, |_| true);
    assert!(early.due.is_empty());
    assert_eq!(early.next, Some(START - 900), "the wake is at the exact time");
    let on_time = reminders(&s, START - 900, |_| true);
    assert_eq!(titles(&on_time.due), ["Dentist"]);
    assert_eq!(on_time.next, None);
    // an alarm after the start (a negative before) and an all-day event's alarm at its local midnight
    let mut all_day = event("u2", "Holiday", 20_000 * 86_400, &[3600]);
    all_day.all_day = true;
    all_day.end = all_day.start + 86_400;
    let s = store(&d, vec![event("u3", "After", START, &[-300]), all_day]);
    assert_eq!(titles(&reminders(&s, START + 300, |_| true).due), ["After"]);
    let midnight = crate::time::local_to_utc(20_000, 0);
    assert_eq!(titles(&reminders(&s, midnight - 3600, |_| true).due), ["Holiday"]);
    assert!(reminders(&s, midnight - 3601, |_| true).due.is_empty());
}

// spec: NOTIF-082
#[test]
fn notif_082_a_reminder_less_than_ten_minutes_late_posts_and_an_older_one_does_not() {
    let d = test_dir::TestDir::new("notify-cal-082");
    let s = store(&d, vec![event("u1", "Dentist", START, &[600])]);
    let due = START - 600;
    assert_eq!(LATE_SECS, 600);
    assert_eq!(reminders(&s, due + LATE_SECS - 1, |_| true).due.len(), 1, "9 minutes 59 seconds late: Shale was closed, it posts");
    assert!(reminders(&s, due + LATE_SECS, |_| true).due.is_empty(), "10 minutes late: too old");
    assert!(reminders(&s, START + 3600, |_| true).due.is_empty());
}

// spec: NOTIF-083
#[test]
fn notif_083_the_key_holds_the_calendar_the_uid_the_start_and_the_alarm_and_never_text() {
    let d = test_dir::TestDir::new("notify-cal-083");
    let s = store(&d, vec![event("u1", "Secret meeting", START, &[600, 60])]);
    let found = reminders(&s, START - 60, |_| true).due;
    assert_eq!(found.len(), 2, "two alarms, two reminders");
    let id = &s.sources[0].id;
    let keys: Vec<&str> = found.iter().map(|i| i.keys[0].as_str()).collect();
    assert_eq!(keys, [format!("cal:{id}:u1:{START}:600"), format!("cal:{id}:u1:{START}:60")]);
    assert!(keys.iter().all(|k| !k.contains("Secret")));
    // seen keys are not made again
    assert!(reminders(&s, START - 60, |k| !k.ends_with(":600")).due.iter().all(|i| i.keys[0].ends_with(":60")));
    // through the bus a reminder rings once
    let (mut n, _) = Notifier::new_silent(None);
    n.set_clock(|| START);
    for i in found.clone() {
        n.post(i, false);
    }
    assert_eq!(n.entries().count(), 2);
    let again = reminders(&s, START - 60, |k| n.is_new(k));
    assert!(again.due.is_empty());
}

// spec: NOTIF-084
#[test]
fn notif_084_the_title_is_the_summary_the_place_the_calendar_and_nothing_else_is_shown() {
    let d = test_dir::TestDir::new("notify-cal-084");
    let mut e = event("u1", "Dentist", START, &[0]);
    e.description = "bring the x-rays".into();
    e.attendees = vec!["ann@example.org".into()];
    e.location = "Main street 1".into();
    let s = store(&d, vec![e, event("u2", "", START, &[0])]);
    let found = reminders(&s, START, |_| true).due;
    let dentist = found.iter().find(|i| i.title.as_deref() == Some("Dentist")).unwrap();
    assert_eq!((dentist.source, dentist.place.name.as_str(), dentist.place.account.clone(), dentist.who.clone(), dentist.count), (Source::CALENDAR, "Home", None, None, 1));
    let shown = format!("{dentist:?}");
    assert!(!shown.contains("x-rays") && !shown.contains("ann@") && !shown.contains("Main street"), "{shown}");
    assert!(found.iter().any(|i| i.title.is_none()), "an event without a summary has no title");
}

// spec: NOTIF-085
#[test]
fn notif_085_a_moved_or_deleted_occurrence_posts_nothing_for_its_old_time() {
    let d = test_dir::TestDir::new("notify-cal-085");
    let mut s = store(&d, vec![event("u1", "Dentist", START, &[600]), event("u2", "Gone", START, &[600])]);
    let id = s.sources[0].id.clone();
    // moved an hour later, and the second one deleted
    s.events.insert(id, vec![event("u1", "Dentist", START + 3600, &[600])]);
    s.generation += 1;
    let at_old_time = reminders(&s, START - 600, |_| true);
    assert!(at_old_time.due.is_empty());
    assert_eq!(at_old_time.next, Some(START + 3000), "the reminder follows the new time");
    assert_eq!(titles(&reminders(&s, START + 3000, |_| true).due), ["Dentist"]);
    // one occurrence of a repeating event moved by a changed date
    let mut series = event("u3", "Weekly", START, &[0]);
    series.rrule = Some("FREQ=DAILY;COUNT=3".into());
    let mut moved = event("u3", "Weekly", START + 86_400 + 7200, &[0]);
    moved.recurrence_id = Some(START + 86_400);
    let s = store(&d, vec![series, moved]);
    assert!(reminders(&s, START + 86_400, |_| true).due.is_empty(), "the old time of the moved occurrence");
    assert_eq!(reminders(&s, START + 86_400 + 7200, |_| true).due.len(), 1);
}

/// A window on the demo vault with a calendar "Home" and these events, with a clock the test moves.
fn window(tag: &str, events: Vec<Event>) -> (ShaleApp, Headless, test_dir::TestDir, Arc<AtomicI64>) {
    let d = test_dir::TestDir::new(&format!("notify-cal-{tag}"));
    crate::userguide::write_demo_vault(&d).unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    let mut hl = Headless::new();
    let clock = Arc::new(AtomicI64::new(START - 3600));
    let c = clock.clone();
    app.notify.set_clock(move || c.load(Ordering::SeqCst));
    let src = app.calendar.new_local_source("Home", &[]);
    app.calendar.events.insert(src.id.clone(), events);
    app.calendar.sources = vec![src];
    app.calendar.generation += 1;
    hl.settle(&mut app);
    (app, hl, d, clock)
}

// spec: NOTIF-081, NOTIF-086
#[test]
fn notif_086_reminders_ring_while_the_calendar_view_is_closed_and_wake_at_the_exact_time() {
    let (mut app, mut hl, _d, clock) = window("closed", vec![event("u1", "Dentist", START, &[900])]);
    assert!(!app.tabbar.tabs.iter().any(|t| t.view == crate::app::View::calendar()), "the Calendar view was never opened");
    assert_eq!(app.notify.entries().count(), 0);
    // not due yet: the next look is at the exact time
    let now = START - 900 - 30;
    clock.store(now, Ordering::SeqCst);
    hl.frames(&mut app, 2);
    assert_eq!(app.notify.entries().count(), 0);
    assert_eq!(app.calendar_notify_check(now), Some(std::time::Duration::from_secs(31)));
    // due
    clock.store(START - 900, Ordering::SeqCst);
    hl.frames(&mut app, 2);
    let n: Vec<_> = app.notify.entries().collect();
    assert_eq!(n.len(), 1);
    assert_eq!((n[0].source, n[0].title.as_deref(), n[0].place.name.as_str()), (Source::CALENDAR, Some("Dentist"), "Home"));
    // only once, however often it looks
    hl.frames(&mut app, 3);
    clock.fetch_add(120, Ordering::SeqCst);
    hl.frames(&mut app, 3);
    assert_eq!(app.notify.entries().count(), 1);
    // switched off: nothing more; and a reminder missed while Shale was closed rings when it opens, if not too old
    app.cfg.notifications.calendar.enabled = false;
    app.calendar.events.get_mut(&app.calendar.sources[0].id.clone()).unwrap().push(event("u2", "Off", START, &[900]));
    app.calendar.generation += 1;
    hl.frames(&mut app, 2);
    assert_eq!(app.notify.entries().count(), 1, "off");
}

// spec: NOTIF-082
#[test]
fn notif_082_a_late_reminder_found_at_the_start_of_the_app_posts_once() {
    let (mut app, mut hl, _d, clock) = window("late", vec![event("u1", "Dentist", START, &[900])]);
    clock.store(START - 900 + 540, Ordering::SeqCst);
    hl.frames(&mut app, 2);
    assert_eq!(app.notify.entries().count(), 1, "9 minutes late");
    hl.frames(&mut app, 2);
    assert_eq!(app.notify.entries().count(), 1);
}

// spec: NOTIF-045
#[test]
fn notif_045_a_calendar_notification_opens_that_occurrence_and_a_moved_one_opens_the_view() {
    let (mut app, mut hl, _d, clock) = window("open", vec![event("u1", "Dentist", START, &[900])]);
    clock.store(START - 900, Ordering::SeqCst);
    hl.frames(&mut app, 2);
    let entry = app.notify.entries().next().unwrap().clone();
    let id = app.calendar.sources[0].id.clone();
    assert_eq!(entry.target, Target::CalendarEvent { source: id.clone(), uid: "u1".into(), start: START });
    match app.notify_open_actions(&entry.target).as_slice() {
        [a] if a.as_open_calendar_event().is_some() => {
            let o = a.as_open_calendar_event().unwrap();
            assert_eq!((o.start, app.calendar.event(o).unwrap().uid.as_str()), (START, "u1"))
        }
        other => panic!("{} actions", other.len()),
    }
    // a click opens the Calendar view with the event's popup
    app.notify_open(entry.id);
    hl.frames(&mut app, 2);
    assert_eq!(app.tabbar.tabs[app.tabbar.active].view, crate::app::View::calendar());
    assert!(app.notify.entry(entry.id).unwrap().read);
    // the event moved since: the view opens
    app.calendar.events.insert(id, vec![event("u1", "Dentist", START + 7200, &[900])]);
    app.calendar.generation += 1;
    assert!(matches!(app.notify_open_actions(&entry.target).as_slice(), [Action::ShowView(v)] if v.is_calendar()));
    // a bundle opens the view
    assert!(matches!(app.notify_open_actions(&Target::Calendar).as_slice(), [Action::ShowView(v)] if v.is_calendar()));
}

// spec: NOTIF-008, NOTIF-086
#[test]
fn notif_086_the_calendar_view_active_in_the_focused_window_shows_the_reminder_so_it_is_not_posted() {
    let (mut app, mut hl, _d, clock) = window("showing", vec![event("u1", "Dentist", START, &[900]), event("u2", "Lunch", START + 3600, &[900])]);
    app.show_view(crate::app::View::calendar(), false);
    hl.frames(&mut app, 2);
    clock.store(START - 900, Ordering::SeqCst);
    hl.frames(&mut app, 2);
    assert_eq!(app.notify.entries().count(), 0, "the view is showing it");
    // another tab active: the next one is delivered
    app.show_view(crate::app::View::graph(), true);
    hl.frames(&mut app, 2);
    clock.store(START + 3600 - 900, Ordering::SeqCst);
    hl.frames(&mut app, 2);
    assert_eq!(titles_of(&app), ["Lunch"]);
}

fn titles_of(app: &ShaleApp) -> Vec<String> {
    app.notify.entries().map(|e| e.title.clone().unwrap_or_default()).collect()
}

// spec: NOTIF-007
#[test]
fn notif_007_the_quiet_time_of_tasks_never_holds_back_a_calendar_reminder() {
    let (mut n, _) = Notifier::new_silent(None);
    n.set_clock(|| START);
    n.policy.tasks = SourcePolicy::on(30);
    n.policy.calendar = SourcePolicy::on(0);
    let task = |t: &str, k: &str| Incoming { source: Source::TASKS, place: Place { account: None, name: "Plan".into() }, who: None, title: Some(t.into()), count: 1, target: Target::Tasks, keys: vec![k.into()] };
    let cal = |t: &str, k: &str| Incoming { source: Source::CALENDAR, place: Place { account: None, name: "Home".into() }, who: None, title: Some(t.into()), count: 1, target: Target::Calendar, keys: vec![k.into()] };
    n.post(task("t1", "k1"), false);
    n.post(task("t2", "k2"), false);
    assert_eq!(n.entries().count(), 1, "the second task is held");
    n.post(cal("Dentist", "c1"), false);
    n.post(cal("Lunch", "c2"), false);
    assert_eq!(n.entries().filter(|e| e.source == Source::CALENDAR).count(), 2, "both reminders at once, the tasks' quiet time does not touch them");
    // and the other way round: a calendar quiet time does not hold a task
    let (mut m, _) = Notifier::new_silent(None);
    m.set_clock(|| START);
    m.policy.calendar = SourcePolicy::on(30);
    m.post(cal("Dentist", "c1"), false);
    m.post(cal("Lunch", "c2"), false);
    m.post(task("t1", "k1"), false);
    assert_eq!(m.entries().filter(|e| e.source == Source::CALENDAR).count(), 1, "the second reminder is held");
    assert_eq!(m.entries().filter(|e| e.source == Source::TASKS).count(), 1);
}
