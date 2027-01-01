//! Every way that changes an elbow arrow (DRAW-053). The file is the one of `elbow_repro_tests.rs`.

use super::*;
use crate::draw_editor::Document;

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

fn step(d: &mut DrawingDoc, ids: &[&str], change: impl FnOnce(&mut DrawingDoc)) {
    d.ed.selection = ids.iter().map(|s| s.to_string()).collect();
    d.begin_step();
    change(d);
    d.finish_change();
}

// spec: DRAW-053
#[test]
fn draw_053_following_keeps_right_angles_and_one_undo_brings_the_same_bytes() {
    let mut d = open();
    let bytes = d.file_text().unwrap();
    step(&mut d, &["boxB"], |d| d.move_by(Vec2::new(10.0, 100.0)));
    sound(&d, "moved");
    assert_eq!(path(&d, "placed"), vec![(106.0, 30.0), (200.0, 30.0), (200.0, 330.0), (304.0, 330.0)]);
    assert_eq!(path(&d, "corner"), vec![(50.0, 66.0), (50.0, 330.0), (304.0, 330.0)]);
    d.undo();
    d.update_bindings();
    assert_eq!(d.file_text().unwrap(), bytes);
}

// spec: DRAW-053
#[test]
fn draw_053_a_single_piece_gets_a_step_and_moving_back_takes_it_away() {
    for dy in [-20.0, 50.0] {
        let mut d = open();
        let bytes = d.file_text().unwrap();
        let points = element(&d, "single").points.clone();
        step(&mut d, &["boxD"], |d| d.move_by(Vec2::new(0.0, dy)));
        let level = 430.0 + f64::from(dy);
        assert_eq!(path(&d, "single"), vec![(106.0, 430.0), (200.0, 430.0), (200.0, level), (294.0, level)]);
        step(&mut d, &["boxD"], |d| d.move_by(Vec2::new(0.0, -dy)));
        assert_eq!(element(&d, "single").points, points, "{dy}");
        d.undo();
        d.undo();
        d.update_bindings();
        assert_eq!(d.file_text().unwrap(), bytes, "{dy}");
    }
    // along its own direction it stays one piece, and a shape in the way is not looked at
    let mut d = open();
    let mut wall = element(&d, "boxD").clone();
    (wall.id, wall.x, wall.y) = ("wall".into(), 180.0, 410.0);
    d.scene.elements.push(wall);
    step(&mut d, &["boxD"], |d| d.move_by(Vec2::new(50.0, 0.0)));
    assert_eq!(path(&d, "single"), vec![(106.0, 430.0), (344.0, 430.0)]);
    step(&mut d, &["boxD"], |d| d.move_by(Vec2::new(0.0, 50.0)));
    assert_eq!(path(&d, "single"), vec![(106.0, 430.0), (225.0, 430.0), (225.0, 480.0), (344.0, 480.0)]);
}

// spec: DRAW-053
#[test]
fn draw_053_a_dragged_end() {
    let mut d = open();
    d.begin_step();
    d.move_end("placed", false, Pos2::new(500.0, 300.0));
    d.attach_end("placed", false, None);
    sound(&d, "dragged");
    assert_eq!(path(&d, "placed"), vec![(106.0, 30.0), (200.0, 30.0), (200.0, 300.0), (500.0, 300.0)]);
    assert_eq!(element(&d, "placed").extra["endBinding"], Value::Null);
    // a single piece gets its step while it is dragged, and is one piece again when the end is level
    d.begin_step();
    d.move_end("single", false, Pos2::new(294.0, 500.0));
    assert_eq!(path(&d, "single"), vec![(106.0, 430.0), (200.0, 430.0), (200.0, 500.0), (294.0, 500.0)]);
    d.move_end("single", false, Pos2::new(294.0, 430.0));
    assert_eq!(path(&d, "single"), vec![(106.0, 430.0), (294.0, 430.0)]);
    // and it takes a shape off its line
    d.attach_end("single", false, Some(("boxB".into(), [0.0, 0.5])));
    assert_eq!(element(&d, "single").extra["endBinding"]["elementId"], json!("boxB"));
    sound(&d, "attached");
    // an arrow that is slanted already does not move, and keeps its binding
    let mut d = open();
    d.scene.elements.iter_mut().find(|e| e.id == "single").unwrap().points[1][1] = 7.0;
    let single = |d: &DrawingDoc| (path(d, "single"), element(d, "single").extra.clone());
    let before = single(&d);
    d.begin_step();
    d.move_end("single", false, Pos2::new(294.0, 500.0));
    d.attach_end("single", false, None);
    d.attach_end("single", false, Some(("boxB".into(), [0.0, 0.5])));
    assert_eq!(single(&d), before);
}

// spec: DRAW-053
#[test]
fn draw_053_several_resized_scale_the_placed_pieces_too() {
    let mut d = open();
    let bytes = d.file_text().unwrap();
    let all: Vec<String> = d.scene.elements.iter().map(|e| e.id.clone()).collect();
    d.ed.selection = all.clone();
    assert!(d.hold(&all));
    step(&mut d, &["boxA", "boxB", "boxC", "boxD", "placed", "corner", "single"], |d| {
        d.scale(Pos2::ZERO, 2.0, 1.5);
        d.scale(Pos2::ZERO, 2.0, 1.5);
    });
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
    d.ed.selection = vec!["boxB".into()];
    d.delete_selection();
    assert!(d.update_bindings());
    assert_eq!(ARROWS.map(|id| path(&d, id)), points);
    assert_eq!(element(&d, "placed").extra["endBinding"], Value::Null);
    sound(&d, "deleted");
}

// spec: DRAW-053
#[test]
fn draw_053_a_duplicate_keeps_its_route() {
    let mut d = open();
    d.ed.selection = vec!["placed".into()];
    d.duplicate_selection();
    let copy = element(&d, &d.ed.selection[0]);
    let original = element(&d, "placed");
    assert_ne!(copy.id, original.id);
    assert_eq!((&copy.points, &copy.extra["fixedSegments"]), (&original.points, &original.extra["fixedSegments"]));
    d.update_bindings();
    assert!(element(&d, &d.ed.selection[0]).points.windows(2).all(|w| w[0][0] == w[1][0] || w[0][1] == w[1][1]));
}

// spec: DRAW-053
#[test]
fn draw_053_a_placed_piece_that_names_no_piece_goes_when_the_arrow_changes() {
    let mut d = open();
    let e = d.scene.elements.iter_mut().find(|e| e.id == "placed").unwrap();
    e.extra.insert("fixedSegments".into(), json!([{"index": 9, "start": [0, 0], "end": [1, 0]}, {"index": "x"}]));
    step(&mut d, &["boxB"], |d| d.move_by(Vec2::new(0.0, 100.0)));
    assert_eq!(element(&d, "placed").extra["fixedSegments"], Value::Null);
}

// spec: DRAW-053, DRAW-009
#[test]
fn draw_053_a_binding_that_was_emptied_is_a_change_where_the_arrow_stayed() {
    let mut d = open();
    // turned arrows cannot be moved here
    for e in d.scene.elements.iter_mut().filter(|e| e.id == "placed" || e.id == "corner") {
        e.angle = 0.5;
    }
    d.ed.selection = vec!["boxB".into()];
    d.delete_selection();
    assert!(d.update_bindings(), "nothing moved, but the file has to be saved without the binding");
    assert_eq!(element(&d, "placed").extra["endBinding"], Value::Null);
}
