//! How a stroke is drawn: the line patterns (solid, dashed, dotted, ...) and the line endings
//! (arrowheads), by the names a diagram file stores. Screen shapes out, nothing format specific.

use super::view::View;
use eframe::egui::{Pos2, Shape, Stroke, Vec2};

/// Stroke patterns offered in the panel: (stored name, label).
pub const STROKE_STYLES: [(&str, &str); 6] = [("solid", "Solid"), ("dashed", "Dashed"), ("dotted", "Dotted"), ("dashdot", "Dash-dot"), ("longdash", "Long dash"), ("sparsedots", "Sparse dots")];

/// All line endings offered in the panel: (stored value, label).
pub const HEADS: [(Option<&str>, &str); 9] = [
    (None, "None"),
    (Some("arrow"), "Arrow (open)"),
    (Some("triangle"), "Triangle (filled)"),
    (Some("triangle_outline"), "Triangle (outline)"),
    (Some("bar"), "Bar"),
    (Some("circle"), "Dot (filled)"),
    (Some("circle_outline"), "Circle (outline)"),
    (Some("diamond"), "Diamond (filled)"),
    (Some("diamond_outline"), "Diamond (outline)"),
];

/// The longest polyline (screen points) that gets a dash pattern.
const LONGEST_PATTERNED: f32 = 200_000.0;

/// Whether the polyline is short enough for dashes: each is a shape of its own, so a line far longer than any screen is drawn solid
/// (DRAW-047). A length that is no number is not short either.
pub fn takes_dashes(points: &[Pos2]) -> bool {
    points.windows(2).map(|w| (w[1] - w[0]).length()).sum::<f32>() <= LONGEST_PATTERNED
}

/// The shapes of the polyline `points` (screen coordinates) in the pattern `style` (a name of
/// `STROKE_STYLES`; any other name is a solid line), added to `out`.
pub fn stroke_shapes(points: Vec<Pos2>, stroke: Stroke, style: &str, out: &mut Vec<Shape>) {
    match if takes_dashes(&points) { style } else { "solid" } {
        "dashed" => out.extend(Shape::dashed_line(&points, stroke, stroke.width * 4.0 + 4.0, stroke.width * 3.0 + 3.0)),
        "dotted" => out.extend(Shape::dotted_line(&points, stroke.color, stroke.width * 2.5 + 3.0, stroke.width * 0.6 + 0.5)),
        "sparsedots" => out.extend(Shape::dotted_line(&points, stroke.color, stroke.width * 5.0 + 8.0, stroke.width * 0.7 + 0.6)),
        "longdash" => out.extend(Shape::dashed_line(&points, stroke, stroke.width * 8.0 + 14.0, stroke.width * 3.0 + 6.0)),
        "dashdot" => out.extend(Shape::dashed_line_with_offset(&points, stroke, &[stroke.width * 5.0 + 10.0, stroke.width * 0.6 + 0.8], &[stroke.width * 2.0 + 4.0, stroke.width * 2.0 + 4.0], 0.0)),
        _ => out.push(Shape::line(points, stroke)),
    }
}

/// The size of a head on a line that is `len` long (world units) and `stroke_width` wide: 45% of the length, at most 14 plus 3 widths. `paint_head`
/// sizes every head with it, and so does `head_cut`.
pub fn head_size(len: f32, stroke_width: f32) -> f32 {
    (len * 0.45).min(14.0 + stroke_width * 3.0)
}

/// How far from its tip anything of a head lies on a line that is `len` long: the back corners of a triangle or the two across
/// of a round head, and half its own stroke. `paint_head` draws within this (DRAW-075).
pub fn head_reach(len: f32, stroke_width: f32) -> f32 {
    let size = head_size(len, stroke_width);
    (size * 1.12).max(2.0 * circle_radius(size, stroke_width)) + stroke_width * 0.5
}

/// How far `stroke_shapes` paints to each side of a line `width` wide: the dots of the dotted patterns are wider than the line.
/// What their radius has on top in screen units is not counted (DRAW-075).
pub fn stroke_reach(width: f32, style: &str) -> f32 {
    width
        * match style {
            "dotted" => 0.6,
            "sparsedots" => 0.7,
            _ => 0.5,
        }
}

/// The radius of a round head of `size`.
fn circle_radius(size: f32, stroke_width: f32) -> f32 {
    (size * 0.3).max(stroke_width * 1.5)
}

/// How far back along the line a head of that name reaches when the line is `len` long: the length of a hollow head (`triangle_outline`,
/// `diamond_outline`, `circle_outline`), which the line is cut back by so that it does not show through; 0 for any other head.
pub fn head_cut(kind: &str, len: f32, stroke_width: f32) -> f32 {
    let size = head_size(len, stroke_width);
    match kind {
        "triangle_outline" | "diamond_outline" => size,
        "circle_outline" => 2.0 * circle_radius(size, stroke_width),
        _ => 0.0,
    }
}

/// Paint a line ending at `tip` of a line that comes from `from` (world coordinates). The names:
/// arrow, triangle, triangle_outline, bar, dot, circle, circle_outline, diamond, diamond_outline.
pub fn paint_head(kind: &str, tip: Pos2, from: Pos2, stroke_width: f32, stroke: Stroke, view: &View, out: &mut Vec<Shape>) {
    let d = tip - from;
    let len = d.length();
    if len < 0.1 {
        return;
    }
    let dir = d / len;
    let perp = Vec2::new(-dir.y, dir.x);
    let size = head_size(len, stroke_width);
    let s = |p: Pos2| view.to_screen(p);
    let fill = stroke.color;
    match kind {
        "triangle" | "triangle_outline" => {
            let back = tip - dir * size;
            let pts = vec![s(tip), s(back + perp * size * 0.5), s(back - perp * size * 0.5)];
            if kind == "triangle" {
                out.push(Shape::convex_polygon(pts, fill, stroke));
            } else {
                out.push(Shape::closed_line(pts, stroke));
            }
        }
        "bar" => {
            out.push(Shape::line_segment([s(tip + perp * size * 0.5), s(tip - perp * size * 0.5)], stroke));
        }
        "dot" | "circle" | "circle_outline" => {
            let r = circle_radius(size, stroke_width);
            let c = s(tip - dir * r);
            if kind == "circle_outline" {
                out.push(Shape::circle_stroke(c, r * view.zoom, stroke));
            } else {
                out.push(Shape::circle_filled(c, r * view.zoom, fill));
            }
        }
        "diamond" | "diamond_outline" => {
            let mid = tip - dir * size * 0.5;
            let pts = vec![s(tip), s(mid + perp * size * 0.3), s(tip - dir * size), s(mid - perp * size * 0.3)];
            if kind == "diamond" {
                out.push(Shape::convex_polygon(pts, fill, stroke));
            } else {
                out.push(Shape::closed_line(pts, stroke));
            }
        }
        _ => {
            // "arrow": open arrowhead
            for a in [0.45f32, -0.45] {
                let (sn, cs) = a.sin_cos();
                let back = Vec2::new(-dir.x * cs + dir.y * sn, -dir.x * sn - dir.y * cs) * size;
                out.push(Shape::line_segment([s(tip), s(tip + back)], stroke));
            }
        }
    }
}
