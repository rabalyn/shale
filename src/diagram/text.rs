//! A text box as a galley (EXT-373). The runs become one `LayoutJob` at the size on the screen (size times the zoom, at most [`MAX_FONT_PX`]): a
//! monospaced run is the monospaced font, an italic run is italic, a bold run gets a little letter spacing as everywhere else in Shale (there is no bold
//! face), underline and strike are lines of the colour of the run, a line break is a new row and a tab is four spaces. The box wraps at its width when
//! `wrap` is set; the lines sit in the box by `align` and `valign`, and a text that is larger than its box overflows evenly about the point the
//! alignment names (both sides for the middle, the right for the start, the left for the end).
//!
//! **Rotation.** The text turns about the centre of its box by the rotation of the item plus the rotation of the box. The galley is placed in the
//! frame of the box (not turned, centred on the box), the offset of its origin from the centre is turned by the angle, and the shape is
//! the galley at that point turned by the same angle about its own origin (the pivot of egui's `TextShape`), so the two meet.
//!
//! **Too small.** A text whose largest run is under [`MIN_TEXT_PX`] pixels high on the screen is not painted, nor is its background (nothing, no line).
//! The `background` of a box is painted behind the laid-out text only, turned with it.

use super::colors::{faded, resolve, Look};
use super::path::Spin;
use crate::diagram_canvas::View;
use eframe::egui::emath::Rot2;
use eframe::egui::epaint::TextShape;
use eframe::egui::text::LayoutJob;
use eframe::egui::{Align, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, TextFormat, Vec2};
use shale_source_protocol as proto;

/// A text whose largest run is smaller than this on the screen is not painted.
pub const MIN_TEXT_PX: f32 = 3.0;

/// The largest size handed to the font system, in pixels.
pub const MAX_FONT_PX: f32 = 512.0;

/// What a text box needs to be painted.
pub struct TextEnv<'a> {
    pub painter: &'a Painter,
    pub view: View,
    pub look: &'a Look,
    /// The rotation of the item the box belongs to.
    pub spin: Spin,
    /// The opacity of the item.
    pub opacity: f64,
}

fn halign(a: &proto::TextAlign) -> Align {
    match a {
        proto::TextAlign::Start => Align::LEFT,
        proto::TextAlign::End => Align::RIGHT,
        _ => Align::Center,
    }
}

fn run_color(run: &proto::Run, env: &TextEnv) -> Color32 {
    match &run.paint {
        Some(p) => resolve(p, env.look, env.opacity, false).flat(),
        None => faded(env.look.text, env.opacity),
    }
}

/// The size of the largest run that has text, in page units; 0 for no text.
pub fn largest_run(tb: &proto::TextBox) -> f64 {
    tb.runs.iter().filter(|r| !r.text.is_empty()).map(|r| r.size).fold(0.0, f64::max)
}

/// The font of a run of a diagram: Shale's own, bold in its bold face (CFG-039).
fn font_of(run: &proto::Run, size: f32) -> FontId {
    if run.mono {
        FontId::monospace(size)
    } else if run.bold {
        FontId::new(size, crate::fonts::AreaFont::shale(size).styled(true, false).family)
    } else {
        FontId::proportional(size)
    }
}

fn layout_job(tb: &proto::TextBox, env: &TextEnv, width_px: f32) -> LayoutJob {
    let zoom = env.view.zoom;
    let mut job = LayoutJob::default();
    job.wrap.max_width = if tb.wrap { width_px.max(1.0) } else { f32::INFINITY };
    job.halign = halign(&tb.align);
    for run in tb.runs.iter().filter(|r| !r.text.is_empty()) {
        let size = (run.size as f32 * zoom).clamp(1.0, MAX_FONT_PX);
        let color = run_color(run, env);
        let line = Stroke::new((size / 14.0).max(1.0), color);
        let format = TextFormat {
            font_id: font_of(run, size),
            color,
            italics: run.italic,
            underline: if run.underline { line } else { Stroke::NONE },
            strikethrough: if run.strike { line } else { Stroke::NONE },
            // code has no bold face: a little spacing says it (CFG-039)
            extra_letter_spacing: if run.bold && run.mono { size * 0.03 } else { 0.0 },
            ..Default::default()
        };
        job.append(&run.text.replace('\t', "    "), 0.0, format);
    }
    job
}

/// Where the origin of a galley (its top, at the left edge, the middle or the right edge of the text) sits relative to the centre of a box of `box_px`, in the frame of the box, for the alignment.
/// `galley_height` is the height of the laid-out text.
pub fn galley_offset(align: &proto::TextAlign, valign: &proto::VerticalAlign, box_px: Vec2, galley_height: f32) -> Vec2 {
    let x = match align {
        proto::TextAlign::Start => -box_px.x / 2.0,
        proto::TextAlign::End => box_px.x / 2.0,
        _ => 0.0,
    };
    let y = match valign {
        proto::VerticalAlign::Top => -box_px.y / 2.0,
        proto::VerticalAlign::Bottom => box_px.y / 2.0 - galley_height,
        _ => -galley_height / 2.0,
    };
    Vec2::new(x, y)
}

/// The place the galley of `tb` is painted at and the angle in radians, for a galley of the given height: the box centre turned by the item, plus the
/// offset turned by the whole angle.
pub fn placement(tb: &proto::TextBox, view: &View, spin: &Spin, galley_height: f32) -> (Pos2, f32) {
    let rect = Rect::from_min_size(Pos2::new(tb.rect[0] as f32, tb.rect[1] as f32), Vec2::new(tb.rect[2] as f32, tb.rect[3] as f32));
    let centre = view.to_screen(spin.apply(rect.center()));
    let angle = ((spin.degrees() + tb.rotation as f32) % 360.0).to_radians();
    let offset = galley_offset(&tb.align, &tb.valign, rect.size() * view.zoom, galley_height);
    (centre + Rot2::from_angle(angle) * offset, angle)
}

/// Whether the text box is large enough on the screen to be laid out at `zoom`.
fn readable(tb: &proto::TextBox, zoom: f32) -> bool {
    let biggest = largest_run(tb) as f32 * zoom;
    !biggest.is_nan() && biggest >= MIN_TEXT_PX
}

/// The characters [`text_shapes`] lays out for `tb` at `zoom`: none when it is too small to be read.
pub fn laid_out_chars(tb: &proto::TextBox, zoom: f32) -> usize {
    if !readable(tb, zoom) {
        return 0;
    }
    tb.runs.iter().map(|r| r.text.chars().count()).sum()
}

/// The shapes of the text box `tb`, added to `out`.
pub fn text_shapes(env: &TextEnv, tb: &proto::TextBox, out: &mut Vec<Shape>) {
    if !readable(tb, env.view.zoom) {
        return;
    }
    let width_px = tb.rect[2] as f32 * env.view.zoom;
    let galley = env.painter.layout_job(layout_job(tb, env, width_px));
    if galley.is_empty() {
        return;
    }
    let (pos, angle) = placement(tb, &env.view, &env.spin, galley.rect.height());
    if let Some(bg) = &tb.background {
        let colour = resolve(bg, env.look, env.opacity, false).flat();
        if colour.a() > 0 {
            let r = galley.rect.expand(2.0);
            let rot = Rot2::from_angle(angle);
            let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].map(|c| pos + rot * c.to_vec2()).to_vec();
            out.push(Shape::convex_polygon(pts, colour, Stroke::NONE));
        }
    }
    out.push(Shape::Text(TextShape::new(pos, galley, env.look.text).with_angle(angle)));
}
