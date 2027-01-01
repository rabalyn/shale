//! A table cell being edited is never written into another cell (EDIT-510).
//!
//! The grid knows its cell, and the changes it keeps for the next frame, by the table's number in the note. When something else
//! changed the note since the editor drew it (a sync, another program, another tab), that number may mean another table now.

use super::NoteEditor;
use crate::i18n::{tr, tr_args};
use crate::media::paste_in::{front_len, place_sure};
use crate::table::{byte_range, find_tables};
use eframe::egui;
use std::path::Path;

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
        if !self.grid.holds() && self.table_edit.is_none() {
            return;
        }
        let Some((of, drawn)) = self.win.drawn() else { return };
        let old = written.as_deref().unwrap_or(drawn);
        let same_note = of == rel;
        if same_note && old == text {
            return;
        }
        // what was typed until now is a step of its own, so that undo never takes the other change back with it
        if (!same_note || old[front_len(old)..] != text[front_len(text)..]) && self.grid.forget_before() {
            undo.of(of).checkpoint(old);
        }
        let to = |n: usize| table_now(old, n, text).filter(|_| same_note);
        let mut dropped = self.grid.follow(&to);
        if let Some((n, change)) = self.table_edit.take() {
            match to(n) {
                Some(m) => self.table_edit = Some((m, change)),
                None => dropped.other = true,
            }
        }
        if dropped.cell || dropped.typed.is_some() {
            // the keyboard goes to nothing: what is typed next must not land in the note
            ctx.memory_mut(|m| m.surrender_focus(crate::table_grid::TableGrid::cell_id(self.id)));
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
        let drawn = self.win.drawn().filter(|(of, _)| *of == rel).map(|(_, drawn)| drawn);
        c.written.as_deref().or(drawn).is_some_and(|old| table_now(old, c.table, now) == Some(table))
    }
}
