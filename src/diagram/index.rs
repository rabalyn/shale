//! The boxes of the items of a page (EXT-368), made once per page: the box of an item on the page (its bounds, its paths, its picture and its texts, turned
//! with the item, grown by the width of its lines, the heads of an edge and how far a text may overflow its box) is what the painter culls with and the
//! hit test looks at first, so a page of 20,000 items costs one pass over the boxes and a precise test only for the few boxes a point is in. The
//! index also holds the bounds of the page (its size united with the items, for fitting it into a window) and the most pieces a curve of the page is cut into
//! ([`super::path::page_detail`]).

use super::path::{cmds_extent, page_detail, rotated_bbox, Spin};
use crate::diagram_canvas::{fit_rect, View};
use eframe::egui::{Pos2, Rect, Vec2};
use shale_source_protocol::{DisplayItem, DisplayPage, TextBox};

/// The margin round the page when it is fitted into a window, in page units.
const FIT_MARGIN: f32 = 16.0;

/// The widest a box may grow for text that overflows its box, in page units.
const MAX_REACH: f32 = 1.0e7;

/// `[x, y, w, h]` as a rect.
pub fn rect_of(r: [f64; 4]) -> Rect {
    Rect::from_min_size(Pos2::new(r[0] as f32, r[1] as f32), Vec2::new(r[2] as f32, r[3] as f32))
}

/// The boxes of one page.
#[derive(Clone, Debug)]
pub struct PageIndex {
    /// The box of each item, in the order of the items, in page coordinates after the rotation, with its margins.
    pub(super) boxes: Vec<Rect>,
    bounds: Rect,
    detail: usize,
}

/// How far the text of a box may reach beyond it, in page units: a guess from the number of characters and the largest size (a text is never
/// wider than a character is high, nor taller than a row of 1.5 times its size for each line or wrap).
fn text_reach(tb: &TextBox) -> f32 {
    let size = tb.runs.iter().map(|r| r.size).fold(0.0, f64::max) as f32;
    let chars: usize = tb.runs.iter().map(|r| r.text.chars().count()).sum();
    let rows = 1 + tb.runs.iter().map(|r| r.text.matches('\n').count()).sum::<usize>();
    let width = chars as f32 * size;
    let reach = if tb.wrap { (rows as f32 + width / (tb.rect[2] as f32).max(1.0)) * size * 1.5 } else { width.max(rows as f32 * size * 1.5) };
    reach.min(MAX_REACH)
}

/// The box of a text without its overflow: the box turned by its own rotation.
fn text_box_rect(tb: &TextBox) -> Rect {
    let r = rect_of(tb.rect);
    rotated_bbox(r, &Spin::new(r.center(), tb.rotation))
}

/// The box of the item in its own frame (before its rotation) and how far lines, heads and overflowing text reach beyond it.
fn core_and_margin(item: &DisplayItem) -> (Rect, f32) {
    let mut core = rect_of(item.bounds);
    let mut margin = 0.0f32;
    for path in &item.paths {
        if let Some(e) = cmds_extent(&path.cmds) {
            core = core.union(e);
        }
        if let Some(s) = &path.stroke {
            margin = margin.max(s.width as f32 * 0.75 + 1.0);
        }
    }
    for text in &item.texts {
        core = core.union(text_box_rect(text));
        margin = margin.max(text_reach(text));
    }
    if let Some(r) = item.picture.as_ref().and_then(|p| p.rect) {
        core = core.union(rect_of(r));
    }
    if item.edge.as_ref().is_some_and(|e| e.start_head.is_some() || e.end_head.is_some()) {
        let width = item.paths.iter().filter_map(|p| p.stroke.as_ref()).map(|s| s.width).fold(0.0, f64::max) as f32;
        margin = margin.max(14.0 + 3.0 * width);
    }
    (core, margin)
}

impl PageIndex {
    pub fn new(page: &DisplayPage) -> PageIndex {
        let mut bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(page.size[0] as f32, page.size[1] as f32));
        let boxes = page
            .items
            .iter()
            .map(|item| {
                let (core, margin) = core_and_margin(item);
                let turned = rotated_bbox(core, &Spin::new(rect_of(item.bounds).center(), item.rotation));
                bounds = bounds.union(turned);
                turned.expand(margin)
            })
            .collect();
        PageIndex { boxes, bounds, detail: page_detail(page) }
    }

    /// The page united with its items, in page coordinates.
    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    /// The size of the picture that [`fit_page`] shows whole: the bounds of the page and a margin on every side. An embed takes its size from it, so a fitted page fills it.
    pub fn framed_size(&self) -> Vec2 {
        self.bounds.expand(FIT_MARGIN).size()
    }

    /// The most pieces a curve of the page is cut into.
    pub fn detail(&self) -> usize {
        self.detail
    }

    /// The box of item `i` with its margins, in page coordinates.
    pub fn item_box(&self, i: usize) -> Option<Rect> {
        self.boxes.get(i).copied()
    }
}

/// The view that shows the whole page in `rect` (screen), at most at `max_zoom`.
pub fn fit_page(index: &PageIndex, rect: Rect, max_zoom: f32) -> View {
    fit_rect(index.bounds, rect, FIT_MARGIN, max_zoom)
}
