use super::view::View;
use super::{paint_head, stroke_shapes, HEADS, STROKE_STYLES};
use eframe::egui::{Color32, Pos2, Shape, Stroke, Vec2};

fn line() -> Vec<Pos2> {
    vec![Pos2::new(0.0, 0.0), Pos2::new(200.0, 0.0)]
}

fn shapes(style: &str) -> Vec<Shape> {
    let mut out = Vec::new();
    stroke_shapes(line(), Stroke::new(2.0, Color32::BLACK), style, &mut out);
    out
}

// spec: DRAW-023
#[test]
fn draw_023_every_line_pattern_gives_its_own_shapes_and_an_unknown_name_is_solid() {
    let solid = shapes("solid");
    assert_eq!(solid.len(), 1, "a solid line is one shape");
    assert_eq!(shapes("no such pattern"), solid, "an unknown name is solid");
    let mut seen = vec![format!("{solid:?}")];
    for (name, _) in STROKE_STYLES.iter().filter(|s| s.0 != "solid") {
        let out = shapes(name);
        assert!(out.len() > 1, "{name} is cut into pieces: {}", out.len());
        let text = format!("{out:?}");
        assert!(!seen.contains(&text), "{name} differs from the patterns before it");
        seen.push(text);
    }
}

// spec: DRAW-023
#[test]
fn draw_023_each_arrowhead_name_paints_something_and_a_point_paints_nothing() {
    let view = View { origin: Pos2::ZERO, offset: Vec2::ZERO, zoom: 1.0 };
    let stroke = Stroke::new(2.0, Color32::BLACK);
    for value in HEADS.iter().filter_map(|h| h.0) {
        let mut out = Vec::new();
        paint_head(value, Pos2::new(100.0, 0.0), Pos2::ZERO, 2.0, stroke, &view, &mut out);
        assert!(!out.is_empty(), "{value} paints a shape");
        let mut none = Vec::new();
        paint_head(value, Pos2::new(5.0, 5.0), Pos2::new(5.0, 5.0), 2.0, stroke, &view, &mut none);
        assert!(none.is_empty(), "{value}: no direction, no head");
    }
}
