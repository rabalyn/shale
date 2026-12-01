//! The paint list (MERM-023): the one renderer-neutral drawing of a diagram. The layout helper makes it from the
//! crate's layout (`build.rs`); the screen painter (`draw.rs`) and the exports of the next parts (the PDF writer, the
//! SVG file) read the same list. Nothing here knows egui: it is plain data, in diagram units (1 unit is 1 CSS pixel
//! of the crate's own SVG, so a diagram is as big on screen as Mermaid would make it), with the y axis down.
//!
//! Items are in drawing order: later items are drawn over earlier ones. Curves (rounded corners, ellipse arcs of a
//! cylinder, pie sectors) are not items of their own where a polyline does: [`flatten_quad`] makes the points, so a
//! writer needs only lines, polygons, circles/ellipses, sectors and text.

use serde::{Deserialize, Serialize};

/// A colour as red, green, blue and alpha bytes (not premultiplied).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgba(pub [u8; 4]);

impl Rgba {
    pub const TRANSPARENT: Rgba = Rgba([0, 0, 0, 0]);

    pub fn opaque(r: u8, g: u8, b: u8) -> Rgba {
        Rgba([r, g, b, 255])
    }

    /// The colour as `#rrggbb` (the alpha is left out; an SVG writer adds `fill-opacity` from [`Rgba::alpha`]).
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0[0], self.0[1], self.0[2])
    }

    pub fn alpha(self) -> u8 {
        self.0[3]
    }

    /// The relative luminance in 0..=1 (sRGB weights, no gamma), to choose a readable text colour.
    pub fn luma(self) -> f32 {
        (0.299 * f32::from(self.0[0]) + 0.587 * f32::from(self.0[1]) + 0.114 * f32::from(self.0[2])) / 255.0
    }
}

/// An outline: colour, width in diagram units and an optional dash pattern (dash length, gap length).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub color: Rgba,
    pub width: f32,
    pub dash: Option<[f32; 2]>,
}

/// How a text sits at its anchor (`x`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// One thing to draw.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Item {
    /// A rectangle with rounded corners of `radius` (0 for square ones).
    Rect { x: f32, y: f32, w: f32, h: f32, radius: f32, fill: Option<Rgba>, stroke: Option<Stroke> },
    /// An ellipse (a circle when `rx == ry`).
    Ellipse { cx: f32, cy: f32, rx: f32, ry: f32, fill: Option<Rgba>, stroke: Option<Stroke> },
    /// A closed polygon (also an arrowhead).
    Polygon { points: Vec<[f32; 2]>, fill: Option<Rgba>, stroke: Option<Stroke> },
    /// An open polyline: an edge, a lifeline, a divider.
    Line { points: Vec<[f32; 2]>, stroke: Stroke },
    /// A pie sector: angles in radians, clockwise from the positive x axis (y down).
    Sector { cx: f32, cy: f32, r: f32, start: f32, end: f32, fill: Option<Rgba>, stroke: Option<Stroke> },
    /// One line of text. `y` is the vertical centre of the line, `x` the anchor named by `align`. `clip` is the width
    /// the text may take (a label is never wider than its node): a painter that measures it wider shrinks or cuts it.
    Text { x: f32, y: f32, text: String, size: f32, bold: bool, italic: bool, mono: bool, color: Rgba, align: Align, clip: Option<f32> },
}

/// A diagram: its size and its items.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PaintList {
    pub width: f32,
    pub height: f32,
    pub items: Vec<Item>,
}

impl PaintList {
    /// The texts of the list, in drawing order.
    #[cfg(test)]
    pub fn texts(&self) -> Vec<&str> {
        self.items
            .iter()
            .filter_map(|i| match i {
                Item::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Whether the list draws anything (an empty one is a failed diagram, MERM-019).
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// Points along the quadratic curve from `a` through the control point `c` to `b`, without `a` and with `b`
/// (`steps` segments).
pub fn flatten_quad(a: [f32; 2], c: [f32; 2], b: [f32; 2], steps: usize) -> Vec<[f32; 2]> {
    (1..=steps)
        .map(|k| {
            let t = k as f32 / steps as f32;
            let u = 1.0 - t;
            [u * u * a[0] + 2.0 * u * t * c[0] + t * t * b[0], u * u * a[1] + 2.0 * u * t * c[1] + t * t * b[1]]
        })
        .collect()
}

/// The polyline `points` with its inner corners rounded by quadratic curves of at most `radius` (MERM-023: the crate
/// rounds them only in its private SVG code). A corner never takes more than half of either neighbouring segment, so
/// short segments stay straight.
pub fn round_corners(points: &[[f32; 2]], radius: f32) -> Vec<[f32; 2]> {
    if points.len() < 3 || radius <= 0.0 {
        return points.to_vec();
    }
    let dist = |a: [f32; 2], b: [f32; 2]| ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    let toward = |from: [f32; 2], to: [f32; 2], d: f32| {
        let len = dist(from, to).max(1e-6);
        [from[0] + (to[0] - from[0]) * d / len, from[1] + (to[1] - from[1]) * d / len]
    };
    let mut out = vec![points[0]];
    for k in 1..points.len() - 1 {
        let (prev, here, next) = (points[k - 1], points[k], points[k + 1]);
        let r = radius.min(dist(prev, here) / 2.0).min(dist(here, next) / 2.0);
        if r < 0.5 {
            out.push(here);
            continue;
        }
        let start = toward(here, prev, r);
        let end = toward(here, next, r);
        out.push(start);
        out.extend(flatten_quad(start, here, end, 6));
    }
    out.push(points[points.len() - 1]);
    out
}

/// The triangle of an arrowhead whose tip is at `tip`, pointing along the direction from `from` to `tip`: `len` long
/// and `width` wide at its base.
pub fn arrow_triangle(from: [f32; 2], tip: [f32; 2], len: f32, width: f32) -> Vec<[f32; 2]> {
    let (dx, dy) = (tip[0] - from[0], tip[1] - from[1]);
    let l = (dx * dx + dy * dy).sqrt().max(1e-6);
    let (ux, uy) = (dx / l, dy / l);
    let base = [tip[0] - ux * len, tip[1] - uy * len];
    let (px, py) = (-uy * width / 2.0, ux * width / 2.0);
    vec![tip, [base[0] + px, base[1] + py], [base[0] - px, base[1] - py]]
}

/// The points of an ellipse arc for a pie sector or a cylinder cap: from `start` to `end` radians, `steps` segments.
pub fn arc_points(cx: f32, cy: f32, rx: f32, ry: f32, start: f32, end: f32, steps: usize) -> Vec<[f32; 2]> {
    (0..=steps)
        .map(|k| {
            let a = start + (end - start) * k as f32 / steps as f32;
            [cx + rx * a.cos(), cy + ry * a.sin()]
        })
        .collect()
}

/// The outline of a rectangle with corners rounded by `radius` (at most half of a side), as points: for a writer that
/// has only polygons (the PDF).
pub fn rounded_rect_points(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Vec<[f32; 2]> {
    let r = radius.min(w / 2.0).min(h / 2.0);
    if r < 0.5 {
        return vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    }
    let pi = std::f32::consts::PI;
    let mut out = Vec::new();
    for (cx, cy, from) in [(x + w - r, y + r, -pi / 2.0), (x + w - r, y + h - r, 0.0), (x + r, y + h - r, pi / 2.0), (x + r, y + r, pi)] {
        out.extend(arc_points(cx, cy, r, r, from, from + pi / 2.0, 6));
    }
    out
}

#[cfg(test)]
#[path = "paint_tests.rs"]
mod tests;
