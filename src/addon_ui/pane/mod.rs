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

use super::tree::draw::Choice;
use crate::app::ShaleApp;
use crate::registry::Key;
use crate::tree_kit::{split, NARROW_BELOW};
use crate::vault::{NoteIndex, Vault};
#[cfg(test)]
use eframe::egui::Rect;
use eframe::egui::{self, Ui};
use shale_source_protocol::NoteLayout;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use thread::Thread;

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

/// What the pane reads of the window: the vault's index and the layout of the family the view stands for (none: the family is unknown).
pub struct Source<'a> {
    pub vault: &'a Vault,
    pub layout: Option<&'a NoteLayout>,
}

/// The thread of the note `rel`: read once per changed note (the cache is by the `Arc` of the vault's index). None when the vault has no such
/// note any more or the family is unknown.
pub fn thread_for(state: &mut PaneUi, source: &Source, rel: &Path) -> Option<Arc<Thread>> {
    let note = source.vault.notes.get(rel)?;
    if let Some(c) = state.cached.as_ref().filter(|c| c.rel == rel && Arc::ptr_eq(&c.note, note)) {
        return Some(Arc::clone(&c.thread));
    }
    let thread = Arc::new(Thread::of(source.layout?, rel, &note.text, note.unreadable.as_deref()));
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

/// What the split shows: what the pane reads, which view it is and the note the pane shows (none: no ticket is chosen).
#[derive(Clone, Copy)]
pub struct Shown<'a> {
    pub source: &'a Source<'a>,
    pub key: &'a Key,
    /// the name the add-on writes itself with (EXT-232)
    pub addon: &'a str,
    pub open: Option<&'a Path>,
}

/// Draws the view of a family with a tree: the tree (drawn by `tree`), and the pane of the note `shown.open` beside it (drawn by `pane`), or
/// one of them when the view is narrow. The item that was chosen in the tree. `saved_width` is the width of the tree that is kept
/// (`addon_tree_width`). The caller hands over the pieces it draws from and keeps; nothing here takes the window (DEV-126).
pub fn show_split(ui: &mut Ui, state: &mut PaneUi, saved_width: &mut Option<u32>, shown: Shown, tree: impl FnOnce(&mut Ui) -> Option<Choice>, pane: impl FnOnce(&mut Ui, &mut PaneUi, &draw::Place)) -> Option<Choice> {
    let Shown { source, key, addon, open } = shown;
    let avail = ui.available_width();
    let thread = open.and_then(|rel| thread_for(state, source, rel));
    let gone = open.is_some() && thread.is_none();
    let word = key.name().to_string();
    let (mut tree, mut pane) = (Some(tree), Some(pane));
    if avail < NARROW_BELOW {
        return match (open, &thread) {
            (Some(rel), Some(thread)) if !state.tree_shown => {
                if let Some(draw_pane) = pane.take() {
                    draw_pane(ui, state, &draw::Place { key: key.as_str(), family: &word, addon, rel, thread, narrow: true });
                }
                None
            }
            _ => tree.take().and_then(|draw_tree| draw_tree(ui)),
        };
    }
    let mut chosen = None;
    let mut dragging = state.dragging;
    let _handle = split(ui, &mut dragging, saved_width, |ui, first| {
        if first {
            if let Some(draw_tree) = tree.take() {
                chosen = draw_tree(ui);
            }
            return;
        }
        match (open, &thread) {
            (Some(rel), Some(thread)) => {
                if let Some(draw_pane) = pane.take() {
                    draw_pane(ui, state, &draw::Place { key: key.as_str(), family: &word, addon, rel, thread, narrow: false });
                }
            }
            _ => {
                let text = if gone { format!("This {word} is not there any more.") } else { format!("Choose a {word} to read it here.") };
                egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| crate::theme::hint(ui, text));
            }
        }
    });
    state.dragging = dragging;
    #[cfg(test)]
    {
        state.handle = Some(_handle);
    }
    chosen
}

#[cfg(test)]
mod ui_tests;
