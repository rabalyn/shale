//! Sounds and do not disturb of the notification center (NOTIF-121 to NOTIF-142, #807): the bus
//! with an injected clock and a recorder in place of the sound card, so no test sleeps or plays.

use super::sound::{parse_clock, SOUND_GAP_SECS};
use super::tests::{bus, inc, window};
use super::*;
use crate::focus_timer::config::SoundChoice;
use crate::keys::Action as K;
use crate::media::chime::Tone;
use crate::settings::SettingsTab;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

type Played = Arc<Mutex<Vec<(Tone, f32)>>>;

/// The clock of `bus()` at the start.
const START_TIME: i64 = 1_800_000_000;

/// A bus whose sounds go to a list, with the tasks source ringing the chime.
fn ringing() -> (Notifier, Arc<AtomicI64>, Played) {
    let (mut n, clock) = bus();
    let played: Played = Arc::default();
    let p = played.clone();
    n.set_player(move |tone, volume| p.lock().unwrap().push((tone, volume)));
    n.policy.sounds.tasks = SourceSound::new(SoundChoice::Chime);
    (n, clock, played)
}

fn count(p: &Played) -> usize {
    p.lock().unwrap().len()
}

/// The local minute of the day at `utc`, so that a window can be built around it in any time zone.
fn minute_of(utc: i64) -> u32 {
    (crate::calendar::time::utc_to_local(utc).1.rem_euclid(86_400) / 60) as u32
}

fn clock_text(minute: u32) -> String {
    format!("{:02}:{:02}", minute / 60 % 24, minute % 60)
}

/// A window of the local day that holds `utc` and reaches two minutes either side (across midnight too).
fn window_around(utc: i64) -> DndConfig {
    let m = minute_of(utc);
    DndConfig { schedule: true, from: clock_text((m + 1440 - 2) % 1440), to: clock_text((m + 2) % 1440), ..DndConfig::default() }
}

// spec: NOTIF-121
#[test]
fn notif_121_every_source_but_the_timer_has_a_sound_setting_and_only_calendar_rings_by_default() {
    let d = NotifyConfig::default();
    assert_eq!(d.sounds.calendar, SourceSound::new(SoundChoice::Chime));
    for s in [&d.sounds.tasks, &d.sounds.feeds, &d.sounds.mail, &d.sounds.chat] {
        assert_eq!((s.sound, s.sound_file.as_ref(), s.gain()), (SoundChoice::None, None, 0.6));
    }
    for s in Source::all() {
        assert_eq!(s.sound(&d.sounds).is_some(), s != Source::TIMER, "{s:?}");
    }
    let (c, _) = crate::config::Config::parse_text("[notifications.sounds.mail]\nsound = \"file\"\nsound_file = \"ding.wav\"\nvolume = 0.25\n").unwrap();
    assert_eq!((c.notifications.sounds.mail.sound, c.notifications.sounds.mail.volume), (SoundChoice::File, 0.25));
    assert_eq!(c.notifications.sounds.calendar, d.sounds.calendar, "a missing key falls back to its default");
    let text = crate::config::Config::default().file_text();
    assert!(text.contains("[notifications.sounds.calendar]") && text.contains("[notifications.dnd]"), "{text}");
    let loud = SourceSound { volume: 7.0, ..SourceSound::default() };
    let nan = SourceSound { volume: f32::NAN, ..SourceSound::default() };
    assert_eq!((loud.gain(), nan.gain()), (1.0, 0.6));
}

// spec: NOTIF-122
#[test]
fn notif_122_a_delivered_item_plays_once_a_bundle_once_and_a_dropped_one_never() {
    let (mut n, clock, played) = ringing();
    n.post(inc("Plan", "one", "k1"), false);
    assert_eq!(played.lock().unwrap().as_slice(), [(Tone::Chime, 0.6)]);
    clock.fetch_add(10, Ordering::SeqCst);
    // dedup, the focus rule and a source that is off make no sound
    n.post(inc("Plan", "one", "k1"), false);
    n.post(inc("Plan", "seen", "k2"), true);
    n.policy.tasks.enabled = false;
    n.post(inc("Plan", "off", "k3"), false);
    n.policy.tasks.enabled = true;
    assert_eq!(count(&played), 1);
    // held items make none until they are delivered, and then one sound for the bundle
    n.policy.tasks.min_minutes = 5;
    clock.fetch_add(400, Ordering::SeqCst);
    n.post(inc("Plan", "a", "a"), false);
    clock.fetch_add(10, Ordering::SeqCst);
    for k in ["b", "c", "d"] {
        n.post(inc("Plan", k, k), false);
    }
    assert_eq!(count(&played), 2, "the first came at once, the others are held");
    clock.fetch_add(301, Ordering::SeqCst);
    n.tick();
    assert_eq!((count(&played), n.entries().count()), (3, 3), "three held items, one bundle, one sound");
}

// spec: NOTIF-123
#[test]
fn notif_123_a_file_choice_without_a_file_plays_the_chime_and_with_one_the_file() {
    let dir = test_dir::TestDir::new("notify-sound-file");
    let file = dir.join("ding.wav");
    std::fs::write(&file, b"x").unwrap();
    let with = |sound, f: Option<std::path::PathBuf>| SourceSound { sound, sound_file: f, volume: 0.3 }.tone();
    assert_eq!(with(SoundChoice::None, Some(file.clone())), None);
    assert_eq!(with(SoundChoice::Chime, Some(file.clone())), Some(Tone::Chime));
    assert_eq!(with(SoundChoice::File, None), Some(Tone::Chime));
    assert_eq!(with(SoundChoice::File, Some(dir.join("missing.wav"))), Some(Tone::Chime));
    assert_eq!(with(SoundChoice::File, Some(file.clone())), Some(Tone::File(file.clone())));
    // and the bus hands the file and the volume to the player
    let (mut n, _, played) = ringing();
    n.policy.sounds.tasks = SourceSound { sound: SoundChoice::File, sound_file: Some(file.clone()), volume: 0.3 };
    n.post(inc("Plan", "x", "x"), false);
    assert_eq!(played.lock().unwrap().as_slice(), [(Tone::File(file), 0.3)]);
}

// spec: NOTIF-124
#[test]
fn notif_124_never_more_than_one_sound_within_three_seconds() {
    let (mut n, clock, played) = ringing();
    n.post(inc("Plan", "a", "a"), false);
    n.post(inc("Other", "b", "b"), false);
    assert_eq!((count(&played), n.entries().count(), n.banners.len()), (1, 2, 2), "the second is delivered, silently");
    clock.fetch_add(SOUND_GAP_SECS - 1, Ordering::SeqCst);
    n.post(inc("Plan", "c", "c"), false);
    assert_eq!(count(&played), 1);
    clock.fetch_add(1, Ordering::SeqCst);
    n.post(inc("Plan", "d", "d"), false);
    assert_eq!(count(&played), 2);
}

// spec: NOTIF-125, NOTIF-136
#[test]
fn notif_125_the_timer_notification_never_plays_a_sound_of_its_own() {
    let (mut n, _, played) = ringing();
    let mut timer = inc("Pomodoro", "Focus ended", "t1");
    timer.source = Source::TIMER;
    timer.target = Target::Timer;
    n.post(timer, false);
    assert_eq!((count(&played), n.banners.len(), n.sound_for(Source::TIMER).is_none()), (0, 1, true), "its banner shows, its phase sound is the timer's own");
    n.policy.dnd.manual = true;
    assert!(n.hushed(Source::TIMER), "do not disturb holds the banner of the timer too");
}

// spec: NOTIF-131
#[test]
fn notif_131_a_window_crossing_midnight_holds_its_ends_and_an_empty_or_bad_one_holds_nothing() {
    let at = |h: u32, m: u32| h * 60 + m;
    let night = DndConfig { schedule: true, ..DndConfig::default() };
    for (minute, want) in [(at(23, 30), true), (at(22, 0), true), (at(0, 0), true), (at(6, 59), true), (at(7, 0), false), (at(12, 0), false), (at(21, 59), false)] {
        assert_eq!(night.window_contains(minute), want, "22:00 to 07:00 at {minute}");
    }
    let day = DndConfig { from: "09:00".into(), to: "17:30".into(), ..night.clone() };
    assert!(day.window_contains(at(9, 0)) && day.window_contains(at(17, 29)) && !day.window_contains(at(17, 30)) && !day.window_contains(at(8, 59)));
    let same = DndConfig { from: "08:00".into(), to: "08:00".into(), ..night.clone() };
    let bad = DndConfig { from: "late".into(), ..night };
    assert!(!same.window_contains(at(8, 0)) && !bad.window_contains(at(23, 0)));
    assert_eq!((parse_clock("07:05"), parse_clock(" 7:5 "), parse_clock("24:00"), parse_clock("12:60"), parse_clock("noon")), (Some(425), Some(425), None, None, None));
}

// spec: NOTIF-131, NOTIF-132
#[test]
fn notif_131_the_window_and_the_switch_make_do_not_disturb() {
    let (mut n, clock, _) = ringing();
    assert!(!n.dnd_on(), "off by default");
    n.policy.dnd = DndConfig { schedule: false, ..window_around(START_TIME) };
    assert!(!n.dnd_on(), "a window that is not switched on holds nothing");
    n.policy.dnd.schedule = true;
    assert!(n.dnd_on(), "the local time of the bus clock is in the window");
    // 3 hours later it is out of the window of two minutes either side
    clock.fetch_add(3 * 3600, Ordering::SeqCst);
    assert!(!n.dnd_on());
    n.policy.dnd.manual = true;
    assert!(n.dnd_on() && n.hushed(Source::MAIL), "the switch needs no window");
}

// spec: NOTIF-133, NOTIF-137
#[test]
fn notif_133_while_do_not_disturb_is_on_a_notification_is_only_listed() {
    let (mut n, clock, played) = ringing();
    n.policy.dnd.manual = true;
    n.post(inc("Plan", "quiet", "q1"), false);
    assert_eq!((n.entries().count(), n.unread(), n.banners.len(), count(&played)), (1, 1, 0, 0), "listed and unread, no banner, no sound");
    assert!(n.hushed(Source::TASKS) && n.sound_for(Source::TASKS).is_some(), "what an OS backend asks");
    // dedup works as before
    n.post(inc("Plan", "quiet", "q1"), false);
    assert_eq!(n.entries().count(), 1);
    // off again: banner and sound come back for what follows
    n.policy.dnd.manual = false;
    clock.fetch_add(1, Ordering::SeqCst);
    n.post(inc("Plan", "loud", "q2"), false);
    assert_eq!((n.entries().count(), n.banners.len(), count(&played)), (2, 1, 1));
}

// spec: NOTIF-135
#[test]
fn notif_135_calendar_reminders_can_break_through() {
    let (mut n, _, played) = ringing();
    n.policy.sounds.calendar = SourceSound::new(SoundChoice::Chime);
    n.policy.dnd.manual = true;
    let mut reminder = inc("Work", "Standup", "c1");
    reminder.source = Source::CALENDAR;
    reminder.target = Target::Calendar;
    n.post(reminder.clone(), false);
    assert_eq!((n.banners.len(), count(&played)), (0, 0), "held back by default");
    n.policy.dnd.calendar_breaks_through = true;
    reminder.keys = vec!["c2".into()];
    n.post(reminder, false);
    assert_eq!((n.banners.len(), count(&played)), (1, 1), "the chime of the calendar and its banner");
    assert!(n.hushed(Source::TASKS) && !n.hushed(Source::CALENDAR));
}

// spec: NOTIF-132
#[test]
fn notif_132_the_command_and_the_box_of_the_popup_switch_do_not_disturb() {
    use crate::keys::{Binding, Keymap};
    let keys = Keymap::default();
    let b = keys.bindings(K::NotifyDnd);
    assert_eq!(b, vec![Binding::parse("Ctrl+Shift+A").unwrap()]);
    assert_eq!(keys.clashes_of(K::NotifyDnd, &b[0]), Vec::<K>::new());
    assert!(crate::keys::DEFS.iter().any(|d| d.action == K::NotifyDnd && d.id == "global.notify_dnd"));
    let (mut app, mut hl, _d, _) = window("dnd-key", &[]);
    assert!(!app.cfg.notifications.dnd.manual);
    app.notify_keys(Some(K::NotifyDnd));
    assert!(app.cfg.notifications.dnd.manual && app.notify.dnd_on());
    // the box in the popup shows it and a click on it switches it off again
    app.notify.popup_open = true;
    hl.frames(&mut app, 2);
    let at = hl.text.iter().find(|(t, _)| t == "Do not disturb").map(|(_, p)| *p).expect("the box in the popup");
    hl.click(&mut app, at + egui::vec2(5.0, 5.0), egui::PointerButton::Primary);
    hl.frames(&mut app, 1);
    assert!(!app.cfg.notifications.dnd.manual && !app.notify.dnd_on());
}

/// Is a red disc, the mark of do not disturb, among the shapes?
fn has_mark(shapes: &[egui::epaint::ClippedShape]) -> bool {
    fn red(s: &egui::Shape) -> bool {
        match s {
            egui::Shape::Circle(c) => c.fill == egui::Color32::from_rgb(200, 60, 60),
            egui::Shape::Vec(v) => v.iter().any(red),
            _ => false,
        }
    }
    shapes.iter().any(|c| red(&c.shape))
}

// spec: NOTIF-134
#[test]
fn notif_134_the_bell_shows_a_mark_and_the_popup_a_ticked_box_while_do_not_disturb_is_on() {
    let (mut app, mut hl, _d, _) = window("dnd-mark", &[]);
    assert!(!has_mark(&hl.frame(&mut app, vec![]).shapes), "no mark while it is off");
    app.cfg.notifications.dnd.manual = true;
    hl.frames(&mut app, 1);
    assert!(has_mark(&hl.frame(&mut app, vec![]).shapes), "the mark");
    // a notification is still counted by the bell, with no banner
    app.notify_post(inc("Plan", "quiet", "m1"));
    assert_eq!((app.notify.unread() > 0, app.notify.banners.len()), (true, 0));
}

// spec: NOTIF-141
#[test]
fn notif_141_the_tab_has_a_sound_row_for_four_sources_and_the_dnd_section() {
    let (mut app, mut hl, _d, _) = window("sound-tab", &[]);
    // tall enough for the whole tab, with the section of system notifications (NOTIF-160)
    hl.set_size(egui::vec2(1500.0, 1200.0));
    app.open_settings(SettingsTab::Notifications);
    hl.frames(&mut app, 3);
    let shown = |t: &str| hl.text.iter().any(|(s, _)| s.contains(t));
    assert!(shown("Sounds") && shown("Do not disturb") && shown("Calendar reminders break through"), "{:?}", hl.text);
    // the calendar chimes by default, so its row has a volume and a "Play" button
    assert!(shown("Play"));
    let n = |label: &str| hl.text.iter().filter(|(s, _)| s == label).count();
    // tasks: its source row and its sound row; the timer: the source row and its own tab in the list of tabs, no sound row
    // the demo vault behind the dialog shows "Feeds" and "Focus timer" once more (a ribbon button or its panel)
    assert_eq!((n("Tasks due"), n("Calendar reminders"), n("Feeds"), n("New mail")), (2, 2, 4, 2), "the Feeds tab is in the list of tabs too");
    assert_eq!(n("Focus timer"), 3);
    // a change applies at once
    app.cfg.notifications.sounds.tasks.sound = SoundChoice::Chime;
    hl.frames(&mut app, 1);
    assert!(app.notify.sound_for(Source::TASKS).is_some());
}

// spec: NOTIF-142
#[test]
fn notif_142_the_settings_are_notifications_sounds_and_dnd_with_defaults() {
    let d = DndConfig::default();
    assert_eq!((d.manual, d.schedule, d.from.as_str(), d.to.as_str(), d.calendar_breaks_through), (false, false, "22:00", "07:00", false));
    let (c, _) = crate::config::Config::parse_text("[notifications.dnd]\nschedule = true\nfrom = \"23:15\"\nlater = 1\n").unwrap();
    assert_eq!((c.notifications.dnd.schedule, c.notifications.dnd.from.as_str(), c.notifications.dnd.to.as_str()), (true, "23:15", "07:00"));
    let described = crate::config::text::described_keys();
    for key in ["notifications.dnd.manual", "notifications.dnd.to", "notifications.sounds.feeds.volume", "notifications.sounds.tasks.sound_file"] {
        assert!(described.contains(&key), "{key} has a description");
    }
}
