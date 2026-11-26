//! The find bar over the reading view (EDIT-138): the engine (`crate::find`) runs over the text of each block the reader
//! lays out (what the reader sees, not the Markdown source), and the matches are painted over the block's galley.
//!
//! The pass is shared with the reader through the context's memory, so that every block the reader draws, also
//! one of an embedded note or a callout, takes part without a parameter that every function has to hand on. The matches are
//! counted in the order the blocks are drawn: a block that is not drawn (the content of a fold, a far part of a very
//! large note) is not counted.

use std::sync::{Arc, Mutex};

use eframe::egui::{self, Galley, Pos2, Rect, Shape, Stroke, StrokeKind, Ui};

use crate::find::{self, FindError, Query};
use crate::{find_bar, markdown, theme};

fn pass_id() -> egui::Id {
    egui::Id::unique("reader-find-pass")
}

#[derive(Default)]
struct Seen {
    count: usize,
    first_in_view: Option<usize>,
    first_visible: bool,
    error: Option<FindError>,
    scrolled: bool,
}

/// What the reading view searches for in this frame, and what it found.
pub struct ReaderFind {
    query: Query,
    current: Option<usize>,
    /// scroll to the current match when it is drawn
    scroll: bool,
    seen: Mutex<Seen>,
}

/// What a pass found.
pub struct Outcome {
    pub total: usize,
    pub first_in_view: Option<usize>,
    /// the first match from the top of the view is in the view, not far below it
    pub first_visible: bool,
    pub error: Option<FindError>,
    pub scrolled: bool,
}

impl ReaderFind {
    /// Start a pass for `query` (an empty needle finds nothing) with the match `current` stronger.
    pub fn begin(ctx: &egui::Context, query: Query, current: Option<usize>, scroll: bool) -> Arc<ReaderFind> {
        let pass = Arc::new(ReaderFind { query, current, scroll, seen: Mutex::default() });
        ctx.data_mut(|d| d.insert_temp(pass_id(), pass.clone()));
        pass
    }

    /// End the pass: the reader's blocks drawn from now on take no part.
    pub fn end(self: &Arc<Self>, ctx: &egui::Context) -> Outcome {
        ctx.data_mut(|d| d.remove::<Arc<ReaderFind>>(pass_id()));
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        Outcome { total: seen.count, first_in_view: seen.first_in_view, first_visible: seen.first_visible, error: seen.error.clone(), scrolled: seen.scrolled }
    }

    /// The pass in this frame, if the find bar is over the reading view.
    fn current_pass(ctx: &egui::Context) -> Option<Arc<ReaderFind>> {
        ctx.data(|d| d.get_temp::<Arc<ReaderFind>>(pass_id()))
    }
}

/// Paint the matches in a block of the reading view, over its galley (placed at `anchor`, and clipped to `clip` when given). The
/// reader calls this for every block of text it paints; with no find bar it does nothing.
pub fn paint_block(ui: &Ui, galley: &Galley, anchor: Pos2, clip: Option<Rect>) {
    let Some(pass) = ReaderFind::current_pass(ui.ctx()) else { return };
    if pass.query.needle.is_empty() {
        return;
    }
    let text = &galley.job.text;
    let found = match find::find_all(text, &pass.query) {
        Ok(f) => f,
        Err(e) => {
            pass.seen.lock().unwrap_or_else(|e| e.into_inner()).error = Some(e);
            return;
        }
    };
    if found.matches.is_empty() {
        return;
    }
    let palette = theme::palette();
    let view = ui.clip_rect();
    let painter = ui.painter().with_clip_rect(clip.unwrap_or(view));
    let mut seen = pass.seen.lock().unwrap_or_else(|e| e.into_inner());
    for m in &found.matches {
        let index = seen.count;
        seen.count += 1;
        let (a, b) = (markdown::byte_to_char(text, m.start), markdown::byte_to_char(text, m.end));
        let rects = find_bar::match_rects(galley, anchor, a, b);
        let Some(first) = rects.first().copied() else { continue };
        if seen.first_in_view.is_none() && first.min.y >= view.min.y {
            seen.first_in_view = Some(index);
            seen.first_visible = first.max.y <= view.max.y;
        }
        let is_current = pass.current == Some(index);
        for r in rects {
            painter.add(Shape::rect_filled(r, 2.0, if is_current { palette.find_current_bg } else { palette.find_match_bg }));
            if is_current {
                painter.add(Shape::rect_stroke(r, 2.0, Stroke::new(1.5, palette.accent), StrokeKind::Outside));
            }
        }
        if is_current && pass.scroll && !seen.scrolled {
            seen.scrolled = true;
            // a comfortable place, a third of the way down, unless it is in the middle part of the view
            let h = view.height();
            if !(first.min.y >= view.min.y + h * 0.1 && first.max.y <= view.max.y - h * 0.15) {
                ui.scroll_to_rect(Rect::from_min_max(first.min, Pos2::new(first.max.x, first.max.y + h / 3.0)), Some(egui::Align::Center));
            }
        }
    }
}
