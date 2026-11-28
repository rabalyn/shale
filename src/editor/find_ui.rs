//! What the editor does for the find bar (EDIT-135, EDIT-136): opening it, stepping through the
//! matches, selecting and scrolling to the current one, unfolding what hides it, painting the
//! matches behind the text and leaving the cursor on the current match when the bar closes.

use super::{moving_first, NoteEditor};
use crate::find;
use crate::find_bar::{self, Go, Keys, Mode, Options, Replace};
use crate::markdown;
use crate::theme;
use eframe::egui::{self, text::CCursor, Galley, Pos2, Rect, Shape, Stroke, StrokeKind, Ui};
use std::ops::Range;
use std::path::Path;

impl NoteEditor {
    /// Ctrl+F (KEY-054): open the bar, with a selection of one line as the text of its field, and give the field the keyboard.
    pub fn open_find(&mut self, ctx: &egui::Context, text: &str) {
        let sel = self.selection_bytes(ctx, text);
        if !sel.is_empty() && !text[sel.clone()].contains('\n') {
            self.find.text = text[sel].to_string();
            self.find.go = Some(Go::FromCursor);
        }
        self.find.open = true;
        self.find.focus_field = true;
        self.find.message = None;
        ctx.request_repaint();
    }

    /// Ctrl+F in the reading view (KEY-054, EDIT-138): open the bar and give its field the keyboard. The reading view has no
    /// text box with a selection, so the field keeps the last search.
    pub fn open_find_reading(&mut self, ctx: &egui::Context) {
        self.find.open = true;
        self.find.focus_field = true;
        self.find.message = None;
        ctx.request_repaint();
    }

    /// The bar over the reading view (EDIT-138): the same line as in the editor, with no replace row and no range. Draws it and
    /// takes its keys; what the reader found is handed back by `reader_found`. Returns what the reader is to search for, `None`
    /// while the bar is closed.
    pub fn reader_find_bar(&mut self, ui: &mut Ui, keys: &Keys, keys_on: bool) -> Option<(crate::find::Query, Option<usize>, bool)> {
        if !self.find.open {
            return None;
        }
        let ctx = ui.ctx().clone();
        self.find.set_reading(true);
        self.find.replace_open = false;
        self.find.set_within(None, "");
        let mut options = Options::get(&ctx);
        let out = find_bar::show(ui, &mut self.find, self.id, &mut options, keys, Mode { keys_on, can_replace: false, can_range: false });
        if out.options {
            options.set(&ctx);
        }
        if out.edited || out.options {
            // the current match is found again, from the top of the view
            self.find.message = None;
            self.find.current = None;
            self.find.reveal = false;
        }
        if let Some(go) = self.find.go.take().or(out.go) {
            match go {
                Go::Next => self.find.reader_step(true),
                Go::Prev => self.find.reader_step(false),
                Go::FromCursor | Go::Quiet => {}
            }
            ctx.request_repaint();
        }
        if out.close {
            self.find.open = false;
            ctx.request_repaint();
            return None;
        }
        Some((self.find.query(options), self.find.current, self.find.reveal))
    }

    /// What the reading view drew for the bar (EDIT-138).
    pub fn reader_found(&mut self, ctx: &egui::Context, found: crate::reader_find::Outcome) {
        if self.find.reader_result(found.total, found.first_in_view.map(|i| (i, found.first_visible)), found.error, found.scrolled) {
            ctx.request_repaint();
        }
    }

    /// Ctrl+H (KEY-054, EDIT-139): open the bar with its replace row. The Replace field gets the keyboard when the Find field
    /// has text (from the selection or the last search) or the bar was open already; else the Find field does. A second
    /// Ctrl+H, with the keyboard in the Replace field, keeps it there and selects its text.
    pub fn open_replace(&mut self, ctx: &egui::Context, text: &str) {
        let was_open = self.find.open;
        if !was_open || !self.find_field_focused(ctx) {
            let sel = self.selection_bytes(ctx, text);
            if !sel.is_empty() && !text[sel.clone()].contains('\n') {
                self.find.text = text[sel].to_string();
                self.find.go = Some(Go::FromCursor);
            }
        }
        self.find.open = true;
        self.find.replace_open = true;
        self.find.message = None;
        if was_open || !self.find.text.is_empty() {
            self.find.focus_replace = true;
        } else {
            self.find.focus_field = true;
        }
        ctx.request_repaint();
    }

    /// F3 and Shift+F3 (KEY-054): the next or previous match; with the bar closed it opens (the keyboard stays where it is, with no search the field gets it).
    pub fn find_step(&mut self, ctx: &egui::Context, forward: bool) {
        self.find.open = true;
        if self.find.text.is_empty() {
            self.find.focus_field = true;
        } else {
            self.find.go = Some(if forward { Go::Next } else { Go::Prev });
        }
        ctx.request_repaint();
    }

    /// Does a field of the find bar (the Find or the Replace field) have the keyboard?
    pub fn find_field_focused(&self, ctx: &egui::Context) -> bool {
        self.find.open && ctx.memory(|m| m.has_focus(find_bar::field_id(self.id)) || m.has_focus(find_bar::replace_id(self.id)))
    }

    /// Draw the bar between the toolbar and the text, and search again when the text, the field or an option changed.
    /// `reloads` counts the reloads of the note from disk: one switches “In selection” off (EDIT-137).
    pub fn find_bar(&mut self, ui: &mut Ui, text: &str, keys: &Keys, keys_on: bool, reloads: u32) {
        if !self.find.open {
            return;
        }
        let ctx = ui.ctx().clone();
        let mut options = Options::get(&ctx);
        self.find.set_reading(false);
        if self.find.reloads != reloads {
            self.find.reloads = reloads;
            self.find.set_within(None, text);
        }
        self.find.follow_edits(text);
        // the text changed under the bar (typing in the note, undo, a change from outside)
        if self.find.refresh(text, options) {
            self.find.message = None;
            if self.find.go.is_none() {
                self.find.go = Some(Go::Quiet);
            }
        }
        let sel = self.selection_bytes(&ctx, text);
        let mode = Mode { keys_on, can_replace: self.grid.cell.is_none(), can_range: text.get(sel.clone()).is_some_and(|s| s.contains('\n')) };
        let out = find_bar::show(ui, &mut self.find, self.id, &mut options, keys, mode);
        if out.options {
            options.set(&ctx);
        }
        if out.range_toggle {
            let range = if self.find.within.is_some() { None } else { Some(sel) };
            self.find.set_within(range, text);
        }
        if out.edited || out.options || out.range_toggle {
            self.find.message = None;
            self.find.refresh(text, options);
            self.find.go = Some(Go::FromCursor);
        }
        if out.go.is_some() {
            self.find.message = None;
            self.find.go = out.go;
        }
        if out.replace.is_some() {
            self.replace_request = out.replace;
            ctx.request_repaint();
        }
        if self.find.go.is_some() {
            let sel = self.selection_bytes(&ctx, text);
            self.find.resolve(sel);
            ctx.request_repaint();
        }
        if out.close {
            self.close_find(&ctx, text);
        }
    }

    /// Esc: close the bar, give the keyboard back to the text and leave the cursor on the current match (EDIT-135).
    pub fn close_find(&mut self, ctx: &egui::Context, text: &str) {
        self.find.open = false;
        self.find.replace_open = false;
        self.find.message = None;
        self.find.set_within(None, text);
        self.find.go = None;
        match self.find.current_range().filter(|m| text.is_char_boundary(m.start) && text.is_char_boundary(m.end)) {
            Some(m) => {
                let (a, b) = (markdown::byte_to_char(text, m.start), markdown::byte_to_char(text, m.end));
                self.pending_cursor = Some(a);
                // with vim-lite the cursor stands on the first character of the match in normal mode
                self.pending_mark_end = (!self.vim_enabled).then_some(b);
                self.vim_lost_at = None;
            }
            None => self.request_focus = true,
        }
        ctx.request_repaint();
    }

    /// Replace the current match, or every match (inside the range of “In selection”), by the Replace field (EDIT-139). Each is
    /// one undo step of its own: for Ctrl+Z and Ctrl+Y (the text box's undo points) and for `u` of vim-lite. A single
    /// Replace goes on to the next match and selects it, Replace all hands the keyboard back to the text. True when the text changed.
    pub(super) fn apply_replacements(&mut self, ui: &Ui, text: &mut String, req: Replace, hist: &mut crate::undo::History) -> bool {
        if self.grid.cell.is_some() {
            return false;
        }
        let options = Options::get(ui.ctx());
        let query = self.find.query(options);
        let Ok(found) = find::find_all(text, &query) else { return false };
        let picked: Vec<Range<usize>> = match req {
            Replace::All => found.matches,
            Replace::One => self.find.current_range().filter(|m| found.matches.contains(m)).into_iter().collect(),
        };
        if picked.is_empty() {
            self.find.message = (req == Replace::All).then(|| "No matches".to_string());
            return false;
        }
        let sel = self.selection_bytes(ui.ctx(), text);
        let done = find::replace(&query, text, &picked, &self.find.replace_text);
        let before = std::mem::replace(text, done.text.clone());
        hist.checkpoint(&before);
        hist.checkpoint(text);
        let (a, b) = (done.map(&picked, sel.start), done.map(&picked, sel.end));
        self.find.follow_edits(text);
        self.find.refresh(text, options);
        match req {
            Replace::One => {
                let at = done.spans[0].end;
                self.record_before(ui.ctx(), &before);
                let next = find::next_match(self.find.matches(), at, true);
                self.find.set_current(next, true);
                self.find.message = None;
                self.last_selection = Some((markdown::byte_to_char(text, at), markdown::byte_to_char(text, at)));
            }
            Replace::All => {
                let (ca, cb) = (markdown::byte_to_char(text, a), markdown::byte_to_char(text, b));
                self.record_before(ui.ctx(), &before);
                self.set_cursor_chars(ui.ctx(), moving_first(ca, cb));
                self.last_selection = Some((cb, ca));
                if self.vim_enabled {
                    self.vim.set_cursor(text, ca);
                }
                self.find.set_current(None, false);
                let n = picked.len();
                self.find.message = Some(format!("Replaced {n} match{}", if n == 1 { "" } else { "es" }));
                self.request_focus = true;
            }
        }
        true
    }

    /// Make the text before a replacement an undo point of the text box, with the cursor it had, so that one Ctrl+Z brings it
    /// back. The state after it is the one the text box has when Ctrl+Z is pressed, so it needs no point of its own (a point
    /// with another cursor would make the first Ctrl+Z a step that changes nothing).
    fn record_before(&self, ctx: &egui::Context, before: &str) {
        let mut state = egui::text_edit::TextEditState::load(ctx, self.id).unwrap_or_default();
        let was = state.cursor.char_range().unwrap_or(egui::text::CCursorRange::one(CCursor::new(0)));
        let mut undoer = state.undoer();
        undoer.add_undo(&(was, before.to_string()));
        state.set_undoer(undoer);
        state.store(ctx, self.id);
    }

    fn set_cursor_chars(&self, ctx: &egui::Context, range: egui::text::CCursorRange) {
        let mut state = egui::text_edit::TextEditState::load(ctx, self.id).unwrap_or_default();
        state.cursor.set_char_range(Some(range));
        state.store(ctx, self.id);
    }

    /// Show the current match: unfold what hides it (EDIT-073), put it into the selection of the text box and remember
    /// where to scroll. Called while the editor lays out its frame; true when a fold opened and the layout changes.
    pub(super) fn find_reveal(&mut self, ui: &Ui, rel: &Path, fold: &crate::fold_ui::Frame, text: &str) -> bool {
        if !std::mem::take(&mut self.find.reveal) {
            return false;
        }
        let Some(m) = self.find.current_range().filter(|m| m.end <= text.len() && text.is_char_boundary(m.start) && text.is_char_boundary(m.end)) else { return false };
        let (a, b) = (markdown::byte_to_char(text, m.start), markdown::byte_to_char(text, m.end));
        if std::mem::take(&mut self.find.select) {
            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), self.id).unwrap_or_default();
            state.cursor.set_char_range(Some(moving_first(a, b)));
            state.store(ui.ctx(), self.id);
            self.last_selection = Some((a, b));
        }
        if self.reveal_for_find(rel, fold, text, &m) {
            // the next frame lays the text out again: scroll then
            self.find.reveal = true;
            ui.ctx().request_repaint();
            return true;
        }
        self.find_scroll = Some(m);
        false
    }

    /// The hook of the find bar for text that hides a match: it unfolds the fold of the match's line, and opens a folded
    /// callout that holds it (EDIT-160: it asks for the mark `+`, written at the start of the next frame). True when
    /// something opened.
    pub fn reveal_for_find(&mut self, rel: &Path, fold: &crate::fold_ui::Frame, text: &str, m: &Range<usize>) -> bool {
        let line = crate::editor_preview::line_of(text, m.start);
        let callout = self.reveal_callouts(fold, text, m.start);
        self.fold.reveal_line(rel, fold, line) | callout
    }

    /// Scroll the current match to a comfortable place (a third of the way down) unless it is in the middle part of the view.
    pub(super) fn find_scroll_to(&mut self, ui: &Ui, galley: &Galley, pos: Pos2) {
        let Some(m) = self.find_scroll.take() else { return };
        let text = &galley.job.text;
        if m.start > text.len() || !text.is_char_boundary(m.start) {
            return;
        }
        let r = galley.pos_from_cursor(CCursor::new(markdown::byte_to_char(text, m.start))).translate(pos.to_vec2());
        let view = ui.clip_rect();
        let h = view.height();
        if r.min.y >= view.min.y + h * 0.1 && r.max.y <= view.max.y - h * 0.15 {
            return;
        }
        ui.scroll_to_rect(Rect::from_min_max(r.min, Pos2::new(r.max.x, r.max.y + h / 3.0)), Some(egui::Align::Center));
    }

    /// The matches in the rows of the view, as shapes for behind the text (EDIT-136). `skip` are byte ranges that are drawn
    /// some other way (a table shown as a grid): their matches are counted and not painted.
    pub(super) fn find_shapes(&self, ui: &Ui, galley: &Galley, index: &crate::galley_index::GalleyIndex, pos: Pos2, skip: &[Range<usize>]) -> Vec<Shape> {
        let text = &galley.job.text;
        let p = theme::palette();
        let mut shapes = Vec::new();
        // the range of “In selection”, faintly (EDIT-137)
        if let Some(r) = self.find.within.as_ref().filter(|r| r.end <= text.len() && text.is_char_boundary(r.start) && text.is_char_boundary(r.end)) {
            let (a, b) = (markdown::byte_to_char(text, r.start), markdown::byte_to_char(text, r.end));
            for rect in find_bar::match_rects(galley, pos, a, b) {
                shapes.push(Shape::rect_filled(rect, 2.0, p.accent.gamma_multiply(0.12)));
            }
        }
        let matches = self.find.matches();
        if matches.is_empty() || self.find.text_len() != Some(text.len()) {
            return shapes;
        }
        let view = ui.clip_rect();
        let chars = index.chars_between(view.min.y - pos.y, view.max.y - pos.y);
        let (lo, hi) = (markdown::char_to_byte(text, chars.start), markdown::char_to_byte(text, chars.end.min(text.chars().count())));
        let first = matches.partition_point(|m| m.end <= lo);
        let last = matches.partition_point(|m| m.start < hi);
        let current = self.find.current_range();
        let (mut at_byte, mut at_char) = (lo, chars.start);
        for m in &matches[first.min(last)..last] {
            if skip.iter().any(|s| s.start <= m.start && m.start < s.end) {
                continue;
            }
            let a = at_char + text[at_byte..m.start].chars().count();
            let b = a + text[m.start..m.end].chars().count();
            (at_byte, at_char) = (m.start, a);
            let is_current = current.as_ref() == Some(m);
            let fill = if is_current { p.find_current_bg } else { p.find_match_bg };
            for r in find_bar::match_rects(galley, pos, a, b) {
                shapes.push(Shape::rect_filled(r, 2.0, fill));
                if is_current {
                    shapes.push(Shape::rect_stroke(r, 2.0, Stroke::new(1.5, p.accent), StrokeKind::Outside));
                }
            }
        }
        shapes
    }
}
