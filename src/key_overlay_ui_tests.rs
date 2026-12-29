//! The key overlay in the whole window (KEY-082 to KEY-086), with real key events: it draws its chips at the bottom right when it
//! is on, nothing when it is off.

use crate::app::{Options, ShaleApp};
use crate::keys::Chord;
use crate::ui_test_support::Headless;
use eframe::egui::{Event, Key, Modifiers};
use std::path::Path;

struct W {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, overlay: bool, vim: bool) -> W {
        let dir = test_dir::TestDir::new(&format!("keyoverlay-{tag}"));
        std::fs::write(dir.join("A.md"), "plain words here and more\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.vim_mode = vim;
        app.cfg.date_prefix_new_notes = false;
        app.open(Path::new("A.md"), false);
        app.focus_editor();
        if overlay {
            app.show_key_overlay();
        }
        let mut w = W { app, hl: Headless::new(), _dir: dir };
        w.hl.frames(&mut w.app, 4);
        w
    }

    fn press(&mut self, key: Key, modifiers: Modifiers, text: &str) {
        let ev = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        let mut down = vec![ev(true)];
        if !text.is_empty() {
            down.push(Event::Text(text.to_string()));
        }
        self.hl.frame(&mut self.app, down);
        self.hl.frame(&mut self.app, vec![ev(false)]);
    }

    /// Is `what` drawn in the lower right part of the window, where the overlay is?
    fn painted_at_bottom_right(&self, what: &str) -> bool {
        self.hl.text.iter().any(|(t, p)| t == what && p.x > 1000.0 && p.y > 500.0)
    }
}

// spec: KEY-082
#[test]
fn key_082_the_overlay_draws_a_chord_when_it_is_on_and_nothing_when_it_is_off() {
    // (the chord as the keyboard of the system gives it, and in the notation of the app there: Cmd on a Mac, #1326)
    let mut off = W::new("off", false, false);
    let mac = off.app.keymap.is_mac();
    let chord = Chord::parse("Ctrl+Shift+F12").unwrap();
    let shown = if mac { "Cmd+Shift+F12" } else { "Ctrl+Shift+F12" };
    off.press(chord.key, chord.event_modifiers(mac), "");
    assert!(!off.painted_at_bottom_right(shown));
    assert!(!off.app.key_overlay.is_on());
    assert!(off.app.key_overlay.chips().is_empty(), "nothing is kept when it is off");
    let mut on = W::new("on", true, false);
    on.press(chord.key, chord.event_modifiers(mac), "");
    assert!(on.painted_at_bottom_right(shown), "{:?}", on.hl.text);
    assert_eq!(on.app.key_overlay.chips(), [shown]);
}

// spec: KEY-084
#[test]
fn key_084_the_window_shows_the_pending_count_and_then_one_chip_for_the_vim_command() {
    let mut w = W::new("vim", true, true);
    assert!(w.painted_at_bottom_right("NORMAL"), "the mode of the note that has the keyboard");
    w.press(Key::Num2, Modifiers::NONE, "2");
    assert!(w.painted_at_bottom_right("NORMAL  2"), "the count is shown while the command builds");
    w.press(Key::D, Modifiers::NONE, "d");
    w.press(Key::W, Modifiers::NONE, "w");
    assert_eq!(w.app.key_overlay.chips(), ["2dw"], "one chip with the notation, no chips of the single keys");
    assert!(w.painted_at_bottom_right("2dw"));
}

// spec: KEY-085
#[test]
fn key_085_typed_text_in_insert_mode_is_one_chip_that_grows_and_normal_mode_keys_are_not() {
    let mut w = W::new("insert", true, true);
    w.press(Key::I, Modifiers::NONE, "i");
    w.press(Key::H, Modifiers::NONE, "h");
    assert!(w.painted_at_bottom_right("INSERT"));
    assert_eq!(w.app.key_overlay.chips(), ["i", "h"], "the command that started insert mode, then the run");
    w.press(Key::I, Modifiers::NONE, "i");
    w.press(Key::Space, Modifiers::NONE, " ");
    w.press(Key::T, Modifiers::NONE, "t");
    assert_eq!(w.app.key_overlay.chips(), ["i", "hi t"], "one chip that grows, with the space");
    assert!(w.painted_at_bottom_right("hi t"));
    w.press(Key::Enter, Modifiers::NONE, "");
    w.press(Key::A, Modifiers::NONE, "a");
    assert_eq!(w.app.key_overlay.chips(), ["i", "hi t", "Enter", "a"], "Enter ends the run");
}

// spec: KEY-083
#[test]
fn key_083_the_paste_vim_asks_for_is_no_ctrl_v_and_a_real_one_is() {
    use eframe::App as _;
    fn hooked(w: &mut W, events: Vec<Event>) {
        let ctx = w.hl.ctx().clone();
        w.hl.frame_with(&mut w.app, events, |app, raw| app.raw_input_hook(&ctx, raw));
    }
    let mut w = W::new("own-paste", true, true);
    let pasted = |w: &W| w.app.key_overlay.chips().iter().any(|c| c.ends_with("+V"));
    w.press(Key::P, Modifiers::NONE, "p");
    // eframe's order: the frame after the request has no event, the one after that has egui's answer
    hooked(&mut w, vec![]);
    hooked(&mut w, vec![Event::Paste("copied".into())]);
    hooked(&mut w, vec![]);
    assert!(!pasted(&w), "{:?}", w.app.key_overlay.chips());
    // the person's own Ctrl+V (Cmd+V on a Mac): the modifier is down when the paste arrives
    let held = Modifiers { command: true, ..Modifiers::NONE };
    hooked(&mut w, vec![Event::ModifiersChanged(held), Event::Paste("copied".into())]);
    hooked(&mut w, vec![Event::ModifiersChanged(Modifiers::NONE)]);
    assert!(pasted(&w), "{:?}", w.app.key_overlay.chips());
}
