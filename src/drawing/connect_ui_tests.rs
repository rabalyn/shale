//! Connecting by keyboard (DRAW-071), with real key and pointer events. (A child module of `drawing::ui_tests`, which has the
//! harness.)

use super::*;
use crate::draw_editor::commands::Command;
use crate::draw_editor::{Document, Tool, Work};
use crate::drawing::follow::tests::{device, device_with, Built};
use crate::i18n::tr;
use serde_json::{json, Value};

const NONE: Modifiers = Modifiers::NONE;

/// Two devices side by side, each with a port on its left and right, and the canvas clicked so that it has the keyboard.
fn two_devices() -> (H, DrawingDoc, Built, Built) {
    let mut d = DrawingDoc::new(PathBuf::from("connect.excalidraw"), "");
    let a = device(&mut d, (0.0, 0.0), "g1");
    let b = device(&mut d, (400.0, 0.0), "g2");
    let mut h = H::new();
    h.settle(&mut d);
    give_keyboard(&mut h, &mut d);
    (h, d, a, b)
}

fn give_keyboard(h: &mut H, d: &mut DrawingDoc) {
    let empty = H::screen(d, Pos2::new(150.0, 300.0));
    h.click_at(d, empty);
    h.settle(d);
}

fn press(h: &mut H, d: &mut DrawingDoc, key: Key) {
    h.key(d, key, NONE);
    h.settle(d);
}

/// Select `ids` and press `C`.
fn connect(h: &mut H, d: &mut DrawingDoc, ids: &[String]) {
    d.ed.selection = ids.to_vec();
    h.settle(d);
    press(h, d, Key::C);
}

fn open(d: &DrawingDoc) -> bool {
    d.ed.connect_work().is_some()
}

fn rows(d: &DrawingDoc) -> Vec<String> {
    d.ed.ui_rects.iter().filter_map(|r| r.0.strip_prefix("connect-row:").map(str::to_string)).collect()
}

/// What of the drawing a write would change.
fn written(d: &DrawingDoc) -> (u64, String, Option<(bool, bool)>) {
    (d.revision, d.scene.to_json(), d.history())
}

fn arrows(d: &DrawingDoc) -> Vec<&Element> {
    d.scene.live().filter(|e| e.kind == "arrow").collect()
}

/// The one arrow without what is new every time: id, seed, time, and the count of changes, which a drag raises with every step.
fn arrow(d: &DrawingDoc) -> Value {
    let all = arrows(d);
    assert_eq!(all.len(), 1, "one arrow");
    let mut value = serde_json::to_value(all[0]).unwrap();
    let map = value.as_object_mut().unwrap();
    for key in ["id", "seed", "version", "versionNonce", "updated"] {
        map.remove(key);
    }
    value
}

fn bound(value: &Value, end: &str) -> String {
    value[end]["elementId"].as_str().unwrap_or_default().to_string()
}

/// An arrow dragged with the arrow tool from the right port of the first device to the left port of the second.
fn draw_one(h: &mut H, d: &mut DrawingDoc) {
    d.ed.tool = Tool::Arrow;
    let from = H::screen(d, Pos2::new(206.0, 50.0));
    let to = H::screen(d, Pos2::new(394.0, 50.0));
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: NONE };
    h.frame(d, vec![Event::PointerMoved(from)]);
    h.frame(d, vec![button(from, true)]);
    h.frame(d, vec![Event::PointerMoved(to)]);
    h.frame(d, vec![button(to, false)]);
    h.settle(d);
}

// spec: DRAW-071
#[test]
fn draw_071_the_arrow_of_the_lists_is_the_drawn_one_and_one_undo_step() {
    let (mut h, mut d, a, b) = two_devices();
    let before = d.scene.to_json();
    draw_one(&mut h, &mut d);
    let drawn = arrow(&d);
    assert_eq!([bound(&drawn, "startBinding"), bound(&drawn, "endBinding")], [a.ports[1].clone(), b.ports[0].clone()]);
    d.undo();
    assert_eq!(d.scene.to_json(), before);
    give_keyboard(&mut h, &mut d);

    connect(&mut h, &mut d, std::slice::from_ref(&a.ports[1]));
    assert_eq!(rows(&d), ["box, p0 (1 of 2)", "box, p0 (2 of 2)", "box, p1"], "the port it starts at is not offered");
    press(&mut h, &mut d, Key::ArrowDown);
    press(&mut h, &mut d, Key::Enter);
    assert!(!open(&d));
    assert_eq!(arrow(&d), drawn);
    assert_eq!(d.ed.selection, [arrows(&d)[0].id.clone()]);
    d.undo();
    assert_eq!(d.scene.to_json(), before, "one step");
}

// spec: DRAW-071
#[test]
fn draw_071_leaving_a_list_without_a_choice_changes_nothing() {
    let (mut h, mut d, a, _) = two_devices();
    let before = written(&d);
    connect(&mut h, &mut d, &a.all);
    assert_eq!(rows(&d), ["p0", "p1"], "a whole device asks for its port first");
    press(&mut h, &mut d, Key::Enter);
    assert_eq!(d.ed.connect_work(), Some(Work { made: 2, searched: 2 }));
    press(&mut h, &mut d, Key::Escape);
    assert_eq!(rows(&d), ["p0", "p1"], "one list back");
    press(&mut h, &mut d, Key::Escape);
    assert!(!open(&d));
    press(&mut h, &mut d, Key::C);
    assert!(open(&d), "the keyboard is back on the canvas");
    let beside = H::screen(&d, Pos2::new(150.0, 300.0));
    h.click_at(&mut d, beside);
    h.settle(&mut d);
    assert!(!open(&d));
    assert_eq!(written(&d), before);
}

// spec: DRAW-071
#[test]
fn draw_071_on_a_cable_one_end_goes_to_a_new_place_and_the_other_stays() {
    let (mut h, mut d, a, b) = two_devices();
    draw_one(&mut h, &mut d);
    let before = d.scene.to_json();
    let drawn = arrow(&d);
    give_keyboard(&mut h, &mut d);
    let cable = arrows(&d)[0].id.clone();
    connect(&mut h, &mut d, &[cable]);
    assert_eq!(rows(&d), ["Start: box, p1", "End: box, p0"]);
    press(&mut h, &mut d, Key::ArrowDown);
    press(&mut h, &mut d, Key::Enter);
    h.click(&mut d, "connect-row:box, p1");
    h.settle(&mut d);
    assert!(!open(&d));
    let moved = arrow(&d);
    assert_eq!(moved["startBinding"], drawn["startBinding"]);
    assert_eq!(bound(&moved, "startBinding"), a.ports[1]);
    assert_eq!(bound(&moved, "endBinding"), b.ports[1]);
    d.undo();
    assert_eq!(d.scene.to_json(), before, "one step");
}

// spec: DRAW-071
#[test]
fn draw_071_a_shape_without_ports_goes_straight_to_where_it_can_go() {
    let (mut h, mut d, _, _) = two_devices();
    let mut e = d.new_element("rectangle", Pos2::new(0.0, 200.0));
    e.id = "plain".into();
    (e.width, e.height) = (100.0, 60.0);
    d.scene.elements.push(e);
    h.settle(&mut d);
    connect(&mut h, &mut d, &["plain".to_string()]);
    assert_eq!(d.ed.connect_work().map(|w| w.made), Some(1));
    press(&mut h, &mut d, Key::Enter);
    let made = arrow(&d);
    assert_eq!(bound(&made, "startBinding"), "plain");
    assert!(!bound(&made, "endBinding").is_empty());
}

// spec: DRAW-071
#[test]
fn draw_071_where_nothing_can_be_connected_it_says_why_and_writes_nothing() {
    let (mut h, mut d, a, b) = two_devices();
    let before = written(&d);
    let both = [a.all.clone(), b.all.clone()].concat();
    for (ids, why) in [(vec![], "draw-connect-none"), (both, "draw-connect-one")] {
        d.ed.selection = ids;
        assert_eq!(Command::Connect.why_off(&d), Some(tr(why)));
        press(&mut h, &mut d, Key::C);
        assert!(!open(&d), "{why}");
    }
    assert_eq!(written(&d), before);
    let body = d.scene.elements.iter_mut().find(|e| e.id == a.body).unwrap();
    body.extra.insert("locked".into(), json!(true));
    d.ed.selection = vec![a.body.clone()];
    assert_eq!(Command::Connect.why_off(&d), Some(tr("draw-connect-locked")));
    let mut stroke = d.new_element("freedraw", Pos2::new(0.0, 200.0));
    stroke.id = "stroke".into();
    d.scene.elements.push(stroke);
    d.ed.selection = vec!["stroke".into()];
    assert_eq!(Command::Connect.why_off(&d), Some(tr("draw-connect-freehand")));

    let text = r#"{"nodes":[{"id":"n","type":"text","text":"x","x":0,"y":0,"width":200,"height":100}],"edges":[]}"#;
    let mut d = DrawingDoc::new(PathBuf::from("m.canvas"), text);
    let mut h = H::new();
    h.settle(&mut d);
    give_keyboard(&mut h, &mut d);
    d.ed.selection = vec!["n".into()];
    assert!(!Command::Connect.enabled(&d, None));
    press(&mut h, &mut d, Key::C);
    assert!(!open(&d));
}

// spec: DRAW-071
#[test]
fn draw_071_a_change_of_the_drawing_closes_the_list() {
    let (mut h, mut d, a, b) = two_devices();
    connect(&mut h, &mut d, std::slice::from_ref(&a.ports[1]));
    assert!(open(&d));
    d.ed.selection = b.all.clone();
    d.delete_selection();
    h.settle(&mut d);
    assert!(!open(&d));
    press(&mut h, &mut d, Key::Enter);
    assert!(arrows(&d).is_empty());
}

// spec: DRAW-071
#[test]
fn draw_071_the_chosen_goal_is_outlined_and_brought_into_view_and_esc_goes_back() {
    let mut d = DrawingDoc::new(PathBuf::from("far.excalidraw"), "");
    let a = device(&mut d, (0.0, 0.0), "g1");
    device(&mut d, (4000.0, 0.0), "g2");
    let mut h = H::new();
    h.settle(&mut d);
    give_keyboard(&mut h, &mut d);
    let offset = d.ed.camera.offset;
    connect(&mut h, &mut d, std::slice::from_ref(&a.ports[1]));
    let first = d.ed.camera.offset;
    press(&mut h, &mut d, Key::ArrowDown);
    assert_ne!(d.ed.camera.offset, first);
    let mark = H::rect(&d, "connect-mark");
    assert!(H::rect(&d, "canvas").contains_rect(mark), "{mark:?}");
    assert!(mark.max.x < H::rect(&d, "connect-search").min.x, "beside the list");
    press(&mut h, &mut d, Key::Escape);
    assert_eq!(d.ed.camera.offset, offset);
}

// spec: DRAW-071
#[test]
fn draw_071_with_many_ports_the_rows_are_made_once_and_only_those_in_view_laid_out() {
    let middles: Vec<(f32, f32)> = (0..1200).map(|n| (0.0, n as f32 * 14.0)).collect();
    let mut d = DrawingDoc::new(PathBuf::from("many.excalidraw"), "");
    let many = device_with(&mut d, (0.0, 0.0), (200.0, 100.0), "g1", &middles);
    let mut h = H::new();
    h.settle(&mut d);
    // the row of ports is higher than the canvas: the click goes beside it, not to a place of the drawing
    let beside = d.ed.canvas.center() + Vec2::new(250.0, 0.0);
    h.click_at(&mut d, beside);
    h.settle(&mut d);
    connect(&mut h, &mut d, std::slice::from_ref(&many.ports[0]));
    h.settle(&mut d);
    assert_eq!(d.ed.connect_work(), Some(Work { made: 1, searched: 1 }));
    assert!((1..40).contains(&rows(&d).len()), "{}", rows(&d).len());
    h.type_text(&mut d, "p1199");
    h.settle(&mut d);
    assert_eq!(d.ed.connect_work(), Some(Work { made: 1, searched: 2 }));
    assert_eq!(rows(&d), ["box, p1199"]);
}

// spec: DRAW-071
#[test]
fn draw_071_ports_that_touch_get_a_short_arrow_at_the_smallest_zoom() {
    for apart in [5.0, 0.0] {
        let mut d = DrawingDoc::new(PathBuf::from("near.excalidraw"), "");
        let a = device(&mut d, (0.0, 0.0), "g1");
        let b = device(&mut d, (200.0 + apart, 0.0), "g2");
        let mut h = H::new();
        h.settle(&mut d);
        give_keyboard(&mut h, &mut d);
        d.ed.camera.zoom = 0.1;
        connect(&mut h, &mut d, std::slice::from_ref(&a.ports[1]));
        h.click(&mut d, "connect-row:box, p0 (2 of 2)");
        h.settle(&mut d);
        let made = arrows(&d)[0];
        assert_eq!(made.points.len(), 2);
        assert!(made.points.iter().flatten().chain([&made.x, &made.y, &made.width, &made.height]).all(|n| n.is_finite()));
        // from the outer edge of one dot to that of the other: the dots, 12 wide, lie half outside their devices
        let between = f64::from((12.0 - apart).abs());
        assert!((made.width - between).abs() < 1.0 && made.height.abs() < 1.0, "{apart}: {} x {}", made.width, made.height);
        let made = arrow(&d);
        assert_eq!([bound(&made, "startBinding"), bound(&made, "endBinding")], [a.ports[1].clone(), b.ports[0].clone()]);
    }
}

// spec: DRAW-071
#[test]
fn draw_071_an_end_that_goes_to_where_it_is_changes_nothing() {
    let (mut h, mut d, _, _) = two_devices();
    draw_one(&mut h, &mut d);
    give_keyboard(&mut h, &mut d);
    let before = written(&d);
    let cable = arrows(&d)[0].id.clone();
    connect(&mut h, &mut d, &[cable]);
    press(&mut h, &mut d, Key::ArrowDown);
    press(&mut h, &mut d, Key::Enter);
    h.click(&mut d, "connect-row:box, p0 (2 of 2)");
    h.settle(&mut d);
    assert!(!open(&d));
    assert_eq!(written(&d), before);
}

// spec: DRAW-071
#[test]
fn draw_071_the_line_names_c_where_something_can_be_connected() {
    let (mut h, mut d, a, b) = two_devices();
    let named = |h: &H| h.texts.iter().any(|t| t.contains("C: connect"));
    assert!(!named(&h), "nothing is chosen");
    press(&mut h, &mut d, Key::ArrowRight);
    assert!(named(&h), "the ring stands on a device: {:?}", h.texts);
    d.ed.selection = a.all.clone();
    h.settle(&mut d);
    assert!(named(&h));
    d.ed.selection = [a.all.clone(), b.all.clone()].concat();
    h.settle(&mut d);
    assert!(!named(&h), "several things");
}
