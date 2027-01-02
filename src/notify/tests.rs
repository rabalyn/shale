//! The notification center (NOTIF): the bus with an injected clock (no test sleeps), the recent
//! list on disk, the Tasks source and the window around them.

use super::tasks::{date_text, items};
use super::*;
use crate::app::{Modal, Options, ShaleApp};
use crate::markdown::Task;
use crate::settings::SettingsTab;
use crate::time;
use crate::ui_test_support::Headless;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

const START: i64 = 1_800_000_000;

/// A bus with a clock the test moves, and no file.
pub(super) fn bus() -> (Notifier, Arc<AtomicI64>) {
    let (mut n, _) = Notifier::new_silent(None);
    let clock = Arc::new(AtomicI64::new(START));
    let c = clock.clone();
    n.set_clock(move || c.load(Ordering::SeqCst));
    (n, clock)
}

/// A bus whose list is in `dir`.
fn bus_in(dir: &std::path::Path) -> (Notifier, Arc<AtomicI64>) {
    let (mut n, _) = Notifier::new_silent(Some(dir.join("shale").join("notifications.json")));
    let clock = Arc::new(AtomicI64::new(START));
    let c = clock.clone();
    n.set_clock(move || c.load(Ordering::SeqCst));
    (n, clock)
}

fn place(name: &str) -> Place {
    Place { account: None, name: name.into() }
}

pub(super) fn inc(place_name: &str, title: &str, key: &str) -> Incoming {
    Incoming {
        source: Source::TASKS,
        place: place(place_name),
        who: None,
        title: Some(title.into()),
        count: 1,
        target: Target::NoteLine { rel: format!("{place_name}.md"), line: 3 },
        keys: if key.is_empty() { vec![] } else { vec![key.into()] },
    }
}

pub(super) fn titles(n: &Notifier) -> Vec<String> {
    n.entries().map(|e| e.title.clone().unwrap_or_default()).collect()
}

fn task(text: &str, due: Option<&str>, done: bool) -> (PathBuf, Task) {
    (PathBuf::from("Notes").join("Plan.md"), Task { line: 4, check_offset: 0, done, kind: crate::markdown::TaskKind::Open, text: text.into(), indent: 0, due: due.map(String::from) })
}

// spec: NOTIF-001, NOTIF-002, NOTIF-014
#[test]
fn notif_001_a_posted_item_is_delivered_to_the_list_and_the_banner_with_its_fields() {
    let (mut n, _) = bus();
    let mut item = inc("Plan", "Pay rent", "k1");
    item.who = Some("Ann".into());
    n.post(item, false);
    let e = n.entries().next().expect("one entry");
    assert_eq!((e.source, e.place.name.as_str(), e.who.as_deref(), e.title.as_deref(), e.read), (Source::TASKS, "Plan", Some("Ann"), Some("Pay rent"), false));
    assert_eq!(e.target, Target::NoteLine { rel: "Plan.md".into(), line: 3 });
    assert_eq!(n.banners.len(), 1, "the in-app banner is the other half of the one delivery step");
    assert_eq!(n.banners[0].id, e.id);
}

// spec: NOTIF-003
#[test]
fn notif_003_a_key_seen_in_the_last_30_days_is_dropped_also_after_a_restart() {
    let dir = test_dir::TestDir::new("notify-dedup");
    let (mut n, clock) = bus_in(&dir);
    n.post(inc("Plan", "a", "same"), false);
    n.post(inc("Plan", "a again", "same"), false);
    assert_eq!(n.entries().count(), 1);
    n.tick();
    let (mut again, c2) = bus_in(&dir);
    again.post(inc("Plan", "a once more", "same"), false);
    assert_eq!(again.entries().count(), 1, "the key came back from the file");
    c2.store(START + KEEP_SECS + 10, Ordering::SeqCst);
    again.post(inc("Plan", "after 30 days", "same"), false);
    assert_eq!(titles(&again), ["after 30 days"], "delivered again, and the old entry is older than 30 days");
    clock.store(START, Ordering::SeqCst);
}

// spec: NOTIF-004
#[test]
fn notif_004_an_item_of_a_source_that_is_off_is_dropped() {
    let (mut n, _) = bus();
    n.policy.tasks.enabled = false;
    n.post(inc("Plan", "a", "k"), false);
    assert_eq!(n.entries().count(), 0);
    assert!(n.banners.is_empty());
}

// spec: NOTIF-005, NOTIF-009
#[test]
fn notif_005_the_first_item_comes_at_once_and_later_ones_wait_for_the_quiet_time() {
    let (mut n, clock) = bus();
    n.policy.tasks = SourcePolicy::on(15);
    n.post(inc("Plan", "first", "1"), false);
    assert_eq!(titles(&n), ["first"]);
    clock.store(START + 60, Ordering::SeqCst);
    n.post(inc("Plan", "second", "2"), false);
    assert_eq!(n.entries().count(), 1, "held");
    // the bus says when to look again, so that nothing polls (NOTIF-009)
    let wait = n.tick().expect("a repaint is asked for").as_secs();
    assert!((14 * 60..=15 * 60).contains(&wait), "{wait}");
    clock.store(START + 14 * 60, Ordering::SeqCst);
    n.tick();
    assert_eq!(n.entries().count(), 1, "14 minutes after the first: still held");
    clock.store(START + 15 * 60, Ordering::SeqCst);
    n.tick();
    assert_eq!(titles(&n), ["second", "first"]);
}

// spec: NOTIF-005
#[test]
fn notif_005_zero_minutes_delivers_every_item_at_once() {
    let (mut n, _) = bus();
    for i in 0..3 {
        n.post(inc("Plan", &format!("t{i}"), &format!("k{i}")), false);
    }
    assert_eq!(n.entries().count(), 3);
}

// spec: NOTIF-006
#[test]
fn notif_006_held_items_of_one_place_become_one_notification_and_a_single_one_stays_single() {
    let (mut n, clock) = bus();
    n.policy.tasks = SourcePolicy::on(10);
    n.post(inc("Plan", "first", "0"), false);
    for i in 1..=3 {
        n.post(inc("Plan", &format!("t{i}"), &format!("k{i}")), false);
    }
    n.post(inc("Garden", "water", "g"), false);
    clock.store(START + 600, Ordering::SeqCst);
    n.tick();
    let got = titles(&n);
    assert_eq!(got.len(), 3, "{got:?}");
    assert!(got.contains(&"3 tasks due in Plan".to_string()), "{got:?}");
    assert!(got.contains(&"water".to_string()), "{got:?}");
    let bundle = n.entries().find(|e| e.place.name == "Plan" && e.count == 3).expect("the bundle");
    assert_eq!(bundle.target, Target::Tasks, "a bundle opens the place, not one item");
}

// spec: NOTIF-008
#[test]
fn notif_008_an_item_in_view_with_the_window_focused_is_dropped_and_listed_nowhere() {
    let (mut n, _) = bus();
    n.post(inc("Plan", "seen", "k"), true);
    assert_eq!(n.entries().count(), 0);
    assert!(n.banners.is_empty());
}

// spec: NOTIF-011, NOTIF-012, NOTIF-013
#[test]
fn notif_011_an_entry_holds_only_its_fields_and_the_text_is_cut_to_80_characters() {
    let dir = test_dir::TestDir::new("notify-fields");
    let (mut n, _) = bus_in(&dir);
    let long = "x".repeat(300);
    let mut item = inc(&long, &long, "task:Plan.md:00ff:2026-11-27:2026-11-27");
    item.who = Some(long.clone());
    n.post(item, false);
    n.tick();
    let e = n.entries().next().unwrap();
    for text in [e.title.as_deref().unwrap(), e.who.as_deref().unwrap(), e.place.name.as_str()] {
        assert_eq!(text.chars().count(), MAX_TEXT, "{text}");
        assert!(text.ends_with('…'));
    }
    let file: serde_json::Value = serde_json::from_slice(&crate::fsutil::read(dir.join("shale").join("notifications.json")).unwrap()).unwrap();
    let mut top: Vec<&String> = file.as_object().unwrap().keys().collect();
    top.sort();
    assert_eq!(top, ["entries", "next_id", "seen", "version"]);
    let mut fields: Vec<&String> = file["entries"][0].as_object().unwrap().keys().collect();
    fields.sort();
    assert_eq!(fields, ["count", "id", "place", "read", "source", "target", "time", "title", "who"]);
    let keys: Vec<&String> = file["seen"].as_object().unwrap().keys().collect();
    assert_eq!(keys, ["task:Plan.md:00ff:2026-11-27:2026-11-27"]);
}

// spec: NOTIF-021, NOTIF-023, NOTIF-024
#[test]
fn notif_021_the_list_is_a_file_in_the_data_dir_that_keeps_the_read_state_and_survives_a_bad_file() {
    let dir = test_dir::TestDir::new("notify-file");
    let file = dir.join("shale").join("notifications.json");
    let (mut n, _) = bus_in(&dir);
    n.post(inc("Plan", "one", "1"), false);
    n.post(inc("Plan", "two", "2"), false);
    let first = n.entries().last().unwrap().id;
    n.mark_read(first);
    n.tick();
    assert!(file.is_file());
    let text = String::from_utf8(crate::fsutil::read(&file).unwrap()).unwrap();
    assert!(text.contains("\"version\": 1"), "{text}");
    assert!(std::fs::read_dir(dir.join("shale")).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with(".shale-tmp")), "written atomically");
    // a new run reads it: two entries, the first read
    let (again, _) = bus_in(&dir);
    assert_eq!(again.entries().count(), 2);
    assert_eq!(again.unread(), 1);
    assert!(again.entry(first).unwrap().read);
    // a file that is no JSON: an empty list, the file kept aside, no failure
    crate::fsutil::write_atomic(&file, b"{ not json").unwrap();
    let (broken, problem) = Notifier::new_silent(Some(file.clone()));
    assert_eq!(broken.entries().count(), 0);
    assert!(problem.is_some());
    // no file at all
    let (none, problem) = Notifier::new_silent(Some(file));
    assert_eq!((none.entries().count(), problem), (0, None));
}

// spec: NOTIF-022
#[test]
fn notif_022_the_list_keeps_200_entries_and_30_days() {
    let (mut n, clock) = bus();
    for i in 0..210 {
        n.post(inc("Plan", &format!("t{i}"), &format!("k{i}")), false);
    }
    assert_eq!(n.entries().count(), MAX_ENTRIES);
    assert_eq!(n.entries().next().unwrap().title.as_deref(), Some("t209"));
    assert_eq!(n.entries().last().unwrap().title.as_deref(), Some("t10"), "the oldest went");
    clock.store(START + KEEP_SECS + 1, Ordering::SeqCst);
    n.tick();
    assert_eq!(n.entries().count(), 0, "older than 30 days");
}

// spec: NOTIF-028
#[test]
fn notif_028_mark_all_read_reads_everything_and_clear_empties_the_list() {
    let (mut n, _) = bus();
    n.post(inc("Plan", "a", "a"), false);
    n.post(inc("Plan", "b", "b"), false);
    assert_eq!(n.unread(), 2);
    n.mark_all_read();
    assert_eq!((n.unread(), n.entries().count()), (0, 2));
    n.clear();
    assert_eq!(n.entries().count(), 0);
}

// spec: NOTIF-051, NOTIF-052, NOTIF-053
#[test]
fn notif_051_the_newest_unread_the_cycle_and_dismiss_all() {
    let (mut n, _) = bus();
    for t in ["a", "b", "c"] {
        n.post(inc("Plan", t, t), false);
    }
    let by_title = |n: &Notifier, t: &str| n.entries().find(|e| e.title.as_deref() == Some(t)).unwrap().id;
    assert_eq!(n.newest_unread(), Some(by_title(&n, "c")));
    // the cycle goes from the newest to older ones and back
    let (c, b, a) = (by_title(&n, "c"), by_title(&n, "b"), by_title(&n, "a"));
    assert_eq!([n.next_unread(), n.next_unread(), n.next_unread(), n.next_unread()], [Some(c), Some(b), Some(a), Some(c)]);
    n.dismiss_all();
    assert!(n.banners.is_empty());
    assert_eq!((n.unread(), n.newest_unread(), n.next_unread()), (0, None, None));
}

// spec: NOTIF-062, NOTIF-063, NOTIF-065
#[test]
fn notif_063_the_settings_are_notifications_source_enabled_and_min_minutes_with_defaults() {
    let d = crate::config::Config::default();
    assert_eq!(d.notifications.tasks, SourcePolicy { enabled: true, min_minutes: 0 }, "NOTIF-065");
    let (c, _) = crate::config::Config::parse_text("[notifications.tasks]\nenabled = false\n").unwrap();
    assert_eq!(c.notifications.tasks, SourcePolicy { enabled: false, min_minutes: 0 }, "a missing key falls back to its default");
    let (c, _) = crate::config::Config::parse_text("[notifications.tasks]\nmin_minutes = 30\nlater = 1\n[notifications.other]\nx = 1\n").unwrap();
    assert_eq!(c.notifications.tasks, SourcePolicy { enabled: true, min_minutes: 30 }, "an unknown key is ignored");
    let text = crate::config::Config::default().file_text();
    assert!(text.contains("[notifications.tasks]") && text.contains("min_minutes = 0"), "{text}");
}

// spec: NOTIF-062
#[test]
fn notif_062_every_source_is_on_by_default_with_its_own_quiet_time() {
    let d = crate::config::Config::default().notifications;
    let by = |s: Source| s.policy(&d);
    assert_eq!(Source::all().count(), 6);
    assert_eq!((by(Source::CALENDAR), by(Source::TASKS), by(Source::MAIL), by(Source::FEEDS), by(Source::TIMER)), (SourcePolicy::on(0), SourcePolicy::on(0), SourcePolicy::on(15), SourcePolicy::on(60), SourcePolicy::on(0)));
    assert_eq!(by(Source::CHAT), SourcePolicy::on(5));
    assert!(Source::all().all(|s| by(s).enabled));
}

// spec: NOTIF-046, NOTIF-074, NOTIF-075
#[test]
fn notif_074_tasks_due_today_or_overdue_make_one_item_or_one_bundle_and_done_ones_none() {
    let all = |t: &[(PathBuf, Task)]| items(t, "2026-11-27", |_| true);
    // one due task: itself, pointing at its line, without the due marker
    let one = all(&[task("pay rent 📅 2026-11-27", Some("2026-11-27"), false)]).unwrap();
    assert_eq!((one.count, one.title.as_deref(), one.place.name.as_str()), (1, Some("pay rent"), "Plan"));
    assert_eq!(one.target, Target::NoteLine { rel: "Notes/Plan.md".into(), line: 4 });
    // several: one bundle for the Tasks view
    let two = all(&[task("a", Some("2026-11-27"), false), task("b", Some("2026-11-01"), false), task("c", Some("2026-11-02"), false)]).unwrap();
    assert_eq!((two.count, two.title.as_deref(), &two.target), (3, Some("1 task due today, 2 overdue"), &Target::Tasks));
    let late = all(&[task("a", Some("2026-11-01"), false), task("b", Some("2026-11-02"), false)]).unwrap();
    assert_eq!(late.title.as_deref(), Some("2 tasks overdue"));
    // not due yet, no date, done: nothing
    assert!(all(&[task("later", Some("2026-11-28"), false), task("no date", None, false), task("done", Some("2026-11-01"), true)]).is_none());
    // a task the bus knows already is left out
    assert!(items(&[task("a", Some("2026-11-27"), false)], "2026-11-27", |_| false).is_none());
}

// spec: NOTIF-073
#[test]
fn notif_073_the_key_of_a_task_holds_the_note_a_hash_the_due_date_and_the_day_and_never_its_text() {
    let key_of = |text: &str, today: &str| items(&[task(text, Some("2026-11-01"), false)], today, |_| true).unwrap().keys.remove(0);
    let k = key_of("secret plan", "2026-11-27");
    assert!(k.starts_with("task:Notes/Plan.md:") && k.ends_with(":2026-11-01:2026-11-27"), "{k}");
    assert!(!k.contains("secret"), "{k}");
    assert_ne!(k, key_of("secret plan", "2026-11-28"), "once a day");
    assert_ne!(k, key_of("another plan", "2026-11-27"), "the text is in the hash");
    assert_eq!(k, key_of("secret plan", "2026-11-27"), "and the hash is stable");
}

/// A window on a vault with these notes, settled, with a clock the test moves.
pub(super) fn window(tag: &str, notes: &[(&str, &str)]) -> (ShaleApp, Headless, test_dir::TestDir, Arc<AtomicI64>) {
    let d = test_dir::TestDir::new(&format!("notify-{tag}"));
    crate::userguide::write_demo_vault(&d).unwrap();
    for (name, text) in notes {
        crate::fsutil::write_atomic(&d.join(name), text.as_bytes()).unwrap();
    }
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    let mut hl = Headless::new_held();
    let clock = Arc::new(AtomicI64::new(time::now()));
    let c = clock.clone();
    app.notify.set_clock(move || c.load(Ordering::SeqCst));
    hl.settle(&mut app);
    (app, hl, d, clock)
}

fn shown(hl: &Headless, text: &str) -> bool {
    hl.text.iter().any(|(t, _)| t.contains(text))
}

// spec: NOTIF-071, NOTIF-072
#[test]
fn notif_071_opening_a_vault_posts_its_tasks_due_today_in_local_time_once_a_day() {
    // (midnight must not pass between the note that is written here and the look at it)
    let _day = time::pin_now(time::now());
    let today = date_text(time::today());
    let text = format!("- [ ] pay rent 📅 2020-01-01\n- [ ] call 📅 {today}\n- [x] done 📅 2020-01-01\n- [ ] later 📅 2999-01-01\n");
    let (mut app, mut hl, _d, clock) = window("tasks-day", &[("Due.md", &text)]);
    assert_eq!(titles(&app.notify), ["1 task due today, 1 overdue"], "{:?}", titles(&app.notify));
    assert_eq!(app.notify.entries().next().unwrap().target, Target::Tasks);
    hl.frames(&mut app, 5);
    assert_eq!(app.notify.entries().count(), 1, "not again within the day");
    // the next local day: the same tasks are due again, with other keys
    clock.fetch_add(86_400, Ordering::SeqCst);
    app.notify.tasks_seen = Default::default();
    hl.frames(&mut app, 2);
    assert_eq!(app.notify.entries().count(), 1, "the day is read from time, which this clock does not move");
}

// spec: NOTIF-071
#[test]
fn notif_071_one_due_task_is_posted_as_itself() {
    let (app, _hl, _d, _) = window("tasks-one", &[("Rent.md", "- [ ] pay rent 📅 2020-01-01\n")]);
    let e = app.notify.entries().next().expect("one notification");
    assert_eq!((e.title.as_deref(), e.place.name.as_str()), (Some("pay rent"), "Rent"));
    assert_eq!(e.target, Target::NoteLine { rel: "Rent.md".into(), line: 0 });
}

// spec: NOTIF-061, NOTIF-064
#[test]
fn notif_061_the_notifications_tab_lists_every_source_and_a_change_applies_at_once() {
    let (mut app, mut hl, _d, _) = window("tab", &[]);
    app.open_settings(SettingsTab::Notifications);
    hl.frames(&mut app, 3);
    assert!(matches!(&app.modal, Some(Modal::Settings { tab, .. }) if *tab == SettingsTab::Notifications));
    for s in Source::all() {
        assert!(shown(&hl, s.label()), "{} is listed: {:?}", s.label(), hl.text);
    }
    assert!(shown(&hl, "at most every") && shown(&hl, "minutes"));
    // changed in the config, used by the next frame (no restart)
    app.cfg.notifications.tasks.enabled = false;
    hl.frames(&mut app, 1);
    assert!(!app.notify.policy.tasks.enabled);
    app.notify_post(inc("Plan", "now off", "off"));
    assert_eq!(app.notify.entries().count(), 0);
}

// spec: NOTIF-025, NOTIF-026, NOTIF-027, NOTIF-041, NOTIF-042, NOTIF-046
#[test]
fn notif_025_the_bell_counts_the_unread_and_its_popup_opens_the_item_and_reads_it() {
    let (mut app, mut hl, _d, _) = window("bell", &[("Rent.md", "# Rent\n\n- [ ] pay rent 📅 2020-01-01\n")]);
    // the one notification of the vault's due task is unread: the bell says 1
    assert_eq!(app.notify.unread(), 1);
    assert!(shown(&hl, "1"), "{:?}", hl.text);
    let bell = app.notify.bell.expect("the bell is in the status bar");
    hl.click(&mut app, bell.center(), egui::PointerButton::Primary);
    assert!(app.notify.popup_open);
    assert!(shown(&hl, "pay rent") && shown(&hl, "Tasks due"), "the list: {:?}", hl.text);
    // a click on the entry opens the note at its line (a new tab: none shows it), marks it read and closes the popup
    app.notify.banners.clear();
    hl.frames(&mut app, 2);
    let at = hl.text.iter().find(|(t, _)| t == "pay rent").map(|(_, p)| *p).expect("the entry in the popup");
    let tabs = app.tabbar.tabs.len();
    hl.click(&mut app, at + egui::vec2(5.0, 5.0), egui::PointerButton::Primary);
    assert_eq!(app.notify.unread(), 0);
    assert!(!app.notify.popup_open);
    assert!(matches!(&app.tabbar.tabs[app.tabbar.active].view, crate::app::View::Note(p) if p == &PathBuf::from("Rent.md")), "{:?}", app.tabbar.tabs[app.tabbar.active].view);
    assert_eq!(app.tabbar.tabs.len(), tabs + 1);
}

// spec: EXT-051
#[test]
fn ext_051_a_click_on_an_extension_target_opens_the_view_of_its_source_and_nothing_when_it_is_not_installed() {
    let (mut app, _hl, _d, _) = window("ext-target", &[("Ideas.md", "# Ideas\n")]);
    let target = |addon: &str, name: &str| Target::Extension { source: crate::registry::Key::new(addon, name).unwrap(), data: serde_json::json!({"id": 3}) };
    let calendar = target("shale", "calendar");
    assert!(matches!(app.notify_open_actions(&calendar).as_slice(), [crate::app::Action::ShowViewInNewTab(v)] if v.is_calendar()), "no tab shows the view yet: a new one");
    app.show_view(crate::app::View::calendar(), true);
    assert!(matches!(app.notify_open_actions(&calendar).as_slice(), [crate::app::Action::ShowView(v)] if v.is_calendar()), "the tab that shows it is reused");
    assert!(app.notify_open_actions(&target("not-installed", "inbox")).is_empty(), "a source that is not registered opens nothing");
}

// spec: NOTIF-041, NOTIF-042, NOTIF-045
#[test]
fn notif_042_an_open_tab_of_the_target_is_reused_and_else_a_new_one_opens() {
    let (mut app, _hl, _d, _) = window("reuse", &[("Ideas.md", "# Ideas\n\none\ntwo\nthree\n")]);
    let rel = "Ideas.md";
    let none_open = app.notify_open_actions(&Target::NoteLine { rel: rel.into(), line: 2 });
    assert!(matches!(none_open.as_slice(), [crate::app::Action::Open { new_tab: true, .. }, crate::app::Action::GotoLine { line: 2, .. }]));
    app.open(std::path::Path::new(rel), false);
    let open = app.notify_open_actions(&Target::NoteLine { rel: rel.into(), line: 2 });
    assert!(matches!(open.as_slice(), [crate::app::Action::GotoLine { line: 2, .. }]));
    assert!(matches!(app.notify_open_actions(&Target::Tasks).as_slice(), [crate::app::Action::ShowViewInNewTab(_)]));
    app.show_view(crate::app::View::Tasks, true);
    assert!(matches!(app.notify_open_actions(&Target::Tasks).as_slice(), [crate::app::Action::ShowView(_)]));
}

// spec: NOTIF-008
#[test]
fn notif_008_the_task_list_shown_in_the_focused_window_gets_no_ping_for_tasks() {
    let (mut app, mut hl, _d, _) = window("focus", &[]);
    app.show_view(crate::app::View::Tasks, false);
    hl.frames(&mut app, 2);
    let bundle = Incoming { target: Target::Tasks, ..inc("Tasks", "2 tasks due today", "b1") };
    app.notify_post(bundle.clone());
    assert_eq!(app.notify.entries().count(), 0, "the Tasks view is the active tab and the window is focused");
    // another tab active: delivered
    app.show_view(crate::app::View::graph(), true);
    hl.frames(&mut app, 2);
    app.notify_post(Incoming { keys: vec!["b2".into()], ..bundle.clone() });
    assert_eq!(app.notify.entries().count(), 1);
    // the window without the system's focus: delivered although the view shows
    app.show_view(crate::app::View::Tasks, false);
    hl.frames(&mut app, 2);
    app.notify.window_focused = false;
    app.notify_post(Incoming { keys: vec!["b3".into()], ..bundle });
    assert_eq!(app.notify.entries().count(), 2);
}

// spec: NOTIF-031, NOTIF-032, NOTIF-033, NOTIF-034
#[test]
fn notif_031_a_banner_shows_for_eight_seconds_opens_on_a_click_and_a_cross_only_dismisses_it() {
    let (mut app, mut hl, _d, clock) = window("banner", &[]);
    app.notify_post(inc("Plan", "banner one", "b1"));
    app.notify_post(inc("Plan", "banner two", "b2"));
    hl.frames(&mut app, 2);
    assert!(shown(&hl, "banner one") && shown(&hl, "banner two"), "two cards: {:?}", hl.text);
    let screen_bottom = 900.0;
    assert!(hl.text.iter().filter(|(t, _)| t.starts_with("banner")).all(|(_, p)| p.y < screen_bottom - 40.0), "above the toasts and the status bar");
    // the cross of one card dismisses it and leaves its entry
    let cross = hl.text.iter().find(|(t, _)| t == "×").map(|(_, p)| *p).expect("a cross");
    hl.click(&mut app, cross + egui::vec2(3.0, 5.0), egui::PointerButton::Primary);
    assert_eq!((app.notify.banners.len(), app.notify.entries().count(), app.notify.unread()), (1, 2, 2));
    // a click on the other opens it and reads it
    let line = hl.text.iter().find(|(t, _)| t.starts_with("banner")).map(|(_, p)| *p).unwrap();
    hl.click(&mut app, line + egui::vec2(5.0, 5.0), egui::PointerButton::Primary);
    assert_eq!((app.notify.banners.len(), app.notify.unread()), (0, 1));
    // the rest of the cards go by themselves after 8 seconds
    app.notify_post(inc("Plan", "banner three", "b3"));
    clock.fetch_add(i64::from(crate::messages::DEFAULT_SECS) - 1, Ordering::SeqCst);
    hl.frames(&mut app, 1);
    assert_eq!(app.notify.banners.len(), 1);
    clock.fetch_add(2, Ordering::SeqCst);
    hl.frames(&mut app, 1);
    assert_eq!(app.notify.banners.len(), 0);
}

// spec: NOTIF-186
#[test]
fn notif_186_the_open_list_of_the_bell_is_not_covered_by_a_card() {
    let (mut app, mut hl, _d, _) = window("list", &[]);
    app.notify_post(inc("Plan", "came before", "o1"));
    app.notify.popup_open = true;
    app.notify_post(inc("Plan", "came while open", "o2"));
    hl.frames(&mut app, 2);
    for text in ["came before", "came while open"] {
        assert_eq!(hl.text.iter().filter(|(t, _)| t.contains(text)).count(), 1, "only the row of the list: {:?}", hl.text);
    }
    assert_eq!((app.notify.entries().count(), app.notify.unread()), (2, 2), "both are listed");
    app.notify.popup_open = false;
    hl.frames(&mut app, 2);
    assert_eq!(app.notify.banners.len(), 1, "no card afterwards for what arrived in the list");
    assert!(shown(&hl, "came before") && !shown(&hl, "came while open"), "{:?}", hl.text);
}

// spec: NOTIF-051, NOTIF-052, NOTIF-053, NOTIF-054
#[test]
fn notif_054_the_shortcuts_are_commands_with_free_keys_and_do_their_work() {
    use crate::keys::{Action as K, Binding, Keymap};
    let keys = Keymap::default();
    assert!(crate::keys::defs().any(|d| d.action == K::NotifyOpenNewest && d.id == "global.notify_open_newest"), "still a command");
    for a in [K::NotifyNext, K::NotifyDismissAll] {
        let b = keys.bindings(a);
        assert_eq!(b.len(), 1, "{a:?} has a default key");
        assert_eq!(keys.clashes_of(a, &b[0]), Vec::<K>::new(), "{a:?}");
        assert!(crate::keys::defs().any(|d| d.action == a && d.id.starts_with("global.notify_")), "listed in the keymap");
    }
    assert_eq!(keys.bindings(K::NotifyOpenNewest), Vec::<Binding>::new(), "no default key: Ctrl+Shift+N is the capture menu (#1617)");
    let (mut app, mut hl, _d, _) = window("keys", &[]);
    app.notify_post(inc("Plan", "one", "1"));
    app.notify_post(inc("Plan", "two", "2"));
    app.notify_keys(Some(K::NotifyOpenNewest));
    assert_eq!(app.notify.unread(), 1, "the newest was opened and read");
    hl.frames(&mut app, 2);
    app.notify_keys(Some(K::NotifyDismissAll));
    assert_eq!((app.notify.unread(), app.notify.banners.len()), (0, 0));
}

// spec: NOTIF-025, NOTIF-031 (the made-up notifications of the guide's pictures)
#[test]
fn notif_demo_views_list_every_source_and_keep_one_banner() {
    let (mut app, _hl, _d, _c) = window("demo-list", &[]);
    app.notify_demo("notifications");
    let sources: Vec<Source> = app.notify.entries().map(|e| e.source).collect();
    assert!(sources.contains(&Source::CALENDAR) && sources.contains(&Source::MAIL) && sources.contains(&Source::TASKS));
    assert!(app.notify.popup_open && app.notify.banners.is_empty());
    for (view, source, headline) in [("notification-calendar", Source::CALENDAR, "Team meeting"), ("notification-mail", Source::MAIL, "5 new mails in INBOX (Work)"), ("notification-banner", Source::TASKS, "3 tasks due today, 1 overdue")] {
        let (mut app, _hl, _d, _c) = window("demo-banner", &[]);
        app.notify_demo(view);
        assert_eq!(app.notify.banners.len(), 1, "{view}");
        let e = app.notify.entry(app.notify.banners[0].id).expect("the banner's entry");
        assert_eq!((e.source, e.headline().as_str()), (source, headline), "{view}");
    }
}

// spec: NOTIF-032, NOTIF-177
#[test]
fn notif_177_a_card_stays_until_it_is_closed_when_the_setting_says_so() {
    let (mut app, mut hl, _d, clock) = window("card-stays", &[]);
    app.cfg.notifications.message_seconds = 0;
    hl.frames(&mut app, 1);
    app.notify_post(inc("Plan", "stays", "s1"));
    clock.fetch_add(100_000, Ordering::SeqCst);
    hl.frames(&mut app, 2);
    assert_eq!(app.notify.banners.len(), 1);
}
