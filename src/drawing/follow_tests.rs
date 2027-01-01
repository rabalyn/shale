//! Bound ends follow their shapes (DRAW-003) and snap to the ports of devices (DRAW-037). (A child module of `drawing::follow`.)

use super::super::board::write_label as write;
use super::super::*;
use crate::draw_editor::Document;
use crate::shapes::label::{DeviceLabel, Label, PortLabel, SlotLabel, TextLabel};
use crate::shapes::{Cables, Dir};

const PLUGIN_EMPTY: &str = include_str!("../testdata/shapes/before.excalidraw.md");
const FILES: [(&str, &str); 2] = [("a.excalidraw", ""), ("a.excalidraw.md", PLUGIN_EMPTY)];

pub(crate) fn open(name: &str, text: &str) -> DrawingDoc {
    let d = DrawingDoc::new(PathBuf::from(name), text);
    assert_eq!(d.error, None);
    d
}

/// What was saved, read again and looked at once, as the first paint does.
fn reread(d: &DrawingDoc, name: &str) -> DrawingDoc {
    let mut again = open(name, &d.file_text().unwrap());
    assert!(!again.update_bindings(), "{name}: looking moves nothing");
    again
}

pub(crate) fn add(d: &mut DrawingDoc, kind: &str, at: (f32, f32), size: (f32, f32)) -> String {
    let mut e = d.new_element(kind, Pos2::new(at.0, at.1));
    e.width = size.0 as f64;
    e.height = size.1 as f64;
    // not the drawing's random ids: a document read again within the same millisecond would give the same ones once more
    e.id = format!("made-{}", d.scene.elements.len());
    let id = e.id.clone();
    d.scene.elements.push(e);
    id
}

pub(crate) fn element<'a>(d: &'a DrawingDoc, id: &str) -> &'a Element {
    d.scene.elements.iter().find(|e| e.id == id).unwrap()
}

fn element_mut<'a>(d: &'a mut DrawingDoc, id: &str) -> &'a mut Element {
    d.scene.elements.iter_mut().find(|e| e.id == id).unwrap()
}

pub(crate) fn as_value(d: &DrawingDoc, id: &str) -> Value {
    serde_json::to_value(element(d, id)).unwrap()
}

pub(crate) fn ends(d: &DrawingDoc, id: &str) -> (Pos2, Pos2) {
    let e = element(d, id);
    let at = |p: &[f64; 2]| Pos2::new((e.x + p[0]) as f32, (e.y + p[1]) as f32);
    (at(e.points.first().unwrap()), at(e.points.last().unwrap()))
}

pub(crate) fn arrow(d: &mut DrawingDoc, points: &[(f32, f32)], start: Value, end: Value) -> String {
    let mut a = d.new_element("arrow", Pos2::ZERO);
    let abs: Vec<Pos2> = points.iter().map(|p| Pos2::new(p.0, p.1)).collect();
    set_abs_points(&mut a, &abs);
    a.extra.insert("startBinding".into(), start);
    a.extra.insert("endBinding".into(), end);
    a.id = format!("made-{}", d.scene.elements.len());
    let id = a.id.clone();
    d.scene.elements.push(a);
    id
}

/// A binding to `id` in one of the three forms, with keys no program knows.
pub(crate) fn binding(form: usize, id: &str, fixed: [f32; 2]) -> Value {
    match form {
        0 => json!({"elementId": id, "focus": 0.1, "gap": 6, "fixedPoint": fixed, "later": [1]}),
        1 => json!({"elementId": id, "mode": "orbit", "fixedPoint": fixed}),
        _ => json!({"elementId": id, "focus": 0, "gap": null}),
    }
}

/// The boxes A (0,0) and B (300,0), both 100 by 60, and an arrow between them whose ends stand 6 outside.
fn two_boxes(name: &str, text: &str, form: usize) -> (DrawingDoc, [String; 3]) {
    let mut d = open(name, text);
    let a = add(&mut d, "rectangle", (0.0, 0.0), (100.0, 60.0));
    let b = add(&mut d, "rectangle", (300.0, 0.0), (100.0, 60.0));
    let line = arrow(&mut d, &[(106.0, 30.0), (294.0, 30.0)], binding(form, &a, [1.0, 0.5]), binding(form, &b, [0.0, 0.5]));
    (reread(&d, name), [a, b, line])
}

fn move_shape(d: &mut DrawingDoc, ids: &[String], by: Vec2) {
    d.ed.selection = ids.to_vec();
    d.begin_step();
    d.move_by(by);
    d.finish_change();
}

// spec: DRAW-003
#[test]
fn draw_003_a_drawing_that_is_only_opened_or_edited_elsewhere_keeps_its_arrows() {
    for (name, text) in FILES {
        let mut d = open(name, text);
        let a = add(&mut d, "rectangle", (0.0, 0.0), (100.0, 60.0));
        let b = add(&mut d, "rectangle", (300.0, 0.0), (100.0, 60.0));
        let picture = add(&mut d, "image", (0.0, 300.0), (100.0, 60.0));
        let other = add(&mut d, "rectangle", (600.0, 600.0), (10.0, 10.0));
        let mut lines: Vec<String> = (0..3).map(|f| arrow(&mut d, &[(106.0, 30.0), (294.0, 31.0)], binding(f, &a, [1.0, 0.5]), binding(f, &b, [0.0, 0.5001]))).collect();
        lines.push(arrow(&mut d, &[(50.0, 306.0), (200.0, 200.0)], binding(0, &picture, [0.5, 1.0]), binding(2, "gone", [0.0, 0.0])));
        let saved = d.file_text().unwrap();
        let mut d = reread(&d, name);
        assert_eq!(d.file_text().unwrap(), saved, "{name}");
        let before: Vec<Value> = lines.iter().map(|l| as_value(&d, l)).collect();
        move_shape(&mut d, std::slice::from_ref(&other), Vec2::new(5.0, 5.0));
        assert!(!d.update_bindings(), "{name}");
        assert_eq!(lines.iter().map(|l| as_value(&d, l)).collect::<Vec<_>>(), before, "{name}");
    }
}

// spec: DRAW-003
#[test]
fn draw_003_every_form_of_binding_follows_a_moved_shape_and_undo_brings_it_back() {
    for (name, text) in FILES {
        for form in 0..3 {
            let (mut d, [_, b, line]) = two_boxes(name, text, form);
            let before = as_value(&d, &line);
            move_shape(&mut d, std::slice::from_ref(&b), Vec2::new(0.0, 100.0));
            assert_eq!(ends(&d, &line), (Pos2::new(106.0, 30.0), Pos2::new(294.0, 130.0)), "{name} form {form}");
            assert_eq!(element(&d, &line).extra["endBinding"], before["endBinding"], "{name} form {form}: the binding is not rewritten");
            let moved = ends(&d, &line);
            assert_eq!(ends(&reread(&d, name), &line), moved, "{name} form {form}");
            d.undo();
            assert!(!d.update_bindings());
            assert_eq!(as_value(&d, &line), before, "{name} form {form}: one undo step");
            d.redo();
            assert!(!d.update_bindings());
            assert_eq!(ends(&d, &line), moved, "{name} form {form}");
        }
    }
}

// spec: DRAW-003
#[test]
fn draw_003_every_form_of_binding_follows_a_resized_shape() {
    for (name, text) in FILES {
        for form in 0..3 {
            let (mut d, [_, b, line]) = two_boxes(name, text, form);
            let before = as_value(&d, &line);
            d.ed.selection = vec![b.clone()];
            assert!(d.hold(std::slice::from_ref(&b)));
            d.begin_step();
            d.resize(&b, Pos2::new(300.0, 0.0), Pos2::new(500.0, 120.0));
            // the frames of a gesture: each places the end from where it stood before it
            d.update_bindings();
            d.resize(&b, Pos2::new(300.0, 0.0), Pos2::new(500.0, 120.0));
            d.finish_change();
            assert_eq!(ends(&d, &line), (Pos2::new(106.0, 30.0), Pos2::new(294.0, 60.0)), "{name} form {form}");
            d.undo();
            assert_eq!(as_value(&d, &line), before, "{name} form {form}");
        }
    }
}

// spec: DRAW-003, DRAW-004
#[test]
fn draw_003_arranged_shapes_take_their_arrows_along() {
    for (name, text) in FILES {
        for form in 0..3 {
            let (mut d, [a, b, both]) = two_boxes(name, text, form);
            let one = arrow(&mut d, &[(200.0, 30.0), (294.0, 30.0)], Value::Null, binding(form, &b, [0.0, 0.5]));
            d.update_bindings();
            let before = [as_value(&d, &both), as_value(&d, &one)];
            d.spread_shapes(1.5);
            let (ra, rb) = (element(&d, &a).bounds(), element(&d, &b).bounds());
            assert_ne!(rb.min, Pos2::new(300.0, 0.0), "the shapes moved");
            assert!((ends(&d, &one).1 - (rb.min + Vec2::new(-6.0, 30.0))).length() < 0.01, "{name} form {form}");
            // an arrow with both ends is routed anew, as ever; keys Shale does not set stay
            assert!((ends(&d, &both).0 - Pos2::new(ra.max.x, ra.center().y)).length() < 0.01, "{name} form {form}");
            assert_eq!(element(&d, &both).extra["startBinding"].get("mode"), before[0]["startBinding"].get("mode"));
            assert_eq!(ends(&reread(&d, name), &one), ends(&d, &one), "{name} form {form}");
            d.undo();
            assert_eq!([as_value(&d, &both), as_value(&d, &one)], before, "{name} form {form}");
        }
    }
}

// spec: DRAW-003
#[test]
fn draw_003_a_deleted_shape_lets_go_of_its_arrows() {
    let (mut d, [a, _, line]) = two_boxes("a.excalidraw", "", 2);
    d.ed.selection = vec![a];
    d.delete_selection();
    assert!(d.update_bindings());
    assert_eq!(element(&d, &line).extra["startBinding"], Value::Null);
    assert_eq!(ends(&d, &line).0, Pos2::new(106.0, 30.0));
}

// spec: DRAW-003
#[test]
fn draw_003_hostile_bindings_never_panic_and_move_nothing_else() {
    let mut d = open("a.excalidraw", "");
    let a = add(&mut d, "rectangle", (0.0, 0.0), (100.0, 60.0));
    let flat = add(&mut d, "rectangle", (300.0, 0.0), (0.0, 0.0));
    let hostile = [json!("x"), json!(5), json!({"elementId": 5}), json!({"elementId": a, "fixedPoint": ["q", 1]}), json!({"elementId": a, "fixedPoint": [1e308, -1e308]}), json!({"elementId": flat, "gap": 1e308})];
    let lines: Vec<String> = hostile.iter().map(|h| arrow(&mut d, &[(50.0, 30.0), (300.0, 0.0)], h.clone(), h.clone())).collect();
    let own = arrow(&mut d, &[(0.0, 100.0), (50.0, 100.0)], Value::Null, Value::Null);
    element_mut(&mut d, &own).extra.insert("startBinding".into(), json!({"elementId": own, "fixedPoint": [1, 1]}));
    let others = |d: &DrawingDoc| [as_value(d, &flat), as_value(d, &own)];
    let mut d = reread(&d, "a.excalidraw");
    let untouched = others(&d);
    let finite = |d: &DrawingDoc| lines.iter().all(|l| element(d, l).points.iter().all(|p| p.iter().all(|v| v.is_finite())) && element(d, l).x.is_finite() && element(d, l).y.is_finite());
    move_shape(&mut d, std::slice::from_ref(&a), Vec2::new(40.0, 40.0));
    assert!(finite(&d));
    // a shape thrown beyond what a screen number holds
    d.begin_step();
    element_mut(&mut d, &a).x = 1e300;
    d.update_bindings();
    assert!(finite(&d));
    assert_eq!(others(&d), untouched);
}

// ---------------------------------------------------------------- devices (DRAW-037)

pub(crate) struct Built {
    pub(crate) body: String,
    pub(crate) text: String,
    pub(crate) ports: Vec<String>,
    pub(crate) all: Vec<String>,
}

pub(crate) fn label(d: &mut DrawingDoc, id: &str, group: &str, label: Label) {
    let e = element_mut(d, id);
    e.extra.insert("groupIds".into(), json!([group]));
    assert!(write(e, &label));
}

fn port_label(n: usize, slot: Option<&str>) -> Label {
    Label::Port(PortLabel { port: format!("p{n}"), label: None, kinds: vec!["hdmi".into()], dir: Dir::Both, cables: Cables::One, protocol: None, slot: slot.map(String::from), object: None })
}

/// A device with a body of `size` at `at`, its name and a port 12 across with its middle at each of `middles` (from `at`).
pub(crate) fn device_with(d: &mut DrawingDoc, at: (f32, f32), size: (f32, f32), group: &str, middles: &[(f32, f32)]) -> Built {
    let body = add(d, "rectangle", at, size);
    label(d, &body, group, Label::Device(DeviceLabel { device: "demo/box".into(), article: None, set: "1".into(), origin: None, maker: None, maker_url: None, details: None, object: None }));
    let text = add(d, "text", (at.0 + 60.0, at.1 + 10.0), (80.0, 20.0));
    label(d, &text, group, Label::Text(TextLabel::Name));
    let ports: Vec<String> = middles.iter().map(|m| add(d, "ellipse", (at.0 + m.0 - 6.0, at.1 + m.1 - 6.0), (12.0, 12.0))).collect();
    for (n, p) in ports.iter().enumerate() {
        label(d, p, group, port_label(n, None));
    }
    let all = [vec![body.clone(), text.clone()], ports.clone()].concat();
    Built { body, text, ports, all }
}

/// A device 200 by 100 with a port in the middle of its left and right side.
pub(crate) fn device(d: &mut DrawingDoc, at: (f32, f32), group: &str) -> Built {
    device_with(d, at, (200.0, 100.0), group, &[(0.0, 50.0), (200.0, 50.0)])
}

fn found(d: &DrawingDoc, x: f32, y: f32) -> Option<(String, [f32; 2], Pos2)> {
    d.find_snap(Pos2::new(x, y), None)
}

fn found_id(d: &DrawingDoc, x: f32, y: f32) -> Option<String> {
    found(d, x, y).map(|s| s.0)
}

// spec: DRAW-037
#[test]
fn draw_037_a_port_is_taken_before_the_body_it_is_on() {
    let mut d = open("a.excalidraw", "");
    let dev = device(&mut d, (0.0, 0.0), "g1");
    assert_eq!(found(&d, 15.0, 55.0), Some((dev.ports[0].clone(), [0.0, 0.5], Pos2::new(-6.0, 50.0))));
    assert_eq!(found(&d, 190.0, 50.0), Some((dev.ports[1].clone(), [1.0, 0.5], Pos2::new(206.0, 50.0))));
    assert_eq!(found_id(&d, 100.0, 95.0), Some(dev.body.clone()), "away from the ports the body, as ever");
    assert_eq!(d.find_snap(Pos2::new(3.0, 50.0), Some(&dev.ports[0])), None, "not the body under the port the other end is on");
    assert_eq!(d.anchors(&dev.ports[0]), [Pos2::new(-6.0, 50.0)]);
}

// spec: DRAW-037
#[test]
fn draw_037_every_port_of_a_tall_or_wide_device_takes_its_line_from_its_own_side() {
    let mut d = open("a.excalidraw", "");
    let sides = [(0.0, 20.0), (0.0, 200.0), (0.0, 386.0), (100.0, 20.0), (100.0, 200.0), (100.0, 386.0)];
    let tall = device_with(&mut d, (0.0, 0.0), (100.0, 400.0), "g1", &sides);
    let ends = [(20.0, 0.0), (300.0, 0.0), (586.0, 0.0), (20.0, 60.0), (300.0, 60.0), (586.0, 60.0)];
    let wide = device_with(&mut d, (600.0, 0.0), (600.0, 60.0), "g2", &ends);
    for (n, id) in tall.ports.iter().enumerate() {
        let want = if n < 3 { [0.0, 0.5] } else { [1.0, 0.5] };
        assert_eq!(d.port_end(element(&d, id)).map(|p| p.0), Some(want), "tall {n}");
    }
    for (n, id) in wide.ports.iter().enumerate() {
        let want = if n < 3 { [0.5, 0.0] } else { [0.5, 1.0] };
        assert_eq!(d.port_end(element(&d, id)).map(|p| p.0), Some(want), "wide {n}");
    }
}

// spec: DRAW-037
#[test]
fn draw_037_a_device_added_after_a_question_is_found_at_once() {
    let mut d = open("a.excalidraw", "");
    d.begin_step();
    assert_eq!(found(&d, 0.0, 50.0), None);
    let dev = device(&mut d, (0.0, 0.0), "g1");
    d.changed();
    assert_eq!(found_id(&d, 0.0, 50.0), Some(dev.ports[0].clone()));
}

// spec: DRAW-037, DRAW-003
#[test]
fn draw_037_a_cable_that_would_run_through_its_device_keeps_its_port_end() {
    let mut d = open("a.excalidraw", "");
    let dev = device(&mut d, (0.0, 0.0), "g1");
    let other = add(&mut d, "rectangle", (400.0, 20.0), (100.0, 60.0));
    let cable = arrow(&mut d, &[(206.0, 50.0), (400.0, 50.0)], binding(0, &dev.ports[1], [1.0, 0.5]), binding(0, &other, [0.0, 0.5]));
    d.update_bindings();
    move_shape(&mut d, std::slice::from_ref(&other), Vec2::new(-700.0, 0.0));
    assert_eq!(element(&d, &cable).extra["startBinding"]["fixedPoint"], json!([1.0, 0.5]));
    assert_eq!(ends(&d, &cable), (Pos2::new(206.0, 50.0), Pos2::new(-200.0, 50.0)), "only the box's end is anchored anew");
}

// spec: DRAW-037
#[test]
fn draw_037_the_text_of_a_device_is_no_target_a_text_of_nobody_is() {
    let mut d = open("a.excalidraw", "");
    let dev = device(&mut d, (0.0, 0.0), "g1");
    assert_eq!(found_id(&d, 100.0, 20.0), Some(dev.body.clone()));
    let free = add(&mut d, "text", (60.0, 200.0), (80.0, 20.0));
    assert_eq!(found_id(&d, 100.0, 210.0), Some(free));
    // ungrouped, the label of the text belongs to no device
    element_mut(&mut d, &dev.text).extra.remove("groupIds");
    d.begin_step();
    assert_eq!(found_id(&d, 100.0, 20.0), Some(dev.text));
}

// spec: DRAW-037
#[test]
fn draw_037_two_equal_boards_offer_their_own_ports_and_no_cell() {
    let mut d = open("a.excalidraw", "");
    let dev = device(&mut d, (0.0, 0.0), "g1");
    let mut boards = Vec::new();
    for (slot, y) in [("in1", 120.0), ("in2", 180.0)] {
        element_mut(&mut d, &dev.body).height = 240.0;
        let cell = add(&mut d, "rectangle", (20.0, y), (160.0, 40.0));
        label(&mut d, &cell, "g1", Label::Slot(SlotLabel { slot: slot.into(), takes: "xtp".into(), board: None }));
        let port = add(&mut d, "ellipse", (40.0, y + 14.0), (12.0, 12.0));
        label(&mut d, &port, "g1", port_label(0, Some(slot)));
        boards.push(port);
    }
    assert_eq!(found_id(&d, 46.0, 140.0), Some(boards[0].clone()));
    assert_eq!(found_id(&d, 46.0, 200.0), Some(boards[1].clone()));
    assert_eq!(found_id(&d, 120.0, 140.0), Some(dev.body), "the middle of a cell is the body");
}

// spec: DRAW-037
#[test]
fn draw_037_copies_of_a_device_and_small_or_turned_ones_have_their_own_ports() {
    let mut d = open("a.excalidraw", "");
    let first = device(&mut d, (0.0, 0.0), "g1");
    let second = device(&mut d, (260.0, 0.0), "g2");
    assert_eq!(found_id(&d, 215.0, 50.0), Some(first.ports[1].clone()));
    assert_eq!(found_id(&d, 245.0, 50.0), Some(second.ports[0].clone()));
    // turned a quarter by another program: the ports stand above and below
    let turned = device(&mut d, (0.0, 500.0), "g3");
    for (id, y) in turned.ports.iter().zip([444.0, 644.0]) {
        let p = element_mut(&mut d, id);
        (p.x, p.y) = (94.0, y);
    }
    d.begin_step();
    assert_eq!(found(&d, 100.0, 460.0), Some((turned.ports[0].clone(), [0.5, 0.0], Pos2::new(100.0, 444.0))));
    // a tiny one
    let tiny = device(&mut d, (1000.0, 0.0), "g4");
    element_mut(&mut d, &tiny.body).width = 8.0;
    element_mut(&mut d, &tiny.body).height = 4.0;
    for (id, x) in tiny.ports.iter().zip([999.0, 1007.0]) {
        let p = element_mut(&mut d, id);
        (p.x, p.y, p.width, p.height) = (x, 1.0, 2.0, 2.0);
    }
    d.begin_step();
    assert_eq!(found_id(&d, 1001.0, 2.0), Some(tiny.ports[0].clone()));
    assert_eq!(found_id(&d, 1007.0, 2.0), Some(tiny.ports[1].clone()));
}

// spec: DRAW-037
#[test]
fn draw_037_a_drawing_without_devices_snaps_as_before() {
    use crate::diagram_canvas::{snap, SnapShape};
    let d = open("a.excalidraw", SAMPLE_SCENE);
    for x in 0..80 {
        for y in 0..30 {
            let p = Pos2::new(x as f32 * 10.0, y as f32 * 10.0);
            let shapes = d.scene.live().filter(|e| is_bindable(e)).map(|e| SnapShape { id: &e.id, kind: &e.kind, rect: e.bounds(), hit: hit(e, p, 0.0) });
            assert_eq!(d.find_snap(p, None), snap(shapes, p, d.ed.camera.zoom).map(|s| (s.id, s.ratio, s.point)), "{p:?}");
        }
    }
}

// spec: DRAW-037
#[test]
fn draw_037_the_devices_are_read_once_per_change_not_per_question() {
    let mut d = open("a.excalidraw", "");
    let dev = device(&mut d, (0.0, 0.0), "g1");
    for x in 0..100 {
        found(&d, x as f32, 50.0);
    }
    assert_eq!(d.reads.get(), 1);
    move_shape(&mut d, &dev.all, Vec2::new(0.0, 100.0));
    for x in 0..100 {
        found(&d, x as f32, 150.0);
    }
    assert_eq!(d.reads.get(), 2);
    // a dragged end changes on every frame: the devices are not read again
    let line = arrow(&mut d, &[(500.0, 500.0), (600.0, 500.0)], Value::Null, Value::Null);
    for x in 0..20 {
        d.move_end(&line, false, Pos2::new(600.0 + x as f32, 500.0));
        found(&d, x as f32, 150.0);
    }
    assert_eq!(d.reads.get(), 2);
    assert_eq!(found_id(&d, 0.0, 150.0), Some(dev.ports[0].clone()));
}

// spec: DRAW-003, DRAW-037
#[test]
fn draw_037_the_custom_data_of_a_cable_stays_value_for_value() {
    let custom = json!({"shale": {"later": {"nested": [1, {"deep": null}]}, "n": 1.5}, "other-tool": {"a": "b", "list": [true]}});
    for (name, text) in FILES {
        let mut d = open(name, text);
        let first = device(&mut d, (0.0, 0.0), "g1");
        let second = device(&mut d, (400.0, 0.0), "g2");
        let cable = arrow(&mut d, &[(206.0, 50.0), (300.0, 80.0), (394.0, 50.0)], binding(0, &first.ports[1], [1.0, 0.5]), binding(1, &second.ports[0], [0.0, 0.5]));
        element_mut(&mut d, &cable).extra.insert("customData".into(), custom.clone());
        let mut d = reread(&d, name);
        let same = |d: &DrawingDoc, id: &str, step: &str| assert_eq!(element(d, id).extra.get("customData"), Some(&custom), "{name}: {step}");
        same(&d, &cable, "read");
        // a plugin file gives its texts new ids when it is written, so the whole device is taken from what was read (DRAW-055)
        let whole: Vec<String> = d.scene.live().filter(|e| e.extra.get("groupIds") == Some(&json!(["g2"]))).map(|e| e.id.clone()).collect();
        assert_eq!(whole.len(), second.all.len(), "{name}");
        // the end goes to another port
        d.begin_step();
        let target = d.find_snap(Pos2::new(600.0, 50.0), None).unwrap();
        d.move_end(&cable, false, target.2);
        d.attach_end(&cable, false, Some((target.0.clone(), target.1)));
        assert_eq!(element(&d, &cable).extra["endBinding"]["elementId"], json!(second.ports[1]));
        same(&d, &cable, "rebound");
        move_shape(&mut d, &whole, Vec2::new(0.0, 100.0));
        assert_eq!(ends(&d, &cable).1, Pos2::new(606.0, 150.0), "{name}: the cable follows its port");
        same(&d, &cable, "device moved");
        d.ed.selection = whole.clone();
        assert!(d.hold(&whole), "{name}");
        d.begin_step();
        d.scale(Pos2::new(394.0, 100.0), 1.5, 1.5);
        d.finish_change();
        same(&d, &cable, "device resized");
        // Shale has no handle for a bend: the point is moved as another tool would
        d.begin_step();
        element_mut(&mut d, &cable).points[1][1] += 20.0;
        d.update_bindings();
        same(&d, &cable, "bend");
        d.ed.selection.clear();
        d.auto_arrange();
        d.spread_shapes(1.25);
        same(&d, &cable, "arranged");
        d.ed.selection = vec![cable.clone()];
        d.duplicate_selection();
        let copy = d.ed.selection[0].clone();
        assert_ne!(copy, cable);
        same(&d, &copy, "copy");
        d.undo();
        same(&d, &cable, "undo");
        d.redo();
        same(&d, &copy, "redo");
        let again = reread(&d, name);
        same(&again, &cable, "saved");
        same(&again, &copy, "saved");
    }
}
