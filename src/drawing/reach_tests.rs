//! A file with extreme numbers opens with a usable view, and keeps those numbers as they are (DRAW-047). (A child module of
//! `drawing`.)

use super::ui_tests::H;
use super::*;
use crate::diagram_canvas::{fit_rect, Camera, REACH};
use eframe::egui::{Event, Modifiers, PointerButton};

const HUGE: f64 = 1e308;

fn rect_of(id: &str, x: Value, y: Value, w: Value, h: Value) -> Value {
    json!({"id": id, "type": "rectangle", "x": x, "y": y, "width": w, "height": h, "version": 3, "groupIds": [], "backgroundColor": "#a5d8ff"})
}

fn with(mut element: Value, key: &str, value: Value) -> Value {
    element[key] = value;
    element
}

/// What lies out of reach or is no number: none of it is shown, all of it is kept.
fn far() -> Vec<Value> {
    let line = |id: &str, points: Value| json!({"id": id, "type": "line", "x": 0, "y": 0, "width": 1, "height": 1, "points": points});
    vec![
        rect_of("far", json!(HUGE), json!(-HUGE), json!(10), json!(10)),
        rect_of("wide", json!(0), json!(0), json!(HUGE), json!(HUGE)),
        with(rect_of("turned", json!(0), json!(0), json!(10), json!(10)), "angle", json!(HUGE)),
        rect_of("texts", json!("NaN"), json!("Infinity"), json!("-Infinity"), json!(null)),
        with(rect_of("seeds", json!(HUGE), json!(0), json!(1), json!(1)), "seed", json!("NaN")),
        line("points", json!([[0, 0], [HUGE, -HUGE]])),
        line("odd-points", json!([[0, 0], ["NaN", null]])),
        with(rect_of("label", json!("NaN"), json!(0), json!(20), json!(20)), "containerId", json!("far")),
        with(with(rect_of("farTexts", json!(-HUGE), json!(0), json!(20), json!(20)), "type", json!("text")), "text", json!("far")),
    ]
}

/// A normal shape, one with absurd styles and one huge but within reach, dashed.
fn near() -> Vec<Value> {
    let near = rect_of("near", json!(0), json!(0), json!(100), json!(60));
    let styled = with(with(with(rect_of("styled", json!(200), json!(0), json!(100), json!(60)), "strokeWidth", json!(HUGE)), "roughness", json!(HUGE)), "strokeStyle", json!("dashed"));
    let words = json!({"id": "wordText", "type": "text", "x": 0, "y": 100, "width": 60, "height": 25, "text": "words", "fontSize": HUGE, "strokeWidth": "NaN", "opacity": null});
    vec![near, styled, words]
}

fn json_text(elements: &[Value]) -> String {
    json!({"type": "excalidraw", "version": 2, "source": "other", "elements": elements}).to_string()
}

fn markdown_text(elements: &[Value]) -> String {
    format!("---\n\nexcalidraw-plugin: parsed\ntags: [excalidraw]\n\n---\n# Excalidraw Data\n\n## Text Elements\n%%\n## Drawing\n```json\n{}\n```\n%%\n", json_text(elements))
}

fn canvas_text(normal: bool) -> String {
    let node = |id: &str, x: Value, y: Value, w: Value| json!({"id": id, "type": "text", "text": id, "x": x, "y": y, "width": w, "height": 60});
    let mut nodes = vec![node("far", json!(HUGE), json!(-HUGE), json!(100)), node("other", json!(-HUGE), json!(HUGE), json!(HUGE))];
    if normal {
        nodes.push(node("near", json!(0), json!(0), json!(100)));
        nodes.push(node("texts", json!("NaN"), json!(null), json!("Infinity")));
    }
    let edges = json!([{"id": "e", "fromNode": "far", "toNode": "other"}]);
    json!({"nodes": nodes, "edges": edges}).to_string()
}

fn files(normal: bool) -> [(&'static str, String); 3] {
    let mut all = far();
    if normal {
        all.extend(near());
    }
    [("a.excalidraw", json_text(&all)), ("a.excalidraw.md", markdown_text(&all)), ("a.canvas", canvas_text(normal))]
}

fn shown(name: &str, text: &str) -> (H, DrawingDoc) {
    let mut h = H::new();
    let mut d = DrawingDoc::new(PathBuf::from(name), text);
    assert_eq!(d.error, None, "{name}");
    h.settle(&mut d);
    (h, d)
}

fn assert_usable(name: &str, step: &str, d: &DrawingDoc) {
    let c = &d.ed.camera;
    assert!(c.offset.x.is_finite() && c.offset.y.is_finite() && c.zoom >= 0.1 && c.zoom <= 10.0, "{name} after {step}: {:?} {}", c.offset, c.zoom);
}

fn canvas_of(d: &DrawingDoc) -> Rect {
    d.ed.ui_rects.iter().rev().find(|r| r.0 == "canvas").unwrap().1
}

/// Press at `from` (on screen), move to `to` and let go.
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

fn element_of<'a>(d: &'a DrawingDoc, id: &str) -> &'a Element {
    d.scene.elements.iter().find(|e| e.id == id).unwrap()
}

// spec: DRAW-047
#[test]
fn draw_047_a_file_with_extreme_numbers_opens_with_a_usable_view() {
    for normal in [true, false] {
        for (name, text) in files(normal) {
            let (mut h, mut d) = shown(name, &text);
            assert_usable(name, "opening", &d);
            let canvas = canvas_of(&d);
            let over = if normal {
                let over = H::screen(&d, Pos2::new(50.0, 30.0));
                assert!(canvas.contains(over), "{name}: the normal shape is in the canvas: {over:?} {canvas:?}");
                over
            } else {
                assert!(canvas.contains(H::screen(&d, Pos2::ZERO)), "{name}: the origin is in view");
                canvas.center()
            };
            h.frame(&mut d, vec![Event::PointerMoved(over)]);
            h.click(&mut d, "zoom-in");
            drag(&mut h, &mut d, over, over + Vec2::new(30.0, 20.0));
            assert_usable(name, "a drag", &d);
            for event in [
                Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: Vec2::new(0.0, 5.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Wheel },
                Event::Zoom(1e30),
                Event::Zoom(f32::INFINITY),
                Event::Zoom(f32::NAN),
                Event::Zoom(0.0),
            ] {
                h.frame(&mut d, vec![Event::PointerMoved(canvas.center()), event]);
                h.settle(&mut d);
                assert_usable(name, "the wheel", &d);
            }
            h.click(&mut d, "fit");
            h.settle(&mut d);
            assert_usable(name, "Fit", &d);
        }
    }
}

/// The elements a saved file holds, read as plain JSON.
fn saved(d: &DrawingDoc) -> Vec<Value> {
    let text = d.file_text().unwrap();
    let json = text.split_once("```json\n").map_or(text.as_str(), |(_, rest)| rest.split_once("\n```").unwrap().0);
    let value: Value = serde_json::from_str(json).unwrap();
    value["elements"].as_array().unwrap().clone()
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

fn assert_far_kept(name: &str, step: &str, d: &DrawingDoc) {
    let written = saved(d);
    for element in far() {
        let found = written.iter().find(|e| e["id"] == element["id"]).unwrap_or_else(|| panic!("{name} {step}: {} is gone", element["id"]));
        for (key, value) in element.as_object().unwrap() {
            assert!(same(&found[key], value), "{name} {step}: {} {key}: {} != {value}", element["id"], found[key]);
        }
        assert_ne!(found["isDeleted"], json!(true), "{name} {step}: {}", element["id"]);
    }
}

// spec: DRAW-047
#[test]
fn draw_047_extreme_numbers_are_written_back_as_they_were() {
    let files = files(true);
    for (name, text) in &files[..2] {
        let (mut h, mut d) = shown(name, text);
        assert_far_kept(name, "opening", &d);
        for element in near() {
            let found = saved(&d).into_iter().find(|e| e["id"] == element["id"]).unwrap();
            for (key, value) in element.as_object().unwrap() {
                assert!(same(&found[key], value), "{name}: {} {key}: {} != {value}", element["id"], found[key]);
            }
        }
        let grab = H::screen(&d, Pos2::new(50.0, 0.0));
        drag(&mut h, &mut d, grab, grab + Vec2::new(30.0, 30.0));
        assert!(element_of(&d, "near").x > 20.0, "{name}: the normal shape moves: {}", element_of(&d, "near").x);
        assert_far_kept(name, "a move", &d);
        let empty = H::screen(&d, Pos2::new(400.0, 300.0));
        h.frame(&mut d, vec![Event::PointerMoved(empty)]);
        h.key(&mut d, egui::Key::A, Modifiers::COMMAND);
        h.settle(&mut d);
        let mut selected = d.ed.selection.clone();
        selected.sort();
        assert_eq!(selected, ["near", "styled", "wordText"], "{name}: only what is shown is selected");
        let grab = H::screen(&d, element_of(&d, "near").bounds().center_top());
        drag(&mut h, &mut d, grab, grab + Vec2::new(20.0, 20.0));
        assert_far_kept(name, "moving all", &d);
        let corner = H::screen(&d, d.selection_bounds().unwrap().max) + Vec2::splat(4.0);
        drag(&mut h, &mut d, corner, corner + Vec2::new(60.0, 60.0));
        assert_far_kept(name, "a resize", &d);
        d.duplicate_selection();
        h.settle(&mut d);
        assert_far_kept(name, "a duplicate", &d);
        d.delete_selection();
        h.settle(&mut d);
        assert_far_kept(name, "a delete", &d);
        d.undo();
        d.undo();
        d.redo();
        h.settle(&mut d);
        assert_far_kept(name, "undo and redo", &d);
        d.ed.selection.clear();
        d.auto_arrange();
        d.spread_shapes(1.5);
        h.settle(&mut d);
        assert_far_kept(name, "arranging", &d);
        assert!(d.scene.shown().all(|e| e.x.is_finite() && e.bounds().is_finite()), "{name}");
    }
}

// spec: DRAW-047
#[test]
fn draw_047_an_embed_and_the_exports_draw_a_file_with_extreme_numbers() {
    for normal in [true, false] {
        for (name, text) in files(normal) {
            let scene = Scene::from_file_text(Path::new(name), &text).unwrap();
            let ctx = egui::Context::default();
            crate::theme::install_fonts(&ctx);
            let mut out = ctx.run_ui(Default::default(), |ui| {
                paint_thumbnail(ui.painter(), &scene, Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 200.0)), false, &crate::drawing::pictures::Pictures::new());
            });
            out.textures_delta.clear();
            let _ = crate::site_export::svg::scene_svg(&scene, &Default::default(), &|_| None);
            let opts = crate::pdf::export::ExportOptions::for_drawing(&scene);
            let pdf = crate::pdf::export::export_drawing(&scene, "Far", &opts, &Default::default());
            // a `.canvas` with no normal card has nothing to export
            assert_eq!(pdf.is_ok(), normal, "{name}: {:?}", pdf.err());
            let dir = test_dir::TestDir::new("draw047");
            std::fs::write(dir.join(name), &text).unwrap();
            let vault = crate::vault::Vault::open(&dir).unwrap();
            let note = format!("![[{name}]]\n");
            crate::pdf::export::export_note(&vault, Path::new("Note.md"), &note, &crate::pdf::export::ExportOptions::for_note()).unwrap();
        }
    }
}

// spec: DRAW-047
#[test]
fn draw_047_the_view_is_finite_for_any_content() {
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
    let corners = [f32::NAN, f32::INFINITY, -f32::INFINITY, 1e30, -1e30, REACH * 2.0, f32::MAX];
    for v in corners {
        for content in [Rect::from_min_max(Pos2::new(v, v), Pos2::new(v, v)), Rect::from_min_max(Pos2::ZERO, Pos2::new(v, 1.0))] {
            let view = fit_rect(content, screen, 16.0, 1.5);
            assert!(view.zoom > 0.0 && view.to_screen(Pos2::ZERO).is_finite() && view.to_world(screen.center()).is_finite(), "{content:?}");
            let mut camera = Camera::default();
            camera.fit_once(screen, || Some(content));
            camera.pan(Vec2::splat(v));
            camera.zoom_at(screen, screen.center(), v);
            assert!(camera.offset.x.is_finite() && camera.offset.y.is_finite() && camera.zoom.is_finite(), "{content:?}: {:?}", camera.offset);
        }
    }
    let wide = fit_rect(Rect::from_min_max(Pos2::new(-REACH, -REACH), Pos2::new(REACH, REACH)), Rect::from_min_size(Pos2::ZERO, Vec2::ZERO), 0.0, 1.0);
    assert!(wide.zoom > 0.0);
}

// spec: DRAW-047
#[test]
fn draw_047_a_very_long_dashed_line_is_drawn_solid() {
    for style in ["dashed", "dotted", "sparsedots", "longdash", "dashdot"] {
        let count = |length: f32| {
            let mut out = Vec::new();
            stroke_shapes(vec![Pos2::ZERO, Pos2::new(length, 0.0)], Stroke::new(1.0, Color32::BLACK), style, &mut out);
            out.len()
        };
        assert!(count(100.0) > 1, "{style}");
        assert_eq!(count(1e8), 1, "{style}");
    }
}

// spec: DRAW-047
#[test]
fn draw_047_what_is_set_replaces_what_was_no_number() {
    let text = json_text(&[with(rect_of("a", json!(0), json!(0), json!(5), json!(5)), "strokeWidth", json!("thick"))]);
    let mut scene = Scene::parse(&text).unwrap();
    assert!(scene.to_json().contains("\"thick\""));
    scene.elements[0].stroke_width = 4.0;
    assert!(!scene.to_json().contains("\"thick\""));
    assert_eq!(Scene::parse(&scene.to_json()).unwrap().elements[0].stroke_width, 4.0);
}

/// A drawing with a box and an arrow bound to it near the edge of the reach.
fn at_the_edge() -> (H, DrawingDoc) {
    let boxed = with(rect_of("box", json!(9_800_000.0), json!(0), json!(100), json!(60)), "boundElements", json!([{"id": "a", "type": "arrow"}]));
    let words = json!({"id": "wordText", "type": "text", "x": 9_800_000.0, "y": 200, "width": 60, "height": 25, "text": "words", "fontSize": 20});
    let arrow = json!({"id": "a", "type": "arrow", "x": 9_799_900.0, "y": 30, "width": 100, "height": 0, "points": [[0, 0], [100, 0]], "endBinding": {"elementId": "box", "fixedPoint": [0.0, 0.5], "focus": 0, "gap": 1}});
    shown("edge.excalidraw", &json_text(&[boxed, words, arrow]))
}

fn assert_held(step: &str, d: &DrawingDoc, id: &str) {
    let e = element_of(d, id);
    assert!(e.in_reach() && !e.is_deleted, "{step}: {id} {:?}", e.bounds());
}

/// Drag from the world point `from` by more than the reach, to the lower right.
fn drag_far(h: &mut H, d: &mut DrawingDoc, from: Pos2) {
    let from = H::screen(d, from);
    drag(h, d, from, from + Vec2::splat(3e7));
}

// spec: DRAW-047
#[test]
fn draw_047_a_hand_stops_at_the_edge() {
    let (mut h, mut d) = at_the_edge();
    drag_far(&mut h, &mut d, Pos2::new(9_800_050.0, 0.0));
    assert_held("a move", &d, "box");
    assert!(element_of(&d, "box").x > 9_850_000.0, "{}", element_of(&d, "box").x);
    let binding = |d: &DrawingDoc| element_of(d, "a").extra["endBinding"]["elementId"].clone();
    assert_eq!(binding(&d), "box", "a move");

    let (mut h, mut d) = at_the_edge();
    d.ed.selection = vec!["box".into()];
    h.settle(&mut d);
    let corner = d.selection_bounds().unwrap().max;
    drag_far(&mut h, &mut d, corner);
    assert_held("a resize", &d, "box");
    assert!(element_of(&d, "box").width > 10_000.0, "a resize");
    assert_eq!(binding(&d), "box", "a resize");

    let (mut h, mut d) = at_the_edge();
    d.ed.selection = vec!["wordText".into()];
    h.settle(&mut d);
    let corner = d.selection_bounds().unwrap().max;
    drag_far(&mut h, &mut d, corner);
    assert_held("a text resize", &d, "wordText");

    let (mut h, mut d) = at_the_edge();
    d.ed.selection = vec!["box".into(), "wordText".into()];
    h.settle(&mut d);
    let corner = d.selection_bounds().unwrap().max;
    drag_far(&mut h, &mut d, corner);
    assert_held("a scale", &d, "box");
    assert_held("a scale", &d, "wordText");

    for tool in [Tool::Rectangle, Tool::Arrow, Tool::Text] {
        let (mut h, mut d) = at_the_edge();
        let count = d.scene.elements.len();
        d.ed.tool = tool;
        if tool == Tool::Text {
            let at = canvas_of(&d).center();
            d.ed.camera.offset = Vec2::splat(-2e7);
            drag(&mut h, &mut d, at, at);
        } else {
            drag_far(&mut h, &mut d, Pos2::new(9_800_000.0, 400.0));
        }
        assert_eq!(d.scene.elements.len(), count + 1, "{tool:?}");
        let new = d.scene.elements.last().unwrap().id.clone();
        assert_held("a new item", &d, &new);
    }

    // the end of an arrow, by its handle
    let (mut h, mut d) = at_the_edge();
    d.ed.selection = vec!["a".into()];
    h.settle(&mut d);
    drag_far(&mut h, &mut d, Pos2::new(9_799_900.0, 30.0));
    assert_held("an arrow end", &d, "a");

    let text = json_text(&[rect_of("last", json!(9_999_890.0), json!(0), json!(100), json!(60))]);
    let (mut h, mut d) = shown("edge.excalidraw", &text);
    d.ed.selection = vec!["last".into()];
    d.duplicate_selection();
    h.settle(&mut d);
    assert!(d.scene.elements.iter().all(Element::in_reach), "a duplicate");

    // a line across the whole area, whose second point is farther from its first than the reach
    let line = json!({"id": "l", "type": "line", "x": 9_000_000.0, "y": 0, "width": 18_000_000.0, "height": 0, "points": [[0, 0], [-18_000_000.0, 0]]});
    let (_, d) = shown("edge.excalidraw", &json_text(&[line]));
    assert_held("a long line", &d, "l");
}

// spec: DRAW-047
#[test]
fn draw_047_an_arrow_keeps_its_binding_to_a_shape_out_of_reach() {
    let near = with(rect_of("near", json!(0), json!(0), json!(100), json!(60)), "boundElements", json!([{"id": "a", "type": "arrow"}]));
    let far = with(rect_of("far", json!(HUGE), json!(0), json!(100), json!(60)), "boundElements", json!([{"id": "a", "type": "arrow"}]));
    let bind = |id: &str, fx: f64| json!({"elementId": id, "fixedPoint": [fx, 0.5], "focus": 0, "gap": 1});
    let arrow = json!({"id": "a", "type": "arrow", "x": 100, "y": 30, "width": 200, "height": 0, "points": [[0, 0], [200, 0]], "startBinding": bind("near", 1.0), "endBinding": bind("far", 0.0)});
    let (mut h, mut d) = shown("a.excalidraw", &json_text(&[near, far, arrow]));
    let end = |d: &DrawingDoc| {
        let a = element_of(d, "a");
        let p = a.points[a.points.len() - 1];
        (a.x + p[0], a.y + p[1], a.extra["endBinding"]["elementId"].clone())
    };
    let was = end(&d);
    let check = |step: &str, d: &DrawingDoc| assert_eq!(end(d), was, "{step}");
    d.ed.selection = vec!["a".into()];
    d.delete_selection();
    d.undo();
    h.settle(&mut d);
    check("undo of another edit", &d);
    d.ed.selection.clear();
    let grab = H::screen(&d, Pos2::new(50.0, 0.0));
    drag(&mut h, &mut d, grab, grab + Vec2::new(40.0, 40.0));
    assert!(element_of(&d, "near").x > 20.0 && element_of(&d, "a").x > 120.0, "the near end follows");
    check("a move of the other shape", &d);
    d.undo();
    h.settle(&mut d);
    check("undo", &d);
    d.redo();
    h.settle(&mut d);
    check("redo", &d);
    d.auto_arrange();
    h.settle(&mut d);
    check("arranging", &d);
    // even when a shape that was in reach is out of it later
    d.scene.elements.iter_mut().find(|e| e.id == "near").unwrap().x = HUGE;
    d.update_bindings();
    assert_eq!(element_of(&d, "a").extra["startBinding"]["elementId"], "near");
}

// spec: DRAW-047
#[test]
fn draw_047_a_label_out_of_reach_goes_with_its_shape() {
    let label = with(with(rect_of("theLabel", json!("NaN"), json!(0), json!(20), json!(20)), "type", json!("text")), "containerId", json!("near"));
    let near = with(rect_of("near", json!(0), json!(0), json!(100), json!(60)), "boundElements", json!([{"id": "theLabel", "type": "text"}]));
    let (mut h, mut d) = shown("a.excalidraw", &json_text(&[near, label]));
    d.ed.selection = vec!["near".into()];
    d.duplicate_selection();
    h.settle(&mut d);
    let copy = d.ed.selection[0].clone();
    let labels = saved(&d).into_iter().filter(|e| e["x"] == "NaN" && e["isDeleted"] != true).map(|e| e["containerId"].clone()).collect::<Vec<_>>();
    assert_eq!(labels, [json!("near"), json!(copy)]);
    d.ed.selection = vec!["near".into()];
    d.delete_selection();
    h.settle(&mut d);
    assert!(element_of(&d, "theLabel").is_deleted);
}

// spec: DRAW-047
#[test]
fn draw_047_a_line_width_and_a_letter_size_are_drawn_within_limits() {
    let sized = |id: &str, v: f64| json!({"id": id, "type": "text", "x": 0, "y": 0, "width": 1, "height": 1, "text": "t", "strokeWidth": v, "fontSize": v});
    let scene = Scene::parse(&json_text(&[sized("huge", HUGE), sized("below", -5.0)])).unwrap();
    let drawn: Vec<(f32, f32)> = scene.elements.iter().map(|e| (e.line_width(), e.letter_size())).collect();
    assert_eq!(drawn, [(1000.0, 1000.0), (0.0, 0.0)]);
}

// spec: DRAW-047
#[test]
fn draw_047_a_huge_roughness_is_painted_near_its_shape() {
    let rough = with(with(rect_of("a", json!(0), json!(0), json!(100), json!(60)), "roughness", json!(1e6)), "strokeColor", json!("#000000"));
    let scene = Scene::parse(&json_text(&[rough])).unwrap();
    let ctx = egui::Context::default();
    let mut painted = Vec::new();
    let mut out = ctx.run_ui(Default::default(), |ui| {
        let view = View { origin: Pos2::ZERO, offset: Vec2::ZERO, zoom: 1.0 };
        painted.clear();
        paint_element(ui.painter(), &scene.elements[0], &view, false, &crate::drawing::pictures::Pictures::new(), None, &mut painted);
    });
    out.textures_delta.clear();
    assert!(!painted.is_empty());
    let near = Rect::from_min_max(Pos2::new(-500.0, -500.0), Pos2::new(600.0, 560.0));
    for shape in &painted {
        let at = shape.visual_bounding_rect();
        assert!(near.contains_rect(at), "{at:?}");
    }
}

fn text_of(id: &str, x: f64, w: f64) -> Value {
    json!({"id": id, "type": "text", "x": x, "y": 0, "width": w, "height": 999, "text": "words", "fontSize": 20})
}

// spec: DRAW-047
#[test]
fn draw_047_measuring_texts_again_leaves_one_out_of_reach_as_it_is() {
    let (mut h, mut d) = shown("a.excalidraw", &json_text(&[text_of("near", 0.0, 999.0), text_of("far", 1e8, 999.0)]));
    d.remeasure_free_text = true;
    h.settle(&mut d);
    assert!(element_of(&d, "near").width < 999.0, "the text in reach is measured");
    let far = element_of(&d, "far");
    assert_eq!((far.width, far.height), (999.0, 999.0));
}

// spec: DRAW-047
#[test]
fn draw_047_a_label_of_a_shape_out_of_reach_stays_as_it_is() {
    let far = with(rect_of("far", json!(1e8), json!(0), json!(100), json!(60)), "boundElements", json!([{"id": "theLabel", "type": "text"}]));
    let label = with(text_of("theLabel", 0.0, 999.0), "containerId", json!("far"));
    let (_, d) = shown("a.excalidraw", &json_text(&[far, label]));
    let l = element_of(&d, "theLabel");
    assert!(!l.is_deleted, "the label is not taken for one without a shape");
    assert_eq!((l.x, l.y, l.width, l.height), (0.0, 0.0, 999.0, 999.0));
}

// spec: DRAW-047
#[test]
fn draw_047_an_arrow_out_of_reach_does_not_follow_its_shape() {
    let boxed = with(rect_of("box", json!(100), json!(0), json!(100), json!(60)), "boundElements", json!([{"id": "near", "type": "arrow"}, {"id": "far", "type": "arrow"}]));
    let arrow =
        |id: &str, angle: f64| json!({"id": id, "type": "arrow", "x": 0, "y": 30, "width": 100, "height": 0, "angle": angle, "points": [[0, 0], [100, 0]], "endBinding": {"elementId": "box", "fixedPoint": [0.0, 0.5], "focus": 0, "gap": 1}});
    let (_, mut d) = shown("a.excalidraw", &json_text(&[boxed, arrow("near", 0.0), arrow("far", 1e9)]));
    d.scene.elements.iter_mut().find(|e| e.id == "box").unwrap().x += 50.0;
    d.update_bindings();
    assert_eq!(element_of(&d, "near").points[1], [150.0, 0.0], "the arrow in reach follows");
    assert_eq!(element_of(&d, "far").points, [[0.0, 0.0], [100.0, 0.0]]);
}

// spec: DRAW-047
#[test]
fn draw_047_spreading_puts_no_shape_out_of_reach() {
    let boxes = [rect_of("left", json!(-9_000_000.0), json!(0), json!(100), json!(60)), rect_of("right", json!(9_000_000.0), json!(0), json!(100), json!(60))];
    let (_, mut d) = shown("a.excalidraw", &json_text(&boxes));
    d.spread_shapes(1.5);
    assert!(d.ed.layout_msg.as_deref().is_some_and(|m| m.starts_with("Spread ")), "{:?}", d.ed.layout_msg);
    assert!(d.scene.live().all(Element::in_reach), "{:?}", d.scene.bounds());
    assert_eq!(d.scene.shown().count(), 2);
}

/// An empty drawing with `tool`, looking at a place beyond the reach; the middle of the canvas on screen.
fn beyond_the_edge(tool: Tool) -> (H, DrawingDoc, Pos2) {
    let (h, mut d) = shown("a.excalidraw", &json_text(&[]));
    d.ed.tool = tool;
    d.ed.camera.offset = Vec2::splat(-2e7);
    let at = canvas_of(&d).center();
    (h, d, at)
}

// spec: DRAW-047
#[test]
fn draw_047_a_drag_that_starts_beyond_the_edge_leaves_nothing_out_of_reach() {
    for tool in [Tool::Rectangle, Tool::Arrow] {
        let (mut h, mut d, at) = beyond_the_edge(tool);
        drag(&mut h, &mut d, at, at + Vec2::splat(50.0));
        assert!(d.scene.live().all(Element::in_reach), "{tool:?}: {:?}", d.scene.live().map(Element::bounds).collect::<Vec<_>>());
    }
}

// spec: DRAW-047
#[test]
fn draw_047_a_click_beyond_the_edge_puts_the_item_within_reach() {
    let (mut h, mut d, at) = beyond_the_edge(Tool::Rectangle);
    drag(&mut h, &mut d, at, at);
    assert_eq!(d.scene.live().count(), 1);
    assert!(d.scene.live().all(Element::in_reach), "{:?}", d.scene.live().map(Element::bounds).collect::<Vec<_>>());
}
