//! The keyboard ring of a drawing (DRAW-069), with real key and pointer events. (A child module of `drawing::ui_tests`, which has
//! the harness.)

use super::*;
use crate::clickable::{canvas_focus, menu_key};
use crate::draw_editor::Document;
use crate::drawing::follow::tests::device;
use serde_json::json;

const NONE: Modifiers = Modifiers::NONE;
const SHIFT: Modifiers = Modifiers::SHIFT;

/// A box of 100 by 60 at `x`.
fn a_box(d: &mut DrawingDoc, id: &str, x: f32) {
    let mut e = d.new_element("rectangle", Pos2::new(x, 0.0));
    e.id = id.to_string();
    e.width = 100.0;
    e.height = 60.0;
    d.scene.elements.push(e);
}

/// Three boxes at x 0, 200 and 400: "a", "b" and "c", and the canvas clicked, so that it has the keyboard.
fn boxes() -> (H, DrawingDoc) {
    let mut d = DrawingDoc::new(PathBuf::from("ring.excalidraw"), "");
    for (n, id) in ["a", "b", "c"].iter().enumerate() {
        a_box(&mut d, id, 200.0 * n as f32);
    }
    let mut h = H::new();
    h.settle(&mut d);
    give_keyboard(&mut h, &mut d);
    (h, d)
}

fn give_keyboard(h: &mut H, d: &mut DrawingDoc) {
    let empty = H::screen(d, Pos2::new(150.0, 200.0));
    h.click_at(d, empty);
    h.settle(d);
}

fn press(h: &mut H, d: &mut DrawingDoc, key: Key, modifiers: Modifiers) {
    h.key(d, key, modifiers);
    h.settle(d);
}

fn ringed(d: &DrawingDoc) -> Option<&str> {
    d.ed.ring.ringed().map(|r| r.0)
}

fn selected(d: &DrawingDoc) -> Vec<&str> {
    let mut ids: Vec<&str> = d.ed.selection.iter().map(String::as_str).collect();
    ids.sort_unstable();
    ids
}

/// What of the drawing a write would change.
fn written(d: &DrawingDoc) -> (u64, String, Option<(bool, bool)>) {
    (d.revision, d.scene.to_json(), d.history())
}

// spec: DRAW-069
#[test]
fn draw_069_arrows_move_the_ring_and_write_nothing() {
    let (mut h, mut d) = boxes();
    let before = written(&d);
    assert_eq!(ringed(&d), None, "the click alone has no ring");
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    assert_eq!(ringed(&d), Some("b"), "the first press shows it in the middle of the view");
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    assert_eq!(ringed(&d), Some("c"));
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    assert_eq!(ringed(&d), Some("c"), "nothing further that way");
    press(&mut h, &mut d, Key::ArrowLeft, NONE);
    assert_eq!(ringed(&d), Some("b"));
    assert!(selected(&d).is_empty(), "the ring selects nothing");
    assert_eq!(d.ed.ring.ringed().map(|r| r.1), Some("Rectangle"));
    assert!(d.ed.ui_rects.iter().any(|r| r.0 == "ring") && d.ed.ui_rects.iter().any(|r| r.0 == "keyline"));
    assert_eq!(written(&d), before);
}

// spec: DRAW-069
#[test]
fn draw_069_the_pointer_over_the_canvas_does_not_give_it_the_keyboard() {
    let mut d = DrawingDoc::new(PathBuf::from("ring.excalidraw"), "");
    a_box(&mut d, "a", 0.0);
    let mut h = H::new();
    h.settle(&mut d);
    let over = H::screen(&d, Pos2::new(50.0, 30.0));
    h.frame(&mut d, vec![Event::PointerMoved(over)]);
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    assert_eq!(ringed(&d), None);
    assert!(!d.ed.ui_rects.iter().any(|r| r.0 == "keyline"), "no line of keys without the keyboard");
}

// spec: DRAW-069
#[test]
fn draw_069_enter_and_space_select_and_esc_goes_back_one_level_each_time() {
    let (mut h, mut d) = boxes();
    let before = written(&d);
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    press(&mut h, &mut d, Key::Enter, NONE);
    assert_eq!(selected(&d), ["b"]);
    press(&mut h, &mut d, Key::Tab, NONE);
    assert_eq!(ringed(&d), Some("a"), "without cables: the rest in reading order");
    press(&mut h, &mut d, Key::Space, NONE);
    assert_eq!(selected(&d), ["a", "b"]);
    press(&mut h, &mut d, Key::Space, NONE);
    assert_eq!(selected(&d), ["b"]);
    press(&mut h, &mut d, Key::Escape, NONE);
    assert!(selected(&d).is_empty());
    assert_eq!(ringed(&d), Some("a"), "the ring stays");
    press(&mut h, &mut d, Key::Escape, NONE);
    assert_eq!(ringed(&d), None);
    assert_eq!(written(&d), before);
}

// spec: DRAW-069
#[test]
fn draw_069_tab_goes_along_the_cable_and_an_arrow_passes_it_by() {
    let (mut h, mut d) = boxes();
    let mut cable = d.new_element("arrow", Pos2::new(100.0, 30.0));
    cable.id = "k".to_string();
    cable.points = vec![[0.0, 0.0], [300.0, 0.0]];
    cable.width = 300.0;
    cable.extra.insert("startBinding".into(), json!({"elementId": "a", "fixedPoint": [1.0, 0.5]}));
    cable.extra.insert("endBinding".into(), json!({"elementId": "c", "fixedPoint": [0.0, 0.5]}));
    d.scene.elements.push(cable);
    d.changed();
    h.settle(&mut d);
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    press(&mut h, &mut d, Key::ArrowLeft, NONE);
    press(&mut h, &mut d, Key::ArrowLeft, NONE);
    assert_eq!(ringed(&d), Some("a"), "an arrow goes from shape to shape");
    press(&mut h, &mut d, Key::Tab, NONE);
    assert_eq!(ringed(&d), Some("k"));
    assert_eq!(d.ed.ring.ringed().map(|r| r.1), Some("Rectangle → Rectangle"));
    press(&mut h, &mut d, Key::Tab, NONE);
    assert_eq!(ringed(&d), Some("c"));
    press(&mut h, &mut d, Key::Tab, NONE);
    assert_eq!(ringed(&d), Some("b"));
    press(&mut h, &mut d, Key::Tab, SHIFT);
    assert_eq!(ringed(&d), Some("c"));
}

// spec: DRAW-069
#[test]
fn draw_069_enter_goes_into_a_group_and_esc_out_again() {
    let (mut h, mut d) = boxes();
    d.ed.selection = vec!["a".into(), "b".into()];
    d.group_selection();
    d.ed.selection.clear();
    h.settle(&mut d);
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    assert_eq!(d.ed.ring.ringed().map(|r| r.1), Some("Group"), "a group counts as one");
    press(&mut h, &mut d, Key::Enter, NONE);
    assert_eq!(selected(&d), ["a", "b"]);
    press(&mut h, &mut d, Key::Enter, NONE);
    assert!(selected(&d).is_empty());
    assert_eq!(ringed(&d), Some("a"), "in the group the ring is on its parts");
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    assert_eq!(ringed(&d), Some("b"));
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    assert_eq!(ringed(&d), Some("b"), "what is outside the group is not reached");
    press(&mut h, &mut d, Key::Escape, NONE);
    assert_eq!(selected(&d), ["a", "b"], "out again, the group selected");
    assert_eq!(d.ed.ring.ringed().map(|r| r.1), Some("Group"));
}

// spec: DRAW-069
#[test]
fn draw_069_the_view_moves_and_fits_and_a_resting_ring_searches_nothing() {
    let (mut h, mut d) = boxes();
    let fitted = (d.ed.camera.zoom, d.ed.camera.offset);
    press(&mut h, &mut d, Key::ArrowRight, SHIFT);
    assert_ne!(d.ed.camera.offset, fitted.1, "Shift and an arrow move the view");
    press(&mut h, &mut d, Key::Plus, NONE);
    assert!(d.ed.camera.zoom > fitted.0);
    press(&mut h, &mut d, Key::F, NONE);
    assert_eq!(d.ed.camera.zoom, fitted.0);
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    let searches = d.ed.ring.searches;
    for _ in 0..50 {
        h.frame(&mut d, vec![]);
    }
    assert_eq!(d.ed.ring.searches, searches, "no search while the ring rests");
}

// spec: DRAW-069
#[test]
fn draw_069_a_drawing_that_is_only_shown_has_the_ring_and_selects_nothing() {
    let (mut h, mut d) = boxes();
    d.read_only = Some("shown only".to_string());
    h.settle(&mut d);
    give_keyboard(&mut h, &mut d);
    let before = written(&d);
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    assert!(ringed(&d).is_some());
    for key in [Key::Enter, Key::Space, Key::Delete, Key::R] {
        press(&mut h, &mut d, key, NONE);
    }
    assert!(selected(&d).is_empty());
    assert_eq!(written(&d), before);
    press(&mut h, &mut d, Key::F, NONE);
    let fitted = d.ed.camera.zoom;
    press(&mut h, &mut d, Key::Plus, NONE);
    assert!(d.ed.camera.zoom > fitted);
    press(&mut h, &mut d, Key::F, NONE);
    assert_eq!(d.ed.camera.zoom, fitted);
}

// spec: DRAW-069
#[test]
fn draw_069_the_menu_key_selects_the_ringed_one() {
    let (mut h, mut d) = boxes();
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    press(&mut h, &mut d, Key::F10, SHIFT);
    assert_eq!(selected(&d), ["b"]);
    assert!(d.ed.ui_rects.iter().any(|r| r.0.starts_with("menu:")));
}

// spec: DRAW-069
#[test]
fn draw_069_a_canvas_with_the_keyboard_is_not_somebody_typing() {
    let (mut h, mut d) = boxes();
    assert!(h.ctx.memory(|m| m.focused()).is_some(), "the click gave the canvas the keyboard");
    assert!(!canvas_focus::typing(&h.ctx));
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    press(&mut h, &mut d, Key::Enter, NONE);
    press(&mut h, &mut d, Key::Enter, NONE);
    assert!(d.ed.editing_text.is_some());
    assert!(canvas_focus::typing(&h.ctx), "a text box is");
}

// spec: DRAW-069 DRAW-043
#[test]
fn draw_069_a_paste_into_a_shown_drawing_is_answered_while_it_has_the_keyboard() {
    let (mut h, mut d) = boxes();
    d.read_only = Some("shown only".to_string());
    h.settle(&mut d);
    give_keyboard(&mut h, &mut d);
    h.actions.clear();
    h.frame(&mut d, vec![Event::Paste("x".to_string())]);
    assert_eq!(h.actions.len(), 1, "the reason is told");
}

// spec: DRAW-069
#[test]
fn draw_069_enter_on_what_the_pointer_selected_goes_into_it_like_on_a_ringed_one() {
    let (mut h, mut d) = boxes();
    d.ed.selection = vec!["a".into(), "b".into()];
    d.group_selection();
    d.ed.selection.clear();
    h.settle(&mut d);
    let a = H::screen(&d, Pos2::new(0.0, 30.0));
    h.click_at(&mut d, a);
    h.settle(&mut d);
    assert_eq!(selected(&d), ["a", "b"]);
    assert_eq!(ringed(&d), None);
    press(&mut h, &mut d, Key::Enter, NONE);
    assert!(d.ed.editing_text.is_none());
    assert_eq!(ringed(&d), Some("a"), "into the group");
}

// spec: DRAW-069
#[test]
fn draw_069_a_letter_with_ctrl_is_not_the_drawings() {
    let (mut h, mut d) = boxes();
    press(&mut h, &mut d, Key::Plus, NONE);
    let zoom = d.ed.camera.zoom;
    let before = written(&d);
    for key in [Key::F, Key::N, Key::Comma, Key::Period] {
        for held in [Modifiers::COMMAND, Modifiers::ALT] {
            // held down, as the window says it, beside the key's own event
            h.mods = held;
            press(&mut h, &mut d, key, held);
            h.mods = NONE;
        }
    }
    assert_eq!(d.ed.camera.zoom, zoom, "Ctrl+F does not fit");
    assert_eq!(written(&d), before);
    press(&mut h, &mut d, Key::F, NONE);
    assert_ne!(d.ed.camera.zoom, zoom);
}

// spec: DRAW-069
#[test]
fn draw_069_the_line_names_the_menu_key_that_is_set() {
    let (mut h, mut d) = boxes();
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    assert!(h.texts.iter().any(|t| t.contains("Menu: menu")), "{:?}", h.texts);
    menu_key::set_name(&h.ctx, "F12".to_string());
    h.settle(&mut d);
    assert!(h.texts.iter().any(|t| t.contains("F12: menu")), "{:?}", h.texts);
}

// spec: DRAW-069
#[test]
fn draw_069_a_dialog_keeps_the_keys_from_the_canvas_that_has_the_focus() {
    let (mut h, mut d) = boxes();
    let canvas = H::screen(&d, Pos2::new(150.0, 300.0));
    for pointer in [canvas, canvas - Vec2::new(0.0, 10_000.0)] {
        h.frame(&mut d, vec![Event::PointerMoved(pointer)]);
        crate::overlay::register(&h.ctx, egui::Id::unique("a dialog"));
        h.key(&mut d, Key::ArrowRight, NONE);
        assert_eq!(ringed(&d), None, "the pointer at {pointer:?}");
    }
}

// spec: DRAW-069
#[test]
fn draw_069_a_device_of_the_library_is_one_item_that_enter_goes_into() {
    let mut d = DrawingDoc::new(PathBuf::from("ring.excalidraw"), "");
    let mut h = H::new();
    // the texts of the shape are measured before the first frame
    let mut out = h.ctx.run_ui(Default::default(), |_| {});
    out.textures_delta.clear();
    let catalogue = crate::shapes::shipped();
    let (set, shape) = catalogue.sets.iter().flat_map(|set| set.families.iter().flat_map(move |f| f.shapes.iter().map(move |s| (set, s)))).find(|(_, s)| s.id.ends_with("/switch-8")).expect("a shipped shape");
    d.insert_shape(&h.ctx, shape, &crate::drawing::shape_insert::SetRef { origin: &set.origin, version: &set.version }, None, Pos2::new(200.0, 100.0)).unwrap();
    d.ed.selection.clear();
    h.settle(&mut d);
    // under the switch, on nothing
    let under = d.scene.shown().map(|e| e.bounds()).reduce(Rect::union).expect("parts").center_bottom() + Vec2::new(0.0, 60.0);
    let under = H::screen(&d, under);
    h.click_at(&mut d, under);
    h.settle(&mut d);
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    let name = d.ed.ring.ringed().map(|r| r.1.to_string()).expect("ringed");
    let all = d.scene.live().count();
    press(&mut h, &mut d, Key::Enter, NONE);
    assert_eq!(d.ed.selection.len(), all, "the whole device is one item, called {name}");
    assert_ne!(name, "Group");
    press(&mut h, &mut d, Key::Enter, NONE);
    let first = ringed(&d).expect("inside").to_string();
    press(&mut h, &mut d, Key::Tab, NONE);
    assert_ne!(ringed(&d), Some(first.as_str()), "from part to part");
    press(&mut h, &mut d, Key::Escape, NONE);
    assert_eq!(d.ed.selection.len(), all, "out, the device selected");
}

// spec: DRAW-069
#[test]
fn draw_069_tab_goes_from_port_to_port_of_a_device() {
    let mut d = DrawingDoc::new(PathBuf::from("ring.excalidraw"), "");
    let dev = device(&mut d, (0.0, 0.0), "g1");
    let mut h = H::new();
    h.settle(&mut d);
    let off = H::screen(&d, Pos2::new(100.0, 300.0));
    h.click_at(&mut d, off);
    h.settle(&mut d);
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    for _ in 0..2 {
        press(&mut h, &mut d, Key::Enter, NONE);
    }
    let mut seen = Vec::new();
    for _ in 0..dev.all.len() {
        press(&mut h, &mut d, Key::Tab, NONE);
        seen.extend(ringed(&d).map(str::to_string));
    }
    assert!(dev.ports.iter().all(|p| seen.contains(p)), "{seen:?}");
    assert_eq!(d.ed.ring.walks, 1, "the order is made once for all the presses");
}

// spec: DRAW-069
#[test]
fn draw_069_a_ringed_item_that_undo_takes_away_takes_the_ring_along() {
    let (mut h, mut d) = boxes();
    d.begin_step();
    a_box(&mut d, "e", 600.0);
    d.changed();
    h.settle(&mut d);
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    for _ in 0..3 {
        press(&mut h, &mut d, Key::ArrowRight, NONE);
    }
    assert_eq!(ringed(&d), Some("e"));
    press(&mut h, &mut d, Key::Z, Modifiers::COMMAND);
    assert_eq!(ringed(&d), None);
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    assert!(ringed(&d).is_some_and(|id| id != "e"));
}

// spec: DRAW-069
#[test]
fn draw_069_typing_in_a_text_box_leaves_the_ring_and_the_keyboard_comes_back() {
    let (mut h, mut d) = boxes();
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    press(&mut h, &mut d, Key::Enter, NONE);
    press(&mut h, &mut d, Key::Enter, NONE);
    assert!(d.ed.editing_text.is_some());
    let searches = d.ed.ring.searches;
    for key in [Key::ArrowLeft, Key::Tab, Key::Space] {
        press(&mut h, &mut d, key, NONE);
    }
    assert_eq!(d.ed.ring.searches, searches, "the keys are the text box's");
    assert_eq!(selected(&d), ["b"]);
    press(&mut h, &mut d, Key::Escape, NONE);
    assert!(d.ed.editing_text.is_none());
    assert!(!canvas_focus::typing(&h.ctx) && h.ctx.memory(|m| m.focused()).is_some(), "back to the canvas");
}

// spec: DRAW-069
#[test]
fn draw_069_the_keyboard_comes_back_after_the_menu() {
    let (mut h, mut d) = boxes();
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    let canvas = h.ctx.memory(|m| m.focused());
    press(&mut h, &mut d, Key::F10, SHIFT);
    press(&mut h, &mut d, Key::Escape, NONE);
    h.settle(&mut d);
    assert_eq!(h.ctx.memory(|m| m.focused()), canvas);
}

// spec: DRAW-069
#[test]
fn draw_069_tab_leaves_the_canvas_without_ring_and_selection() {
    let (mut h, mut d) = boxes();
    let canvas = h.ctx.memory(|m| m.focused());
    press(&mut h, &mut d, Key::Tab, NONE);
    assert_eq!(ringed(&d), None);
    assert_ne!(h.ctx.memory(|m| m.focused()), canvas);
}

// spec: DRAW-069, UX-002
#[test]
fn draw_069_tab_leaves_the_canvas_when_the_pointer_selected_something() {
    let (mut h, mut d) = boxes();
    let at = H::screen(&d, Pos2::new(25.0, 0.0));
    h.click_at(&mut d, at);
    h.settle(&mut d);
    assert_eq!(selected(&d), ["a"]);
    let canvas = h.ctx.memory(|m| m.focused());
    press(&mut h, &mut d, Key::Tab, NONE);
    assert_eq!((ringed(&d), selected(&d)), (None, vec!["a"]), "to the toolbar and the style panel, what is selected stays");
    assert_ne!(h.ctx.memory(|m| m.focused()), canvas);
}

const COMMAND: Modifiers = Modifiers::COMMAND;

fn place(d: &DrawingDoc, id: &str) -> (f64, f64, f64, f64) {
    let e = d.scene.elements.iter().find(|e| e.id == id).expect("there");
    (e.x, e.y, e.width, e.height)
}

/// A key goes down, repeats `repeats` times and is let go.
fn hold_key(h: &mut H, d: &mut DrawingDoc, key: Key, modifiers: Modifiers, repeats: usize) {
    let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
    for _ in 0..=repeats {
        h.frame(d, vec![event(true)]);
    }
    h.frame(d, vec![event(false)]);
    h.settle(d);
}

/// "b" selected by the keys.
fn b_selected() -> (H, DrawingDoc) {
    let (mut h, mut d) = boxes();
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    press(&mut h, &mut d, Key::Enter, NONE);
    (h, d)
}

// spec: DRAW-070
#[test]
fn draw_070_arrows_move_the_selection_and_a_held_key_is_one_step() {
    let (mut h, mut d) = b_selected();
    let was = d.scene.to_json();
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    assert_eq!(place(&d, "b"), (201.0, 0.0, 100.0, 60.0));
    press(&mut h, &mut d, Key::ArrowDown, SHIFT);
    assert_eq!(place(&d, "b"), (201.0, 10.0, 100.0, 60.0));
    assert_eq!(ringed(&d), Some("b"), "the ring stays on what moved");
    hold_key(&mut h, &mut d, Key::ArrowRight, NONE, 4);
    assert_eq!(place(&d, "b").0, 206.0);
    assert!(!d.gesture_running());
    for x in [201.0, 201.0, 200.0] {
        press(&mut h, &mut d, Key::Z, COMMAND);
        assert_eq!(place(&d, "b").0, x, "one step for each key that was held");
    }
    assert_eq!(d.scene.to_json(), was, "the same bytes");
}

// spec: DRAW-070 DATA-001
#[test]
fn draw_070_a_held_key_is_a_gesture_that_the_save_waits_for() {
    let (mut h, mut d) = b_selected();
    h.frame(&mut d, vec![Event::Key { key: Key::ArrowRight, physical_key: None, pressed: true, repeat: false, modifiers: NONE }]);
    assert!(d.gesture_running());
    h.frame(&mut d, vec![Event::Key { key: Key::ArrowRight, physical_key: None, pressed: false, repeat: false, modifiers: NONE }]);
    assert!(!d.gesture_running());
}

// spec: DRAW-070
#[test]
fn draw_070_another_key_or_a_click_ends_the_step() {
    let (mut h, mut d) = b_selected();
    let down = |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: NONE };
    h.frame(&mut d, vec![down(Key::ArrowRight)]);
    h.frame(&mut d, vec![down(Key::ArrowDown)]);
    assert_eq!(place(&d, "b").0, 201.0);
    let away = H::screen(&d, Pos2::new(150.0, 200.0));
    h.click_at(&mut d, away);
    assert!(!d.gesture_running());
    press(&mut h, &mut d, Key::Z, COMMAND);
    assert_eq!(place(&d, "b"), (201.0, 0.0, 100.0, 60.0), "the second key's step");
    press(&mut h, &mut d, Key::Z, COMMAND);
    assert_eq!(place(&d, "b"), (200.0, 0.0, 100.0, 60.0));
}

// spec: DRAW-070
#[test]
fn draw_070_ctrl_and_the_arrows_resize_from_the_top_left_corner() {
    let (mut h, mut d) = b_selected();
    press(&mut h, &mut d, Key::ArrowRight, COMMAND);
    press(&mut h, &mut d, Key::ArrowDown, Modifiers { shift: true, ..COMMAND });
    assert_eq!(place(&d, "b"), (200.0, 0.0, 101.0, 70.0));
    press(&mut h, &mut d, Key::ArrowLeft, COMMAND);
    press(&mut h, &mut d, Key::ArrowUp, COMMAND);
    assert_eq!(place(&d, "b"), (200.0, 0.0, 100.0, 69.0));
    // never turned over
    for _ in 0..12 {
        press(&mut h, &mut d, Key::ArrowLeft, Modifiers { shift: true, ..COMMAND });
    }
    assert_eq!(place(&d, "b"), (200.0, 0.0, 1.0, 69.0));
    let before = written(&d);
    press(&mut h, &mut d, Key::ArrowLeft, COMMAND);
    assert_eq!(written(&d), before, "at the least size a press changes nothing");
}

// spec: DRAW-070 DRAW-067
#[test]
fn draw_070_a_cable_follows_the_shape_that_is_moved() {
    let (mut h, mut d) = boxes();
    let mut cable = d.new_element("arrow", Pos2::new(100.0, 30.0));
    cable.id = "k".to_string();
    cable.points = vec![[0.0, 0.0], [100.0, 0.0]];
    cable.width = 100.0;
    cable.extra.insert("startBinding".into(), json!({"elementId": "a", "fixedPoint": [1.0, 0.5]}));
    cable.extra.insert("endBinding".into(), json!({"elementId": "b", "fixedPoint": [0.0, 0.5]}));
    d.scene.elements.push(cable);
    d.changed();
    d.ed.selection = vec!["b".into()];
    h.settle(&mut d);
    let end = |d: &DrawingDoc| d.line_ends("k").expect("ends")[1].0;
    let was = end(&d);
    hold_key(&mut h, &mut d, Key::ArrowDown, SHIFT, 2);
    let by = end(&d).y - was.y;
    assert!((by - 30.0).abs() < 3.0, "the end went with its shape: {by}");
}

// spec: DRAW-070 DRAW-054 DRAW-055
#[test]
fn draw_070_a_part_of_a_device_is_left_and_says_so_once() {
    let mut d = DrawingDoc::new(PathBuf::from("ring.excalidraw"), "");
    let dev = device(&mut d, (0.0, 0.0), "g1");
    let mut h = H::new();
    h.settle(&mut d);
    let off = H::screen(&d, Pos2::new(100.0, 300.0));
    h.click_at(&mut d, off);
    d.ed.selection = vec![dev.ports[0].clone()];
    h.settle(&mut d);
    let before = written(&d);
    h.actions.clear();
    hold_key(&mut h, &mut d, Key::ArrowRight, NONE, 5);
    assert_eq!(written(&d), before, "no step, nothing written");
    assert_eq!(h.actions.len(), 1, "told once for the held key");
}

// spec: DRAW-070 DRAW-047
#[test]
fn draw_070_at_the_edge_of_the_numbers_a_press_makes_no_step() {
    let (mut h, mut d) = boxes();
    let edge = f64::from(crate::diagram_canvas::HAND_REACH);
    d.scene.elements.iter_mut().find(|e| e.id == "b").expect("b").x = edge - 100.0;
    d.changed();
    d.ed.selection = vec!["b".into()];
    h.settle(&mut d);
    let before = written(&d);
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    press(&mut h, &mut d, Key::ArrowRight, COMMAND);
    assert_eq!(written(&d), before);
}

// spec: DRAW-070
#[test]
fn draw_070_a_drawing_that_is_only_shown_is_not_moved() {
    let (mut h, mut d) = b_selected();
    d.read_only = Some("shown only".to_string());
    h.settle(&mut d);
    give_keyboard(&mut h, &mut d);
    d.ed.selection = vec!["b".into()];
    h.settle(&mut d);
    let before = written(&d);
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    press(&mut h, &mut d, Key::ArrowRight, COMMAND);
    assert_eq!(written(&d), before);
}

// spec: DRAW-070 DRAW-054
#[test]
fn draw_070_a_device_keeps_its_proportions_when_resized_by_keys() {
    let mut d = DrawingDoc::new(PathBuf::from("ring.excalidraw"), "");
    let dev = device(&mut d, (0.0, 0.0), "g1");
    let mut h = H::new();
    h.settle(&mut d);
    let off = H::screen(&d, Pos2::new(100.0, 300.0));
    h.click_at(&mut d, off);
    d.ed.selection = dev.all.clone();
    h.settle(&mut d);
    press(&mut h, &mut d, Key::ArrowRight, Modifiers { shift: true, ..COMMAND });
    let (_, _, w, ht) = place(&d, &dev.body);
    assert!(w > 200.0 && (w / ht - 2.0).abs() < 0.01, "{w} by {ht}");
}

// spec: DRAW-070
#[test]
fn draw_070_a_single_line_is_moved_but_not_resized() {
    let (mut h, mut d) = boxes();
    let mut line = d.new_element("line", Pos2::new(0.0, 100.0));
    line.id = "l".to_string();
    line.points = vec![[0.0, 0.0], [80.0, 0.0]];
    line.width = 80.0;
    d.scene.elements.push(line);
    d.changed();
    d.ed.selection = vec!["l".into()];
    h.settle(&mut d);
    let before = written(&d);
    press(&mut h, &mut d, Key::ArrowRight, COMMAND);
    assert_eq!(written(&d), before);
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    assert_eq!(place(&d, "l").0, 1.0);
}

// spec: DRAW-070
#[test]
fn draw_070_a_new_selection_or_a_lost_focus_ends_the_step() {
    for focus_lost in [false, true] {
        let (mut h, mut d) = b_selected();
        let down = Event::Key { key: Key::ArrowRight, physical_key: None, pressed: true, repeat: false, modifiers: NONE };
        h.frame(&mut d, vec![down]);
        assert!(d.gesture_running());
        if focus_lost {
            h.ctx.memory_mut(|m| {
                let id = m.focused().expect("the canvas has the keyboard");
                m.surrender_focus(id);
            });
        } else {
            d.ed.selection = vec!["c".into()];
        }
        h.frame(&mut d, vec![]);
        assert!(!d.gesture_running(), "focus lost: {focus_lost}");
    }
}

// spec: DRAW-070
#[test]
fn draw_070_the_line_names_the_keys_that_move_and_resize() {
    let (h, _d) = b_selected();
    assert!(h.texts.iter().any(|t| t.contains("Arrows: move") && t.contains("+arrows: size")), "{:?}", h.texts);
}

fn held_down(key: Key, modifiers: Modifiers) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

// spec: DRAW-070 DATA-001
#[test]
fn draw_070_a_save_while_a_key_is_held_writes_a_finished_drawing() {
    let (mut h, mut d) = boxes();
    let mut cable = d.new_element("arrow", Pos2::new(100.0, 30.0));
    cable.id = "k".to_string();
    cable.points = vec![[0.0, 0.0], [100.0, 0.0]];
    cable.width = 100.0;
    cable.extra.insert("startBinding".into(), json!({"elementId": "a", "fixedPoint": [1.0, 0.5]}));
    cable.extra.insert("endBinding".into(), json!({"elementId": "b", "fixedPoint": [0.0, 0.5]}));
    d.scene.elements.push(cable);
    d.changed();
    d.ed.selection = vec!["b".into()];
    h.settle(&mut d);
    let was = d.scene.to_json();
    h.frame(&mut d, vec![held_down(Key::ArrowDown, SHIFT)]);
    let saved = d.text_to_save().expect("written");
    assert!(!d.gesture_running());
    let after_save = written(&d);
    h.frame(&mut d, vec![Event::Key { key: Key::ArrowDown, physical_key: None, pressed: false, repeat: false, modifiers: SHIFT }]);
    h.settle(&mut d);
    assert_eq!(written(&d), after_save, "the release has nothing left to finish");
    assert_eq!(saved, d.file_text().expect("written"));
    press(&mut h, &mut d, Key::Z, COMMAND);
    assert_eq!(d.scene.to_json(), was);
}

// spec: DRAW-070 DATA-003
#[test]
fn draw_070_a_change_from_outside_during_a_held_key_is_kept() {
    let (mut h, mut d) = b_selected();
    h.frame(&mut d, vec![held_down(Key::ArrowRight, COMMAND)]);
    d.scene.elements.iter_mut().find(|e| e.id == "b").expect("b").width = 150.0;
    d.changed();
    h.frame(&mut d, vec![held_down(Key::ArrowRight, COMMAND)]);
    assert_eq!(place(&d, "b").2, 151.0, "not the box that was kept at the start of the gesture");
}

// spec: DRAW-070
#[test]
fn draw_070_the_view_follows_what_the_keys_move() {
    let (mut h, mut d) = b_selected();
    let was = d.ed.camera.offset;
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    assert_eq!(d.ed.camera.offset, was, "it is well inside the view");
    for _ in 0..200 {
        h.key(&mut d, Key::ArrowRight, SHIFT);
    }
    h.settle(&mut d);
    let right = H::screen(&d, Pos2::new(place(&d, "b").0 as f32 + 100.0, 0.0)).x;
    assert!(d.ed.camera.offset.x < was.x && right <= h.size.x, "{right}");
    // larger than the view and partly in it: the view stays
    d.scene.elements.iter_mut().find(|e| e.id == "b").expect("b").width = 9000.0;
    d.changed();
    h.settle(&mut d);
    let was = d.ed.camera.offset;
    press(&mut h, &mut d, Key::ArrowDown, NONE);
    assert_eq!(d.ed.camera.offset, was);
}
