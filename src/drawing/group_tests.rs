//! Groups (DRAW-024) and fills of concave outlines (DRAW-026) in the drawing editor.

use super::*;
use crate::draw_editor::Document;

/// Three boxes side by side, "a", "b" and "c".
fn three_boxes() -> DrawingDoc {
    let mut d = DrawingDoc::new(PathBuf::from("g.excalidraw"), "");
    for (i, id) in ["a", "b", "c"].iter().enumerate() {
        let mut e = d.new_element("rectangle", Pos2::new(200.0 * i as f32, 0.0));
        e.id = id.to_string();
        e.width = 100.0;
        e.height = 60.0;
        d.scene.elements.push(e);
    }
    d
}

fn picked(d: &DrawingDoc) -> Vec<&str> {
    let mut ids: Vec<&str> = d.ed.selection.iter().map(String::as_str).collect();
    ids.sort_unstable();
    ids
}

fn groups_of<'a>(d: &'a DrawingDoc, id: &str) -> Vec<&'a str> {
    let e = d.scene.elements.iter().find(|e| e.id == id).expect("the element");
    e.extra.get("groupIds").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default()
}

fn group(d: &mut DrawingDoc, ids: &[&str]) {
    d.ed.selection = ids.iter().map(|s| s.to_string()).collect();
    d.group_selection();
}

#[test]
fn draw_024_a_click_on_one_takes_the_group_and_a_double_click_goes_inside() {
    let mut d = three_boxes();
    group(&mut d, &["a", "b"]);
    group(&mut d, &["a", "b", "c"]);
    assert_eq!(groups_of(&d, "a").len(), 2);
    assert_eq!(groups_of(&d, "c"), groups_of(&d, "a")[1..]);
    d.ed.selection.clear();
    d.pick("a", false);
    assert_eq!(picked(&d), ["a", "b", "c"]);
    assert!(d.enter_group("a"));
    assert_eq!(picked(&d), ["a", "b"]);
    assert!(d.enter_group("a"));
    assert_eq!(picked(&d), ["a"]);
    assert!(!d.enter_group("a"), "nothing further in: the double-click edits the text");
    // a click outside the entered group leaves it
    d.pick("c", false);
    assert_eq!(picked(&d), ["a", "b", "c"]);
    d.pick("c", true);
    assert!(d.ed.selection.is_empty(), "Shift takes the whole group away again");
}

#[test]
fn draw_024_ungroup_takes_the_outer_group_first_and_each_step_can_be_undone() {
    let mut d = three_boxes();
    group(&mut d, &["a", "b"]);
    let inner = groups_of(&d, "a")[0].to_string();
    group(&mut d, &["a", "b", "c"]);
    assert!(!d.can_group(), "they are one group already");
    d.ungroup_selection();
    assert_eq!(groups_of(&d, "a"), [inner.as_str()]);
    assert!(groups_of(&d, "c").is_empty());
    d.undo();
    assert_eq!(groups_of(&d, "c").len(), 1);
    d.redo();
    assert!(groups_of(&d, "c").is_empty());
}

#[test]
fn draw_024_a_copy_has_groups_of_its_own_and_labels_are_grouped_with_their_shapes() {
    let mut d = three_boxes();
    d.edit_label("a");
    let label = d.ed.editing_text.take().expect("a label");
    d.scene.elements.iter_mut().find(|e| e.id == label).expect("the label").text = Some("A".into());
    group(&mut d, &["a", "b"]);
    assert_eq!(groups_of(&d, &label), groups_of(&d, "a"));
    d.duplicate_selection();
    assert_eq!(d.ed.selection.len(), 2);
    let copies = d.ed.selection.clone();
    let new = groups_of(&d, &copies[0]).to_vec();
    assert_eq!(new, groups_of(&d, &copies[1]));
    assert_ne!(new, groups_of(&d, "a"));
    let copied_label = d.label_of(&copies[0]).expect("the copied label");
    assert_eq!(groups_of(&d, &copied_label), new);
}

#[test]
fn draw_024_the_eraser_and_delete_take_the_whole_group() {
    let mut d = three_boxes();
    group(&mut d, &["a", "b"]);
    d.snapshot();
    d.erase(Pos2::new(0.0, 30.0), 3.0);
    let left: Vec<&str> = d.scene.live().map(|e| e.id.as_str()).collect();
    assert_eq!(left, ["c"]);
    d.undo();
    d.ed.selection.clear();
    d.pick("b", false);
    d.delete_selection();
    assert_eq!(d.scene.live().count(), 1);
}

#[test]
fn draw_024_groups_of_another_program_survive_a_round_trip() {
    let text = r#"{"type":"excalidraw","version":2,"elements":[
        {"id":"a","type":"rectangle","x":0,"y":0,"width":10,"height":10,"groupIds":["inner","outer"],"customData":{"k":1}},
        {"id":"b","type":"rectangle","x":20,"y":0,"width":10,"height":10,"groupIds":["outer"]}]}"#;
    let mut d = DrawingDoc::new(PathBuf::from("g.excalidraw"), text);
    d.pick("a", false);
    assert_eq!(picked(&d), ["a", "b"]);
    let saved = Scene::parse(&d.scene.to_json()).expect("parses");
    assert_eq!(saved.elements, d.scene.elements);
    assert_eq!(saved.elements[0].extra["groupIds"], json!(["inner", "outer"]));
}

/// The triangles a list of shapes fills, a convex polygon as a fan.
fn filled(shapes: &[Shape]) -> Vec<[Pos2; 3]> {
    let mut out = Vec::new();
    for s in shapes {
        match s {
            Shape::Mesh(m) => out.extend(m.triangles().map(|t| t.map(|i| m.vertices[i as usize].pos))),
            Shape::Path(p) if p.fill != Color32::TRANSPARENT => out.extend((2..p.points.len()).map(|i| [p.points[0], p.points[i - 1], p.points[i]])),
            _ => {}
        }
    }
    out
}

fn inside(p: Pos2, [a, b, c]: [Pos2; 3]) -> bool {
    let side = |a: Pos2, b: Pos2| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
    let (x, y, z) = (side(a, b), side(b, c), side(c, a));
    (x > 0.0 && y > 0.0 && z > 0.0) || (x < 0.0 && y < 0.0 && z < 0.0)
}

#[test]
fn draw_026_a_solid_fill_leaves_the_notch_of_a_concave_outline_empty() {
    // an L: the upper right quarter is outside
    let text = r##"{"type":"excalidraw","elements":[{"id":"l","type":"line","x":0,"y":0,"roughness":0,"fillStyle":"solid","backgroundColor":"#ff0000","points":[[0,0],[50,0],[50,50],[100,50],[100,100],[0,100],[0,0]]}]}"##;
    let scene = Scene::parse(text).expect("parses");
    let ctx = egui::Context::default();
    let view = View { origin: Pos2::ZERO, offset: Vec2::ZERO, zoom: 1.0 };
    let mut shapes = Vec::new();
    let mut out = ctx.run_ui(Default::default(), |ui| paint_element(ui.painter(), &scene.elements[0], &view, false, &Default::default(), None, &mut shapes));
    out.textures_delta.clear();
    let triangles = filled(&shapes);
    let covered = |p: Pos2| triangles.iter().any(|t| inside(p, *t));
    assert!(covered(Pos2::new(20.0, 70.0)) && covered(Pos2::new(70.0, 80.0)));
    assert!(!covered(Pos2::new(70.0, 20.0)) && !covered(Pos2::new(60.0, 40.0)));
}
