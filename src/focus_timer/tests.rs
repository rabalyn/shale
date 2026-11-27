//! The focus timer without a window: the settings, the state machine and what a restart keeps.
//! The machine is given the time, so nothing here sleeps.

use super::config::{builtin_presets, length, FocusTimerConfig, Kind, Phase, Preset, SoundChoice};
use super::machine::{Clock, Machine};
use super::store::Saved;
use super::{clock, repaint_in, FocusTimer};
use crate::config::Config;
use std::time::Duration;

const T0: i64 = 1_800_000_000;

fn phase(name: &str, secs: u32, kind: Kind) -> Phase {
    Phase { name: name.into(), seconds: secs, kind, ..Phase::default() }
}

/// 10 s of focus and 4 s of break, `loops` rounds.
fn small(loops: Option<u32>) -> Preset {
    Preset { name: "Small".into(), loops, phases: vec![phase("Focus", 10, Kind::Work), phase("Break", 4, Kind::Break)] }
}

fn started(loops: Option<u32>) -> Machine {
    Machine::start(&small(loops), T0).unwrap()
}

// ---------------------------------------------------------------- the settings

// spec: FOCUS-001
#[test]
fn focus_001_a_new_settings_file_has_the_three_builtin_presets_and_the_sound_on() {
    let c = Config::default();
    let names: Vec<&str> = c.focus_timer.presets.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Pomodoro 25/5", "Long focus 50/10", "Micro-breaks 10 min / 30 s"]);
    let lengths = |p: &Preset| p.phases.iter().map(|x| x.seconds).collect::<Vec<_>>();
    assert_eq!(lengths(&c.focus_timer.presets[0]), [1500, 300]);
    assert_eq!(lengths(&c.focus_timer.presets[1]), [3000, 600]);
    assert_eq!(lengths(&c.focus_timer.presets[2]), [600, 30], "a break of 30 seconds");
    assert!(c.focus_timer.presets.iter().all(|p| p.loops.is_none()), "endless");
    assert!(c.focus_timer.presets.iter().all(|p| p.phases[0].kind == Kind::Work && p.phases[1].kind == Kind::Break && p.phases[1].overlay && !p.phases[0].overlay));
    assert!(c.focus_timer.sound && (c.focus_timer.volume - 0.6).abs() < 1e-6);
    // a settings file that has no [focus_timer] yet gets the same, with no version change
    let (back, _) = Config::parse_text("toolbar_size = 100\n").unwrap();
    assert_eq!(back.focus_timer, FocusTimerConfig::default());
}

// spec: FOCUS-001, FOCUS-002
#[test]
fn focus_001_the_settings_file_is_read_and_a_wrong_shape_or_an_empty_list_falls_back() {
    // lines that are left out take their defaults
    let (c, _) = Config::parse_text("[focus_timer]\nvolume = 0.25\n").unwrap();
    assert_eq!((c.focus_timer.sound, c.focus_timer.volume), (true, 0.25));
    assert_eq!(c.focus_timer.presets, builtin_presets());
    // a preset typed by hand, the words of the kinds and sounds, the rest by default
    let text = "[focus_timer]\nsound = false\n[[focus_timer.presets]]\nname = \"Deep\"\nloops = 2\n[[focus_timer.presets.phases]]\nname = \"Write\"\nseconds = 2400\nkind = \"work\"\nsound = \"file\"\nsound_file = \"/music/bell.ogg\"\n[[focus_timer.presets.phases]]\nname = \"Walk\"\nseconds = 20\nkind = \"break\"\nsound = \"none\"\noverlay = true\nimage = \"/pictures/sea.png\"\n";
    let (c, _) = Config::parse_text(text).unwrap();
    assert!(!c.focus_timer.sound);
    let p = &c.focus_timer.presets[0];
    assert_eq!((p.name.as_str(), p.loops, p.phases.len()), ("Deep", Some(2), 2));
    assert_eq!((p.phases[0].seconds, p.phases[0].kind, p.phases[0].sound, p.phases[0].sound_file.as_deref()), (2400, Kind::Work, SoundChoice::File, Some(std::path::Path::new("/music/bell.ogg"))));
    assert_eq!((p.phases[1].kind, p.phases[1].sound, p.phases[1].overlay, p.phases[1].image.as_deref()), (Kind::Break, SoundChoice::None, true, Some(std::path::Path::new("/pictures/sea.png"))));
    assert_eq!(p.phases[1].sound_file, None);
    // a table of the wrong shape or a word that is not known leaves the whole table at its defaults, not the file unreadable
    for bad in ["focus_timer = 3\n", "[focus_timer]\nvolume = \"loud\"\n", "[focus_timer]\n[[focus_timer.presets]]\n[[focus_timer.presets.phases]]\nkind = \"nap\"\n"] {
        let (c, _) = Config::parse_text(bad).unwrap();
        assert_eq!(c.focus_timer, FocusTimerConfig::default(), "{bad}");
    }
    // no preset, or one without a phase, is not a timer that runs: the built-in ones are used
    let none = FocusTimerConfig { presets: vec![], ..Default::default() };
    assert_eq!(none.presets(), builtin_presets());
    let empty = FocusTimerConfig { presets: vec![Preset { name: "Empty".into(), loops: None, phases: vec![] }], ..Default::default() };
    assert_eq!(empty.presets(), builtin_presets());
    assert!(Machine::start(&empty.presets[0], T0).is_none());
}

// spec: FOCUS-001, FOCUS-002
#[test]
fn focus_002_a_phase_is_never_shorter_than_a_second_and_the_volume_stays_between_0_and_1() {
    assert_eq!(phase("x", 0, Kind::Work).secs(), 1);
    assert_eq!(phase("x", 30, Kind::Break).secs(), 30);
    for (v, want) in [(0.5, 0.5), (3.0, 1.0), (-1.0, 0.0), (f32::NAN, 0.0)] {
        assert_eq!(FocusTimerConfig { volume: v, ..Default::default() }.gain(), want, "{v}");
    }
    assert_eq!(length(1500), "25 min");
    assert_eq!(length(30), "30 s");
    assert_eq!(length(90), "1 min 30 s");
    assert_eq!(builtin_presets()[2].summary(), "10 min focus, 30 s look away, endless");
    assert_eq!(small(Some(1)).summary(), "10 s focus, 4 s break, once");
    assert_eq!(small(Some(3)).summary(), "10 s focus, 4 s break, 3 rounds");
}

// ---------------------------------------------------------------- the machine

// spec: FOCUS-003
#[test]
fn focus_003_the_phases_run_in_order_and_each_end_is_reported_with_the_next_phase() {
    let mut m = started(None);
    assert_eq!((m.current().name.as_str(), m.left(T0), m.left(T0 + 3)), ("Focus", 10, 7));
    assert_eq!(m.upcoming().map(|p| p.name.as_str()), Some("Break"));
    assert!(m.tick(T0 + 9).is_none(), "nothing ends before its time");
    let end = m.tick(T0 + 10).expect("the focus ends at its second");
    assert_eq!((end.preset.as_str(), end.ended.name.as_str(), end.next.as_ref().map(|p| p.name.as_str())), ("Small", "Focus", Some("Break")));
    assert_eq!((m.current().name.as_str(), m.left(T0 + 10), m.left(T0 + 12)), ("Break", 4, 2));
    assert!(m.tick(T0 + 10).is_none(), "an end is reported once");
    let end = m.tick(T0 + 14).unwrap();
    assert_eq!((end.ended.kind, end.next.map(|p| p.kind)), (Kind::Break, Some(Kind::Work)));
    assert_eq!((m.current().name.as_str(), m.round, m.left(T0 + 14)), ("Focus", 1, 10), "the next round starts with the first phase");
}

// spec: FOCUS-003
#[test]
fn focus_003_a_preset_with_rounds_stops_after_the_last_and_an_endless_one_goes_on() {
    let mut once = started(Some(1));
    assert!(once.tick(T0 + 10).unwrap().next.is_some());
    let end = once.tick(T0 + 14).unwrap();
    assert_eq!((end.ended.name.as_str(), end.next), ("Break", None), "after the last phase of the last round the preset is through");
    let mut two = started(Some(2));
    assert_eq!(two.round_text(), "Round 1 of 2");
    two.tick(T0 + 14);
    assert_eq!((two.round, two.round_text()), (1, "Round 2 of 2".to_string()));
    assert!(two.tick(T0 + 28).unwrap().next.is_none());
    // 0 rounds count as one
    let mut zero = started(Some(0));
    assert!(zero.tick(T0 + 14).unwrap().next.is_none());
    assert_eq!(started(Some(1)).round_text(), "", "one round needs no number");
    // endless: a hundred rounds later it is still going
    let mut forever = started(None);
    let mut at = T0;
    for round in 0..100 {
        for secs in [10, 4] {
            at += secs;
            assert!(forever.tick(at).unwrap().next.is_some(), "round {round}");
        }
    }
    assert_eq!((forever.round, forever.round_text()), (100, "Round 101".to_string()));
}

// spec: FOCUS-004
#[test]
fn focus_004_pause_keeps_the_time_left_and_resume_goes_on_from_it() {
    let mut m = started(None);
    m.pause(T0 + 3);
    assert_eq!((m.running(), m.clock), (false, Clock::Paused { left: 7 }));
    assert_eq!(m.left(T0 + 500), 7, "no time passes while it is paused");
    assert!(m.tick(T0 + 500).is_none(), "and nothing ends");
    m.pause(T0 + 600);
    assert_eq!(m.left(T0 + 600), 7, "pausing twice changes nothing");
    m.resume(T0 + 1000);
    assert_eq!((m.running(), m.left(T0 + 1000), m.left(T0 + 1004)), (true, 7, 3));
    assert!(m.tick(T0 + 1006).is_none() && m.tick(T0 + 1007).is_some());
    // toggle does both
    m.toggle(T0 + 1008);
    assert!(!m.running());
    m.toggle(T0 + 2000);
    assert!(m.running());
}

// spec: FOCUS-004
#[test]
fn focus_004_skip_starts_the_next_phase_in_full_and_keeps_a_pause() {
    let mut m = started(None);
    let end = m.skip(T0 + 2);
    assert_eq!((end.ended.name.as_str(), end.next.as_ref().map(|p| p.name.as_str())), ("Focus", Some("Break")));
    assert_eq!((m.current().name.as_str(), m.left(T0 + 2), m.running()), ("Break", 4, true), "the break has all its time");
    m.pause(T0 + 3);
    m.skip(T0 + 100);
    assert_eq!((m.current().name.as_str(), m.left(T0 + 5000), m.running()), ("Focus", 10, false), "skipping a paused timer leaves it paused, on the full phase");
    // the last phase skipped ends the preset
    let mut last = started(Some(1));
    last.skip(T0);
    assert_eq!(last.skip(T0).next, None);
}

// spec: FOCUS-005
#[test]
fn focus_005_a_late_tick_does_not_lose_time_and_a_long_sleep_reports_the_last_end_only() {
    // the tick comes 3 s after the end: the break still ends 4 s after the focus, not after the tick
    let mut m = started(None);
    assert!(m.tick(T0 + 13).is_some());
    assert_eq!(m.left(T0 + 13), 1, "the break runs from the end of the focus");
    assert_eq!(m.clock, Clock::Running { ends_at: T0 + 14 });
    // a computer that slept for 5 minutes and 7 s: rounds of 14 s have passed; the phase that runs is the right one
    let mut m = started(None);
    let end = m.tick(T0 + 307).unwrap();
    // 307 = 21 rounds of 14 s (294) + 13: in the break of round 22, 1 s left
    assert_eq!((m.round, m.current().name.as_str(), m.left(T0 + 307)), (21, "Break", 1));
    assert_eq!((end.ended.name.as_str(), end.next.map(|p| p.name)), ("Focus", Some("Break".to_string())), "the phase that ended last, the one that runs now");
    // a sleep past the end of a preset with rounds: through
    let mut m = started(Some(2));
    let end = m.tick(T0 + 100_000).unwrap();
    assert_eq!((end.ended.name.as_str(), end.next), ("Break", None));
}

// spec: FOCUS-005
#[test]
fn focus_005_the_time_left_is_never_negative_and_a_clock_goes_backwards_without_harm() {
    let m = started(None);
    assert_eq!(m.left(T0 + 99), 0);
    // the system clock set back: more time left than the phase has, which is shown as it is and ends in time
    assert_eq!(m.left(T0 - 5), 15);
    assert_eq!(clock(1500), "25:00");
    assert_eq!(clock(59), "0:59");
    assert_eq!(clock(3725), "1:02:05");
    assert_eq!(clock(-4), "0:00");
}

// spec: FOCUS-015
#[test]
fn focus_015_the_window_is_drawn_again_at_the_next_second_and_never_later_than_the_phase_end_or_a_second() {
    assert_eq!(repaint_in(600, 0), Duration::from_millis(1000), "just at a second: a second");
    assert_eq!(repaint_in(600, 250), Duration::from_millis(755));
    assert_eq!(repaint_in(600, 999), Duration::from_millis(6));
    assert!(repaint_in(600, 500) <= Duration::from_secs(1));
    assert_eq!(repaint_in(0, 100), Duration::from_millis(5), "the phase is over: at once");
    assert!(repaint_in(1, 0) <= Duration::from_secs(1));
    for subsec in (0..1000).step_by(37) {
        let d = repaint_in(30, subsec);
        assert!(d >= Duration::from_millis(5) && d <= Duration::from_secs(1), "{subsec}: {d:?}");
    }
}

// ---------------------------------------------------------------- the timer of the window

fn cfg_with(preset: Preset) -> FocusTimerConfig {
    FocusTimerConfig { presets: vec![preset], ..Default::default() }
}

// spec: FOCUS-004
#[test]
fn focus_004_start_toggle_skip_and_reset_of_the_timer() {
    let cfg = cfg_with(small(Some(1)));
    let mut t = FocusTimer::default();
    assert!(t.machine.is_none() && !t.overlay_shown());
    t.toggle(&cfg, T0);
    assert!(t.machine.as_ref().is_some_and(|m| m.running() && m.preset.name == "Small"), "the first toggle starts the chosen preset");
    t.toggle(&cfg, T0 + 2);
    assert!(!t.machine.as_ref().unwrap().running(), "the next one pauses");
    t.toggle(&cfg, T0 + 9);
    assert_eq!(t.machine.as_ref().unwrap().left(T0 + 9), 8, "and the next goes on");
    assert!(t.skip(T0 + 9).is_some());
    assert_eq!(t.machine.as_ref().unwrap().current().name, "Break");
    let end = t.skip(T0 + 9).unwrap();
    assert!(end.next.is_none() && t.machine.is_none(), "skipping the last phase ends the timer");
    assert!(t.skip(T0).is_none(), "nothing to skip");
    t.start(&cfg, T0);
    t.reset();
    assert!(t.machine.is_none(), "reset stops it");
    // a tick that ends the preset ends the timer, once
    t.start(&cfg, T0);
    assert!(t.tick(T0 + 10).unwrap().next.is_some());
    assert!(t.tick(T0 + 14).unwrap().next.is_none() && t.machine.is_none());
    assert!(t.tick(T0 + 15).is_none());
}

// spec: FOCUS-007
#[test]
fn focus_007_the_picker_chooses_a_preset_by_name_and_falls_back_to_the_first() {
    let cfg = FocusTimerConfig::default();
    let mut t = FocusTimer::default();
    assert_eq!(t.chosen(&cfg).name, "Pomodoro 25/5");
    t.select("Long focus 50/10");
    assert_eq!(t.chosen(&cfg).name, "Long focus 50/10");
    t.start(&cfg, T0);
    assert_eq!(t.machine.as_ref().unwrap().left(T0), 3000);
    t.select("Gone");
    assert_eq!(t.chosen(&cfg).name, "Pomodoro 25/5", "a preset that was removed from the settings: the first");
    // a running timer keeps its own copy: editing the preset does not change it
    let mut edited = cfg.clone();
    edited.presets[1].phases[0].seconds = 5;
    assert_eq!(t.machine.as_ref().unwrap().left(T0 + 1), 2999);
    assert_eq!(edited.presets[1].phases[0].seconds, 5);
    assert_eq!(t.machine.as_ref().unwrap().current().seconds, 3000);
}

// ---------------------------------------------------------------- a restart

fn state_file(tag: &str) -> (test_dir::TestDir, std::path::PathBuf) {
    let dir = test_dir::TestDir::new(&format!("focus-state-{tag}"));
    let path = dir.join("shale").join("focus-timer.json");
    (dir, path)
}

// spec: FOCUS-006
#[test]
fn focus_006_a_running_timer_comes_back_after_a_restart_with_the_right_time_left() {
    let (_dir, path) = state_file("running");
    let cfg = cfg_with(small(None));
    let (mut t, problem) = FocusTimer::restore(path.clone(), T0);
    assert!(problem.is_none() && t.machine.is_none(), "no file: no timer");
    t.select("Small");
    t.start(&cfg, T0);
    drop(t);
    // the window was closed for 6 s: the focus has 4 s left
    let (t, problem) = FocusTimer::restore(path.clone(), T0 + 6);
    assert!(problem.is_none());
    let m = t.machine.as_ref().expect("the timer is back");
    assert_eq!((m.current().name.as_str(), m.left(T0 + 6), m.running(), t.selected.as_str()), ("Focus", 4, true, "Small"));
    // closed for 11 s: the focus ended meanwhile, the break has 3 s left; nothing is announced (the end is not returned)
    let (t, _) = FocusTimer::restore(path.clone(), T0 + 11);
    let m = t.machine.as_ref().unwrap();
    assert_eq!((m.current().name.as_str(), m.left(T0 + 11)), ("Break", 3));
    // and the file now says so: a third start finds the same
    let (t, _) = FocusTimer::restore(path, T0 + 11);
    assert_eq!(t.machine.as_ref().unwrap().current().name, "Break");
}

// spec: FOCUS-006
#[test]
fn focus_006_a_paused_timer_stays_paused_and_a_finished_one_is_gone() {
    let (_dir, path) = state_file("paused");
    let cfg = cfg_with(small(Some(1)));
    let mut t = FocusTimer { path: Some(path.clone()), ..FocusTimer::default() };
    t.start(&cfg, T0);
    t.toggle(&cfg, T0 + 3);
    let (t, _) = FocusTimer::restore(path.clone(), T0 + 100_000);
    let m = t.machine.as_ref().unwrap();
    assert_eq!((m.running(), m.left(T0 + 100_000)), (false, 7), "a day later it still has 7 s");
    // a timer that would have ended while the program was closed
    let mut t = FocusTimer { path: Some(path.clone()), ..FocusTimer::default() };
    t.start(&cfg, T0);
    let (t, _) = FocusTimer::restore(path.clone(), T0 + 100);
    assert!(t.machine.is_none(), "the preset ran through: nothing to show");
    let (t, _) = FocusTimer::restore(path, T0 + 101);
    assert!(t.machine.is_none());
}

// spec: FOCUS-006
#[test]
fn focus_006_the_state_is_kept_on_this_device_in_a_file_of_its_own_and_not_in_the_vault() {
    let path = super::state_path().expect("a data folder");
    assert!(path.ends_with(std::path::Path::new("shale").join("focus-timer.json")), "{path:?}");
    let (_dir, file) = state_file("device");
    let mut t = FocusTimer { path: Some(file.clone()), ..FocusTimer::default() };
    t.start(&FocusTimerConfig::default(), T0);
    let json = String::from_utf8(crate::fsutil::read(&file).unwrap()).unwrap();
    assert!(json.contains("\"version\": 1") && json.contains("\"ends_at\"") && json.contains("Pomodoro 25/5"), "{json}");
    assert!(json.contains(&(T0 + 1500).to_string()), "the end of the phase is a wall-clock time: {json}");
}

// spec: FOCUS-006
#[test]
fn focus_006_a_file_that_cannot_be_read_is_set_aside_and_one_of_a_newer_shale_is_not_written() {
    let (_dir, path) = state_file("broken");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    crate::fsutil::write_atomic(&path, b"{ this is not json").unwrap();
    let (t, problem) = FocusTimer::restore(path.clone(), T0);
    assert!(t.machine.is_none());
    assert!(problem.is_some_and(|p| p.contains("focus timer state") && p.contains("could not be loaded")));
    assert!(std::fs::read_dir(path.parent().unwrap()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains("broken")), "the broken file is kept");
    // a newer Shale wrote it: its timer is used as far as understood and the file is left alone
    let (_dir, path) = state_file("newer");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let newer = String::from_utf8(crate::vault_state::to_bytes(&Saved { version: 9, selected: "Small".into(), machine: Machine::start(&small(None), T0) })).unwrap();
    crate::fsutil::write_atomic(&path, newer.as_bytes()).unwrap();
    let (mut t, problem) = FocusTimer::restore(path.clone(), T0 + 1);
    assert!(problem.is_some_and(|p| p.contains("newer Shale")));
    assert!(t.machine.is_some());
    t.reset();
    assert_eq!(String::from_utf8(crate::fsutil::read(&path).unwrap()).unwrap(), newer, "not overwritten");
}
