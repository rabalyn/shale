//! The painter (MERM-017, MERM-024): a paint list drawn with the egui painter, sharp at any zoom. Shapes and lines are
//! drawn as they are; text is laid out with egui's galley in the editor font at the zoom of the view and, when wider than
//! its clip width, made smaller and then cut with an ellipsis, so a label never leaves its node. Nothing here follows a
//! link or runs a script: a paint list holds none.

use super::paint::{Align, Item, PaintList, Rgba, Stroke};
use eframe::egui::epaint::{Mesh, PathShape};
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Shape, Ui, Vec2};

/// The size a diagram of `list` takes in a column `available` wide: its own size, scaled down to fit and never up.
pub fn fit(list: &PaintList, available: f32) -> Vec2 {
    let scale = (available / list.width.max(1.0)).min(1.0);
    Vec2::new(list.width * scale, list.height * scale)
}

fn color(c: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(c.0[0], c.0[1], c.0[2], c.0[3])
}

fn stroke_of(s: Option<Stroke>, scale: f32) -> egui::Stroke {
    s.map_or(egui::Stroke::NONE, |s| egui::Stroke::new((s.width * scale).max(0.5), color(s.color)))
}

fn at(origin: Pos2, scale: f32, p: [f32; 2]) -> Pos2 {
    Pos2::new(origin.x + p[0] * scale, origin.y + p[1] * scale)
}

/// The shapes that draw the list into `rect` (its top left is the diagram's origin; one diagram unit is
/// `rect.width() / list.width` points). `fonts` lays text out.
pub fn shapes(list: &PaintList, rect: Rect, ui: &Ui) -> Vec<Shape> {
    let scale = rect.width() / list.width.max(1.0);
    let origin = rect.min;
    let mut out = Vec::new();
    for item in &list.items {
        match item {
            Item::Rect { x, y, w, h, radius, fill, stroke } => {
                let r = Rect::from_min_size(at(origin, scale, [*x, *y]), Vec2::new(w * scale, h * scale));
                let radius = (radius * scale).round().clamp(0.0, 255.0) as u8;
                out.push(Shape::rect_filled(r, radius, fill.map_or(Color32::TRANSPARENT, color)));
                if stroke.is_some() {
                    out.extend(dashed_or_solid_rect(r, radius, *stroke, scale));
                }
            }
            Item::Ellipse { cx, cy, rx, ry, fill, stroke } => {
                let pts: Vec<Pos2> = super::paint::arc_points(*cx, *cy, *rx, *ry, 0.0, std::f32::consts::TAU, 40).into_iter().map(|p| at(origin, scale, p)).collect();
                out.push(Shape::Path(PathShape { points: pts, closed: true, fill: fill.map_or(Color32::TRANSPARENT, color), stroke: stroke_of(*stroke, scale).into() }));
            }
            Item::Polygon { points, fill, stroke } => {
                let pts: Vec<Pos2> = points.iter().map(|p| at(origin, scale, *p)).collect();
                out.push(Shape::Path(PathShape { points: pts, closed: true, fill: fill.map_or(Color32::TRANSPARENT, color), stroke: stroke_of(*stroke, scale).into() }));
            }
            Item::Line { points, stroke } => {
                let pts: Vec<Pos2> = points.iter().map(|p| at(origin, scale, *p)).collect();
                let s = stroke_of(Some(*stroke), scale);
                match stroke.dash {
                    Some([dash, gap]) => out.extend(Shape::dashed_line(&pts, s, dash * scale, gap * scale)),
                    None => out.push(Shape::line(pts, s)),
                }
            }
            Item::Sector { cx, cy, r, start, end, fill, stroke } => {
                let arc: Vec<Pos2> = super::paint::arc_points(*cx, *cy, *r, *r, *start, *end, 48).into_iter().map(|p| at(origin, scale, p)).collect();
                let center = at(origin, scale, [*cx, *cy]);
                if let Some(f) = fill {
                    let mut mesh = Mesh::default();
                    mesh.colored_vertex(center, color(*f));
                    for p in &arc {
                        mesh.colored_vertex(*p, color(*f));
                    }
                    for k in 1..arc.len() as u32 {
                        mesh.add_triangle(0, k, k + 1);
                    }
                    out.push(Shape::mesh(mesh));
                }
                let mut outline = vec![center];
                outline.extend(arc);
                out.push(Shape::Path(PathShape { points: outline, closed: true, fill: Color32::TRANSPARENT, stroke: stroke_of(*stroke, scale).into() }));
            }
            Item::Text { x, y, text, size, bold, color: c, align, clip, .. } => {
                out.extend(text_shapes(ui, &TextAt { pos: at(origin, scale, [*x, *y]), text, size: size * scale, bold: *bold, color: color(*c), align: *align, clip: clip.map(|w| w * scale) }));
            }
        }
    }
    out
}

fn dashed_or_solid_rect(r: Rect, radius: u8, stroke: Option<Stroke>, scale: f32) -> Vec<Shape> {
    let Some(s) = stroke else { return Vec::new() };
    let es = stroke_of(Some(s), scale);
    match s.dash {
        Some([dash, gap]) => {
            let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
            Shape::dashed_line(&corners, es, dash * scale, gap * scale)
        }
        None => vec![Shape::rect_stroke(r, radius, es, egui::StrokeKind::Middle)],
    }
}

/// One line of text to draw, in points.
struct TextAt<'a> {
    pos: Pos2,
    text: &'a str,
    size: f32,
    bold: bool,
    color: Color32,
    align: Align,
    clip: Option<f32>,
}

/// One line of text at `pos` (the centre of the line for `x` by `align`), made smaller down to 60 % and then cut with an
/// ellipsis when it is wider than `clip`.
fn text_shapes(ui: &Ui, t: &TextAt) -> Vec<Shape> {
    let painter = ui.painter();
    let (pos, c, align, clip, bold) = (t.pos, t.color, t.align, t.clip, t.bold);
    let mut size = t.size.max(1.0);
    let mut shown = t.text.to_string();
    let mut galley = painter.layout_no_wrap(shown.clone(), FontId::proportional(size), c);
    if let Some(limit) = clip.filter(|l| *l > 1.0) {
        if galley.size().x > limit {
            size = (size * (limit / galley.size().x)).max(size * 0.6);
            galley = painter.layout_no_wrap(shown.clone(), FontId::proportional(size), c);
        }
        while galley.size().x > limit && shown.chars().count() > 1 {
            shown = shown.chars().take(shown.chars().count().saturating_sub(2)).collect::<String>();
            galley = painter.layout_no_wrap(format!("{}…", shown.trim_end()), FontId::proportional(size), c);
        }
    }
    let w = galley.size().x;
    let left = match align {
        Align::Left => pos.x,
        Align::Center => pos.x - w / 2.0,
        Align::Right => pos.x - w,
    };
    let top = pos.y - galley.size().y / 2.0;
    let mut out = vec![Shape::galley(Pos2::new(left, top), galley.clone(), c)];
    if bold {
        // the editor font has no bold of its own here: a second pass half a point to the right
        out.push(Shape::galley(Pos2::new(left + 0.5 * (size / 14.0).max(0.5), top), galley, c));
    }
    out
}

/// Draw `list` into `rect`.
pub fn paint(ui: &Ui, list: &PaintList, rect: Rect) {
    let painter = ui.painter().with_clip_rect(rect.expand(2.0).intersect(ui.clip_rect()));
    for shape in shapes(list, rect, ui) {
        painter.add(shape);
    }
}

#[cfg(test)]
#[path = "draw_tests.rs"]
mod tests;
