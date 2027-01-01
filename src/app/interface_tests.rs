//! CFG-099: the interface size, driven through the whole window.

use super::super::program_end::Leave;
use super::super::tests::test_app;
use super::super::{ShaleApp, View};
use crate::config::testing::TestConfig;
use crate::config::Config;
use crate::keys::Action;
use crate::ui_test_support::Headless;
use eframe::egui::{self, Event, Key, Modifiers};

struct W {
    app: ShaleApp,
    hl: Headless,
    config: TestConfig,
    _dir: test_dir::TestDir,
}

impl W {
    /// A window on a small vault that keeps a settings file of its own.
    fn new(tag: &str) -> W {
        let (mut app, dir) = test_app(tag);
        let config = TestConfig::new(&format!("interface-{tag}"));
        app.config_kept = true;
        let mut hl = Headless::new();
        hl.frames(&mut app, 4);
        W { app, hl, config, _dir: dir }
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        let press = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        self.hl.frame(&mut self.app, vec![press(true)]);
        self.hl.frame(&mut self.app, vec![press(false)]);
        self.hl.frames(&mut self.app, 2);
    }

    /// Turns the wheel by `lines` with Ctrl held, the pointer at `at`.
    fn ctrl_wheel(&mut self, at: egui::Pos2, lines: f32) {
        self.hl.frame(&mut self.app, vec![Event::PointerMoved(at)]);
        self.hl.frames(&mut self.app, 3);
        let turn = Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::Vec2::new(0.0, lines), modifiers: Modifiers::CTRL, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel };
        self.hl.frame(&mut self.app, vec![turn]);
        self.hl.frames(&mut self.app, 3);
    }

    /// The size the settings hold, after checking that the window has it.
    fn size(&mut self) -> u16 {
        let percent = self.app.cfg.interface.interface_size;
        assert_eq!(self.hl.ctx().zoom_factor(), f32::from(percent) / 100.0, "the window has the size of the settings");
        percent
    }

    fn written(&self) -> u16 {
        let text = std::fs::read_to_string(self.config.file()).expect("the settings file is written");
        Config::parse_text(&text).unwrap().0.interface.interface_size
    }
}

// spec: CFG-099
#[test]
fn cfg_099_the_keys_change_the_size_of_the_window_and_the_settings_file_keeps_it() {
    let mut w = W::new("keys");
    let ctrl = Modifiers::COMMAND | Modifiers::CTRL;
    w.key(Key::Plus, ctrl);
    assert_eq!((w.size(), w.written()), (110, 110));
    w.key(Key::Equals, ctrl);
    w.key(Key::Plus, ctrl | Modifiers::SHIFT);
    assert_eq!((w.size(), w.written()), (130, 130));
    w.key(Key::Minus, ctrl);
    assert_eq!((w.size(), w.written()), (120, 120));
    // Ctrl+0 is the left sidebar, not the way back
    w.key(Key::Num0, ctrl);
    assert_eq!(w.size(), 120);
    // the command of the palette goes back
    w.app.interface_action(&w.hl.ctx().clone(), Action::InterfaceReset);
    w.hl.frames(&mut w.app, 2);
    assert_eq!((w.size(), w.written()), (100, 100));
}

// spec: CFG-099
#[test]
fn cfg_099_the_size_of_the_settings_is_the_size_after_a_start_and_the_keys_work_in_a_dialog() {
    let mut w = W::new("start");
    w.app.cfg.interface.interface_size = 150;
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.size(), 150);
    // a value out of range is brought into it for the window
    w.app.cfg.interface.interface_size = 900;
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.hl.ctx().zoom_factor(), 2.0);
    w.app.cfg.interface.interface_size = 100;
    w.app.open_settings(crate::settings::SettingsTab::Fonts);
    w.hl.frames(&mut w.app, 4);
    w.key(Key::Plus, Modifiers::COMMAND | Modifiers::CTRL);
    assert_eq!(w.size(), 110);
}

// spec: CFG-099
#[test]
fn cfg_099_ctrl_wheel_changes_the_size_except_over_content_that_zooms_itself() {
    let mut w = W::new("wheel");
    let middle = egui::Pos2::new(600.0, 400.0);
    w.ctrl_wheel(middle, 1.0);
    assert_eq!(w.size(), 110, "over the note");
    w.ctrl_wheel(middle, -2.0);
    assert_eq!(w.size(), 90);
    w.app.show_view(View::graph(), false);
    w.hl.frames(&mut w.app, 6);
    w.ctrl_wheel(middle, 1.0);
    assert_eq!(w.size(), 90, "over the graph the wheel zooms the graph");
    // the file list beside the graph is not the graph
    w.ctrl_wheel(egui::Pos2::new(60.0, 400.0), 1.0);
    assert_eq!(w.size(), 100, "over the sidebar");
}

// spec: CFG-099
#[test]
fn cfg_099_the_wheel_writes_the_settings_once_when_it_rests_and_at_exit() {
    let mut w = W::new("wheel-writes");
    w.hl.set_frame_interval(std::time::Duration::from_millis(20));
    let middle = egui::Pos2::new(600.0, 400.0);
    // four steps close together: nothing is written while the wheel turns
    for _ in 0..4 {
        w.ctrl_wheel(middle, 1.0);
    }
    assert_eq!((w.size(), w.config.writes()), (140, 0));
    w.hl.frames(&mut w.app, 40);
    assert_eq!((w.config.writes(), w.written()), (1, 140));
    w.hl.frames(&mut w.app, 40);
    assert_eq!(w.config.writes(), 1);
    // a key writes at once, and takes a waiting wheel value with it
    w.ctrl_wheel(middle, -1.0);
    w.key(Key::Minus, Modifiers::COMMAND | Modifiers::CTRL);
    assert_eq!((w.config.writes(), w.written()), (2, 120));
    w.hl.frames(&mut w.app, 40);
    assert_eq!(w.config.writes(), 2);
    // the end of the program comes before the wheel has rested
    w.ctrl_wheel(middle, -1.0);
    assert_eq!((w.config.writes(), w.written()), (2, 120));
    w.app.end_program(Leave::Closed);
    assert_eq!((w.config.writes(), w.written()), (3, 110));
}
