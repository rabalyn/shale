//! One page as shapes (EXT-368). In paint order: the ground of the page with its edge, then every item in the order of the list: the paths of an item in
//! their order (the fill of a path, then its line), the heads of an edge right after the paths they belong to (the start head at the start of the first
//! stroked path, the end head at the end of the last), the picture, then the texts. An item of a hidden layer (the layer's own flag, or the set of the
//! person) is skipped, and so is an item whose box is off the screen. An item of the kind `placeholder`, a kind this Shale does not know, and a picture
//! item with no picture is a dashed box of its bounds with its texts.
//!
//! [`frame_shapes`] gives the shapes and [`paint_page`] adds them to a painter; both take the page, its index, the view, the [`Look`], the hidden layers
//! and a function that says what became of each picture. The work of a frame is bounded: [`FILL_WORK_PER_PAGE`] for fills, [`MAX_DASHES_PER_PAGE`] for
//! dashes, and the caps of the points (see the modules `path`, `fill` and `stroke`).

use super::colors::{faded, resolve, Look, Resolved};
use super::fill::{fill_shapes, FillSpec, FILL_WORK_PER_PAGE, FILL_WORK_PER_PATH};
use super::heads::{self, Flat};
use super::index::{rect_of, PageIndex};
use super::path::{corners, flatten, Part, Spin};
use super::pictures::{picture_shapes, PictureEnv, PictureState};
use super::stroke::{dash_pattern, dashed_box, stroke_part, StrokeSpec, MAX_DASHES_PER_PAGE, MIN_WIDTH_PX};
use super::text::{laid_out_chars, text_shapes, TextEnv};
use crate::diagram_canvas::View;
use eframe::egui::{Align2, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2};
use shale_source_protocol as proto;
use std::collections::HashSet;

/// The most characters of text one frame lays out; texts beyond it are left out and the person is told.
pub const MAX_TEXT_CHARS_PER_FRAME: usize = 200_000;

/// Everything the painter needs to know about a page and how it is shown.
pub struct PageView<'a> {
    pub page: &'a proto::DisplayPage,
    /// [`PageIndex::new`] of the same page.
    pub index: &'a PageIndex,
    pub view: View,
    pub look: &'a Look,
    /// The layers the person hid (the flag `visible` of the page's own layers counts as well).
    pub hidden_layers: &'a HashSet<String>,
    /// What became of the file of a picture.
    pub pictures: &'a dyn Fn(&proto::Picture) -> PictureState,
}

/// The ids of the layers of the page that are hidden, by the page or by the person.
pub(super) fn hidden_ids<'a>(page: &'a proto::DisplayPage, person: &HashSet<String>) -> HashSet<&'a str> {
    page.layers.iter().filter(|l| !l.visible || person.contains(&l.id)).map(|l| l.id.as_str()).collect()
}

/// Whether the item is a dashed box with its texts: a placeholder, a kind this Shale does not know, or a picture item with no picture.
pub(super) fn is_boxed(item: &proto::DisplayItem) -> bool {
    matches!(item.kind, proto::ItemKind::Placeholder | proto::ItemKind::Other(_)) || (item.kind == proto::ItemKind::Picture && item.picture.is_none())
}

/// [`frame_shapes`] without what it says about left out texts.
#[cfg(test)]
pub fn page_shapes(painter: &Painter, pv: &PageView, visible: Rect) -> Vec<Shape> {
    frame_shapes(painter, pv, visible).0
}

/// The shapes of the page that can be seen in `visible` (screen), in paint order, and whether a text was left out because the frame had laid out
/// its share of characters.
pub fn frame_shapes(painter: &Painter, pv: &PageView, visible: Rect) -> (Vec<Shape>, bool) {
    let mut out = Vec::new();
    ground(pv, &mut out);
    let hidden = hidden_ids(pv.page, pv.hidden_layers);
    let mut ctx = Ctx { painter, pv, fill: FILL_WORK_PER_PAGE, dashes: MAX_DASHES_PER_PAGE, chars: MAX_TEXT_CHARS_PER_FRAME, left_out: false };
    for (i, item) in pv.page.items.iter().enumerate() {
        let Some(b) = pv.index.item_box(i) else { continue };
        let on_screen = Rect::from_min_max(pv.view.to_screen(b.min), pv.view.to_screen(b.max)).expand(2.0).intersects(visible);
        if on_screen && !hidden.contains(item.layer.as_str()) {
            ctx.item(item, &mut out);
        }
    }
    (out, ctx.left_out)
}

/// Paint the page with `painter`; what is outside its clip rectangle is not made. When a text was left out, a line in the corner says so.
pub fn paint_page(painter: &Painter, pv: &PageView) {
    let (shapes, left_out) = frame_shapes(painter, pv, painter.clip_rect());
    painter.extend(shapes);
    if left_out {
        let at = painter.clip_rect().left_bottom() + Vec2::new(6.0, -6.0);
        painter.text(at, Align2::LEFT_BOTTOM, crate::i18n::tr("diagram-texts-not-drawn"), FontId::proportional(13.0), pv.look.text);
    }
}

/// The page itself: its background (its own colour, or the ground of the look) and a thin edge.
fn ground(pv: &PageView, out: &mut Vec<Shape>) {
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(pv.page.size[0] as f32, pv.page.size[1] as f32));
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let paint = pv.page.background.as_ref().map_or(Resolved::Solid(pv.look.page), |p| resolve(p, pv.look, 1.0, true));
    let part = Part { pts: corners(rect, &Spin::none()).to_vec(), closed: true };
    let spec = FillSpec { parts: std::slice::from_ref(&part), paint: &paint, gbox: rect, spin: Spin::none(), view: pv.view, seam: false };
    let mut budget = FILL_WORK_PER_PATH;
    fill_shapes(&spec, &mut budget, out);
    let edge = corners(rect, &Spin::none()).map(|p| pv.view.to_screen(p)).to_vec();
    out.push(Shape::closed_line(edge, Stroke::new(1.0, pv.look.line.gamma_multiply(0.35))));
}

/// The line of a stroke: none for no width or no colour.
pub(super) fn stroke_spec(s: &proto::Stroke, look: &Look, opacity: f64, zoom: f32) -> Option<StrokeSpec> {
    if s.width <= 0.0 {
        return None;
    }
    let color = resolve(&s.paint, look, opacity, false).flat();
    (color.a() > 0).then(|| StrokeSpec { color, width_px: (s.width as f32 * zoom).max(MIN_WIDTH_PX), dash_px: dash_pattern(&s.dash, zoom) })
}

/// The box a gradient runs across: the bounds of the item, or, in an axis where they have no size, the extent of the path.
fn gradient_box(bounds: Rect, parts: &[Part]) -> Rect {
    let mut pb = Rect::NOTHING;
    for p in parts.iter().flat_map(|p| p.pts.iter()) {
        pb.extend_with(*p);
    }
    if pb.min.x > pb.max.x {
        return bounds;
    }
    let (x0, x1) = if bounds.width() > 1e-3 { (bounds.min.x, bounds.max.x) } else { (pb.min.x, pb.max.x) };
    let (y0, y1) = if bounds.height() > 1e-3 { (bounds.min.y, bounds.max.y) } else { (pb.min.y, pb.max.y) };
    Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1))
}

struct Ctx<'a> {
    painter: &'a Painter,
    pv: &'a PageView<'a>,
    /// What is left of the work of fills in this frame.
    fill: usize,
    /// What is left of the dashes of this frame.
    dashes: usize,
    /// What is left of the characters of this frame.
    chars: usize,
    left_out: bool,
}

impl Ctx<'_> {
    fn item(&mut self, item: &proto::DisplayItem, out: &mut Vec<Shape>) {
        if item.opacity.is_nan() || item.opacity <= 0.0 {
            return;
        }
        let bounds = rect_of(item.bounds);
        let spin = Spin::new(bounds.center(), item.rotation);
        if is_boxed(item) {
            let c = corners(bounds, &spin).map(|p| self.pv.view.to_screen(p));
            dashed_box(c, faded(self.pv.look.line, item.opacity), false, &mut self.dashes, out);
        } else {
            self.paths(item, bounds, spin, out);
            if let Some(pic) = &item.picture {
                let env = PictureEnv { view: self.pv.view, look: self.pv.look, spin, opacity: item.opacity };
                picture_shapes(&env, bounds, pic, (self.pv.pictures)(pic), &mut self.dashes, out);
            }
        }
        let env = TextEnv { painter: self.painter, view: self.pv.view, look: self.pv.look, spin, opacity: item.opacity };
        for tb in &item.texts {
            let n = laid_out_chars(tb, self.pv.view.zoom);
            if n > self.chars {
                self.left_out = true;
                continue;
            }
            self.chars -= n;
            text_shapes(&env, tb, out);
        }
    }

    fn paths(&mut self, item: &proto::DisplayItem, bounds: Rect, spin: Spin, out: &mut Vec<Shape>) {
        let (view, look) = (self.pv.view, self.pv.look);
        let flats: Vec<Flat> = item
            .paths
            .iter()
            .map(|p| Flat { parts: flatten(&p.cmds, view.zoom, self.pv.index.detail()), spec: p.stroke.as_ref().and_then(|s| stroke_spec(s, look, item.opacity, view.zoom)), width: p.stroke.as_ref().map_or(0.0, |s| s.width as f32) })
            .collect();
        let plan = item.edge.as_ref().map(|e| heads::plan(e, &flats));
        for (n, (path, flat)) in item.paths.iter().zip(&flats).enumerate() {
            if let Some(fill) = &path.fill {
                let paint = resolve(fill, look, item.opacity, false);
                let gbox = if matches!(paint, Resolved::Solid(_)) { bounds } else { gradient_box(bounds, &flat.parts) };
                fill_shapes(&FillSpec { parts: &flat.parts, paint: &paint, gbox, spin, view, seam: path.stroke.is_none() }, &mut self.fill, out);
            }
            let Some(spec) = &flat.spec else { continue };
            for (k, part) in flat.parts.iter().enumerate() {
                let (cs, ce) = plan.as_ref().map_or((0.0, 0.0), |p| p.cuts(n, k));
                let trimmed = (cs > 0.0 || ce > 0.0).then(|| heads::trim(&part.pts, cs, ce));
                let (pts, closed) = match &trimmed {
                    Some(t) => (t.as_slice(), false),
                    None => (part.pts.as_slice(), part.closed),
                };
                let screen: Vec<Pos2> = pts.iter().map(|p| view.to_screen(spin.apply(*p))).collect();
                stroke_part(&screen, closed, spec, &mut self.dashes, out);
            }
        }
        if let Some(plan) = plan {
            plan.paint(&flats, spin, &view, out);
        }
    }
}
