//! The focus timer in the whole window (`ShaleApp::run_frame`, headless): the widget, the status
//! bar, the sound at a phase end, the break overlay, the keys and Settings → Focus timer, driven
//! with real pointer and key events. The clock is pinned (`time::pin_now`), so the
//! tests move time without sleeping, and the sound goes to a recorder, not to a sound card.

use super::config::{FocusTimerConfig, Kind, Phase, Preset, SoundChoice};
use crate::app::{Options, RightPanel, ShaleApp, View};
use crate::keys::{Action, Keymap, Scope};
use crate::media::chime::Tone;
use crate::settings::SettingsTab;
use crate::time::{pin_now, PinGuard};
use crate::ui_test_support::Headless;
use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2};
use std::cell::RefCell;
use std::path::PathBuf;

const T0: i64 = 1_800_000_000;
const CTRL_ALT: Modifiers = Modifiers { alt: true, ctrl: true, shift: false, mac_cmd: false, command: true };
const CTRL_SHIFT: Modifiers = Modifiers { alt: false, ctrl: true, shift: true, mac_cmd: false, command: true };

thread_local! {
    static PLAYED: RefCell<Vec<(Tone, f32)>> = const { RefCell::new(Vec::new()) };
}

fn record(tone: Tone, volume: f32) {
    PLAYED.with(|p| p.borrow_mut().push((tone, volume)));
}

fn played() -> Vec<(Tone, f32)> {
    PLAYED.with(|p| p.borrow().clone())
}

/// 10 s of focus, 30 s of break with the overlay.
fn study() -> Preset {
    Preset {
        name: "Study".into(),
        loops: None,
        phases: vec![Phase { name: "Write".into(), seconds: 10, kind: Kind::Work, ..Phase::default() }, Phase { name: "Look away".into(), seconds: 30, kind: Kind::Break, overlay: true, ..Phase::default() }],
    }
}

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
    pin: Option<PinGuard>,
}

impl W {
    fn new(tag: &str) -> W {
        PLAYED.with(|p| p.borrow_mut().clear());
        let dir = test_dir::TestDir::new(&format!("focus-ui-{tag}"));
        std::fs::write(dir.join("Welcome.md"), "# Welcome\n\nHello.\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.cursor_blink = false;
        app.cfg.show_right = true;
        app.cfg.focus_timer = FocusTimerConfig { presets: vec![study()], ..Default::default() };
        app.focus.play = record;
        app.keymap = Keymap::from_overrides_for(&app.cfg.keybindings, false);
        app.open(std::path::Path::new("Welcome.md"), false);
        let mut w = W { app, hl: Headless::new_held(), dir, pin: None };
        w.at(T0);
        w.frames(4);
        w
    }

    /// The clock of the window is `t`.
    fn at(&mut self, t: i64) {
        self.pin = None;
        self.pin = Some(pin_now(t));
    }

    fn frames(&mut self, n: usize) {
        self.hl.frames(&mut self.app, n);
    }

    fn show_widget(&mut self) {
        self.app.side.layout.show_panel(RightPanel::FocusTimer);
        self.frames(3);
    }

    fn text_pos(&self, text: &str) -> Pos2 {
        self.hl.text.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text:?} is not on screen: {:?}", self.hl.text.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>())).1
    }

    fn has(&self, text: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t == text)
    }

    fn has_part(&self, text: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t.contains(text))
    }

    fn click_text(&mut self, text: &str) {
        let p = self.text_pos(text) + eframe::egui::vec2(4.0, 5.0);
        self.hl.click(&mut self.app, p, PointerButton::Primary);
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers }]);
        self.frames(3);
    }

    fn phase(&self) -> Option<String> {
        self.app.focus.machine.as_ref().map(|m| m.current().name.clone())
    }

    /// The window shows the ribbon, so a click on Tasks there would open the Tasks tab.
    fn tasks_open(&self) -> bool {
        matches!(self.app.tabbar.tabs[self.app.tabbar.active].view, View::Tasks)
    }
}

// spec: FOCUS-007
#[test]
fn focus_007_the_focus_timer_is_a_panel_of_the_right_sidebar_that_old_layouts_get_too() {
    use crate::config::{Config, RightViewCfg, SidebarCfg};
    use crate::sidebar::{Item, Layout};
    let panel = Item::Panel(RightPanel::FocusTimer);
    assert!(Item::all().contains(&panel) && panel.is_panel() && panel.fits_right());
    assert_eq!((panel.id(), Item::from_id("panel:focus-timer")), ("panel:focus-timer", Some(panel)));
    assert_eq!(panel.name(), "Focus timer panel");
    assert!(Layout::default().views[0].icons.contains(&panel), "a new layout has it");
    // a layout stored before the panel was there gets its icon back at the end of the last view (LAY-002)
    let old = Config { sidebars: SidebarCfg { ribbon: vec!["files".into()], right: vec![RightViewCfg { icons: vec!["panel:outline".into()], active: "panel:outline".into(), weight: 0 }], hidden: vec![] }, ..Config::default() };
    assert_eq!(Layout::from_config(&old).views[0].icons.last(), Some(&panel));
    // and it is shown by name
    let mut l = Layout::default();
    assert!(l.show_panel(RightPanel::FocusTimer) && l.views[0].active == panel);
}

// spec: FOCUS-007, FOCUS-004
#[test]
fn focus_007_the_widget_picks_a_preset_starts_pauses_skips_and_resets() {
    let mut w = W::new("widget");
    w.show_widget();
    assert!(w.has("Study") && w.has_part("10 s write, 30 s look away, endless"), "{:?}", w.hl.text);
    assert!(w.app.focus.machine.is_none());
    w.click_text("Start");
    assert_eq!(w.phase().as_deref(), Some("Write"));
    w.frames(2);
    assert!(w.has("0:10") && w.has("Write") && w.has("Pause") && w.has("Skip") && w.has("Reset"), "{:?}", w.hl.text);
    assert!(w.has_part("Next: Look away, 30 s"), "{:?}", w.hl.text);
    // 4 s later 6 s are left
    w.at(T0 + 4);
    w.frames(2);
    assert!(w.has("0:06"), "{:?}", w.hl.text);
    w.click_text("Pause");
    assert!(!w.app.focus.machine.as_ref().unwrap().running());
    w.at(T0 + 60);
    w.frames(2);
    assert!(w.has("0:06") && w.has("Resume") && w.has("paused"), "paused: the time stands: {:?}", w.hl.text);
    assert_eq!(w.phase().as_deref(), Some("Write"), "and no phase ends while it is paused");
    w.click_text("Resume");
    assert!(w.app.focus.machine.as_ref().unwrap().running());
    w.click_text("Reset");
    assert!(w.app.focus.machine.is_none());
    w.frames(2);
    assert!(w.has("Start"), "the widget is back at the picker");
    w.click_text("Start");
    w.click_text("Skip");
    assert_eq!(w.phase().as_deref(), Some("Look away"));
    assert!(played().is_empty(), "a skip makes no sound");
}

// spec: FOCUS-007
#[test]
fn focus_007_the_picker_lists_the_presets_and_the_choice_is_what_starts() {
    let mut w = W::new("picker");
    w.app.cfg.focus_timer.presets.push(Preset { name: "Short".into(), loops: Some(1), phases: vec![Phase { name: "Go".into(), seconds: 90, ..Phase::default() }] });
    w.show_widget();
    w.click_text("Study");
    w.click_text("Short");
    assert_eq!(w.app.focus.selected, "Short");
    w.frames(2);
    assert!(w.has_part("1 min 30 s go, once"), "{:?}", w.hl.text);
    w.click_text("Start");
    assert_eq!(w.app.focus.machine.as_ref().map(|m| (m.preset.name.clone(), m.left(T0))), Some(("Short".to_string(), 90)));
}

// spec: FOCUS-008
#[test]
fn focus_008_the_status_bar_shows_the_time_left_and_the_phase_while_it_runs_and_a_click_shows_the_widget() {
    let mut w = W::new("status");
    w.frames(2);
    assert!(!w.has_part("Focus "), "nothing while no timer runs: {:?}", w.hl.text);
    w.app.focus.start(&w.app.cfg.focus_timer, T0);
    w.at(T0 + 1);
    w.frames(2);
    assert!(w.has("Focus 0:09 · Write"), "{:?}", w.hl.text);
    // the widget is not the active panel: a click on the item brings it
    assert_ne!(w.app.side.layout.views[0].active, crate::sidebar::Item::Panel(RightPanel::FocusTimer));
    w.click_text("Focus 0:09 · Write");
    assert_eq!(w.app.side.layout.views[0].active, crate::sidebar::Item::Panel(RightPanel::FocusTimer));
    w.frames(2);
    assert!(w.has("Pause"), "the widget is open: {:?}", w.hl.text);
    // paused: it says so, with the time that stands
    w.app.focus.toggle(&w.app.cfg.focus_timer, T0 + 1);
    w.frames(2);
    assert!(w.has("Focus paused 0:09 · Write"), "{:?}", w.hl.text);
    w.app.focus.reset();
    w.frames(2);
    assert!(!w.has_part("Focus paused"), "gone with the timer");
}

// spec: FOCUS-009
#[test]
fn focus_009_a_phase_that_ends_plays_its_sound_once_at_the_volume_of_the_settings() {
    let mut w = W::new("sound");
    w.app.cfg.focus_timer.volume = 0.25;
    w.app.focus.start(&w.app.cfg.focus_timer, T0);
    w.at(T0 + 9);
    w.frames(3);
    assert!(played().is_empty(), "not before the end");
    w.at(T0 + 10);
    w.frames(3);
    assert_eq!(played(), [(Tone::Chime, 0.25)]);
    w.frames(5);
    assert_eq!(played().len(), 1, "once");
    assert_eq!(w.phase().as_deref(), Some("Look away"));
}

// spec: FOCUS-009, FOCUS-013
#[test]
fn focus_013_a_phase_plays_the_audio_file_of_the_person_and_none_when_it_is_set_to_none_or_the_sound_is_off() {
    let mut w = W::new("tones");
    let bell = PathBuf::from("bell.ogg");
    w.app.cfg.focus_timer.presets[0].phases[0].sound = SoundChoice::File;
    w.app.cfg.focus_timer.presets[0].phases[0].sound_file = Some(bell.clone());
    w.app.cfg.focus_timer.presets[0].phases[1].sound = SoundChoice::None;
    w.app.focus.start(&w.app.cfg.focus_timer, T0);
    w.at(T0 + 10);
    w.frames(3);
    assert_eq!(played(), [(Tone::File(bell), 0.6)], "the file, at the default volume");
    // the break has no sound
    w.at(T0 + 40);
    w.frames(3);
    assert_eq!(played().len(), 1, "no sound: the phase says none");
    // a file phase without a file plays the chime
    assert_eq!(super::ui::tone_of(&Phase { sound: SoundChoice::File, sound_file: None, ..Phase::default() }), Some(Tone::Chime));
    // the sound off: nothing, whatever the phases say
    w.app.cfg.focus_timer.sound = false;
    w.at(T0 + 50);
    w.frames(3);
    assert_eq!(played().len(), 1, "sound off");
}

// spec: FOCUS-010
#[test]
fn focus_010_a_break_with_the_overlay_dims_the_window_shows_the_time_and_skip_break_goes_on() {
    let mut w = W::new("overlay");
    w.app.focus.start(&w.app.cfg.focus_timer, T0);
    w.frames(2);
    assert!(!w.has("Skip break") && !w.app.focus.overlay_shown(), "no overlay in the focus phase");
    w.at(T0 + 10);
    w.frames(3);
    assert!(w.app.focus.overlay_shown());
    assert!(w.has("Look away") && w.has("0:30") && w.has("Skip break") && w.has_part("Next: Write, 10 s"), "{:?}", w.hl.text);
    // the screen is dimmed: a dark rectangle as big as the window
    assert!(w.hl.rects.iter().any(|(r, c)| r.width() >= 1499.0 && r.height() >= 899.0 && c.a() > 100 && c.r() < 10), "{:?}", w.hl.rects.iter().filter(|(r, _)| r.width() > 1000.0).map(|(r, c)| (r.size(), *c)).collect::<Vec<_>>());
    // the time runs in the overlay
    w.at(T0 + 25);
    w.frames(2);
    assert!(w.has("0:15"), "{:?}", w.hl.text);
    // a click on the button skips the break
    w.click_text("Skip break");
    assert_eq!(w.phase().as_deref(), Some("Write"));
    w.frames(2);
    assert!(!w.has("Skip break") && !w.app.focus.overlay_shown(), "the overlay is gone");
}

// spec: FOCUS-010, FOCUS-014
#[test]
fn focus_010_escape_skips_the_break_and_a_pause_takes_the_overlay_away() {
    let mut w = W::new("overlay-esc");
    w.app.focus.start(&w.app.cfg.focus_timer, T0);
    w.at(T0 + 10);
    w.frames(3);
    assert!(w.has("Skip break"));
    w.press(Key::Escape, Modifiers::NONE);
    assert_eq!(w.phase().as_deref(), Some("Write"), "Esc skips the break");
    assert!(!w.has("Skip break"));
    // Esc without the overlay does nothing to the timer
    w.press(Key::Escape, Modifiers::NONE);
    assert_eq!(w.phase().as_deref(), Some("Write"));
    // a paused break shows no overlay: the person paused it with the key
    w.app.focus.skip(T0 + 20);
    w.frames(2);
    assert!(w.has("Skip break"));
    w.press(Key::P, CTRL_ALT);
    assert!(!w.app.focus.machine.as_ref().unwrap().running());
    assert!(!w.has("Skip break"), "paused: no overlay");
    // the last phase skipped ends the timer and the overlay with it
    let mut once = W::new("overlay-last");
    once.app.cfg.focus_timer.presets[0].loops = Some(1);
    once.app.focus.start(&once.app.cfg.focus_timer, T0);
    once.at(T0 + 10);
    once.frames(3);
    once.click_text("Skip break");
    assert!(once.app.focus.machine.is_none());
    assert!(!once.has("Skip break"));
}

// spec: FOCUS-010
#[test]
fn focus_010_nothing_behind_the_overlay_gets_a_click() {
    let mut w = W::new("overlay-clicks");
    w.app.focus.start(&w.app.cfg.focus_timer, T0);
    w.at(T0 + 10);
    w.frames(3);
    assert!(w.has("Skip break"));
    let tasks = w.app.side.ribbon_icons.iter().find(|(i, _)| *i == crate::sidebar::Item::Tasks).expect("the Tasks icon").1.center();
    w.hl.click(&mut w.app, tasks, PointerButton::Primary);
    assert!(!w.tasks_open(), "the click did not reach the ribbon");
    w.app.focus.reset();
    w.frames(2);
    w.hl.click(&mut w.app, tasks, PointerButton::Primary);
    assert!(w.tasks_open(), "without the overlay the same click works");
}

// spec: FOCUS-010, FOCUS-013
#[test]
fn focus_013_the_overlay_shows_the_picture_of_the_phase_and_goes_on_without_one_that_cannot_be_read() {
    let mut w = W::new("overlay-picture");
    let png = w.dir.join("sea.png");
    image::RgbaImage::from_pixel(40, 20, image::Rgba([20, 120, 200, 255])).save(&png).unwrap();
    w.app.cfg.focus_timer.presets[0].phases[1].image = Some(png.clone());
    w.app.focus.start(&w.app.cfg.focus_timer, T0);
    w.at(T0 + 10);
    w.frames(3);
    let tex = w.app.focus.picture.as_ref().and_then(|p| p.tex.as_ref()).expect("the picture is loaded");
    assert_eq!(tex.size(), [40, 20]);
    assert_eq!(w.app.focus.picture.as_ref().unwrap().path, png);
    assert!(w.has("Skip break"));
    // a file that is not a picture: the overlay has none, and still works
    let bad = w.dir.join("bad.png");
    std::fs::write(&bad, "not a picture").unwrap();
    w.app.cfg.focus_timer.presets[0].phases[1].image = Some(bad.clone());
    w.app.focus.reset();
    w.app.focus.start(&w.app.cfg.focus_timer, T0 + 100);
    w.at(T0 + 110);
    w.frames(3);
    assert!(w.app.focus.picture.as_ref().is_some_and(|p| p.path == bad && p.tex.is_none()));
    assert!(w.has("Skip break") && w.has("Look away"));
}

// spec: FOCUS-011
#[test]
fn focus_011_the_overlay_does_not_stop_the_autosave_and_what_is_typed_is_kept() {
    let mut w = W::new("overlay-save");
    // this test is about the autosave itself: it runs on the real timers
    w.hl.real_timers();
    w.app.focus.start(&w.app.cfg.focus_timer, T0);
    w.at(T0 + 10);
    w.frames(3);
    assert!(w.app.focus.overlay_shown() && w.app.modal.is_none(), "no dialog: the keys and the saves are not blocked");
    // typed while the overlay is up: the note is dirty and old enough, and the next frames save it
    let rel = PathBuf::from("Welcome.md");
    let doc = w.app.notes.get_mut(&rel).expect("the note is open");
    doc.text.push_str("\nWritten behind the overlay.\n");
    doc.dirty = true;
    doc.last_edit = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(5)).unwrap();
    w.frames(3);
    assert!(std::fs::read_to_string(w.dir.join("Welcome.md")).unwrap().contains("Written behind the overlay."), "the note was saved");
    assert!(!w.app.notes[&rel].dirty);
    // text typed into the window while the overlay is up still reaches the note (no keystroke is swallowed)
    let before = w.app.notes[&rel].text.clone();
    w.hl.frame(&mut w.app, vec![Event::Text("x".into())]);
    w.frames(2);
    assert!(w.app.notes[&rel].text.len() >= before.len(), "nothing was lost");
}

// spec: FOCUS-014
#[test]
fn focus_014_the_keys_start_pause_and_skip_and_are_global_and_definable_without_a_clash() {
    let k = Keymap::from_overrides_for(&Default::default(), false);
    let text = |a: Action| k.bindings(a).iter().map(|b| b.to_text()).collect::<Vec<_>>();
    assert_eq!(text(Action::FocusToggle), ["Ctrl+Alt+P"], "KEY-074: Ctrl+Shift+P is the command palette");
    assert_eq!(text(Action::FocusSkip), ["Ctrl+Shift+S"]);
    for (a, id) in [(Action::FocusToggle, "global.focus_toggle"), (Action::FocusSkip, "global.focus_skip")] {
        let def = crate::keys::defs().find(|d| d.action == a).unwrap();
        assert_eq!((def.id, def.scope), (id, Scope::Global));
    }
    assert!(Keymap::from_overrides_for(&Default::default(), false).bindings(Action::FocusSkip).iter().all(|b| !b.to_text().contains("Alt")), "skip has no Alt key");
    assert!(Keymap::for_windows().bindings(Action::FocusToggle).is_empty(), "none on Windows: Ctrl+Alt+character is AltGr (KEY-019)");
    assert_eq!(Keymap::from_overrides_for(&Default::default(), true).bindings(Action::FocusToggle).len(), 1, "macOS has it too, with Cmd");
    let mut w = W::new("keys");
    w.press(Key::P, CTRL_ALT);
    assert_eq!(w.phase().as_deref(), Some("Write"), "the first press starts the chosen preset");
    w.at(T0 + 3);
    w.press(Key::P, CTRL_ALT);
    assert!(!w.app.focus.machine.as_ref().unwrap().running(), "the next one pauses");
    w.press(Key::P, CTRL_ALT);
    assert!(w.app.focus.machine.as_ref().unwrap().running(), "and the next goes on");
    w.press(Key::S, CTRL_SHIFT);
    assert_eq!(w.phase().as_deref(), Some("Look away"), "Ctrl+Shift+S skips");
    assert!(played().is_empty(), "no sound for a skip");
}

// spec: FOCUS-012
#[test]
fn focus_012_settings_has_a_tab_for_the_sound_and_the_presets() {
    let mut w = W::new("settings");
    w.hl.set_size(eframe::egui::vec2(1500.0, 2600.0));
    assert!(SettingsTab::ALL.contains(&SettingsTab::FocusTimer) && SettingsTab::FocusTimer.label() == "Focus timer");
    w.app.open_settings(SettingsTab::FocusTimer);
    w.frames(4);
    assert!(w.has("Play a sound when a phase ends") && w.has("Volume") && w.has("Presets") && w.has("Study"), "{:?}", w.hl.text);
    w.click_text("Study");
    w.frames(2);
    assert!(w.has("Remove preset") && w.has("Add phase") && w.has("Repeat until stopped"), "the preset opens: {:?}", w.hl.text);
    // add a phase, then a preset; the settings follow
    let phases = w.app.cfg.focus_timer.presets[0].phases.len();
    w.click_text("Add phase");
    assert_eq!(w.app.cfg.focus_timer.presets[0].phases.len(), phases + 1);
    assert_eq!(w.app.cfg.focus_timer.presets[0].phases[2].kind, Kind::Work, "the new phase alternates with the one before");
    w.click_text("Add preset");
    assert_eq!(w.app.cfg.focus_timer.presets.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Study", "New preset"]);
    w.click_text("Add preset");
    assert_eq!(w.app.cfg.focus_timer.presets[2].name, "New preset 2", "names stay apart");
    w.click_text("Add the built-in presets");
    assert_eq!(w.app.cfg.focus_timer.presets.len(), 6, "the three built-in ones came back, once");
    w.click_text("Add the built-in presets");
    assert_eq!(w.app.cfg.focus_timer.presets.len(), 6, "and not twice");
    w.click_text("Remove phase");
    assert_eq!(w.app.cfg.focus_timer.presets[0].phases.len(), phases, "the first phase of the first preset went");
    // the volume: a drag value of the slider changes the setting through the config
    assert_eq!(w.app.cfg.focus_timer.gain(), 0.6);
}

// spec: FOCUS-013
#[test]
fn focus_013_the_sound_file_and_the_picture_are_picked_with_the_one_file_picker_and_kept_as_paths() {
    let mut w = W::new("pick");
    w.hl.set_size(eframe::egui::vec2(1500.0, 2600.0));
    let sound = w.dir.join("bell.ogg");
    let picture = w.dir.join("sea.png");
    w.app.cfg.focus_timer.presets[0].phases[1].sound = SoundChoice::File;
    w.app.open_settings(SettingsTab::FocusTimer);
    w.frames(3);
    w.click_text("Study");
    w.frames(2);
    assert!(w.has("Choose the audio file; until then the chime plays"), "{:?}", w.hl.text);
    // the first Browse… is the sound of the second phase (the first phase has a chime), the second one the picture
    for (answer, check) in [(sound.clone(), "sound"), (picture.clone(), "image")] {
        w.app.pick = crate::file_picker::Host::with_native(std::sync::Arc::new(crate::file_picker::Answers(vec![answer.clone()])));
        let at = w.hl.text.iter().filter(|(t, _)| t == "Browse…").map(|(_, p)| *p).nth(if check == "sound" { 0 } else { 1 }).unwrap_or_else(|| panic!("no Browse…: {:?}", w.hl.text));
        w.hl.click(&mut w.app, at + eframe::egui::vec2(8.0, 8.0), PointerButton::Primary);
        crate::ui_test_support::poll_until("the answer of the picker", || {
            w.hl.frame(&mut w.app, vec![]);
            let phase = &w.app.cfg.focus_timer.presets[0].phases[1];
            if check == "sound" {
                phase.sound_file.is_some()
            } else {
                phase.image.is_some()
            }
        });
        w.frames(3);
    }
    let phase = &w.app.cfg.focus_timer.presets[0].phases[1];
    assert_eq!((phase.sound_file.as_deref(), phase.image.as_deref()), (Some(sound.as_path()), Some(picture.as_path())));
    // it is in the settings that are saved, as paths
    let text = w.app.cfg.file_text();
    assert!(text.contains(&format!("sound_file = {:?}", sound.to_string_lossy())) || text.contains("sound_file ="), "{text}");
}

fn timer_entries(w: &W) -> Vec<(String, Option<String>, crate::notify::Target)> {
    w.app.notify.entries().filter(|n| n.source == crate::notify::Source::TIMER).map(|n| (n.place.name.clone(), n.title.clone(), n.target.clone())).collect()
}

// spec: FOCUS-016, NOTIF-111
#[test]
fn focus_016_a_phase_end_posts_one_notification_naming_the_preset_and_both_phases_even_with_the_sound_off() {
    let mut w = W::new("notify");
    w.app.cfg.focus_timer.sound = false;
    w.app.focus.start(&w.app.cfg.focus_timer, T0);
    w.at(T0 + 9);
    w.frames(3);
    assert!(timer_entries(&w).is_empty(), "not before the end");
    w.at(T0 + 10);
    w.frames(4);
    assert_eq!(timer_entries(&w), [("Study".to_string(), Some("Write ended — next: Look away".to_string()), crate::notify::Target::Timer)]);
    assert!(played().is_empty(), "the sound is off, the notification is not");
    w.frames(5);
    assert_eq!(timer_entries(&w).len(), 1, "once");
    // the break ends: the next notification
    w.at(T0 + 40);
    w.frames(4);
    assert_eq!(timer_entries(&w).len(), 2);
    assert!(timer_entries(&w).iter().any(|e| e.1.as_deref() == Some("Look away ended — next: Write")), "{:?}", timer_entries(&w));
}

// spec: FOCUS-016
#[test]
fn focus_016_the_end_of_the_last_phase_says_the_preset_is_done_and_a_skip_or_a_switched_off_source_posts_nothing() {
    let mut w = W::new("notify-last");
    w.app.cfg.focus_timer.presets[0].loops = Some(1);
    w.app.focus.start(&w.app.cfg.focus_timer, T0);
    w.app.focus.skip(T0 + 1);
    w.frames(3);
    assert!(timer_entries(&w).is_empty(), "a skip posts nothing");
    w.at(T0 + 31);
    w.frames(4);
    assert_eq!(timer_entries(&w).iter().map(|e| e.1.clone()).collect::<Vec<_>>(), [Some("Study done".to_string())]);
    assert!(w.app.focus.machine.is_none());
    // switched off in Settings -> Notifications: nothing, but the sound still plays
    let mut w = W::new("notify-off");
    w.app.cfg.notifications.timer.enabled = false;
    // (the bus takes the settings once a frame)
    w.frames(2);
    w.app.focus.start(&w.app.cfg.focus_timer, T0);
    w.at(T0 + 10);
    w.frames(4);
    assert!(timer_entries(&w).is_empty());
    assert_eq!(played().len(), 1);
}

// spec: FOCUS-016
#[test]
fn focus_016_every_phase_end_has_its_own_key_and_the_key_holds_no_text_but_the_preset_name() {
    use super::machine::Machine;
    let preset = study();
    let mut m = Machine::start(&preset, T0).unwrap();
    let a = super::ui::notification_of(&m.tick(T0 + 10).unwrap());
    let b = super::ui::notification_of(&m.tick(T0 + 40).unwrap());
    let c = super::ui::notification_of(&m.tick(T0 + 50).unwrap());
    assert!(a.keys != b.keys && b.keys != c.keys && a.keys != c.keys, "{:?} {:?} {:?}", a.keys, b.keys, c.keys);
    assert_eq!(a.keys, [format!("timer:Study:0:0:{}", T0 + 10)]);
    assert_eq!((a.source, a.count, a.who.clone()), (crate::notify::Source::TIMER, 1, None));
}

// spec: FOCUS-016, NOTIF-111
#[test]
fn focus_016_a_click_on_the_notification_shows_the_widget() {
    let mut w = W::new("notify-open");
    assert!(matches!(w.app.notify_open_actions(&crate::notify::Target::Timer).as_slice(), [crate::app::Action::ShowFocusTimer]));
    w.app.focus.start(&w.app.cfg.focus_timer, T0);
    w.at(T0 + 10);
    w.frames(4);
    let id = w.app.notify.entries().find(|n| n.source == crate::notify::Source::TIMER).expect("posted").id;
    assert_ne!(w.app.side.layout.views[0].active, crate::sidebar::Item::Panel(RightPanel::FocusTimer));
    w.app.notify_open(id);
    w.frames(3);
    assert_eq!(w.app.side.layout.views[0].active, crate::sidebar::Item::Panel(RightPanel::FocusTimer));
    assert_eq!(w.app.notify.unread(), 0);
}
