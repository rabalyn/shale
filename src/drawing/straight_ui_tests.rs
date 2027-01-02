//! Shift+drag and "Straighten connection" (DRAW-059) with real pointer events: where the shape ends up, counted by hand.
//! (A child module of `drawing::ui_tests`, which has the harness.)

use super::*;
use crate::diagram_canvas::{Cable, HAND_REACH};
use crate::draw_editor::commands::Command;
use crate::draw_editor::Document as _;
use crate::drawing::follow::tests::{add, arrow, binding, device, open, Built};
use crate::i18n::tr;

const COMMON: &str = r##""strokeColor":"#1e1e1e","backgroundColor":"#a5d8ff","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":0,"opacity":100,"seed":1,"version":1,"versionNonce":1,"isDeleted":false,"angle":0"##;

/// A box of 100 by 60.
fn boxed(id: &str, x: f32, y: f32) -> String {
    format!(r##"{{"id":"{id}","type":"rectangle","x":{x},"y":{y},"width":100,"height":60,{COMMON}}}"##)
}

/// An arrow from a place on a box to a place on another: each the box's id and corner, and the share of its width and height.
fn arrow_el(id: &str, from: (&str, (f32, f32), [f32; 2]), to: (&str, (f32, f32), [f32; 2]), more: &str) -> String {
    let at = |(_, (x, y), [fx, fy]): (&str, (f32, f32), [f32; 2])| (x + 100.0 * fx, y + 60.0 * fy);
    let binding = |(shape, _, [fx, fy]): (&str, (f32, f32), [f32; 2])| format!(r##"{{"elementId":"{shape}","fixedPoint":[{fx},{fy}],"focus":0,"gap":1}}"##);
    let ((x, y), (tx, ty)) = (at(from), at(to));
    let (dx, dy) = (tx - x, ty - y);
    format!(r##"{{"id":"{id}","type":"arrow","x":{x},"y":{y},"width":{},"height":{},"points":[[0,0],[{dx},{dy}]],"startBinding":{},"endBinding":{},{more}{COMMON}}}"##, dx.abs(), dy.abs(), binding(from), binding(to))
}

fn drawing(elements: &[String]) -> (H, DrawingDoc) {
    let scene = format!(r##"{{"type":"excalidraw","version":2,"source":"shale","elements":[{}],"appState":{{"viewBackgroundColor":"#ffffff"}},"files":{{}}}}"##, elements.join(","));
    let mut h = H::new();
    let mut d = DrawingDoc::new(PathBuf::from("ui.excalidraw"), &scene);
    h.settle(&mut d);
    (h, d)
}

const RIGHT: [f32; 2] = [1.0, 0.5];
const LEFT: [f32; 2] = [0.0, 0.5];
const DOWN: [f32; 2] = [0.5, 1.0];
const UP: [f32; 2] = [0.5, 0.0];

/// The box `a` with a cable to `p` on its right, straight when `a` is 10 lower, and one to `q` below it, straight when `a` is 40
/// further right.
fn two_cables() -> (H, DrawingDoc) {
    two_cables_to((40.0, 400.0))
}

fn two_cables_to(q: (f32, f32)) -> (H, DrawingDoc) {
    let (a, p) = ((0.0, 0.0), (400.0, 10.0));
    drawing(&[boxed("a", a.0, a.1), boxed("p", p.0, p.1), boxed("q", q.0, q.1), arrow_el("c1", ("a", a, RIGHT), ("p", p, LEFT), ""), arrow_el("c2", ("a", a, DOWN), ("q", q, UP), "")])
}

fn place(d: &DrawingDoc, id: &str) -> (f64, f64) {
    let e = el(d, id);
    ((e.x * 10.0).round() / 10.0, (e.y * 10.0).round() / 10.0)
}

fn assert_at(d: &DrawingDoc, id: &str, x: f64, y: f64) {
    let (ax, ay) = place(d, id);
    assert!((ax - x).abs() < 0.6 && (ay - y).abs() < 0.6, "{id} is at {ax} {ay}, not {x} {y}");
}

/// The screen point of a world point.
fn sp(d: &DrawingDoc, x: f32, y: f32) -> Pos2 {
    H::screen(d, Pos2::new(x, y))
}

const INSIDE: (f32, f32) = (20.0, 30.0);

/// Press inside `a`, then move in steps to where its box would be at `to` with a free move, keys as `h.mods` says.
fn press_and_move(h: &mut H, d: &mut DrawingDoc, to: (f32, f32)) -> (Pos2, Pos2) {
    let from = sp(d, INSIDE.0, INSIDE.1);
    let end = from + Vec2::new(to.0, to.1) * d.ed.camera.zoom;
    h.frame(d, vec![Event::PointerMoved(from)]);
    h.frame(d, vec![H::button(from, PointerButton::Primary, true, h.mods)]);
    for k in 1..=6 {
        h.frame(d, vec![Event::PointerMoved(from + (end - from) * (k as f32 / 6.0))]);
    }
    (from, end)
}

fn let_go(h: &mut H, d: &mut DrawingDoc, at: Pos2) {
    h.frame(d, vec![H::button(at, PointerButton::Primary, false, h.mods)]);
    h.settle(d);
}

fn shift_drag(h: &mut H, d: &mut DrawingDoc, to: (f32, f32)) {
    h.mods = Modifiers::SHIFT;
    let (_, end) = press_and_move(h, d, to);
    let_go(h, d, end);
    h.mods = Modifiers::NONE;
}

fn level(d: &DrawingDoc, id: &str) -> bool {
    let p = &el(d, id).points;
    (p[1][1] - p[0][1]).abs() < 0.1
}

fn upright(d: &DrawingDoc, id: &str) -> bool {
    let p = &el(d, id).points;
    (p[1][0] - p[0][0]).abs() < 0.1
}

// spec: DRAW-059
#[test]
fn draw_059_shift_drag_puts_both_cables_straight_and_one_undo_brings_the_same_file() {
    let (mut h, mut d) = two_cables();
    d.ed.selection.clear();
    let before = d.file_text().unwrap();
    shift_drag(&mut h, &mut d, (38.0, 8.0));
    assert_at(&d, "a", 40.0, 10.0);
    assert!(level(&d, "c1") && upright(&d, "c2"));
    assert_eq!(d.ed.selection, ["a"]);
    let text = d.file_text().unwrap();
    assert!(!text.contains("lock") && !text.contains("straight"), "nothing of the lock is in the file");
    d.undo();
    assert_eq!(d.file_text().unwrap(), before);
    assert!(!d.history().unwrap().0, "it was one step");
}

// spec: DRAW-059
#[test]
fn draw_059_a_hard_pull_takes_the_shape_off_the_first_line() {
    let (mut h, mut d) = two_cables();
    d.ed.selection.clear();
    shift_drag(&mut h, &mut d, (38.0, 60.0));
    assert_at(&d, "a", 40.0, 60.0);
    assert!(upright(&d, "c2") && !level(&d, "c1"));
}

// spec: DRAW-059
#[test]
fn draw_059_shift_takes_effect_when_it_is_pressed_and_when_it_is_let_go() {
    let (mut h, mut d) = two_cables();
    d.ed.selection = vec!["a".into()];
    let (_, end) = press_and_move(&mut h, &mut d, (38.0, 8.0));
    assert_at(&d, "a", 38.0, 8.0);
    h.mods = Modifiers::SHIFT;
    h.frame(&mut d, vec![Event::PointerMoved(end)]);
    assert_at(&d, "a", 40.0, 10.0);
    h.frame(&mut d, vec![Event::PointerMoved(end)]);
    assert_at(&d, "a", 40.0, 10.0);
    h.mods = Modifiers::NONE;
    h.frame(&mut d, vec![Event::PointerMoved(end)]);
    assert_at(&d, "a", 38.0, 8.0);
    let_go(&mut h, &mut d, end);
    assert_at(&d, "a", 38.0, 8.0);
}

// spec: DRAW-059
#[test]
fn draw_059_shift_drag_takes_one_shape_ctrl_drag_all_and_shift_click_adds() {
    let (mut h, mut d) = two_cables();
    d.ed.selection = vec!["p".into()];
    h.mods = Modifiers::COMMAND;
    let (_, end) = press_and_move(&mut h, &mut d, (38.0, 8.0));
    let_go(&mut h, &mut d, end);
    assert_at(&d, "a", 38.0, 8.0);
    assert_at(&d, "p", 438.0, 18.0);
    let (mut h, mut d) = two_cables();
    d.ed.selection = vec!["p".into()];
    shift_drag(&mut h, &mut d, (38.0, 8.0));
    assert_at(&d, "p", 400.0, 10.0);
    assert_eq!(d.ed.selection, ["a"]);
    h.mods = Modifiers::SHIFT;
    let q = sp(&d, 60.0, 430.0);
    h.click_at(&mut d, q);
    assert_eq!(d.ed.selection, ["a", "q"], "Shift+click adds as before");
}

// spec: DRAW-059
#[test]
fn draw_059_a_selection_moved_whole_looks_at_the_cables_that_leave_it() {
    let (mut h, mut d) = two_cables();
    d.ed.selection = vec!["a".into(), "p".into()];
    shift_drag(&mut h, &mut d, (38.0, 8.0));
    assert!(upright(&d, "c2"));
    assert_at(&d, "a", 40.0, 8.0);
    assert_at(&d, "p", 440.0, 18.0);
}

// spec: DRAW-059
#[test]
fn draw_059_without_a_cable_the_move_keeps_to_a_multiple_of_45_degrees() {
    let (mut h, mut d) = drawing(&[boxed("a", 0.0, 0.0)]);
    shift_drag(&mut h, &mut d, (80.0, 6.0));
    assert_at(&d, "a", 80.0, 0.0);
}

// spec: DRAW-059
#[test]
fn draw_059_only_cables_with_one_end_on_what_moves_and_no_right_angles_of_their_own_count() {
    let (a, p) = ((0.0, 0.0), (400.0, 10.0));
    let loose = format!(r##"{{"id":"free","type":"arrow","x":10,"y":200,"width":50,"height":0,"points":[[0,0],[50,0]],{COMMON}}}"##);
    let els = [boxed("a", a.0, a.1), boxed("p", p.0, p.1), arrow_el("angled", ("a", a, DOWN), ("p", p, LEFT), r#""elbowed":true,"#), arrow_el("cable", ("a", a, RIGHT), ("p", p, LEFT), ""), loose];
    let (_, d) = drawing(&els);
    let names: Vec<String> = d.cables_out(&["a".into()]).into_iter().map(|c| c.0).collect();
    assert_eq!(names, ["cable"]);
    let end = Cable { end: Pos2::new(400.0, 40.0), other: Pos2::new(100.0, 30.0) };
    assert_eq!(d.cables_out(&["p".into()]), [("cable".to_string(), end)], "from the side that moves");
    assert!(d.cables_out(&["a".into(), "p".into()]).is_empty());
    assert_eq!(d.cable_shape("cable").as_deref(), Ok("p"), "the shape at the arrow end");
    assert_eq!(d.cable_shape("angled"), Err(tr("draw-straight-elbow")));
    assert_eq!(d.cable_shape("free"), Err(tr("draw-straight-loose")));
}

// spec: DRAW-059
#[test]
fn draw_059_the_command_moves_the_selected_shape_by_the_least_and_is_one_step() {
    // the place for both is much farther than the one for the nearer cable: only that one
    let (_, mut far) = two_cables_to((100.0, 400.0));
    far.ed.selection = vec!["a".into()];
    Command::Straighten.run(&mut far, None);
    assert_at(&far, "a", 0.0, 10.0);
    let (_, mut d) = two_cables();
    d.ed.selection = vec!["a".into()];
    let before = d.file_text().unwrap();
    Command::Straighten.run(&mut d, None);
    assert_at(&d, "a", 40.0, 10.0);
    assert!(level(&d, "c1") && upright(&d, "c2"));
    assert_eq!(d.ed.selection, ["a"]);
    Command::Straighten.run(&mut d, None);
    assert_at(&d, "a", 40.0, 10.0);
    d.undo();
    assert_eq!(d.file_text().unwrap(), before);
    assert!(!d.history().unwrap().0, "a second run that moves nothing is no step");
}

// spec: DRAW-059
#[test]
fn draw_059_the_command_stops_before_a_shape_but_not_before_a_line() {
    let line = format!(r##"{{"id":"l","type":"line","x":135,"y":0,"width":5,"height":80,"points":[[0,0],[5,80]],{COMMON}}}"##);
    for (more, x) in [(boxed("s", 130.0, -20.0), 0.0), (line, 40.0)] {
        let (a, p, q) = ((0.0, 0.0), (400.0, 10.0), (40.0, 400.0));
        let (_, mut d) = drawing(&[boxed("a", a.0, a.1), boxed("p", p.0, p.1), boxed("q", q.0, q.1), more, arrow_el("c1", ("a", a, RIGHT), ("p", p, LEFT), ""), arrow_el("c2", ("a", a, DOWN), ("q", q, UP), "")]);
        d.ed.selection = vec!["a".into()];
        Command::Straighten.run(&mut d, None);
        assert_at(&d, "a", x, 10.0);
    }
}

// spec: DRAW-059
#[test]
fn draw_059_the_command_for_a_cable_moves_the_shape_at_its_arrow_end() {
    let (_, mut d) = two_cables();
    d.ed.selection = vec!["c1".into()];
    Command::Straighten.run(&mut d, None);
    assert_at(&d, "p", 400.0, 0.0);
    assert_at(&d, "a", 0.0, 0.0);
    assert!(level(&d, "c1"));
    assert_eq!(d.ed.selection, ["c1"]);
}

// spec: DRAW-059
#[test]
fn draw_059_the_command_is_greyed_with_the_reason() {
    let loose = format!(r##"{{"id":"free","type":"arrow","x":10,"y":200,"width":50,"height":0,"points":[[0,0],[50,0]],{COMMON}}}"##);
    let (_, mut d) = drawing(&[boxed("a", 0.0, 0.0), loose]);
    for (picked, why, offered) in [("free", "draw-straight-loose", true), ("a", "draw-straight-none", false)] {
        d.ed.selection = vec![picked.into()];
        assert!(!Command::Straighten.enabled(&d, None));
        assert_eq!(Command::Straighten.why_off(&d), Some(tr(why)));
        assert_eq!(Command::Straighten.offered(&d, None), offered);
        Command::Straighten.run(&mut d, None);
        assert_eq!(d.ed.said, Some(tr(why)));
        assert!(!d.dirty);
    }
}

// spec: DRAW-059
#[test]
fn draw_059_the_command_stops_at_the_edge_of_reach() {
    let x = HAND_REACH - 110.0;
    let (a, q) = ((x, 0.0), (x + 40.0, 400.0));
    let (_, mut d) = drawing(&[boxed("a", a.0, a.1), boxed("q", q.0, q.1), arrow_el("c2", ("a", a, DOWN), ("q", q, UP), "")]);
    d.ed.selection = vec!["a".into()];
    Command::Straighten.run(&mut d, None);
    let right = el(&d, "a").x + 100.0;
    assert!(right <= f64::from(HAND_REACH) + 1.0 && right > f64::from(HAND_REACH) - 12.0, "{right}");
}

/// Two devices with the arrow from a port of one to a port of the other, and the arrow from the first device's other port to one
/// below: straight when the first device is 10 lower and 40 further right.
fn devices() -> (H, DrawingDoc, [Built; 3]) {
    let mut h = H::new();
    let mut d = open("ui.excalidraw", "");
    let a = device(&mut d, (0.0, 0.0), "g1");
    let b = device(&mut d, (500.0, 10.0), "g2");
    let c = device(&mut d, (-172.0, 400.0), "g3");
    arrow(&mut d, &[(206.0, 50.0), (494.0, 60.0)], binding(0, &a.ports[1], [1.0, 0.5]), binding(0, &b.ports[0], [0.0, 0.5]));
    arrow(&mut d, &[(-6.0, 50.0), (34.0, 450.0)], binding(0, &a.ports[0], [0.0, 0.5]), binding(0, &c.ports[1], [1.0, 0.5]));
    h.settle(&mut d);
    (h, d, [a, b, c])
}

/// The ids of the two arrows of `devices`.
fn arrows(d: &DrawingDoc) -> [String; 2] {
    let all: Vec<String> = d.scene.elements.iter().filter(|e| e.kind == "arrow").map(|e| e.id.clone()).collect();
    [all[0].clone(), all[1].clone()]
}

/// How far each part of `dev` has gone from where it was in `before`, which must be the same for all: the device is one.
fn gone(d: &DrawingDoc, before: &DrawingDoc, dev: &Built) -> (f64, f64) {
    let by: Vec<(f64, f64)> = dev.all.iter().map(|id| (((el(d, id).x - el(before, id).x) * 10.0).round() / 10.0, ((el(d, id).y - el(before, id).y) * 10.0).round() / 10.0)).collect();
    assert!(by.iter().all(|p| *p == by[0]), "the parts went apart: {by:?}");
    by[0]
}

// spec: DRAW-059
#[test]
fn draw_059_shift_drag_of_a_device_puts_the_cables_of_two_ports_straight() {
    let (mut h, mut d, [a, ..]) = devices();
    let before = open("ui.excalidraw", &d.file_text().unwrap());
    let [c1, c2] = arrows(&d);
    h.mods = Modifiers::SHIFT;
    let from = sp(&d, 100.0, 20.0);
    let end = from + Vec2::new(38.0, 8.0) * d.ed.camera.zoom;
    h.drag(&mut d, from, end);
    assert_eq!(gone(&d, &before, &a), (40.0, 10.0));
    assert!(level(&d, &c1) && upright(&d, &c2));
}

// spec: DRAW-059
#[test]
fn draw_059_the_command_for_a_cable_moves_the_whole_device_at_its_arrow_end() {
    let (_, mut d, [a, b, _]) = devices();
    let before = open("ui.excalidraw", &d.file_text().unwrap());
    let [c1, _] = arrows(&d);
    d.ed.selection = vec![c1.clone()];
    Command::Straighten.run(&mut d, None);
    assert_eq!(gone(&d, &before, &b), (0.0, -10.0));
    assert_eq!(gone(&d, &before, &a), (0.0, 0.0));
    assert!(level(&d, &c1));
}

/// Two boxes and an arrow between them whose ends stand off them and off their middles, as another program stores it: with a
/// `fixedPoint` and a gap (form 0) or with `focus` and `gap` alone (form 2).
fn off_the_anchors(form: usize) -> (H, DrawingDoc, String) {
    let mut h = H::new();
    let mut d = open("ui.excalidraw", "");
    let a = add(&mut d, "rectangle", (0.0, 0.0), (100.0, 60.0));
    let b = add(&mut d, "rectangle", (300.0, 0.0), (100.0, 60.0));
    for id in [&a, &b] {
        d.scene.elements.iter_mut().find(|e| &e.id == id).unwrap().background_color = "#a5d8ff".into();
    }
    let line = arrow(&mut d, &[(105.0, 22.3), (295.0, 41.7)], binding(form, &a, [1.0, 0.5]), binding(form, &b, [0.0, 0.5]));
    h.settle(&mut d);
    (h, d, line)
}

fn slant_of(d: &DrawingDoc, id: &str) -> f64 {
    let p = &el(d, id).points;
    (p[1][1] - p[0][1]).abs()
}

// spec: DRAW-059
#[test]
fn draw_059_ends_that_stand_off_their_shapes_are_stored_straight_by_drag_and_command() {
    for form in [0, 2] {
        let (mut h, mut d, line) = off_the_anchors(form);
        h.mods = Modifiers::SHIFT;
        let from = sp(&d, 20.0, 30.0);
        let end = from + Vec2::new(1.0, 15.0) * d.ed.camera.zoom;
        h.drag(&mut d, from, end);
        assert!(slant_of(&d, &line) < 0.1, "drag, form {form}: {}", slant_of(&d, &line));
        let (_, mut d, line) = off_the_anchors(form);
        d.ed.selection = vec!["made-0".into()];
        Command::Straighten.run(&mut d, None);
        assert!(slant_of(&d, &line) < 0.1, "command, form {form}: {}", slant_of(&d, &line));
    }
}

// spec: DRAW-059
#[test]
fn draw_059_the_dragged_end_of_an_elbow_arrow_gets_no_guide() {
    let (a, p) = ((0.0, 0.0), (400.0, 200.0));
    for (more, straight) in [(r#""elbowed":true,"#, false), ("", true)] {
        let (mut h, mut d) = drawing(&[boxed("a", a.0, a.1), boxed("p", p.0, p.1), arrow_el("c", ("a", a, RIGHT), ("p", p, LEFT), more)]);
        d.ed.selection = vec!["c".into()];
        h.settle(&mut d);
        h.mods = Modifiers::SHIFT;
        let (from, to) = (sp(&d, 400.0, 230.0), sp(&d, 300.0, 300.0));
        h.frame(&mut d, vec![Event::PointerMoved(from)]);
        h.frame(&mut d, vec![H::button(from, PointerButton::Primary, true, h.mods)]);
        for k in 1..=6 {
            h.frame(&mut d, vec![Event::PointerMoved(from + (to - from) * (k as f32 / 6.0))]);
        }
        assert!(matches!(d.ed.drag, Drag::Endpoint { straight: s, .. } if s == straight), "{more}");
    }
}
