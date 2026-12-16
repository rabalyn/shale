//! Which item is under a point (EXT-375): the topmost one, with its link and tooltip. Items of a hidden layer are skipped. The boxes of the
//! [`PageIndex`] are looked at first, from the top of the list down, so a page of 20,000 items costs one pass and a precise test only for the items whose
//! box holds the point. The point is turned back by the rotation of the item (and of a text box by its own), so a rotated item is tested in its own frame.
//! What counts as a hit of an item: **inside a filled part** (the nonzero winding rule, as the painter fills; a part that is not closed is closed), **near a
//! line** (within half its width and [`HIT_TOL_PX`] pixels), **in the rect of a text box**, **in the rect of a picture**, and the whole bounds of a
//! placeholder. An item with a fill-less outline (a container) is hit at its outline and not inside.

use super::index::{rect_of, PageIndex};
use super::paint::{hidden_ids, is_boxed};
use super::path::{flatten, Part, Spin};
use crate::diagram_canvas::hit_path;
use eframe::egui::{Pos2, Rect};
use shale_source_protocol as proto;
use std::collections::HashSet;

/// How far from a line a point still hits it, in pixels.
pub const HIT_TOL_PX: f32 = 4.0;

/// The item under a point.
#[derive(Clone, Copy, Debug)]
pub struct Hit<'a> {
    /// The place of the item in the list.
    pub index: usize,
    pub item: &'a proto::DisplayItem,
}

impl<'a> Hit<'a> {
    /// The link of the item, as written in the file (opened only on a click, EXT-361).
    pub fn link(&self) -> Option<&'a str> {
        self.item.link.as_deref()
    }

    pub fn tooltip(&self) -> Option<&'a str> {
        self.item.tooltip.as_deref()
    }
}

/// The topmost visible item of `page` at `at` (page coordinates) when the page is shown at `zoom`, or none.
pub fn hit_test<'a>(page: &'a proto::DisplayPage, index: &PageIndex, at: Pos2, zoom: f32, hidden_layers: &HashSet<String>) -> Option<Hit<'a>> {
    let tol = HIT_TOL_PX / zoom.max(1e-3);
    let hidden = hidden_ids(page, hidden_layers);
    for (i, item) in page.items.iter().enumerate().rev() {
        let Some(b) = index.item_box(i) else { continue };
        if b.expand(tol).contains(at) && !hidden.contains(item.layer.as_str()) && item_hit(item, at, (tol, zoom, index.detail())) {
            return Some(Hit { index: i, item });
        }
    }
    None
}

/// Whether the point (page coordinates) is on the item; `(tol, zoom, detail)` are the reach in page units, the zoom and the detail of the curves.
fn item_hit(item: &proto::DisplayItem, at: Pos2, (tol, zoom, detail): (f32, f32, usize)) -> bool {
    let bounds = rect_of(item.bounds);
    let p = Spin::new(bounds.center(), item.rotation).undo(at);
    let body = if is_boxed(item) { bounds.expand(tol).contains(p) } else { item.paths.iter().any(|path| path_hit(path, p, tol, zoom, detail)) || item.picture.as_ref().is_some_and(|pic| pic.rect.map_or(bounds, rect_of).contains(p)) };
    body || item.texts.iter().any(|tb| text_hit(tb, p))
}

fn text_hit(tb: &proto::TextBox, p: Pos2) -> bool {
    let r: Rect = rect_of(tb.rect);
    r.contains(Spin::new(r.center(), tb.rotation).undo(p))
}

/// The winding number of the parts round `p`: every part counts as closed.
fn winding(parts: &[Part], p: Pos2) -> i32 {
    let mut wn = 0;
    for part in parts.iter().filter(|q| q.pts.len() >= 3) {
        let n = part.pts.len();
        for i in 0..n {
            let (a, b) = (part.pts[i], part.pts[(i + 1) % n]);
            let side = (b.x - a.x) * (p.y - a.y) - (p.x - a.x) * (b.y - a.y);
            if a.y <= p.y {
                if b.y > p.y && side > 0.0 {
                    wn += 1;
                }
            } else if b.y <= p.y && side < 0.0 {
                wn -= 1;
            }
        }
    }
    wn
}

fn path_hit(path: &proto::PathShape, p: Pos2, tol: f32, zoom: f32, detail: usize) -> bool {
    if path.fill.is_none() && path.stroke.is_none() {
        return false;
    }
    let parts = flatten(&path.cmds, zoom, detail);
    if path.fill.is_some() && winding(&parts, p) != 0 {
        return true;
    }
    let Some(s) = path.stroke.as_ref().filter(|s| s.width > 0.0) else { return false };
    let half = s.width as f32 / 2.0;
    parts.iter().any(|part| {
        let closing = match (part.closed, part.pts.first(), part.pts.last()) {
            (true, Some(a), Some(b)) => hit_path(p, &[*b, *a], tol, half),
            _ => false,
        };
        closing || hit_path(p, &part.pts, tol, half)
    })
}
