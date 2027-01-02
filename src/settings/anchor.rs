//! Anchors and the pulse (CFG-073): the drawing code of a page names the rect of a setting with
//! `anchor(ui, "<id>", |ui| …)` (or `mark` for a rect it has already), and the id is a row of
//! the registry (`registry.rs`). A search result that is picked starts a jump to an id (`start`):
//! the page scrolls the anchor into view and a box around it pulses for a moment, then fades.
//! The state is small and lives in the egui context, so an anchor deep in a page needs nothing
//! passed to it.

use super::registry;
use crate::pulse::{intensity, steady, DURATION};
use eframe::egui::{Align, Context, Id, Rect, Ui};

/// How many frames the page is scrolled to the anchor: the first frame of a page may not have
/// laid out everything above the anchor yet.
const SCROLL_FRAMES: u8 = 2;

/// The jump in progress.
#[derive(Clone, Default)]
struct Jump {
    /// The anchor to pulse; empty: none.
    id: String,
    started: f64,
    scroll_frames: u8,
    /// The row's fallback has been taken (it has none of its own).
    retargeted: bool,
}

/// The anchors drawn in this frame, in order.
#[derive(Clone, Default)]
struct Seen(Vec<(String, Rect)>);

fn jump_id() -> Id {
    Id::unique("settings-anchor-jump")
}

fn seen_id() -> Id {
    Id::unique("settings-anchors-seen")
}

fn now(ctx: &Context) -> f64 {
    ctx.input(|i| i.time)
}

/// Start the jump to the anchor `id`: scroll to it and pulse a box around it.
pub fn start(ctx: &Context, id: &str) {
    let jump = Jump { id: id.to_string(), started: now(ctx), scroll_frames: SCROLL_FRAMES, retargeted: false };
    ctx.data_mut(|d| d.insert_temp(jump_id(), jump));
    ctx.request_repaint();
}

/// The anchor that pulses and how strong the box is now; `None` when there is none.
#[cfg(test)]
pub fn active(ctx: &Context) -> Option<(String, f32)> {
    let jump: Jump = ctx.data(|d| d.get_temp(jump_id()))?;
    let k = intensity(now(ctx) - jump.started, steady(ctx));
    (!jump.id.is_empty() && k > 0.0).then_some((jump.id, k))
}

/// The start of a frame of the dialog: no anchor is drawn yet.
pub fn begin(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(seen_id(), Seen::default()));
}

/// The end of a frame of the dialog: the page is scrolled to the anchor of a jump; a jump to an anchor that the page
/// did not draw (a font of one area while one font is used for all) goes to the row's fallback; a jump that has run
/// out ends.
///
/// The scroll is asked for here, with a `ui` outside the areas of a page: egui's `ScrollArea` takes the targets of
/// both directions when it ends, also the one it does not scroll, so what [`mark`] asks for on the Keybindings tab,
/// inside an area that scrolls sideways, never reaches the page.
pub fn end(ui: &Ui) {
    let ctx = ui.ctx();
    let Some(mut jump) = ctx.data(|d| d.get_temp::<Jump>(jump_id())) else { return };
    if jump.id.is_empty() {
        return;
    }
    if now(ctx) - jump.started >= DURATION {
        ctx.data_mut(|d| d.remove::<Jump>(jump_id()));
        return;
    }
    let seen: Seen = ctx.data(|d| d.get_temp(seen_id())).unwrap_or_default();
    match seen.0.iter().find(|(id, _)| *id == jump.id) {
        Some((_, rect)) if jump.scroll_frames > 0 => {
            ui.scroll_to_rect(rect.expand(8.0), Some(Align::Center));
            jump.scroll_frames -= 1;
            ctx.data_mut(|d| d.insert_temp(jump_id(), jump));
        }
        None if !jump.retargeted => {
            // (the page of the row's tab was drawn in this frame, or the jump would have no tab)
            if let Some(fallback) = registry::entry(&jump.id).and_then(|e| e.fallback) {
                jump.id = fallback.to_string();
                jump.retargeted = true;
                jump.scroll_frames = SCROLL_FRAMES;
                ctx.data_mut(|d| d.insert_temp(jump_id(), jump));
            }
        }
        _ => {}
    }
    ctx.request_repaint();
}

/// The anchors drawn since `begin`, for the tests.
#[cfg(test)]
pub fn seen(ctx: &Context) -> Vec<(String, Rect)> {
    ctx.data(|d| d.get_temp::<Seen>(seen_id())).unwrap_or_default().0
}

/// An anchor id chosen at run time, from a set of literals (`match area { … => anchor_id("fonts.ui") }`):
/// the registry test finds the literal by this call, as it finds those of `anchor` and `mark`.
pub const fn anchor_id(id: &'static str) -> &'static str {
    id
}

/// Draw `add` and make its rect the anchor `id`.
pub fn anchor<R>(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let out = ui.scope(add);
    mark(ui, id, out.response.rect);
    out.inner
}

/// Make `rect` the anchor `id`: it is recorded, and while a jump is to it, scrolled into view and
/// boxed. An empty rect is no anchor.
pub fn mark(ui: &Ui, id: &str, rect: Rect) {
    // nothing was drawn (a part of a page that has nothing to show now): there is nothing to box
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let ctx = ui.ctx();
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Seen>(seen_id()).0.push((id.to_string(), rect)));
    let Some(jump) = ctx.data(|d| d.get_temp::<Jump>(jump_id())).filter(|j| j.id == id) else { return };
    if jump.scroll_frames > 0 {
        // for an area around the anchor, such as the one that scrolls sideways; [`end`] counts and scrolls the page
        ui.scroll_to_rect(rect.expand(8.0), Some(Align::Center));
    }
    let k = intensity(now(ctx) - jump.started, steady(ctx));
    if k > 0.0 {
        // the box may reach a little beyond the page's own clip rectangle
        ui.painter().with_clip_rect(ui.clip_rect().expand(6.0)).add(crate::pulse::shapes(rect.expand(3.0), k));
        ctx.request_repaint();
    }
}
