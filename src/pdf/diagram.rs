//! A diagram in the built-in PDF (MERM-010): the paint list drawn as vector paths and text, not as a picture. Rects,
//! ellipses, sectors and polygons are closed paths, lines are open ones (dashed when the stroke says so), and a label is
//! text of the PDF's own font, measured with its own metrics and made smaller or cut when it is wider than its clip
//! width, as the screen painter does (MERM-024).

use super::write::{ascent, natural_height, styled_width, FontKind, Page, Rgba, TextStyle};
use crate::mermaid::export::fit_text;
use crate::mermaid::paint::{arc_points, rounded_rect_points, Align, Item, PaintList, Rgba as Paint, Stroke};

/// A diagram unit is a CSS pixel; a PDF point is 0.75 of one, so a diagram has the size on paper it has in a browser.
pub const POINTS_PER_UNIT: f32 = 0.75;

/// The scale of `list` on a page: its natural size, made smaller (never bigger) to fit the width `cw` and the height
/// `max_h`, with its aspect ratio kept.
pub fn scale(list: &PaintList, cw: f32, max_h: f32) -> f32 {
    let natural = POINTS_PER_UNIT;
    natural.min(cw / list.width.max(1.0)).min(max_h / list.height.max(1.0))
}

fn colour(c: Paint) -> Rgba {
    Rgba(c.0[0], c.0[1], c.0[2], c.0[3])
}

fn stroke_of(s: Option<Stroke>, scale: f32) -> Option<(Rgba, f32)> {
    s.filter(|s| s.color.alpha() > 0 && s.width > 0.0).map(|s| (colour(s.color), (s.width * scale).max(0.3)))
}

fn dash_of(s: Option<Stroke>, scale: f32) -> Option<[f32; 2]> {
    s.and_then(|s| s.dash).map(|[on, off]| [on * scale, off * scale])
}

/// Draw `list` with its top left corner at (`x`, `y`) of `page`, one diagram unit being `scale` points. `sans` and `mono` are
/// the PDF's fonts for the two kinds of label.
pub fn draw(page: &mut Page, list: &PaintList, x: f32, y: f32, scale: f32, sans: FontKind, mono: FontKind) {
    let at = |p: [f32; 2]| [x + p[0] * scale, y + p[1] * scale];
    let shape = |page: &mut Page, pts: &[[f32; 2]], closed: bool, fill: Option<Paint>, stroke: Option<Stroke>| {
        let pts: Vec<[f32; 2]> = pts.iter().map(|p| at(*p)).collect();
        page.dashed_path(&pts, closed, fill.filter(|f| f.alpha() > 0).map(colour), stroke_of(stroke, scale), dash_of(stroke, scale));
    };
    for item in &list.items {
        match item {
            Item::Rect { x, y, w, h, radius, fill, stroke } => shape(page, &rounded_rect_points(*x, *y, *w, *h, *radius), true, *fill, *stroke),
            Item::Ellipse { cx, cy, rx, ry, fill, stroke } => shape(page, &arc_points(*cx, *cy, *rx, *ry, 0.0, std::f32::consts::TAU, 40), true, *fill, *stroke),
            Item::Polygon { points, fill, stroke } => shape(page, points, true, *fill, *stroke),
            Item::Line { points, stroke } => shape(page, points, false, None, Some(*stroke)),
            Item::Sector { cx, cy, r, start, end, fill, stroke } => {
                let mut pts = vec![[*cx, *cy]];
                pts.extend(arc_points(*cx, *cy, *r, *r, *start, *end, 48));
                shape(page, &pts, true, *fill, *stroke);
            }
            Item::Text { x: tx, y: ty, text, size, bold, italic, mono: is_mono, color, align, clip } => {
                let kind = if *is_mono { mono } else { sans };
                let measure = |s: &str, sz: f32| styled_width(&TextStyle { kind, size: sz, color: colour(*color), italic: *italic, bold: *bold }, s);
                let (shown, pt) = fit_text(|s, sz| measure(s, sz * scale) / scale, text, *size, *clip);
                if shown.trim().is_empty() {
                    continue;
                }
                let size_pt = pt * scale;
                let width = measure(&shown, size_pt);
                let left = match align {
                    Align::Left => x + tx * scale,
                    Align::Center => x + tx * scale - width / 2.0,
                    Align::Right => x + tx * scale - width,
                };
                // the baseline puts the middle of the line box on `ty`
                let baseline = y + ty * scale + size_pt * (ascent(kind) - natural_height(kind) / 2.0);
                page.text(TextStyle { kind, size: size_pt, color: colour(*color), italic: *italic, bold: *bold }, left, baseline, &shown);
            }
        }
    }
}

/// A PDF of one page that holds only `list`, at the size it has on paper (a diagram unit is [`POINTS_PER_UNIT`] points): the
/// picture file of a diagram for the LaTeX export (MERM-011), which includes it with `\includegraphics` and scales it itself.
pub fn one_page(list: &PaintList) -> Vec<u8> {
    let mut doc = super::write::Doc::new("");
    let page = doc.add_page((list.width * POINTS_PER_UNIT).max(1.0), (list.height * POINTS_PER_UNIT).max(1.0));
    draw(doc.page(page), list, 0.0, 0.0, POINTS_PER_UNIT, FontKind::Sans, FontKind::Mono);
    doc.finish()
}

#[cfg(test)]
#[path = "diagram_tests.rs"]
mod tests;
