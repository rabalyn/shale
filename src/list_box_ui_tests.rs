//! The keys of a list box (UX-004, rabalyn/shale#1834), with real key and pointer events, and a
//! guard that every `ComboBox` of the window is shown with `clickable::ComboBoxPointer`.

use crate::app::{Modal, Options, SettingsTab, ShaleApp};
use crate::clickable::ComboBoxPointer;
use crate::ui_test_support::Headless;
use eframe::egui::{self, accesskit, Event, Id, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use std::path::Path;

const NAMES: [&str; 3] = ["One", "Two", "Three"];

/// A window of a text field, a list box of `NAMES` and a button after it.
#[derive(Default)]
struct Rig {
    ctx: egui::Context,
    t: f64,
    value: usize,
    text: String,
    /// the list has a text field above its entries
    field_in_list: bool,
    inner: String,
    /// choosing an entry gives the keyboard to the text field
    moves_focus: bool,
    /// the box is shown with egui's own `show_ui`, to compare with
    raw: bool,
    /// name, id and place of what the last frame drew
    places: Vec<(&'static str, Id, Rect)>,
    /// the Esc and Enter that something drawn after the box still saw
    seen: Vec<Key>,
}

impl Rig {
    fn new() -> Rig {
        let mut r = Rig::default();
        r.frames(2);
        r
    }

    fn content(&mut self, ui: &mut egui::Ui) {
        let mut places = vec![];
        let field = ui.add(egui::TextEdit::singleline(&mut self.text).id(Id::unique("list-box-field")));
        places.push(("field", field.id, field.rect));
        let (value, inner, in_field, moves) = (&mut self.value, &mut self.inner, self.field_in_list, self.moves_focus);
        let list = egui::ComboBox::from_id_salt("box").selected_text(NAMES[*value]);
        let entries = |ui: &mut egui::Ui| {
            if in_field {
                let r = ui.add(egui::TextEdit::singleline(inner));
                places.push(("inner", r.id, r.rect));
            }
            for (n, name) in NAMES.into_iter().enumerate() {
                let r = ui.selectable_value(value, n, name);
                if r.clicked() && moves {
                    ui.memory_mut(|m| m.request_focus(field.id));
                }
                places.push((name, r.id, r.rect));
            }
        };
        let shown = if self.raw { list.show_ui(ui, entries) } else { list.show_pointer(ui, entries) };
        places.push(("box", shown.response.id, shown.response.rect));
        let after = ui.button("After");
        places.push(("after", after.id, after.rect));
        for key in [Key::Escape, Key::Enter] {
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                self.seen.push(key);
            }
        }
        self.places = places;
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.t += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(600.0, 500.0))), time: Some(self.t), events, ..Default::default() };
        let ctx = self.ctx.clone();
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| self.content(ui));
        });
        out.textures_delta.clear();
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame(vec![]);
        }
    }

    fn tap(&mut self, key: Key) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }]);
        }
        self.frames(3);
    }

    fn click_at(&mut self, p: Pos2) {
        let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for events in [vec![Event::PointerMoved(p)], vec![b(true)], vec![b(false)]] {
            self.frame(events);
        }
        self.frames(3);
    }

    fn place(&self, name: &str) -> (Id, Rect) {
        let p = self.places.iter().find(|p| p.0 == name).unwrap_or_else(|| panic!("{name} is not drawn"));
        (p.1, p.2)
    }

    fn click(&mut self, name: &str) {
        let at = self.place(name).1.center();
        self.click_at(at);
    }

    /// The name of what has the keyboard, or nothing.
    fn focus(&self) -> &'static str {
        let focused = self.ctx.memory(|m| m.focused());
        self.places.iter().find(|p| Some(p.1) == focused).map_or("", |p| p.0)
    }

    fn open(&self) -> bool {
        egui::ComboBox::is_open(&self.ctx, self.place("box").0)
    }

    fn tab_to(&mut self, name: &str) {
        for _ in 0..12 {
            if self.focus() == name {
                return;
            }
            self.tap(Key::Tab);
        }
        panic!("Tab does not reach {name}");
    }

    /// Open the list with `key` on the box and go to `entry`.
    fn open_by(&mut self, key: Key, entry: &str) {
        self.tab_to("box");
        self.tap(key);
        assert!(self.open(), "{key:?} on the box opens the list");
        self.tab_to(entry);
        self.seen.clear();
    }
}

// spec: UX-004
#[test]
fn ux_004_enter_or_space_takes_the_entry_closes_the_list_and_the_box_has_the_keyboard() {
    // the break: in `clickable::show_list` delete `ui.close();`
    for key in [Key::Enter, Key::Space] {
        let mut r = Rig::new();
        r.open_by(key, "Two");
        r.tap(key);
        assert_eq!(r.value, 1, "{key:?}");
        assert!(!r.open(), "{key:?} closes the list");
        assert_eq!(r.focus(), "box", "{key:?}");
        assert!(r.seen.is_empty(), "nothing after the box sees the key: {:?}", r.seen);
        r.tap(Key::Tab);
        assert_eq!(r.focus(), "after", "Tab goes on from the box");
    }
}

// spec: UX-004
#[test]
fn ux_004_the_chosen_entry_taken_again_closes_the_list_too() {
    // the break: in `clickable::show_list` delete `ui.close();`
    let mut r = Rig::new();
    r.open_by(Key::Enter, "One");
    r.tap(Key::Enter);
    assert!(!r.open());
    assert_eq!((r.value, r.focus()), (0, "box"));
}

// spec: UX-004
#[test]
fn ux_004_esc_closes_the_list_without_a_change_and_is_used_up() {
    // the break: in `clickable::give_back` delete the loop that consumes the keys
    let mut r = Rig::new();
    r.open_by(Key::Enter, "Two");
    r.tap(Key::Escape);
    assert!(!r.open());
    assert_eq!((r.value, r.focus()), (0, "box"));
    assert!(r.seen.is_empty(), "the Esc of the list reaches nothing behind it: {:?}", r.seen);
    r.tap(Key::Escape);
    assert_eq!(r.seen, [Key::Escape], "the next one does");
}

// spec: UX-004
#[test]
fn ux_004_the_mouse_takes_an_entry_as_before_and_the_box_gets_no_keyboard() {
    // the break: in `clickable::give_back` delete the condition `!(chosen || …)`
    let mut r = Rig::new();
    r.click("box");
    assert!(r.open());
    r.click("Two");
    assert!(!r.open());
    assert_eq!((r.value, r.focus()), (1, ""));
    r.click("box");
    r.click_at(Pos2::new(500.0, 450.0));
    assert!(!r.open(), "a click outside closes");
    assert_eq!((r.value, r.focus()), (1, ""));
}

// spec: UX-004
#[test]
fn ux_004_a_choice_with_the_mouse_leaves_a_text_field_that_has_the_keyboard_as_egui_does() {
    // the break: in `clickable::chosen_by_key` count a pointer click too (`|| i.pointer.any_click()`)
    let run = |raw: bool| {
        let mut r = Rig::new();
        r.raw = raw;
        r.click("field");
        r.frame(vec![Event::Text("ab".into())]);
        r.click("box");
        r.click("Two");
        r.frame(vec![Event::Text("c".into())]);
        r.frames(2);
        (r.value, r.focus(), r.text.clone())
    };
    let (as_egui, ours) = (run(true), run(false));
    assert_eq!(ours.0, 1);
    assert_eq!(ours, as_egui);
    assert_ne!(ours.1, "box");
}

// spec: UX-004
#[test]
fn ux_004_a_choice_that_moves_the_keyboard_elsewhere_keeps_it_there() {
    // the break: in `clickable::give_back` request the focus without comparing with `before`
    let mut r = Rig::new();
    r.moves_focus = true;
    r.open_by(Key::Enter, "Two");
    r.tap(Key::Enter);
    assert!(!r.open());
    assert_eq!((r.value, r.focus()), (1, "field"));
}

// spec: UX-004
#[test]
fn ux_004_space_types_in_a_text_field_of_a_list() {
    // the break: in `clickable::chosen_by_key` delete the `TextEditState` condition
    let mut r = Rig::new();
    r.field_in_list = true;
    r.open_by(Key::Enter, "inner");
    let space = |pressed| Event::Key { key: Key::Space, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    r.frame(vec![space(true), Event::Text(" ".into())]);
    r.frame(vec![space(false)]);
    r.frames(3);
    assert!(r.open(), "the list stays open");
    assert_eq!(r.inner, " ");
}

// spec: UX-004
#[test]
fn ux_004_a_click_through_the_accessibility_tree_chooses_too() {
    // the break: in `clickable::show_list` delete `ui.close();`
    let mut r = Rig::new();
    r.ctx.enable_accesskit();
    r.click("box");
    let target_node = r.place("Two").0.accesskit_id();
    let ask = accesskit::ActionRequest { action: accesskit::Action::Click, target_tree: accesskit::TreeId::ROOT, target_node, data: None };
    r.frame(vec![Event::AccessKitActionRequest(ask)]);
    r.frames(3);
    assert!(!r.open());
    assert_eq!((r.value, r.focus()), (1, "box"));
}

// spec: UX-004
#[test]
fn ux_004_esc_in_a_list_of_the_settings_leaves_the_settings_open() {
    // the break: in `clickable::give_back` delete the `request_focus` line
    let dir = test_dir::TestDir::new("list-box-settings");
    crate::userguide::write_demo_vault(&dir).unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    app.cfg.cursor_blink = false;
    app.cfg.vim_mode = true;
    let mut hl = Headless::new();
    hl.settle(&mut app);
    app.open_settings(SettingsTab::Vim);
    hl.frames(&mut app, 5);
    let current = app.cfg.esc_cursor.label();
    let mut found = false;
    for _ in 0..80 {
        hl.tap(&mut app, Key::Tab, Modifiers::NONE);
        if hl.focused_label(&mut app) == current {
            found = true;
            break;
        }
    }
    assert!(found, "Tab reaches the list box");
    hl.tap(&mut app, Key::Enter, Modifiers::NONE);
    assert!(egui::Popup::is_any_open(hl.ctx()), "the list is open");
    hl.tap(&mut app, Key::Escape, Modifiers::NONE);
    assert!(!egui::Popup::is_any_open(hl.ctx()));
    assert!(matches!(app.modal, Some(Modal::Settings { .. })), "the Settings are still open");
    assert_eq!(hl.focused_label(&mut app), current);
    hl.tap(&mut app, Key::Escape, Modifiers::NONE);
    assert!(app.modal.is_none(), "the next Esc closes them");
}

/// The lines of the `show_ui` (or `show_index`) calls of the list boxes in `src`.
fn raw_list_boxes(src: &str) -> Vec<usize> {
    let mut found = vec![];
    for (start, _) in src.match_indices("ComboBox::from").chain(src.match_indices("ComboBox::new(")) {
        let rest = &src[start..];
        let first = [".show_ui(", ".show_index(", ".show_pointer(", ".show_pointer_staying_open("].into_iter().filter_map(|call| rest.find(call).map(|at| (at, call))).min();
        if let Some((at, ".show_ui(" | ".show_index(")) = first {
            found.push(src[..start + at].lines().count());
        }
    }
    found
}

fn sources(dir: &Path, out: &mut Vec<(String, String)>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            sources(&p, out);
            continue;
        }
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if name.ends_with(".rs") && !name.ends_with("_tests.rs") && name != "clickable.rs" {
            out.push((p.display().to_string(), std::fs::read_to_string(&p).unwrap()));
        }
    }
}

// spec: UX-004
#[test]
fn ux_004_every_list_box_is_shown_with_its_keys() {
    // the break: show any list box with `.show_ui(` (the one of `chat/accounts_ui.rs`, on a later line)
    assert_eq!(raw_list_boxes("egui::ComboBox::from_id_salt(1)\n    .width(2.0)\n    .show_ui(ui, |ui| {});"), [3], "the scan finds a call on a later line");
    assert_eq!(raw_list_boxes("let l = ComboBox::from_label(a);\nl.show_pointer(ui, f);\ng.show_ui(ui, f);"), Vec::<usize>::new());
    let mut all = vec![];
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
    let bad: Vec<String> = all.iter().flat_map(|(file, src)| raw_list_boxes(src).into_iter().map(move |line| format!("{file}:{line}"))).collect();
    assert!(bad.is_empty(), "show these list boxes with clickable::ComboBoxPointer (UX-004):\n{}", bad.join("\n"));
}
