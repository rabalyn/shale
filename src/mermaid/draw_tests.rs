use super::*;
use crate::mermaid::helper::{layout, Request, Response};
use crate::mermaid::paint::{Item, PaintList};
use crate::mermaid::theme::Colors;
use eframe::egui;

/// What the painter makes of `list` in a column of `width` points, run in a headless window.
fn painted(list: &PaintList, width: f32) -> (Vec<Shape>, Rect) {
    let ctx = egui::Context::default();
    let mut out = None;
    let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let size = fit(list, width);
            let rect = Rect::from_min_size(ui.cursor().min, size);
            out = Some((shapes(list, rect, ui), rect));
        });
    });
    frame.textures_delta.clear();
    out.expect("a frame ran")
}

fn drawn(text: &str) -> PaintList {
    match layout(&Request { text: text.to_string(), colors: Colors::light() }) {
        Response::Drawn(list) => list,
        Response::Failed(why) => panic!("{why}"),
    }
}

fn texts_of(shapes: &[Shape]) -> Vec<String> {
    shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

// spec: MERM-007
#[test]
fn merm_007_a_diagram_is_as_wide_as_the_column_allows_and_no_wider_than_its_own_size() {
    let list = PaintList { width: 400.0, height: 200.0, items: vec![] };
    assert_eq!(fit(&list, 1000.0), Vec2::new(400.0, 200.0));
    assert_eq!(fit(&list, 200.0), Vec2::new(200.0, 100.0));
}

// spec: MERM-024, MERM-017, MERM-001
#[test]
fn merm_024_the_painter_makes_a_shape_for_each_item_and_the_labels_as_galleys() {
    let list = drawn("flowchart LR\n  A[Start] --> B[End]\n");
    let (shapes, rect) = painted(&list, 2000.0);
    assert!(rect.width() > 50.0);
    let texts = texts_of(&shapes);
    assert!(texts.iter().any(|t| t == "Start") && texts.iter().any(|t| t == "End"), "{texts:?}");
    assert!(shapes.len() >= list.items.len(), "{} shapes for {} items", shapes.len(), list.items.len());
}

// spec: MERM-024
#[test]
fn merm_024_a_pie_is_painted_as_meshes_and_a_dashed_edge_as_dashes() {
    let (shapes, _) = painted(&drawn("pie\n  \"a\" : 3\n  \"b\" : 1\n"), 2000.0);
    assert!(shapes.iter().filter(|s| matches!(s, Shape::Mesh(_))).count() >= 2, "a mesh for each slice");
    let (shapes, _) = painted(&drawn("flowchart LR\n  A -.-> B\n"), 2000.0);
    assert!(shapes.iter().any(|s| matches!(s, Shape::LineSegment { .. })), "the dashes of the dotted edge are segments");
}

// spec: MERM-024
#[test]
fn merm_024_a_label_wider_than_its_clip_is_made_smaller_and_then_cut_so_it_stays_in_its_node() {
    let long = "A very long label that does not fit in its node at all";
    let list = PaintList {
        width: 300.0,
        height: 40.0,
        items: vec![Item::Text { x: 100.0, y: 20.0, text: long.to_string(), size: 14.0, bold: false, italic: false, mono: false, color: Rgba::opaque(0, 0, 0), align: Align::Center, clip: Some(60.0) }],
    };
    let (shapes, rect) = painted(&list, 300.0);
    let galley = shapes.iter().find_map(|s| if let Shape::Text(t) = s { Some(t.galley.clone()) } else { None }).expect("the text");
    assert!(galley.size().x <= 60.5, "{}", galley.size().x);
    assert!(galley.text().ends_with('…') || galley.size().x <= 60.5);
    assert!(rect.width() == 300.0);
    // a short label is not touched
    let short = PaintList { items: vec![Item::Text { x: 10.0, y: 20.0, text: "ok".into(), size: 14.0, bold: false, italic: false, mono: false, color: Rgba::opaque(0, 0, 0), align: Align::Left, clip: Some(60.0) }], ..list };
    assert_eq!(texts_of(&painted(&short, 300.0).0), vec!["ok".to_string()]);
}

// spec: MERM-024
#[test]
fn merm_024_a_bold_label_is_drawn_twice_and_a_right_aligned_one_ends_at_its_anchor() {
    let item = |bold, align| Item::Text { x: 100.0, y: 20.0, text: "Name".into(), size: 14.0, bold, italic: false, mono: false, color: Rgba::opaque(0, 0, 0), align, clip: None };
    let one = |bold, align| painted(&PaintList { width: 300.0, height: 40.0, items: vec![item(bold, align)] }, 300.0).0;
    assert_eq!(one(false, Align::Left).len(), 1);
    assert_eq!(one(true, Align::Left).len(), 2);
    let right = one(false, Align::Right);
    let Shape::Text(t) = &right[0] else { panic!("text") };
    assert!((t.pos.x + t.galley.size().x - 100.0 - 0.0).abs() < 25.0 + 1.0 && t.pos.x < 100.0);
}
