//! The ways that change an elbow arrow here (DRAW-053). The file is the one of `elbow_repro_tests.rs`.

use super::ui_tests::H;
use super::*;
use eframe::egui::{Event, Modifiers, PointerButton};

const FILE: &str = include_str!("../testdata/shapes/elbow-handmade.excalidraw");
const ARROWS: [&str; 3] = ["placed", "corner", "single"];

fn open() -> DrawingDoc {
    let mut d = DrawingDoc::new(PathBuf::from("elbow.excalidraw"), FILE);
    assert_eq!(d.error, None);
    assert!(!d.update_bindings());
    d
}

fn element<'a>(d: &'a DrawingDoc, id: &str) -> &'a Element {
    d.scene.elements.iter().find(|e| e.id == id).unwrap()
}

fn path(d: &DrawingDoc, id: &str) -> Vec<(f64, f64)> {
    let e = element(d, id);
    e.points.iter().map(|p| (e.x + p[0], e.y + p[1])).collect()
}

/// Across and down only, every placed piece where the points are, and what is not Shale's to change unchanged.
fn sound(d: &DrawingDoc, step: &str) {
    for id in ARROWS {
        let e = element(d, id);
        assert!(e.points.windows(2).all(|w| (w[0][0] - w[1][0]).abs() < 0.01 || (w[0][1] - w[1][1]).abs() < 0.01), "{step}: {id} {:?}", e.points);
        assert_eq!(e.extra["elbowed"], json!(true), "{step}");
    }
    let e = element(d, "placed");
    let piece = &e.extra["fixedSegments"][0];
    for (key, i) in [("start", 1), ("end", 2)] {
        let at = |c: usize| (piece[key][c].as_f64().unwrap() - e.points[i][c]).abs() < 1e-6;
        assert!(at(0) && at(1), "{step}: {piece} is stale for {:?}", e.points);
    }
    assert_eq!((&piece["index"], &piece["later"]), (&json!(2), &json!([1])), "{step}");
    assert_eq!(e.extra["laterField"], json!({"n": 1.5}), "{step}");
}

/// Shapes are moved and let go of.
fn moved(d: &mut DrawingDoc, id: &str, by: Vec2) {
    d.selection = vec![id.into()];
    d.snapshot();
    d.move_selection(by);
    d.drag = Drag::Move { last: Pos2::ZERO };
    d.end_drag();
}

fn drag(h: &mut H, d: &mut DrawingDoc, from: (f32, f32), to: (f32, f32)) {
    let (from, to) = (H::screen(d, Pos2::new(from.0, from.1)), H::screen(d, Pos2::new(to.0, to.1)));
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    h.frame(d, vec![Event::PointerMoved(from)]);
    h.frame(d, vec![button(from, true)]);
    for step in 1..=5 {
        h.frame(d, vec![Event::PointerMoved(from + (to - from) * (step as f32 / 5.0))]);
    }
    h.frame(d, vec![button(to, false)]);
    h.settle(d);
}

// spec: DRAW-053, DRAW-009
#[test]
fn draw_053_a_drawing_that_nobody_moved_is_saved_as_before() {
    // what Shale writes for the file when none of its arrows is looked at
    let before = Scene::from_file_text(Path::new("elbow.excalidraw"), FILE).unwrap().to_json();
    let mut h = H::new();
    let mut d = open();
    h.settle(&mut d);
    assert!(!d.dirty);
    assert_eq!(d.file_text().unwrap(), before);
    // and the arrows are what the file has, when something else is changed
    let arrows: Vec<Value> = ARROWS.map(|id| serde_json::to_value(element(&d, id)).unwrap()).to_vec();
    let other = d.new_element("rectangle", Pos2::new(600.0, 600.0));
    let id = other.id.clone();
    d.scene.elements.push(other);
    moved(&mut d, &id, Vec2::new(10.0, 10.0));
    assert_eq!(ARROWS.map(|id| serde_json::to_value(element(&d, id)).unwrap()).to_vec(), arrows);
}

// spec: DRAW-053
#[test]
fn draw_053_following_keeps_right_angles_and_one_undo_brings_the_same_bytes() {
    let mut d = open();
    let bytes = d.file_text().unwrap();
    moved(&mut d, "boxB", Vec2::new(10.0, 100.0));
    sound(&d, "moved");
    assert_eq!(path(&d, "placed"), vec![(106.0, 30.0), (200.0, 30.0), (200.0, 330.0), (304.0, 330.0)]);
    assert_eq!(path(&d, "corner"), vec![(50.0, 66.0), (50.0, 330.0), (304.0, 330.0)]);
    d.undo();
    d.update_bindings();
    assert_eq!(d.file_text().unwrap(), bytes);
}

// spec: DRAW-053
#[test]
fn draw_053_an_arrow_that_is_no_elbow_arrow_moves_as_before() {
    let mut d = DrawingDoc::new(PathBuf::from("straight.excalidraw"), &FILE.replace("\"elbowed\": true", "\"elbowed\": false"));
    assert!(!d.update_bindings());
    moved(&mut d, "boxB", Vec2::new(10.0, 100.0));
    assert_eq!(element(&d, "placed").extra["elbowed"], json!(false));
    assert_eq!(path(&d, "placed"), vec![(106.0, 30.0), (200.0, 30.0), (200.0, 230.0), (304.0, 330.0)], "only the bound end moved");
}

// spec: DRAW-053
#[test]
fn draw_053_a_dragged_end() {
    let mut h = H::new();
    let mut d = open();
    h.settle(&mut d);
    d.selection = vec!["placed".into()];
    h.settle(&mut d);
    drag(&mut h, &mut d, (294.0, 230.0), (600.0, 300.0));
    sound(&d, "dragged");
    let end = path(&d, "placed");
    assert!(end[2].0 == 200.0 && (end[3].0 - 600.0).abs() < 1.0 && (end[3].1 - 300.0).abs() < 1.0 && end[2].1 == end[3].1, "{end:?}");
    assert_eq!(element(&d, "placed").extra["endBinding"], Value::Null);
}

// spec: DRAW-053
#[test]
fn draw_053_an_arrow_that_cannot_keep_right_angles_stays_as_it_is() {
    let mut h = H::new();
    let mut d = open();
    d.scene.elements.iter_mut().find(|e| e.id == "single").unwrap().points[1][1] = 7.0;
    h.settle(&mut d);
    d.selection = vec!["single".into()];
    h.settle(&mut d);
    let bytes = d.file_text().unwrap();
    drag(&mut h, &mut d, (294.0, 437.0), (600.0, 500.0));
    assert_eq!(d.file_text().unwrap(), bytes, "not moved, still bound, no new time stamp");
    assert!(!d.dirty);
    d.attach_end("single", false, Some(("boxB".into(), [0.0, 0.5])));
    assert_eq!(d.file_text().unwrap(), bytes);
}

// spec: DRAW-053
#[test]
fn draw_053_several_resized_scale_the_placed_pieces_too() {
    let mut h = H::new();
    let mut d = open();
    h.settle(&mut d);
    d.selection = d.scene.elements.iter().map(|e| e.id.clone()).collect();
    h.settle(&mut d);
    let bytes = d.file_text().unwrap();
    let held = d.selection_bounds().unwrap();
    let grab = selection_box(held, d.camera.zoom).right_bottom();
    drag(&mut h, &mut d, (grab.x, grab.y), (grab.x + held.width(), grab.y + held.height() / 2.0));
    assert!(element(&d, "boxB").width > 150.0, "the shapes were resized");
    sound(&d, "resized");
    d.undo();
    d.update_bindings();
    assert_eq!(d.file_text().unwrap(), bytes);
}

// spec: DRAW-053
#[test]
fn draw_053_spread_pull_together_and_arrange_keep_the_sides_and_the_right_angles() {
    let changes: [fn(&mut DrawingDoc); 3] = [|d| d.spread_shapes(1.5), |d| d.spread_shapes(0.8), |d| d.auto_arrange()];
    for (i, change) in changes.into_iter().enumerate() {
        let mut d = open();
        let bytes = d.file_text().unwrap();
        change(&mut d);
        sound(&d, &format!("change {i}"));
        for (id, side) in [("placed", json!([1, 0.5001])), ("corner", json!([0.5001, 1])), ("single", json!([1, 0.5001]))] {
            assert_eq!(element(&d, id).extra["startBinding"]["fixedPoint"], side, "change {i}: {id}");
        }
        if d.file_text().unwrap() != bytes {
            d.undo();
            d.update_bindings();
            assert_eq!(d.file_text().unwrap(), bytes, "change {i}");
        }
    }
}

// spec: DRAW-053
#[test]
fn draw_053_a_deleted_shape_empties_the_binding_and_leaves_the_points() {
    let mut d = open();
    let points = ARROWS.map(|id| path(&d, id));
    d.selection = vec!["boxB".into()];
    d.delete_selection();
    assert!(d.update_bindings());
    assert_eq!(ARROWS.map(|id| path(&d, id)), points);
    assert_eq!(element(&d, "placed").extra["endBinding"], Value::Null);
    sound(&d, "deleted");
}

// spec: DRAW-053, DRAW-009
#[test]
fn draw_053_a_binding_that_was_emptied_is_a_change_where_the_arrow_stayed() {
    let mut d = open();
    // turned arrows cannot be moved here
    for e in d.scene.elements.iter_mut().filter(|e| e.id == "placed" || e.id == "corner") {
        e.angle = 0.5;
    }
    d.selection = vec!["boxB".into()];
    d.delete_selection();
    assert!(d.update_bindings(), "nothing moved, but the file has to be saved without the binding");
    assert_eq!(element(&d, "placed").extra["endBinding"], Value::Null);
}
