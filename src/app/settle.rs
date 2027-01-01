//! The window's side of the panels' pace (PERF-060 to PERF-065, `panel_settle`): what a frame tells
//! `Settle` before the panels are drawn, and where a click on an entry of the outline goes.

use super::ShaleApp;
use crate::panel_settle::{Frame, VaultState};
use crate::scheduler;
use eframe::egui;
use std::path::Path;

impl ShaleApp {
    /// The start of the layout of a frame: the panels that read the open note's text are given a new state when the rule says so
    /// (PERF-060, PERF-061). A click, from its press to the frame after its release, or a key of a shortcut (or of no text
    /// field) holds the panels as they were, and the next frame updates them: the click is drawn, and lands, on what the person saw.
    pub(crate) fn settle_tick(&mut self, ctx: &egui::Context) {
        // the note the panels read: the open note, else the one the reading pane of a view shows (EXT-126). That one is nobody's text box,
        // so any change of it is a change of the vault and shows at once (PERF-061), and the counts of the status bar, which go by
        // `current_path`, still have no note beside a view.
        let rel = self.panel_path();
        let own = self.tabbar.tabs.get(self.tabbar.active).is_some_and(|t| t.view.path().is_some());
        let vault = self.vault.as_ref().map(|v| rel.as_deref().filter(|_| own).map_or(VaultState { uid: v.uid, generation: v.generation, without: v.generation, index_epoch: v.index_epoch() }, |r| VaultState::of(v, r)));
        let live = rel.as_deref().and_then(|r| self.notes.get(r).map(|d| d.text.as_str()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(r)).map(|n| n.text.as_str())));
        let wants_keys = crate::clickable::canvas_focus::typing(ctx);
        let pressed = ctx.input(|i| {
            i.pointer.any_down() || i.pointer.any_released() || i.pointer.any_pressed() || i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, modifiers, .. } if modifiers.command || modifiers.alt || !wants_keys))
        });
        self.side.settle.tick(&Frame { now: scheduler::now(), rel: rel.as_deref(), vault, live, pressed });
        if self.side.settle.is_armed() {
            ctx.request_repaint();
        }
    }

    /// A click on an entry of the outline (PERF-063): the heading of the note as it is now, found by its level and title and, of
    /// several, the one nearest to where the entry was (a `GotoHeading` that names no entry, as from the chat, goes to its line). A
    /// heading that was renamed or deleted since the outline was made is not there: nothing moves, and the outline shows the note as
    /// it is in the next frame.
    pub(crate) fn goto_heading_of(&mut self, rel: &Path, line: usize, entry: Option<&crate::outline_follow::Entry>) {
        let Some(entry) = entry else { return self.goto_heading(rel, line) };
        let text = self.notes.get(rel).map(|d| d.text.as_str()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(rel)).map(|n| n.text.as_str()));
        // of several of the same title the one nearest to where the entry is in the text as it is now
        let line = text.and_then(|t| crate::outline_follow::refind(t, &crate::outline_follow::Entry { line: self.side.settle.in_live(t, entry.line), ..entry.clone() }));
        if let Some(line) = line {
            self.goto_heading(rel, line);
        }
    }
}
