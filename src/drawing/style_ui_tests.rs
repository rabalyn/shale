//! The style panel of a drawing by keyboard (DRAW-073), with real key and pointer events. (A child module of `drawing::ui_tests`,
//! which has the harness.)

use super::*;
use crate::draw_editor::{Document as _, Tool};
use crate::drawing::follow::tests::device;
use crate::i18n::tr;

const NONE: Modifiers = Modifiers::NONE;
const SHIFT: Modifiers = Modifiers::SHIFT;

/// A filled element of 100 by 60 at (`x`, 0).
fn item(d: &mut DrawingDoc, kind: &str, id: &str, x: f32) {
    let mut e = d.new_element(kind, Pos2::new(x, 0.0));
    e.id = id.to_string();
    e.width = 100.0;
    e.height = 60.0;
    e.background_color = "#a5d8ff".into();
    if kind == "text" {
        e.text = Some("words".into());
    }
    if matches!(kind, "line" | "arrow") {
        e.points = vec![[0.0, 0.0], [100.0, 60.0]];
    }
    d.scene.elements.push(e);
}

/// Two boxes "a" and "b", and the canvas clicked, so that it has the keyboard.
fn boxes() -> (H, DrawingDoc) {
    let mut d = DrawingDoc::new(PathBuf::from("style.excalidraw"), "");
    item(&mut d, "rectangle", "a", 0.0);
    item(&mut d, "rectangle", "b", 200.0);
    let mut h = H::new();
    h.settle(&mut d);
    give_keyboard(&mut h, &mut d);
    (h, d)
}

fn nothing(d: &DrawingDoc) -> Pos2 {
    H::screen(d, Pos2::new(150.0, 250.0))
}

fn give_keyboard(h: &mut H, d: &mut DrawingDoc) {
    let empty = nothing(d);
    h.click_at(d, empty);
    h.settle(d);
}

fn press(h: &mut H, d: &mut DrawingDoc, key: Key, modifiers: Modifiers) {
    h.key(d, key, modifiers);
    h.settle(d);
}

fn select(h: &mut H, d: &mut DrawingDoc, ids: &[&str]) {
    d.ed.selection = ids.iter().map(|s| s.to_string()).collect();
    h.settle(d);
}

/// What of the drawing a write would change.
fn written(d: &DrawingDoc) -> (u64, String, Option<(bool, bool)>) {
    (d.revision, d.scene.to_json(), d.history())
}

/// Where the widget with the keyboard is.
fn focused(h: &H) -> Option<Rect> {
    h.ctx.memory(|m| m.focused()).and_then(|id| h.ctx.read_response(id)).map(|r| r.rect)
}

fn at_canvas(h: &H, d: &DrawingDoc) -> bool {
    focused(h) == Some(H::rect(d, "canvas"))
}

/// The name of the control of the panel that has the keyboard.
fn control(h: &H, d: &DrawingDoc) -> Option<String> {
    let has = focused(h)?;
    let panel = d.ed.props_rect?;
    if !panel.expand(1.0).contains(has.center()) {
        return None;
    }
    let other = ["canvas", "props-block", "keyline", "ring"];
    d.ed.ui_rects.iter().find(|(k, r)| !other.contains(&k.as_str()) && r.expand(0.5).contains_rect(has)).map(|(k, _)| k.clone())
}

fn entries(d: &DrawingDoc) -> Vec<&str> {
    d.ed.ui_rects.iter().filter_map(|(k, _)| k.strip_prefix("menu:")).collect()
}

/// Press Tab until `there` says so.
fn tab_until(h: &mut H, d: &mut DrawingDoc, there: impl Fn(&H, &DrawingDoc) -> bool) {
    for _ in 0..200 {
        if there(h, d) {
            return;
        }
        press(h, d, Key::Tab, NONE);
    }
    panic!("Tab never got there; the keyboard is on {:?}", control(h, d));
}

fn tab_to(h: &mut H, d: &mut DrawingDoc, name: &str) {
    tab_until(h, d, |h, d| control(h, d).as_deref() == Some(name));
}

/// The menu by its key, then "Style…" by Tab and Enter.
fn open_style(h: &mut H, d: &mut DrawingDoc) {
    press(h, d, Key::F10, SHIFT);
    assert!(entries(d).contains(&"Style"), "{:?}", entries(d));
    tab_until(h, d, |h, d| focused(h) == Some(H::rect(d, "menu:Style")));
    press(h, d, Key::Enter, NONE);
}

fn button(h: &mut H, d: &mut DrawingDoc, p: Pos2, b: PointerButton, pressed: bool) {
    h.frame(d, vec![Event::PointerButton { pos: p, button: b, pressed, modifiers: NONE }]);
}

fn right_click(h: &mut H, d: &mut DrawingDoc, p: Pos2) {
    h.frame(d, vec![Event::PointerMoved(p)]);
    button(h, d, p, PointerButton::Secondary, true);
    button(h, d, p, PointerButton::Secondary, false);
    h.settle(d);
}

// spec: DRAW-073
#[test]
fn draw_073_the_menu_key_and_style_give_the_panel_the_keyboard_and_write_nothing() {
    let (mut h, mut d) = boxes();
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    press(&mut h, &mut d, Key::Space, NONE);
    let (selection, ringed, before) = (d.ed.selection.clone(), d.ed.ring.ringed().map(|r| r.0.to_string()), written(&d));
    assert!(ringed.is_some() && !selection.is_empty());
    open_style(&mut h, &mut d);
    assert_eq!(control(&h, &d), Some(format!("stroke:{}", crate::draw_editor::STROKE_COLORS[0])), "the first control");
    assert!(entries(&d).is_empty(), "the menu is closed");
    assert_eq!(d.ed.selection, selection);
    assert_eq!(d.ed.ring.ringed().map(|r| r.0.to_string()), ringed);
    assert_eq!(written(&d), before);
}

// spec: DRAW-073
#[test]
fn draw_073_every_kind_of_selection_can_be_styled() {
    let mut d = DrawingDoc::new(PathBuf::from("style.excalidraw"), "");
    for (n, kind) in ["rectangle", "rectangle", "line", "text", "image"].iter().enumerate() {
        item(&mut d, kind, &format!("i{n}"), 150.0 * n as f32);
    }
    let dev = device(&mut d, (0.0, 100.0), "g1");
    let mut h = H::new();
    h.settle(&mut d);
    let whole: Vec<&str> = dev.all.iter().map(String::as_str).collect();
    let cases: [(&str, Vec<&str>); 6] = [("a shape", vec!["i0"]), ("several", vec!["i0", "i1"]), ("a line", vec!["i2"]), ("a text", vec!["i3"]), ("a picture", vec!["i4"]), ("a device", whole)];
    let part = [("a part of a device", vec![dev.ports[0].as_str()])];
    for (what, ids) in cases.into_iter().chain(part) {
        select(&mut h, &mut d, &[]);
        give_keyboard(&mut h, &mut d);
        select(&mut h, &mut d, &ids);
        let before = written(&d);
        open_style(&mut h, &mut d);
        assert!(control(&h, &d).is_some(), "{what}");
        assert_eq!(d.ed.selection, ids, "{what}");
        assert_eq!(written(&d), before, "{what}");
    }
    // and a menu that was opened with the mouse
    select(&mut h, &mut d, &[]);
    give_keyboard(&mut h, &mut d);
    let shape = H::screen(&d, Pos2::new(50.0, 30.0));
    right_click(&mut h, &mut d, shape);
    h.click(&mut d, "menu:Style");
    h.settle(&mut d);
    assert!(control(&h, &d).is_some(), "by the mouse");
}

// spec: DRAW-073
#[test]
fn draw_073_tab_walks_and_a_colour_changes_all_in_one_step() {
    let (mut h, mut d) = boxes();
    // values off the steps of the sliders, as a file of another program may have
    for e in &mut d.scene.elements {
        e.stroke_width = 2.25;
        e.opacity = 55.5;
    }
    // taken before the panel is first shown: showing it writes nothing either
    let before = written(&d);
    select(&mut h, &mut d, &["a", "b"]);
    open_style(&mut h, &mut d);
    let first = control(&h, &d).expect("in the panel");
    press(&mut h, &mut d, Key::Tab, NONE);
    let second = control(&h, &d).expect("still in the panel");
    assert_ne!(first, second);
    press(&mut h, &mut d, Key::Tab, SHIFT);
    assert_eq!(control(&h, &d), Some(first.clone()));
    press(&mut h, &mut d, Key::Tab, SHIFT);
    assert!(focused(&h).is_some() && focused(&h) != d.ed.props_rect, "before the panel, not on the invisible ground behind it");
    press(&mut h, &mut d, Key::Tab, NONE);
    assert_eq!(control(&h, &d), Some(first.clone()));
    let mut seen = vec![first.clone()];
    for _ in 0..80 {
        press(&mut h, &mut d, Key::Tab, NONE);
        match control(&h, &d) {
            Some(name) => seen.push(name),
            None => break,
        }
    }
    for name in ["width-slider", "pattern", "opacity-slider", "action:Remove"] {
        assert!(seen.iter().any(|s| s == name), "{name}: {seen:?}");
    }
    assert_eq!(written(&d), before, "walking through the panel writes nothing");

    select(&mut h, &mut d, &[]);
    give_keyboard(&mut h, &mut d);
    select(&mut h, &mut d, &["a", "b"]);
    open_style(&mut h, &mut d);
    let red = crate::draw_editor::STROKE_COLORS[1];
    tab_to(&mut h, &mut d, &format!("stroke:{red}"));
    let colours = |d: &DrawingDoc| d.scene.live().map(|e| e.stroke_color.clone()).collect::<Vec<_>>();
    let was = colours(&d);
    press(&mut h, &mut d, Key::Enter, NONE);
    assert_eq!(colours(&d), [red, red]);
    assert_eq!(control(&h, &d), Some(format!("stroke:{red}")), "the same control keeps the keyboard");
    let others = |d: &DrawingDoc| d.scene.live().map(|e| (e.stroke_width, e.opacity)).collect::<Vec<_>>();
    assert_eq!(others(&d), [(2.25, 55.5); 2], "the sliders round nothing when something else is changed");
    for shown in ["2.25", "55.5"] {
        assert!(h.texts.iter().any(|t| t == shown), "{shown}: {:?}", h.texts);
    }
    d.undo();
    assert_eq!(colours(&d), was, "one step");
}

// spec: DRAW-073
#[test]
fn draw_073_esc_gives_the_canvas_the_keyboard_and_the_next_one_goes_back() {
    let (mut h, mut d) = boxes();
    press(&mut h, &mut d, Key::ArrowRight, NONE);
    press(&mut h, &mut d, Key::Space, NONE);
    let (selection, ringed, before) = (d.ed.selection.clone(), d.ed.ring.ringed().map(|r| r.0.to_string()), written(&d));
    for over_the_board in [false, true] {
        open_style(&mut h, &mut d);
        if over_the_board {
            let p = nothing(&d);
            h.frame(&mut d, vec![Event::PointerMoved(p)]);
        }
        press(&mut h, &mut d, Key::Escape, NONE);
        assert!(at_canvas(&h, &d), "over the board: {over_the_board}");
        assert_eq!(d.ed.selection, selection, "over the board: {over_the_board}");
        assert_eq!(d.ed.ring.ringed().map(|r| r.0.to_string()), ringed);
    }
    press(&mut h, &mut d, Key::Escape, NONE);
    assert!(d.ed.selection.is_empty(), "the next one goes back a level");
    assert_eq!(written(&d), before);
    // reached with Tab, without a ring: Esc does the same
    press(&mut h, &mut d, Key::Escape, NONE);
    select(&mut h, &mut d, &["a"]);
    tab_until(&mut h, &mut d, |h, d| control(h, d).is_some());
    press(&mut h, &mut d, Key::Escape, NONE);
    assert!(at_canvas(&h, &d));
    assert_eq!(d.ed.selection, ["a"]);
}

// spec: DRAW-073, UX-004
#[test]
fn draw_073_esc_closes_an_open_list_first() {
    let (mut h, mut d) = boxes();
    select(&mut h, &mut d, &["a"]);
    open_style(&mut h, &mut d);
    tab_to(&mut h, &mut d, "pattern");
    let list_open = |d: &DrawingDoc| d.ed.ui_rects.iter().any(|(k, _)| k.starts_with("pattern:"));
    press(&mut h, &mut d, Key::Enter, NONE);
    assert!(list_open(&d));
    press(&mut h, &mut d, Key::Escape, NONE);
    assert!(!list_open(&d));
    assert_eq!(control(&h, &d).as_deref(), Some("pattern"), "on its box");
    press(&mut h, &mut d, Key::Escape, NONE);
    assert!(at_canvas(&h, &d));
    assert_eq!(d.ed.selection, ["a"]);
}

// spec: DRAW-073, UX-004
#[test]
fn draw_073_an_open_list_keeps_the_keys_from_the_canvas_under_the_pointer() {
    let (mut h, mut d) = boxes();
    select(&mut h, &mut d, &["a"]);
    h.click(&mut d, "pattern");
    h.settle(&mut d);
    let list_open = |d: &DrawingDoc| d.ed.ui_rects.iter().any(|(k, _)| k.starts_with("pattern:"));
    assert!(list_open(&d));
    let p = nothing(&d);
    h.frame(&mut d, vec![Event::PointerMoved(p)]);
    let before = written(&d);
    for key in [Key::R, Key::Delete] {
        press(&mut h, &mut d, key, NONE);
    }
    assert_eq!((d.ed.tool, written(&d)), (Tool::Select, before));
    press(&mut h, &mut d, Key::Escape, NONE);
    assert!(!list_open(&d));
    assert_eq!(d.ed.selection, ["a"], "Esc closed the list only");
}

// spec: DRAW-073
#[test]
fn draw_073_remove_and_edit_label_leave_the_canvas_with_the_keyboard() {
    let (mut h, mut d) = boxes();
    select(&mut h, &mut d, &["a"]);
    open_style(&mut h, &mut d);
    tab_to(&mut h, &mut d, "action:Edit label");
    press(&mut h, &mut d, Key::Enter, NONE);
    assert!(d.ed.editing_text.is_some());
    press(&mut h, &mut d, Key::Escape, NONE);
    assert!(d.ed.editing_text.is_none());
    assert!(at_canvas(&h, &d), "after the label");
    select(&mut h, &mut d, &["b"]);
    open_style(&mut h, &mut d);
    tab_to(&mut h, &mut d, "action:Remove");
    press(&mut h, &mut d, Key::Enter, NONE);
    assert!(d.scene.live().all(|e| e.id != "b"));
    assert!(at_canvas(&h, &d), "after Remove");
}

// spec: DRAW-073
#[test]
fn draw_073_the_keys_of_the_canvas_do_nothing_from_the_panel() {
    let (mut h, mut d) = boxes();
    select(&mut h, &mut d, &["a"]);
    open_style(&mut h, &mut d);
    let p = nothing(&d);
    h.frame(&mut d, vec![Event::PointerMoved(p)]);
    let before = written(&d);
    for key in [Key::R, Key::Delete, Key::Backspace, Key::A] {
        press(&mut h, &mut d, key, NONE);
    }
    assert!(d.ed.tool == Tool::Select);
    assert_eq!(d.ed.selection, ["a"]);
    assert_eq!(written(&d), before);
}

// spec: DRAW-073
#[test]
fn draw_073_a_control_below_the_edge_is_scrolled_into_view() {
    let (mut h, mut d) = boxes();
    select(&mut h, &mut d, &["a"]);
    h.size = Vec2::new(900.0, 420.0);
    h.settle(&mut d);
    let inside = |d: &DrawingDoc, name: &str| H::rect(d, name).max.y <= d.ed.props_rect.expect("the panel").max.y + 1.0;
    assert!(!inside(&d, "action:Remove"), "the window is too high for this test");
    open_style(&mut h, &mut d);
    tab_to(&mut h, &mut d, "action:Remove");
    assert!(inside(&d, "action:Remove"));
}

// spec: DRAW-073
#[test]
fn draw_073_the_empty_board_and_a_shown_drawing_have_no_entry() {
    let (mut h, mut d) = boxes();
    let empty = nothing(&d);
    right_click(&mut h, &mut d, empty);
    assert!(!entries(&d).is_empty() && !entries(&d).contains(&"Style"), "{:?}", entries(&d));
    press(&mut h, &mut d, Key::Escape, NONE);
    d.read_only = Some("shown only".to_string());
    h.settle(&mut d);
    let shape = H::screen(&d, Pos2::new(50.0, 30.0));
    right_click(&mut h, &mut d, shape);
    assert!(!entries(&d).is_empty() && !entries(&d).contains(&"Style"), "{:?}", entries(&d));
    assert!(!d.ed.ui_rects.iter().any(|(k, _)| k.starts_with("stroke:")), "and no panel");
}

// spec: DRAW-073, DRAW-069
#[test]
fn draw_073_the_line_names_the_keys_of_who_has_the_keyboard() {
    let (mut h, mut d) = boxes();
    let style = tr("draw-ring-keys-style");
    let says = |h: &H| h.texts.iter().any(|t| t.contains(&style));
    let line = |d: &DrawingDoc| d.ed.ui_rects.iter().any(|(k, _)| k == "keyline");
    select(&mut h, &mut d, &["a"]);
    assert!(line(&d) && !says(&h), "the canvas has its own");
    open_style(&mut h, &mut d);
    assert!(line(&d) && says(&h));
    press(&mut h, &mut d, Key::Escape, NONE);
    assert!(line(&d) && !says(&h));
    let id = h.ctx.memory(|m| m.focused()).expect("the canvas");
    h.ctx.memory_mut(|m| m.surrender_focus(id));
    h.settle(&mut d);
    assert!(!line(&d) && !says(&h), "nobody has it");
}
