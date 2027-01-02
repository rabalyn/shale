//! A table cell being edited is never written into another cell (EDIT-512).
//!
//! The grid knows its cell, and the changes it keeps for the next frame, by the table's number in the note. When something else
//! changed the note since the editor drew it (a sync, another program, another tab), that number may mean another table now. So
//! may another note the same editor shows, while a rename leaves the note what it was.

use super::NoteEditor;
use crate::i18n::{tr, tr_args};
use crate::media::paste_in::{front_len, place_sure};
use crate::table::{byte_range, find_tables};
use eframe::egui;
use std::path::{Path, PathBuf};

/// The number in `now` of the table that has the number `n` in `old`: only when it is surely the same one, unchanged.
fn table_now(old: &str, n: usize, now: &str) -> Option<usize> {
    if old == now {
        return Some(n);
    }
    let table = find_tables(old).into_iter().nth(n)?;
    let at = place_sure(old, now, byte_range(old, &table.lines))?;
    find_tables(now).iter().position(|t| byte_range(now, &t.lines) == at)
}

impl NoteEditor {
    /// Call at the start of a frame, before anything of the grid is written and before the table of blocks follows `text`: its
    /// copy is then the note as it was drawn last. What the grid holds goes on with the table's new number, or, when the table is
    /// not surely the same, is dropped and the person told.
    pub(super) fn grid_follow(&mut self, ctx: &egui::Context, rel: &Path, text: &str, undo: &mut crate::undo::Histories) {
        // the note the app wrote for the cell since then (a formula from the builder): it counts once, in place of the drawn one
        let written = self.grid.cell.as_mut().and_then(|c| c.written.take());
        let moved = self.grid.moved.take();
        if !self.grid.holds() && self.table_edit.is_none() {
            return;
        }
        let Some((drawn_of, drawn)) = self.win.drawn() else { return };
        let of = moved.as_deref().unwrap_or(drawn_of);
        let old = written.as_deref().unwrap_or(drawn);
        if of != rel {
            // another note in this tab: nothing held is done to it, and the keyboard it asked for stays its own
            if self.grid.forget_before() {
                undo.of(of).checkpoint(old);
            }
            let dropped = self.grid.follow(&|_| None);
            (self.grid.ended, self.table_edit) = (None, None);
            if dropped.cell {
                ctx.memory_mut(|m| m.surrender_focus(crate::table_grid::TableGrid::cell_id(self.id)));
            }
            if let Some(typed) = dropped.typed {
                self.grid.said = Some(tr_args("table-left-typed", &[("text", &typed)]));
            }
            return;
        }
        if old == text {
            return;
        }
        // what was typed until now is a step of its own, so that undo never takes the other change back with it
        if old[front_len(old)..] != text[front_len(text)..] && self.grid.forget_before() {
            undo.of(of).checkpoint(old);
        }
        let to = |n: usize| table_now(old, n, text);
        let mut dropped = self.grid.follow(&to);
        if let Some((n, change)) = self.table_edit.take() {
            match to(n) {
                Some(m) => self.table_edit = Some((m, change)),
                None => dropped.other = true,
            }
        }
        if dropped.cell || dropped.typed.is_some() {
            // the keyboard goes to nothing: what is typed next must not land in the note
            let cell = crate::table_grid::TableGrid::cell_id(self.id);
            if ctx.memory(|m| m.has_focus(cell)) {
                // the guard of NAV-037 leaves this loss as it is
                self.grid.let_go = Some(ctx.cumulative_frame_nr());
            }
            ctx.memory_mut(|m| m.surrender_focus(cell));
            self.request_focus = false;
            self.focus_retry = 0;
        }
        self.grid.said = match dropped.typed {
            Some(typed) => Some(tr_args("table-changed-typed", &[("text", &typed)])),
            None if dropped.cell => Some(tr("table-changed-ended")),
            None if dropped.other => Some(tr("table-changed-nothing")),
            None => self.grid.said.take(),
        };
    }

    /// The note this editor drew was renamed or moved (`map` gives its new path): what the grid holds is still of this note.
    pub fn note_moved(&mut self, map: &dyn Fn(&Path) -> Option<PathBuf>) {
        if !self.grid.holds() && self.table_edit.is_none() {
            return;
        }
        let Some(from) = self.grid.moved.as_deref().or(self.win.drawn().map(|(of, _)| of)) else { return };
        if let Some(to) = map(from) {
            self.grid.moved = Some(to);
        }
    }

    /// Give the frame's answer what [`Self::grid_follow`] has to say: after any other action, never in place of one.
    pub(super) fn grid_say(&mut self, ctx: &egui::Context, action: &mut Option<super::EditorAction>) {
        if action.is_none() {
            *action = self.grid.said.take().map(super::EditorAction::Say);
        } else if self.grid.said.is_some() {
            ctx.request_repaint();
        }
    }

    /// Whether this editor edits the cell `(table, row, col)` of the note `now` of `rel`: its own number of the table may still be
    /// that of the note as it drew it.
    pub fn edits_cell(&self, rel: &Path, now: &str, (table, row, col): (usize, usize, usize)) -> bool {
        let Some(c) = self.grid.cell.as_ref().filter(|c| (c.row, c.col) == (row, col)) else { return false };
        let drawn = self.win.drawn().filter(|(of, _)| self.grid.moved.as_deref().unwrap_or(of) == rel).map(|(_, drawn)| drawn);
        c.written.as_deref().or(drawn).is_some_and(|old| table_now(old, c.table, now) == Some(table))
    }
}
