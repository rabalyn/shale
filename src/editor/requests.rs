//! What the editor does at the start of a frame, before its text box: the requests made since the last frame (a table
//! change, a toolbar command, a formula, a jump...) and the keys that edit the text on their own (EDIT-206).

use super::NoteEditor;
use crate::markdown;
use eframe::egui::{
    text::{CCursor, CCursorRange},
    Key, Modifiers, Ui,
};
use std::path::Path;

impl NoteEditor {
    /// The requests of the last frame, done on the text in the order of the frame. True when the text changed.
    pub(super) fn apply_requests(&mut self, ui: &mut Ui, text: &mut String, rel: &Path, undo: &mut crate::undo::Histories, focused: bool) -> bool {
        // Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z walk the note's history, never the text box's snapshots of the text, which can be another note's
        // (EDIT-196, EDIT-508)
        let mut changed = self.typing_history(ui, text, rel, undo.of(rel), focused);
        if let Some((n, change)) = self.table_edit.take() {
            changed |= self.apply_table_edit(ui, text, undo.of(rel), n, &change, true);
        }
        // a toolbar command goes to the cell being edited (EDIT-030); else to the note below
        if let Some(n) = self.grid.cell.as_ref().map(|c| c.table) {
            if let Some(cmd) = self.format_request.take() {
                self.grid.format(ui.ctx(), self.id, n, cmd);
            }
        }
        for (n, change, step) in std::mem::take(&mut self.grid.pending) {
            changed |= self.apply_table_edit(ui, text, undo.of(rel), n, &change, step);
        }
        if let Some((_, done)) = self.pending_relink.take().filter(|(for_rel, _)| for_rel == rel) {
            changed |= self.apply_relink(ui, text, undo.of(rel), &done);
        }
        for (for_rel, insert) in std::mem::take(&mut self.pending_insert) {
            if for_rel == rel {
                changed |= self.apply_insert(ui, text, undo.of(rel), &insert);
            } else {
                self.pending_insert.push((for_rel, insert));
            }
        }
        if let Some((before, give_back)) = self.grid.ended.take() {
            self.end_cell_edit(ui, text, undo.of(rel), before, give_back);
        }
        if let Some(cmd) = self.format_request.take() {
            if self.apply_format(ui, text, cmd, undo.of(rel)) {
                changed = true;
            }
        }
        if let Some(req) = self.replace_request.take() {
            if self.apply_replacements(ui, text, req, undo.of(rel)) {
                changed = true;
            }
        }
        if let Some((op, at)) = self.thesis_request.take() {
            if self.apply_thesis(ui, text, &op, at, undo.of(rel)) {
                changed = true;
            }
        }
        if let Some(req) = self.link_request.take() {
            if req.rel != rel {
                self.refused = Some(crate::i18n::tr("insert-changed"));
            } else if self.apply_links(ui, text, &req, undo.of(rel)) {
                changed = true;
            }
        }
        // a template's text put into the note (TPL-012)
        if let Some(req) = self.template_request.take().filter(|r| r.rel == rel) {
            if self.apply_template(ui, text, req, undo.of(rel)) {
                changed = true;
            }
        }
        if let Some(e) = self.formula_request.take() {
            if self.apply_formula(ui, text, &e, undo.of(rel)) {
                changed = true;
            }
        }
        changed |= self.apply_menu(ui, text, undo.of(rel));
        if let Some(at) = self.label_fix.take() {
            if self.apply_label_fix(ui, text, at, undo.of(rel)) {
                changed = true;
            }
        }
        // the folded callouts that find, `:` or a jump of the cursor asked to open (EDIT-160)
        if self.open_callouts(ui, text, undo.of(rel)) {
            changed = true;
        }
        changed
    }

    /// The app changed the text of the note from `old` to `new` between two frames (the link of a download became its file's, EXT-441): the
    /// cursor, the selection and the places vim remembers move with the text. The front matter alone is followed at the next frame
    /// (VAULT-045), and so are the dates that a save adds to `new`. An editor that did not show `old` keeps its places.
    pub fn follow_change(&mut self, ctx: &eframe::egui::Context, old: &str, new: &str) {
        let (seen, now) = (super::front_matter_extent(old), super::front_matter_extent(new));
        if self.fm_seen.as_ref().is_some_and(|f| *f != seen) {
            // the save of a change before this one, in the same frame
            self.follow_front_matter(ctx, old);
        }
        if self.fm_seen.as_ref() != Some(&seen) || old[seen.0.len()..] == new[now.0.len()..] {
            return;
        }
        self.fm_seen = Some(now);
        let same = old.chars().zip(new.chars()).take_while(|(a, b)| a == b).count();
        let (was, is) = (old.chars().count(), new.chars().count());
        let tail = old.chars().rev().zip(new.chars().rev()).take(was.min(is) - same).take_while(|(a, b)| a == b).count();
        let shift = |at: usize| super::after_relink(at, &(same..was - tail), is - tail - same);
        if let Some(r) = self.sel().get(ctx) {
            self.sel().set(ctx, super::moving_first(shift(r.primary.index.0), shift(r.secondary.index.0)));
        }
        self.last_selection = self.last_selection.map(|(a, b)| (shift(a), shift(b)));
        if self.vim_enabled {
            self.vim.follow(new, &shift);
            self.vim_expected = self.vim_expected.map(|(a, b)| (shift(a), shift(b)));
        }
    }

    /// Smart lists and headings: Enter continues a list, a carousel (EDIT-206) or a quote (EDIT-500), Tab / Shift+Tab indent or change levels,
    /// Alt+Up / Alt+Down move lines. True when the text changed.
    pub(super) fn smart_edit_keys(&mut self, ui: &mut Ui, text: &mut String, rel: &Path, undo: &mut crate::undo::Histories) -> bool {
        let mut changed = false;
        if let Some(range) = self.selection(ui.ctx()) {
            let a = markdown::char_to_byte(text, range.primary.index.0);
            let b = markdown::char_to_byte(text, range.secondary.index.0);
            let sel = a.min(b)..a.max(b);
            let (alt_up, alt_down) = ui.input_mut(|i| (i.consume_key(Modifiers::ALT, Key::ArrowUp), i.consume_key(Modifiers::ALT, Key::ArrowDown)));
            let result: Option<(String, std::ops::Range<usize>)> = if alt_up || alt_down {
                crate::lists::move_lines(text, sel.clone(), alt_up)
            } else {
                ui.input_mut(|i| crate::lists::take_key_edit(i, text, sel.clone(), |t, c| crate::carousel::continue_slide(t, c).or_else(|| crate::callout::attendees::enter(t, c)).or_else(|| crate::callout::quote_enter::enter(t, c))))
            };
            if let Some((t, r)) = result {
                undo.of(rel).checkpoint(text);
                let before = std::mem::replace(text, t);
                changed = true;
                let cs = markdown::byte_to_char(text, r.start);
                let ce = markdown::byte_to_char(text, r.end);
                // a line move, a list item or an indent is a step of its own for Ctrl+Z
                undo.of(rel).checkpoint(text);
                self.record_edit(ui.ctx(), &before, text, CCursorRange::two(CCursor::new(cs), CCursor::new(ce)));
            }
        }
        changed
    }
}
