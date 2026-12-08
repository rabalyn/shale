//! What the editor does at the start of a frame, before its text box: the requests made since the last frame (a table
//! change, a toolbar command, a formula, a jump...) and the keys that edit the text on their own (EDIT-206).

use super::NoteEditor;
use crate::markdown;
use crate::vault::Vault;
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange},
    Key, Modifiers, Ui,
};
use std::path::Path;

impl NoteEditor {
    /// The requests of the last frame, done on the text in the order of the frame. True when the text changed.
    pub(super) fn apply_requests(&mut self, ui: &mut Ui, text: &mut String, vault: &Vault, rel: &Path, undo: &mut crate::undo::Histories, focused: bool) -> bool {
        let mut changed = false;
        // Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z walk the note's history, not the text box's snapshots of the whole text (EDIT-196)
        if !self.vim_enabled {
            changed |= self.typing_history(ui, text, rel, undo.of(rel), focused);
        }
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
        if let Some((before, give_back)) = self.grid.ended.take() {
            self.end_cell_edit(ui, text, undo.of(rel), before, give_back);
        }
        self.refresh_links(text, vault, rel);
        if let Some(cmd) = self.format_request.take() {
            if self.apply_format(ui, text, cmd, undo.of(rel)) {
                changed = true;
                self.refresh_links(text, vault, rel);
            }
        }
        if let Some(req) = self.replace_request.take() {
            if self.apply_replacements(ui, text, req, undo.of(rel)) {
                changed = true;
                self.refresh_links(text, vault, rel);
            }
        }
        if let Some((op, at)) = self.thesis_request.take() {
            if self.apply_thesis(ui, text, &op, at, undo.of(rel)) {
                changed = true;
                self.refresh_links(text, vault, rel);
            }
        }
        if let Some((at, links)) = self.link_request.take() {
            if self.apply_links(ui, text, at, &links, undo.of(rel)) {
                changed = true;
                self.refresh_links(text, vault, rel);
            }
        }
        if let Some(e) = self.formula_request.take() {
            if self.apply_formula(ui, text, &e, undo.of(rel)) {
                changed = true;
                self.refresh_links(text, vault, rel);
            }
        }
        if let Some(at) = self.label_fix.take() {
            if self.apply_label_fix(ui, text, at, undo.of(rel)) {
                changed = true;
                self.refresh_links(text, vault, rel);
            }
        }
        // the folded callouts that find, `:` or a jump of the cursor asked to open (EDIT-160)
        if self.open_callouts(ui, text, undo.of(rel)) {
            changed = true;
            self.refresh_links(text, vault, rel);
        }
        changed
    }

    /// Smart lists and headings: Enter continues a list or a carousel (EDIT-206), Tab / Shift+Tab indent or change levels,
    /// Alt+Up / Alt+Down move lines. True when the text changed.
    pub(super) fn smart_edit_keys(&mut self, ui: &mut Ui, text: &mut String, vault: &Vault, rel: &Path, undo: &mut crate::undo::Histories) -> bool {
        let mut changed = false;
        if let Some(range) = egui::text_edit::TextEditState::load(ui.ctx(), self.id).and_then(|st| st.cursor.char_range()) {
            let a = markdown::char_to_byte(text, range.primary.index.0);
            let b = markdown::char_to_byte(text, range.secondary.index.0);
            let sel = a.min(b)..a.max(b);
            let (alt_up, alt_down) = ui.input_mut(|i| (i.consume_key(Modifiers::ALT, Key::ArrowUp), i.consume_key(Modifiers::ALT, Key::ArrowDown)));
            let (enter, tab, shift_tab) = ui.input(|i| {
                (
                    i.events.iter().any(|e| matches!(e, egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.is_none())),
                    i.events.iter().any(|e| matches!(e, egui::Event::Key { key: Key::Tab, pressed: true, modifiers, .. } if modifiers.is_none())),
                    i.events.iter().any(|e| matches!(e, egui::Event::Key { key: Key::Tab, pressed: true, modifiers, .. } if modifiers.shift_only())),
                )
            });
            let mut result: Option<(String, std::ops::Range<usize>)> = None;
            if alt_up || alt_down {
                result = crate::lists::move_lines(text, sel.clone(), alt_up);
            } else if enter && sel.is_empty() {
                if let Some((t, c)) = crate::lists::continue_list(text, sel.start).or_else(|| crate::carousel::continue_slide(text, sel.start)) {
                    ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
                    result = Some((t, c..c));
                }
            } else if tab || shift_tab {
                if let Some(r) = crate::lists::indent(text, sel.clone(), shift_tab) {
                    ui.input_mut(|i| {
                        i.consume_key(Modifiers::NONE, Key::Tab);
                        i.consume_key(Modifiers::SHIFT, Key::Tab);
                    });
                    result = Some(r);
                }
            }
            if let Some((t, r)) = result {
                undo.of(rel).checkpoint(text);
                let before = std::mem::replace(text, t);
                changed = true;
                let cs = markdown::byte_to_char(text, r.start);
                let ce = markdown::byte_to_char(text, r.end);
                // a line move, a list item or an indent is a step of its own for Ctrl+Z
                undo.of(rel).checkpoint(text);
                self.record_edit(ui.ctx(), &before, text, CCursorRange::two(CCursor::new(cs), CCursor::new(ce)));
                self.refresh_links(text, vault, rel);
            }
        }
        changed
    }
}
