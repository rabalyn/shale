//! The reading pane beside the tree of a family with a `view` (EXT-123, #1067): what is chosen in the tree is shown here, inside the view,
//! read-only.
//!
//! * [`thread`]: the model, read from the text of the vault's index once per changed note: the header, the articles in the order of the
//!   note, the person's part. No egui.
//! * [`draw`]: the drawing. The bodies are drawn by the reading view (`reader::show`), so a link, an embed or an image obeys the rules and
//!   the settings it obeys there; only the actions that open something are taken from the reading view, never one that writes.
//!
//! This module makes the two panes one view: the tree on the left, a border that can be dragged, the pane on the right; in a window too
//! narrow for both ([`NARROW_BELOW`]) one of them with a Back button. [`PaneUi`] is what the window keeps of it between frames.
//!
//! **The keys** are the mail view's (MAIL-064): Up and Down in the tree only move the selection, as j and k move the cursor of the message
//! list; the pane shows an item when it is chosen with a click or Enter, as Enter and a click open a message.

pub mod draw;
pub mod thread;

use super::family_notes;
use super::tree::draw::Choice;
use crate::app::ShaleApp;
use crate::registry::Key;
use crate::vault::NoteIndex;
use eframe::egui::{self, vec2, CornerRadius, Rect, Sense, Ui};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use thread::Thread;

/// The least width of the tree.
pub const MIN_TREE_W: f32 = 240.0;
/// The least width of the pane.
pub const MIN_PANE_W: f32 = 320.0;
/// The width of the border between them, which is the handle that is dragged.
pub const HANDLE_W: f32 = 8.0;
/// A view narrower than this shows the tree or the pane, not both: the tree and the pane at their least width and the border between.
pub const NARROW_BELOW: f32 = MIN_TREE_W + HANDLE_W + MIN_PANE_W;

/// The thread of a note and what it was read from: the same note (the same `Arc` of the vault's index) is not read again.
struct Cached {
    rel: PathBuf,
    note: Arc<NoteIndex>,
    thread: Arc<Thread>,
}

/// What the window keeps of the reading pane of one view between frames.
#[derive(Default)]
pub struct PaneUi {
    cached: Option<Cached>,
    /// The note that was drawn last: another one starts at the top.
    shown: Option<PathBuf>,
    heights: draw::Heights,
    /// In a narrow view: the person went Back, so the tree is shown although an item is open. Choosing an item clears it.
    pub(crate) tree_shown: bool,
    /// The width of the tree while its border is dragged.
    dragging: Option<f32>,
    /// How many threads were read: a frame with the same note reads none.
    #[cfg(test)]
    pub parsed: usize,
    /// How many parts of the thread were laid out in the last frame: only the ones near the visible part are.
    #[cfg(test)]
    pub drawn: usize,
    /// The part count of the last frame.
    #[cfg(test)]
    pub total: usize,
    /// Where the border between the tree and the pane was drawn in the last frame; none in a narrow view.
    #[cfg(test)]
    pub handle: Option<Rect>,
}

/// The width of the tree in a view `avail` wide: the width that was set (or about a third of the view), at least [`MIN_TREE_W`] and so
/// that the pane keeps [`MIN_PANE_W`]. Only meant for a view that is not narrow.
pub fn tree_width(avail: f32, wanted: Option<f32>) -> f32 {
    let most = (avail - MIN_PANE_W - HANDLE_W).max(MIN_TREE_W);
    wanted.unwrap_or((avail * 0.38).clamp(MIN_TREE_W, 420.0)).clamp(MIN_TREE_W, most)
}

/// The thread of the note `rel` for the view `key` of `family` of `addon`: read once per changed note (the cache is by the `Arc` of the
/// vault's index). None when the vault has no such note any more or the family is unknown.
pub fn thread_for(app: &mut ShaleApp, addon: &str, family: &str, key: &str, rel: &Path) -> Option<Arc<Thread>> {
    let note = app.vault.as_ref()?.notes.get(rel)?;
    let state = app.addon_ui.panes.entry(key.to_string()).or_default();
    if let Some(c) = state.cached.as_ref().filter(|c| c.rel == rel && Arc::ptr_eq(&c.note, note)) {
        return Some(Arc::clone(&c.thread));
    }
    let (families, item_families) = app.addons_app.note_families(addon)?;
    let layout = family_notes::family_of(families, item_families, family)?;
    let thread = Arc::new(Thread::of(layout, rel, &note.text, note.unreadable.as_deref()));
    #[cfg(test)]
    {
        state.parsed += 1;
    }
    state.cached = Some(Cached { rel: rel.to_path_buf(), note: Arc::clone(note), thread: Arc::clone(&thread) });
    Some(thread)
}

impl ShaleApp {
    /// The note the panels of the right sidebar that only read (Backlinks, Outgoing links, Outline, Local graph) show: the open note, else the
    /// note that the reading pane of the active add-on view shows while the vault's index has it (EXT-126). `current_path()` stays none for
    /// a view, so nothing that changes a note (rename, trash, history, properties) acts on it.
    pub fn panel_path(&self) -> Option<PathBuf> {
        self.current_path().or_else(|| {
            let crate::app::View::Source(s) = &self.tabbar.tabs.get(self.tabbar.active)?.view else { return None };
            let rel = s.state.get::<super::view::ViewRef>()?.note.clone()?;
            self.vault.as_ref()?.notes.contains_key(&rel).then_some(rel)
        })
    }
}

/// Draws the view of a family with a tree: the tree (drawn by `tree`), and the pane of the note `open` beside it, or one of them when the
/// view is narrow. The item that was chosen in the tree.
pub fn show_split(app: &mut ShaleApp, ui: &mut Ui, key: &Key, open: Option<&Path>, tree: impl FnOnce(&mut ShaleApp, &mut Ui) -> Option<Choice>) -> Option<Choice> {
    let (avail, height) = (ui.available_width(), ui.available_height());
    let state_key = key.as_str().to_string();
    let thread = open.and_then(|rel| thread_for(app, key.addon(), key.name(), &state_key, rel));
    let gone = open.is_some() && thread.is_none();
    let word = key.name().to_string();
    let addon = crate::extension::app::page::name_of(key.addon());
    if avail < NARROW_BELOW {
        let tree_wanted = app.addon_ui.panes.entry(state_key).or_default().tree_shown;
        return match (open, &thread) {
            (Some(rel), Some(thread)) if !tree_wanted => {
                draw::pane(app, ui, &draw::Place { key: key.as_str(), family: &word, addon: &addon, rel, thread, narrow: true });
                None
            }
            _ => tree(app, ui),
        };
    }
    let wanted = app.addon_ui.panes.entry(state_key.clone()).or_default().dragging.or(app.cfg.addon_tree_width.map(|w| w as f32));
    let tree_w = tree_width(avail, wanted);
    let mut chosen = None;
    let mut dragged: Option<(f32, bool)> = None;
    #[cfg(test)]
    let mut handle = None;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.allocate_ui_with_layout(vec2(tree_w, height), egui::Layout::top_down(egui::Align::Min), |ui| {
            chosen = tree(app, ui);
        });
        let (rect, resp) = ui.allocate_exact_size(vec2(HANDLE_W, height), Sense::drag());
        let resp = resp.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        #[cfg(test)]
        {
            handle = Some(rect);
        }
        let hot = resp.hovered() || resp.dragged();
        let (line, colour) = if hot { (2.0, crate::theme::palette().accent) } else { (1.0, crate::theme::palette().border) };
        ui.painter().rect_filled(Rect::from_center_size(rect.center(), vec2(line, rect.height())), CornerRadius::ZERO, colour);
        if resp.dragged() {
            dragged = Some((tree_w + resp.drag_delta().x, false));
        } else if resp.drag_stopped() {
            dragged = Some((tree_w, true));
        }
        let rest = ui.available_width();
        ui.allocate_ui_with_layout(vec2(rest, height), egui::Layout::top_down(egui::Align::Min), |ui| match (open, &thread) {
            (Some(rel), Some(thread)) => draw::pane(app, ui, &draw::Place { key: key.as_str(), family: &word, addon: &addon, rel, thread, narrow: false }),
            _ => {
                let text = if gone { format!("This {word} is not there any more.") } else { format!("Choose a {word} to read it here.") };
                egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| crate::theme::hint(ui, text));
            }
        });
    });
    #[cfg(test)]
    {
        app.addon_ui.panes.entry(state_key.clone()).or_default().handle = handle;
    }
    if let Some((w, done)) = dragged {
        let w = tree_width(avail, Some(w));
        let state = app.addon_ui.panes.entry(key.as_str().to_string()).or_default();
        if done {
            state.dragging = None;
            app.cfg.addon_tree_width = Some(w.round() as u32);
        } else {
            state.dragging = Some(w);
        }
    }
    chosen
}

#[cfg(test)]
mod ui_tests;

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-123
    #[test]
    fn ext_123_the_tree_is_given_its_width_and_the_pane_keeps_its_least_width() {
        let wide = 1400.0;
        assert_eq!(tree_width(wide, Some(300.0)), 300.0);
        assert_eq!(tree_width(wide, Some(10.0)), MIN_TREE_W, "not narrower than the least width");
        assert_eq!(tree_width(wide, Some(5000.0)), wide - MIN_PANE_W - HANDLE_W, "the pane keeps its least width");
        let default = tree_width(wide, None);
        assert!((MIN_TREE_W..=420.0).contains(&default));
        // the least window that is not narrow has both at their least width, and nothing more
        assert_eq!(tree_width(NARROW_BELOW, None), MIN_TREE_W);
        assert_eq!(tree_width(NARROW_BELOW, Some(400.0)), MIN_TREE_W);
        // a degenerate width never gives a width below the least or a NaN
        for avail in [0.0, 1.0, 100.0, f32::MAX] {
            let w = tree_width(avail, Some(f32::MAX));
            assert!(w >= MIN_TREE_W && w.is_finite() || avail == f32::MAX, "{avail} -> {w}");
        }
    }
}
