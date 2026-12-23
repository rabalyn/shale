//! What an embed of a diagram shows in the editor and in the reading view (EXT-388): the size it takes from the page and the link (`|300`, `|300x200`, as every picture), the painting of the
//! page with the painter of the tab and the look of the window (EXT-362), and the sentence in its place when there is no page. Nothing here reads a file: [`face`] asks the service,
//! which answers from memory.

use super::service::{service, Seen, Want};
use super::source::PageSel;
use super::Embedded;
use crate::diagram::{fit_page, paint_page, Look, PageView};
use eframe::egui::{Context, Painter, Rect, Vec2};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

/// The farthest a page is zoomed in to fill an embed that the link made larger than the page.
const MAX_ZOOM: f32 = 8.0;

/// Where an embed is and what its link says.
pub struct Place<'a> {
    pub rel: &'a Path,
    pub abs: &'a Path,
    /// The modification time of the file in the vault's index.
    pub stamp: Option<SystemTime>,
    /// The part after `#` of the link: the name of a page.
    pub heading: Option<&'a str>,
    /// The size the link asks for (`|300x200`).
    pub width: Option<f32>,
    pub height: Option<f32>,
    /// The width of the place.
    pub max_w: f32,
    /// The caller says the embed is to be shown now: only such an embed starts work.
    pub visible: bool,
}

/// What the embed shows now.
pub enum Face {
    /// The page, and the size it takes.
    Page(Arc<Embedded>, Vec2),
    /// On its way.
    Loading,
    /// A sentence in its place: why the page cannot be shown (the file, the page that is not there).
    Notice(String),
    /// An add-on claims the file and cannot open it now (EXT-365): the sentence says which and why; the file is shown as an unknown file is, with this sentence besides.
    Unavailable(String),
}

/// What the embed at `place` shows; none when no add-on claims the file, so the file is what it always was (EXT-388).
pub fn face(ctx: &Context, place: &Place) -> Option<Face> {
    let page = PageSel::of(place.heading);
    match service().look(ctx, &Want { rel: place.rel, abs: place.abs, stamp: place.stamp, page: &page, visible: place.visible }) {
        Seen::Unclaimed => None,
        Seen::Unavailable(why) => Some(Face::Unavailable(why)),
        Seen::Failed(why) => Some(Face::Notice(why)),
        Seen::Loading => Some(Face::Loading),
        Seen::Ready(held) => {
            let size = size_of(&held, place);
            Some(Face::Page(held, size))
        }
    }
}

/// The size of the page in its place: fitted to the width with the height limit a drawing has, or the size the link asks for.
fn size_of(held: &Embedded, place: &Place) -> Vec2 {
    fitted(held.index.framed_size(), (place.width, place.height), place.max_w)
}

/// The size a picture of the size `natural` takes in a place `max_w` wide: fitted to the width with the height limit a drawing has, or, when the link asks for a width (and a height), that size, as
/// every picture of a note. The editor, the reading view and the exports all size a diagram with it.
pub fn fitted(natural: Vec2, (width, height): (Option<f32>, Option<f32>), max_w: f32) -> Vec2 {
    let natural = natural.max(Vec2::splat(40.0));
    match (width, height) {
        (None, None) => crate::embed_size::drawing(natural, max_w),
        (width, height) => crate::embed_size::picture_asked(natural, width, height, max_w),
    }
}

/// Paints the page fitted into `rect` with the look of the window; what is outside `rect` is not made (EXT-368).
pub fn paint(painter: &Painter, ctx: &Context, rect: Rect, held: &Embedded) {
    let look = Look::from_palette(&crate::theme::palette());
    let view = fit_page(&held.index, rect, MAX_ZOOM);
    let none = HashSet::new();
    let clipped = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let state = |p: &shale_source_protocol::Picture| held.state(ctx, p);
    paint_page(&clipped, &PageView { page: &held.page, index: &held.index, view, look: &look, hidden_layers: &none, pictures: &state });
}
