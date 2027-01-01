//! Opening a drawing keeps every arrow: an end moves only when its own shape does, and a binding Shale cannot use stays as the file
//! has it (DRAW-003, DRAW-009). Every test goes through the editor's frames, as a person's edit does. (A child module of `drawing`.)

use super::ui_tests::H;
use super::*;
use crate::drawing::excalidraw_md::lz_string;
use eframe::egui::{Event, Modifiers, PointerButton};

const PLUGIN: &str = include_str!("../testdata/plugin-drawing.excalidraw.md");

/// A binding to `id` in one of the three forms: with `focus`, `gap` and a `fixedPoint` (Shale, older excalidraw.com), with a `mode`
/// (the Obsidian plugin) and with `focus` and `gap` alone (Excalidraw 0.18.1).
fn binding(form: usize, id: &str, fixed: [f64; 2]) -> Value {
    match form {
        0 => json!({"elementId": id, "focus": 0.1, "gap": 6, "fixedPoint": fixed, "later": [1]}),
        1 => json!({"elementId": id, "mode": "orbit", "fixedPoint": fixed}),
        _ => json!({"elementId": id, "focus": 0, "gap": null}),
    }
}

fn shape(id: &str, kind: &str, at: (f64, f64), size: (f64, f64)) -> Value {
    json!({"id": id, "type": kind, "x": at.0, "y": at.1, "width": size.0, "height": size.1, "version": 3, "groupIds": []})
}

fn arrow(id: &str, points: &[(f64, f64)], start: Value, end: Value) -> Value {
    let (x, y) = points[0];
    let relative: Vec<[f64; 2]> = points.iter().map(|p| [p.0 - x, p.1 - y]).collect();
    let (w, h) = relative.iter().fold((0.0f64, 0.0f64), |(w, h), p| (w.max(p[0].abs()), h.max(p[1].abs())));
    json!({"id": id, "type": "arrow", "x": x, "y": y, "width": w, "height": h, "points": relative, "version": 7, "groupIds": [], "startBinding": start, "endBinding": end})
}

fn with(mut element: Value, key: &str, value: Value) -> Value {
    element[key] = value;
    element
}

/// Two boxes A (0,0) and B (300,0), a far box to edit, and every kind of bound arrow that must be left alone.
fn elements() -> Vec<Value> {
    let ends = |a: &str, b: &str, form| (binding(form, a, [1.0, 0.5]), binding(form, b, [0.0, 0.5]));
    let mut all = vec![
        with(shape("boxa", "rectangle", (0.0, 0.0), (100.0, 60.0)), "boundElements", json!([{"id": "off0", "type": "arrow"}, {"id": "insidelb", "type": "text"}])),
        with(shape("boxb", "rectangle", (300.0, 0.0), (100.0, 60.0)), "boundElements", json!([{"id": "off0", "type": "arrow"}])),
        shape("far", "rectangle", (600.0, 500.0), (80.0, 60.0)),
        with(shape("turned", "rectangle", (0.0, 200.0), (100.0, 60.0)), "angle", json!(0.6)),
        with(shape("picture", "image", (300.0, 200.0), (100.0, 60.0)), "boundElements", json!([{"id": "to-picture", "type": "arrow"}])),
        shape("frame", "frame", (0.0, 320.0), (100.0, 60.0)),
        with(shape("insidelb", "text", (20.0, 20.0), (40.0, 20.0)), "containerId", json!("boxa")),
        with(shape("removed", "rectangle", (300.0, 320.0), (100.0, 60.0)), "isDeleted", json!(true)),
    ];
    // ends that stand off their `fixedPoint`, in every form
    for form in 0..3 {
        let (start, end) = ends("boxa", "boxb", form);
        all.push(arrow(&format!("off{form}"), &[(106.0, 33.0), (294.0, 31.0)], start, end));
    }
    for (i, target) in ["picture", "frame", "nothing", "removed", "insidelb", "turned"].into_iter().enumerate() {
        all.push(arrow(&format!("to-{target}"), &[(106.0, 30.0), (200.0, 150.0 + 20.0 * i as f64)], binding(i % 3, "boxa", [1.0, 0.5]), binding(i % 3, target, [0.5, 0.0])));
    }
    let (start, end) = ends("boxa", "boxb", 1);
    all.push(with(arrow("elbow", &[(50.0, 66.0), (50.0, 100.0), (350.0, 100.0), (350.0, 66.0)], start.clone(), end.clone()), "elbowed", json!(true)));
    all.push(arrow("bent", &[(106.0, 50.0), (200.0, 90.0), (294.0, 50.0)], start, end));
    let unusable = [json!({"elementId": "boxa", "fixedPoint": null}), json!({"elementId": "boxb", "fixedPoint": ["x"], "mode": "other"}), json!({"elementId": 4}), json!("boxa")];
    for (i, b) in unusable.into_iter().enumerate() {
        let arrow = arrow(&format!("odd{i}"), &[(106.0, 10.0), (294.0, 12.0)], b.clone(), b);
        all.push(with(arrow, "customData", json!({"other": {"kept": true}})));
    }
    all
}

fn json_text(elements: &[Value]) -> String {
    json!({"type": "excalidraw", "version": 2, "source": "other", "elements": elements}).to_string()
}

fn markdown_text(elements: &[Value]) -> String {
    format!("---\n\nexcalidraw-plugin: parsed\ntags: [excalidraw]\n\n---\n# Excalidraw Data\n\n## Text Elements\n%%\n## Drawing\n```json\n{}\n```\n%%\n", json_text(elements))
}

/// The files of the tests: (name, content).
pub(crate) fn files() -> [(&'static str, String); 3] {
    [("a.excalidraw", json_text(&elements())), ("a.excalidraw.md", markdown_text(&elements())), ("Plan.excalidraw.md", PLUGIN.to_string())]
}

fn open(name: &str, text: &str) -> DrawingDoc {
    let d = DrawingDoc::new(PathBuf::from(name), text);
    assert_eq!(d.error, None, "{name}");
    d
}

/// Each line and arrow as Shale writes it.
fn lines(scene: &Scene) -> Vec<String> {
    scene.elements.iter().filter(|e| e.is_linear() && e.kind != "freedraw").map(|e| serde_json::to_string(e).unwrap()).collect()
}

/// Equal value for value, however a number is written.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        (Value::Object(a), Value::Object(b)) => a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w))),
        _ => a == b,
    }
}

/// The shape that [`edit_elsewhere`] changes: no line is bound to it.
const EDITED: [&str; 2] = ["far", "8EfXyTcf"];

/// Every element as Shale writes it, but for the edited one and the labels, which are laid out anew on every frame.
fn others(scene: &Scene) -> Vec<String> {
    scene.elements.iter().filter(|e| !EDITED.contains(&e.id.as_str()) && container_of(e).is_none()).map(|e| serde_json::to_string(e).unwrap()).collect()
}

/// The elements as the file itself has them, read as plain JSON.
fn as_in_file(original: &str) -> Vec<Value> {
    if original != PLUGIN {
        return elements();
    }
    let data = original.split_once("```compressed-json\n").and_then(|(_, rest)| rest.split_once("\n```")).unwrap().0;
    let data: String = data.chars().filter(|c| !c.is_whitespace()).collect();
    let json: Value = serde_json::from_str(&lz_string::decompress_from_base64(&data).unwrap()).unwrap();
    json["elements"].as_array().unwrap().clone()
}

/// The saved `text` has the elements of the file it came from: byte for byte as Shale writes that file when nothing was shown or
/// edited, and value for value as the file itself has them.
pub(crate) fn assert_kept(name: &str, original: &str, text: &str) {
    let saved = Scene::from_file_text(Path::new(name), text).unwrap();
    let untouched = Scene::from_file_text(Path::new(name), &open(name, original).file_text().unwrap()).unwrap();
    assert!(!lines(&untouched).is_empty(), "{name}");
    assert_eq!(lines(&saved), lines(&untouched), "{name}: the lines as written");
    assert_eq!(others(&saved), others(&untouched), "{name}: the other elements as written");
    let from_file = as_in_file(original);
    for element in from_file.iter().filter(|e| e["type"] != "text" && !EDITED.iter().any(|id| e["id"] == *id)) {
        let found = saved.elements.iter().find(|e| Some(e.id.as_str()) == element["id"].as_str()).unwrap();
        let written = serde_json::to_value(found).unwrap();
        for (key, value) in element.as_object().unwrap() {
            assert!(same(&written[key], value), "{name}: {} {key}: {} != {value}", found.id, written[key]);
        }
    }
}

fn shown(name: &str, text: &str) -> (H, DrawingDoc) {
    let mut h = H::new();
    let mut d = open(name, text);
    h.settle(&mut d);
    (h, d)
}

/// Change the colour of a shape no line is bound to.
fn edit_elsewhere(h: &mut H, d: &mut DrawingDoc) {
    d.ed.selection = vec![d.scene.live().find(|e| EDITED.contains(&e.id.as_str())).unwrap().id.clone()];
    h.settle(d);
    h.click(d, "stroke:#e03131");
    assert!(d.dirty, "the edit is a change");
}

// spec: DRAW-003, DRAW-009
#[test]
fn draw_003_opening_and_editing_something_else_keeps_every_arrow() {
    for (name, text) in files() {
        let (mut h, mut d) = shown(name, &text);
        edit_elsewhere(&mut h, &mut d);
        h.settle(&mut d);
        assert_kept(name, &text, &d.file_text().unwrap());
    }
}

/// The arrow of the plugin's sample does not stand on its anchor points: a save keeps it as the file has it.
// spec: DRAW-003, DRAW-029
#[test]
fn draw_003_the_arrow_of_a_plugin_drawing_is_saved_as_it_was() {
    let (mut h, mut d) = shown("Plan.excalidraw.md", PLUGIN);
    edit_elsewhere(&mut h, &mut d);
    h.settle(&mut d);
    let saved = Scene::from_file_text(Path::new("Plan.excalidraw.md"), &d.file_text().unwrap()).unwrap();
    let arrow = saved.elements.iter().find(|e| e.kind == "arrow").expect("the sample has an arrow");
    let file = as_in_file(PLUGIN).into_iter().find(|e| e["type"] == "arrow").unwrap();
    for (key, value) in [("x", json!(arrow.x)), ("y", json!(arrow.y)), ("width", json!(arrow.width)), ("height", json!(arrow.height)), ("points", json!(arrow.points))] {
        assert!(same(&value, &file[key]), "{key}: {value} != {}", file[key]);
    }
}

/// A box, an element of `kind` named `target` (none for an empty `kind`) and an arrow from the box to it, whose start stands at
/// `from`: after an edit elsewhere the arrow is as the file has it.
fn one_arrow_is_kept(target: &str, kind: &str, from: (f64, f64)) {
    let line = arrow("one", &[from, (294.0, 30.0)], binding(0, "boxa", [1.0, 0.5]), binding(0, target, [0.0, 0.5]));
    let mut all = vec![shape("boxa", "rectangle", (0.0, 0.0), (100.0, 60.0)), shape("far", "rectangle", (600.0, 500.0), (80.0, 60.0)), line.clone()];
    if !kind.is_empty() {
        all.push(shape(target, kind, (300.0, 0.0), (100.0, 60.0)));
    }
    let (mut h, mut d) = shown("a.excalidraw", &json_text(&all));
    edit_elsewhere(&mut h, &mut d);
    let written = serde_json::to_value(element_of(&d, "one")).unwrap();
    for key in ["x", "y", "points", "startBinding", "endBinding", "version"] {
        assert!(same(&written[key], &line[key]), "arrow at {target}: {key} is {}, the file has {}", written[key], line[key]);
    }
}

// spec: DRAW-003, DRAW-009
#[test]
fn draw_003_an_arrow_at_a_picture_keeps_its_binding() {
    one_arrow_is_kept("picture", "image", (100.0, 30.0));
}

// spec: DRAW-003, DRAW-009
#[test]
fn draw_003_an_arrow_at_a_frame_keeps_its_binding() {
    one_arrow_is_kept("frame", "frame", (100.0, 30.0));
}

// spec: DRAW-003, DRAW-009
#[test]
fn draw_003_an_arrow_at_a_missing_element_keeps_its_binding() {
    one_arrow_is_kept("nothing", "", (100.0, 30.0));
}

// spec: DRAW-003, DRAW-009
#[test]
fn draw_003_an_end_off_its_fixed_point_is_not_shifted() {
    one_arrow_is_kept("boxb", "rectangle", (106.0, 33.0));
}

// spec: DRAW-003, DRAW-009
#[test]
fn draw_003_undo_and_redo_of_that_edit_keep_every_arrow() {
    for (name, text) in files() {
        let (mut h, mut d) = shown(name, &text);
        edit_elsewhere(&mut h, &mut d);
        for step in ["undo", "redo"] {
            h.click(&mut d, step);
            h.settle(&mut d);
            assert_kept(name, &text, &d.file_text().unwrap());
        }
    }
}

// spec: DRAW-003, DRAW-009
#[test]
fn draw_003_looking_changes_no_arrow_in_memory_either() {
    for (name, text) in files() {
        let (mut h, mut d) = shown(name, &text);
        h.settle(&mut d);
        assert!(!d.dirty, "{name}");
        assert_eq!(lines(&d.scene), lines(&Scene::from_file_text(Path::new(name), &text).unwrap()), "{name}");
    }
}

// spec: DRAW-003, DRAW-009
#[test]
fn draw_003_a_second_round_changes_no_arrow() {
    for (name, text) in files() {
        let (mut h, mut d) = shown(name, &text);
        edit_elsewhere(&mut h, &mut d);
        let once = d.file_text().unwrap();
        let (mut h, mut d) = shown(name, &once);
        edit_elsewhere(&mut h, &mut d);
        assert_kept(name, &text, &d.file_text().unwrap());
    }
}

/// The editor shows `d` and a shape no line is bound to is changed: for the tests of saving.
pub(crate) fn show_and_edit_elsewhere(d: &mut DrawingDoc) {
    let mut h = H::new();
    h.settle(d);
    edit_elsewhere(&mut h, d);
    h.settle(d);
}

/// Press at `from` (on screen), move there in several steps and let go.
fn drag(h: &mut H, d: &mut DrawingDoc, from: Pos2, to: Pos2) {
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    h.frame(d, vec![Event::PointerMoved(from)]);
    h.frame(d, vec![button(from, true)]);
    for step in 1..=5 {
        h.frame(d, vec![Event::PointerMoved(from + (to - from) * (step as f32 / 5.0))]);
    }
    h.frame(d, vec![button(to, false)]);
    h.settle(d);
}

/// Delete, with the pointer over an empty place of the canvas (the keys are the canvas's only then).
fn delete_key(h: &mut H, d: &mut DrawingDoc) {
    let over = H::screen(d, Pos2::new(250.0, 450.0));
    h.frame(d, vec![Event::PointerMoved(over)]);
    h.key(d, egui::Key::Delete, Modifiers::NONE);
}

fn end_of(d: &DrawingDoc, id: &str, start: bool) -> Pos2 {
    let e = d.scene.elements.iter().find(|e| e.id == id).unwrap();
    let p = if start { e.points[0] } else { e.points[e.points.len() - 1] };
    Pos2::new((e.x + p[0]) as f32, (e.y + p[1]) as f32)
}

fn element_of<'a>(d: &'a DrawingDoc, id: &str) -> &'a Element {
    d.scene.elements.iter().find(|e| e.id == id).unwrap()
}

fn close(a: Pos2, b: Pos2) -> bool {
    (a - b).length() < 0.5
}

/// A and B with an arrow of each form between them, its ends 6 outside.
fn bound_boxes() -> String {
    let mut all = vec![shape("boxa", "rectangle", (0.0, 0.0), (100.0, 60.0)), shape("boxb", "rectangle", (300.0, 0.0), (100.0, 60.0))];
    for form in 0..3 {
        let y = 20.0 + 10.0 * form as f64;
        all.push(arrow(&format!("line{form}"), &[(106.0, y), (294.0, y)], binding(form, "boxa", [1.0, 0.5]), binding(form, "boxb", [0.0, 0.5])));
    }
    json_text(&all)
}

// spec: DRAW-003
#[test]
fn draw_003_every_form_of_binding_follows_a_moved_shape_and_undo_brings_it_back() {
    let (mut h, mut d) = shown("a.excalidraw", &bound_boxes());
    let before = lines(&d.scene);
    let grab = H::screen(&d, Pos2::new(350.0, 0.0));
    let to = H::screen(&d, Pos2::new(350.0, 100.0));
    drag(&mut h, &mut d, grab, to);
    assert!(close(element_of(&d, "boxb").bounds().min, Pos2::new(300.0, 100.0)), "the shape moved: {:?}", element_of(&d, "boxb").bounds());
    let by = element_of(&d, "boxb").bounds().min - Pos2::new(300.0, 0.0);
    for form in 0..3 {
        let id = format!("line{form}");
        let y = 20.0 + 10.0 * form as f32;
        assert!(close(end_of(&d, &id, true), Pos2::new(106.0, y)), "{id}: the other end stays");
        assert!(close(end_of(&d, &id, false), Pos2::new(294.0, y) + by), "{id}: {:?}", end_of(&d, &id, false));
        assert_eq!(element_of(&d, &id).extra["endBinding"], binding(form, "boxb", [0.0, 0.5]), "{id}: the binding is not rewritten");
    }
    h.click(&mut d, "undo");
    h.settle(&mut d);
    assert_eq!(lines(&d.scene), before, "one undo step");
}

// spec: DRAW-003
#[test]
fn draw_003_every_form_of_binding_follows_a_resized_shape() {
    let (mut h, mut d) = shown("a.excalidraw", &bound_boxes());
    let before = lines(&d.scene);
    d.ed.selection = vec!["boxb".into()];
    h.settle(&mut d);
    // the lower right handle stands a little outside the corner
    let grab = H::screen(&d, Pos2::new(400.0, 60.0)) + Vec2::splat(4.0);
    let to = H::screen(&d, Pos2::new(500.0, 120.0));
    drag(&mut h, &mut d, grab, to);
    let size = element_of(&d, "boxb").bounds().size();
    assert!((size - Vec2::new(200.0, 120.0)).length() < 1.0, "resized: {size:?}");
    let grown = size.y / 60.0;
    for form in 0..3 {
        let id = format!("line{form}");
        let y = 20.0 + 10.0 * form as f32;
        // the gap outside keeps its length, the height on the side its share
        assert!(close(end_of(&d, &id, false), Pos2::new(294.0, y * grown)), "{id}: {:?}", end_of(&d, &id, false));
    }
    h.click(&mut d, "undo");
    h.settle(&mut d);
    assert_eq!(lines(&d.scene), before);
}

// spec: DRAW-003
#[test]
fn draw_003_a_deleted_shape_lets_go_of_its_ends_and_undo_binds_them_again() {
    let (mut h, mut d) = shown("a.excalidraw", &bound_boxes());
    let before = lines(&d.scene);
    d.ed.selection = vec!["boxb".into()];
    h.settle(&mut d);
    delete_key(&mut h, &mut d);
    h.settle(&mut d);
    for form in 0..3 {
        let id = format!("line{form}");
        assert_eq!(element_of(&d, &id).extra["endBinding"], Value::Null, "{id}");
        assert!(close(end_of(&d, &id, false), Pos2::new(294.0, 20.0 + 10.0 * form as f32)), "{id}: the end stays where it is");
    }
    h.click(&mut d, "undo");
    h.settle(&mut d);
    assert_eq!(lines(&d.scene), before);
}

// spec: DRAW-003
#[test]
fn draw_003_delete_right_after_undo_still_lets_go() {
    let (mut h, mut d) = shown("a.excalidraw", &bound_boxes());
    let grab = H::screen(&d, Pos2::new(350.0, 0.0));
    let to = H::screen(&d, Pos2::new(350.0, 100.0));
    drag(&mut h, &mut d, grab, to);
    // no frame between the undo and the key: the ends are not seen again before the edit
    d.undo();
    d.ed.selection = vec!["boxb".into()];
    h.key(&mut d, egui::Key::Delete, Modifiers::NONE);
    h.settle(&mut d);
    for form in 0..3 {
        let id = format!("line{form}");
        assert!(element_of(&d, "boxb").is_deleted, "boxb was deleted");
        assert_eq!(element_of(&d, &id).extra["endBinding"], Value::Null, "{id}");
    }
}

/// The arrows from "boxa" to something Shale cannot use: (id, where the end is in the file).
const FROM_BOXA: [(&str, f32); 4] = [("to-picture", 150.0), ("to-frame", 170.0), ("to-nothing", 190.0), ("to-removed", 210.0)];

/// The full file shown, and "boxa" selected.
fn boxa_selected() -> (H, DrawingDoc) {
    let (mut h, mut d) = shown("a.excalidraw", &json_text(&elements()));
    d.ed.selection = vec!["boxa".into()];
    h.settle(&mut d);
    (h, d)
}

/// The end of each arrow of [`FROM_BOXA`] and its binding are as the file has them; the start is at `start`.
fn assert_other_end_kept(d: &DrawingDoc, start: Pos2) {
    for (id, y) in FROM_BOXA {
        let file = elements().into_iter().find(|e| e["id"] == id).unwrap();
        assert!(close(end_of(d, id, true), start), "{id}: start {:?}, expected {start:?}", end_of(d, id, true));
        assert!(close(end_of(d, id, false), Pos2::new(200.0, y)), "{id}: end {:?}", end_of(d, id, false));
        let binding = &element_of(d, id).extra["endBinding"];
        assert!(same(binding, &file["endBinding"]), "{id}: {binding}");
    }
}

fn undo_restores(h: &mut H, d: &mut DrawingDoc, before: &[String]) {
    h.click(d, "undo");
    h.settle(d);
    assert_eq!(lines(&d.scene), before, "undo");
}

// spec: DRAW-003
#[test]
fn draw_003_moving_the_bound_shape_leaves_the_unusable_end_alone() {
    let (mut h, mut d) = boxa_selected();
    let before = lines(&d.scene);
    let grab = H::screen(&d, Pos2::new(80.0, 0.0));
    let to = H::screen(&d, Pos2::new(80.0, -40.0));
    drag(&mut h, &mut d, grab, to);
    let by = element_of(&d, "boxa").bounds().min - Pos2::ZERO;
    assert!(by.y < -30.0, "the shape moved: {by:?}");
    assert_other_end_kept(&d, Pos2::new(106.0, 30.0) + by);
    undo_restores(&mut h, &mut d, &before);
}

// spec: DRAW-003
#[test]
fn draw_003_resizing_the_bound_shape_leaves_the_unusable_end_alone() {
    let (mut h, mut d) = boxa_selected();
    let before = lines(&d.scene);
    let grab = H::screen(&d, Pos2::new(100.0, 60.0)) + Vec2::splat(4.0);
    let to = H::screen(&d, Pos2::new(200.0, 120.0));
    drag(&mut h, &mut d, grab, to);
    let b = element_of(&d, "boxa").bounds();
    assert!(b.width() > 180.0, "resized: {b:?}");
    assert_other_end_kept(&d, Pos2::new(b.max.x + 6.0, b.center().y));
    undo_restores(&mut h, &mut d, &before);
}

// spec: DRAW-003
#[test]
fn draw_003_deleting_the_bound_shape_frees_only_its_own_end() {
    let (mut h, mut d) = boxa_selected();
    let before = lines(&d.scene);
    delete_key(&mut h, &mut d);
    h.settle(&mut d);
    for (id, _) in FROM_BOXA {
        assert_eq!(element_of(&d, id).extra["startBinding"], Value::Null, "{id}");
    }
    assert_other_end_kept(&d, Pos2::new(106.0, 30.0));
    undo_restores(&mut h, &mut d, &before);
}

// spec: DRAW-003
#[test]
fn draw_003_an_end_shale_binds_anew_to_its_shape_keeps_unknown_keys() {
    let line = arrow("line0", &[(100.0, 30.0), (300.0, 30.0)], binding(0, "boxa", [1.0, 0.5]), binding(0, "boxb", [0.0, 0.5]));
    let text = json_text(&[shape("boxa", "rectangle", (0.0, 0.0), (100.0, 60.0)), shape("boxb", "rectangle", (300.0, 0.0), (100.0, 60.0)), line]);
    let (mut h, mut d) = shown("a.excalidraw", &text);
    // boxb goes to the other side of boxa: the line would run through both
    let grab = H::screen(&d, Pos2::new(380.0, 0.0));
    let to = H::screen(&d, Pos2::new(-220.0, 0.0));
    drag(&mut h, &mut d, grab, to);
    for (key, shape) in [("startBinding", "boxa"), ("endBinding", "boxb")] {
        let binding = &element_of(&d, "line0").extra[key];
        assert!(binding["elementId"] == shape && binding["later"] == json!([1]), "{key}: {binding}");
    }
    assert_eq!(element_of(&d, "line0").extra["startBinding"]["fixedPoint"], json!([0.0, 0.5]), "the other anchor");
}

// spec: DRAW-003
#[test]
fn draw_003_undoing_twice_brings_a_dragged_end_back() {
    let mut all: Vec<Value> = serde_json::from_str::<Value>(&bound_boxes()).unwrap()["elements"].as_array().unwrap().clone();
    all.push(shape("far", "rectangle", (600.0, 500.0), (80.0, 60.0)));
    let text = json_text(&all);
    let (mut h, mut d) = shown("a.excalidraw", &text);
    let file = lines(&Scene::from_file_text(Path::new("a.excalidraw"), &text).unwrap());
    assert_eq!(lines(&d.scene), file);
    d.ed.selection = vec!["line0".into()];
    h.settle(&mut d);
    // from the left side of boxb to its top
    let grab = H::screen(&d, Pos2::new(294.0, 20.0));
    let to = H::screen(&d, Pos2::new(350.0, 0.0));
    drag(&mut h, &mut d, grab, to);
    assert_eq!(end_of(&d, "line0", false), Pos2::new(350.0, 0.0), "the end snapped");
    let dragged = lines(&d.scene);
    edit_elsewhere(&mut h, &mut d);
    for (step, expected) in [("undo", &dragged), ("undo", &file), ("redo", &dragged), ("redo", &dragged)] {
        h.click(&mut d, step);
        h.settle(&mut d);
        assert_eq!(&lines(&d.scene), expected, "{step}");
    }
}

// spec: DRAW-003
#[test]
fn draw_003_hostile_bindings_never_panic_and_move_nothing_else() {
    let huge = 1e308;
    let odd = [json!({"elementId": "boxa", "fixedPoint": [huge, -huge]}), json!({"elementId": "endless", "fixedPoint": [0.5, 0.5]}), json!({"elementId": null}), json!([1]), json!({"elementId": "boxa", "fixedPoint": [0]})];
    let mut all = vec![shape("boxa", "rectangle", (0.0, 0.0), (100.0, 60.0)), shape("endless", "rectangle", (huge, huge), (huge, huge))];
    for (i, b) in odd.iter().enumerate() {
        all.push(arrow(&format!("odd{i}"), &[(106.0, 30.0), (294.0, 30.0)], b.clone(), b.clone()));
    }
    all.push(json!({"id": "short", "type": "arrow", "x": 0, "y": 0, "points": [[0, 0]], "startBinding": {"elementId": "boxa"}}));
    let text = json_text(&all);
    let (mut h, mut d) = shown("a.excalidraw", &text);
    let points = |d: &DrawingDoc, id: &str| {
        let e = element_of(d, id);
        e.points.iter().map(|p| Pos2::new((e.x + p[0]) as f32, (e.y + p[1]) as f32)).collect::<Vec<_>>()
    };
    let shapes = |d: &DrawingDoc| d.scene.elements.iter().filter(|e| e.kind != "arrow" && e.id != "boxa").map(|e| (e.x, e.y, e.width, e.height)).collect::<Vec<_>>();
    let ids = ["odd0", "odd1", "odd2", "odd3", "odd4", "short"];
    let before: Vec<Vec<Pos2>> = ids.iter().map(|id| points(&d, id)).collect();
    let others = shapes(&d);
    d.ed.selection = vec!["boxa".into()];
    h.settle(&mut d);
    let grab = H::screen(&d, Pos2::new(50.0, 0.0));
    drag(&mut h, &mut d, grab, grab + Vec2::new(30.0, 30.0));
    let by = element_of(&d, "boxa").bounds().min - Pos2::ZERO;
    assert!(by.x > 20.0, "the shape moved: {by:?}");
    assert_eq!(shapes(&d), others, "no other shape moved");
    for e in d.scene.elements.iter().filter(|e| e.kind == "arrow") {
        assert!(e.x.is_finite() && e.y.is_finite() && e.points.iter().all(|p| p[0].is_finite() && p[1].is_finite()), "{}: {:?}", e.id, e.points);
    }
    for (id, old) in ids.into_iter().zip(before) {
        // odd0 and odd4 are bound to "boxa" (their `fixedPoint` is absurd or too short to use), so both their ends go with it;
        // the others are bound to a shape that stays, or to nothing
        let step = if id == "odd0" || id == "odd4" { by } else { Vec2::ZERO };
        let now = points(&d, id);
        assert!(now.len() == old.len() && now.iter().zip(&old).all(|(n, o)| close(*n, *o + step)), "{id}: {old:?} -> {now:?}");
    }
}

// spec: DATA-046
#[test]
fn data_046_decimal_numbers_nobody_touched_are_written_as_they_were_read() {
    // numbers with up to 17 digits, as Excalidraw writes them; about one in seven came back with another last digit before (#1789)
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut number = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        ((seed >> 11) as f64 / (1u64 << 53) as f64 * 4000.0 - 2000.0).to_string()
    };
    let rows: Vec<[String; 4]> = (0..500).map(|_| [number(), number(), number(), number()]).collect();
    // two fields that Shale knows, a point of a line, and a field it does not know
    let elements: Vec<String> = rows.iter().enumerate().map(|(i, [x, y, p, own])| format!(r#"{{"id":"e{i}","type":"arrow","x":{x},"y":{y},"width":1,"height":1,"points":[[0,0],[{p},1]],"customData":{{"own":{own}}}}}"#)).collect();
    let text = format!(r#"{{"type":"excalidraw","version":2,"source":"t","elements":[{}],"appState":{{}},"files":{{}}}}"#, elements.join(","));
    let once = Scene::parse(&text).unwrap().to_json();
    let written: std::collections::HashSet<&str> = once.split(|c: char| c.is_whitespace() || ",:[]{}".contains(c)).collect();
    let lost: Vec<&String> = rows.iter().flatten().filter(|n| !written.contains(n.as_str())).collect();
    assert!(lost.is_empty(), "{} of {} numbers changed, for example {:?}", lost.len(), rows.len() * 4, lost.first());
    assert_eq!(Scene::parse(&once).unwrap().to_json(), once, "saving again changes nothing");
}

/// Two boxes with an arrow between them. A lists it beside an entry of another program that names nothing.
fn listed_arrow() -> String {
    let both = json!([{"id": "stale", "type": "arrow", "later": 1}, {"id": "wire", "type": "arrow"}]);
    let all = [
        with(shape("boxa", "rectangle", (0.0, 0.0), (100.0, 60.0)), "boundElements", both),
        with(shape("boxb", "rectangle", (300.0, 0.0), (100.0, 60.0)), "boundElements", json!([{"id": "wire", "type": "arrow"}])),
        with(shape("boxc", "rectangle", (600.0, 0.0), (100.0, 60.0)), "boundElements", json!([])),
        arrow("wire", &[(106.0, 30.0), (294.0, 30.0)], binding(0, "boxa", [1.0, 0.5]), binding(0, "boxb", [0.0, 0.5])),
    ];
    json_text(&all)
}

fn assert_unbound(d: &DrawingDoc, how: &str) {
    assert!(element_of(d, "wire").is_deleted, "{how}: the arrow is gone");
    assert_eq!(element_of(d, "boxa").extra["boundElements"], json!([{"id": "stale", "type": "arrow", "later": 1}]), "{how}: the other entry stays");
    assert_eq!(element_of(d, "boxb").extra["boundElements"], Value::Null, "{how}");
    assert_eq!(element_of(d, "boxc").extra["boundElements"], json!([]), "{how}: a shape that is not named is not written");
    assert_eq!(element_of(d, "boxc").version, 3, "{how}: nor touched");
}

// spec: DRAW-068
#[test]
fn draw_068_a_deleted_or_erased_arrow_leaves_no_entry_behind_and_undo_gives_the_same_bytes() {
    for how in ["delete", "erase"] {
        let (mut h, mut d) = shown("a.excalidraw", &listed_arrow());
        let before = d.file_text().unwrap();
        let on_arrow = H::screen(&d, Pos2::new(200.0, 30.0));
        if how == "erase" {
            // the keys are the canvas's only while the pointer is over it (DRAW-036)
            h.frame(&mut d, vec![Event::PointerMoved(on_arrow)]);
            h.key(&mut d, egui::Key::E, Modifiers::NONE);
        }
        h.click_at(&mut d, on_arrow);
        if how == "delete" {
            h.key(&mut d, egui::Key::Delete, Modifiers::NONE);
        }
        h.settle(&mut d);
        assert_unbound(&d, how);
        h.click(&mut d, "undo");
        h.settle(&mut d);
        assert_eq!(d.file_text().unwrap(), before, "{how}: one undo step, the same bytes");
    }
}
