//! What the editor does for the find bar (EDIT-135, EDIT-136): opening it, stepping through the
//! matches, selecting and scrolling to the current one, unfolding what hides it, painting the
//! matches behind the text and leaving the cursor on the current match when the bar closes.

use super::{moving_first, NoteEditor};
use crate::find_bar::{self, Go, Keys, Options};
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

    /// Does a field of the find bar have the keyboard?
    pub fn find_field_focused(&self, ctx: &egui::Context) -> bool {
        self.find.open && ctx.memory(|m| m.has_focus(find_bar::field_id(self.id)))
    }

    /// Draw the bar between the toolbar and the text, and search again when the text, the field or an option changed.
    pub fn find_bar(&mut self, ui: &mut Ui, text: &str, keys: &Keys, keys_on: bool) {
        if !self.find.open {
            return;
        }
        let ctx = ui.ctx().clone();
        let mut options = Options::get(&ctx);
        // the text changed under the bar (typing in the note, undo, a change from outside)
        if self.find.refresh(text, options) && self.find.go.is_none() {
            self.find.go = Some(Go::Quiet);
        }
        let out = find_bar::show(ui, &mut self.find, self.id, &mut options, keys, keys_on);
        if out.options {
            options.set(&ctx);
        }
        if out.edited || out.options {
            self.find.refresh(text, options);
            self.find.go = Some(Go::FromCursor);
        }
        if out.go.is_some() {
            self.find.go = out.go;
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
        let matches = self.find.matches();
        if matches.is_empty() || self.find.text_len() != Some(text.len()) {
            return Vec::new();
        }
        let view = ui.clip_rect();
        let chars = index.chars_between(view.min.y - pos.y, view.max.y - pos.y);
        let (lo, hi) = (markdown::char_to_byte(text, chars.start), markdown::char_to_byte(text, chars.end.min(text.chars().count())));
        let first = matches.partition_point(|m| m.end <= lo);
        let last = matches.partition_point(|m| m.start < hi);
        let p = theme::palette();
        let current = self.find.current_range();
        let mut shapes = Vec::new();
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
            for r in match_rects(galley, pos, a, b) {
                shapes.push(Shape::rect_filled(r, 2.0, fill));
                if is_current {
                    shapes.push(Shape::rect_stroke(r, 2.0, Stroke::new(1.5, p.accent), StrokeKind::Outside));
                }
            }
        }
        shapes
    }
}

/// The rectangles of chars `a` to `b` of the galley: one per row the match covers.
fn match_rects(galley: &Galley, pos: Pos2, a: usize, b: usize) -> Vec<Rect> {
    let (r1, r2) = (galley.pos_from_cursor(CCursor::new(a)).translate(pos.to_vec2()), galley.pos_from_cursor(CCursor::new(b)).translate(pos.to_vec2()));
    if (r1.min.y - r2.min.y).abs() < 0.5 {
        return vec![Rect::from_min_max(r1.min, Pos2::new(r2.min.x, r1.max.y))];
    }
    let (left, right) = (pos.x + galley.rect.min.x, pos.x + galley.rect.max.x);
    let mut rects = vec![Rect::from_min_max(r1.min, Pos2::new(right, r1.max.y))];
    if r2.min.y > r1.max.y {
        rects.push(Rect::from_min_max(Pos2::new(left, r1.max.y), Pos2::new(right, r2.min.y)));
    }
    rects.push(Rect::from_min_max(Pos2::new(left, r2.min.y), Pos2::new(r2.min.x, r2.max.y)));
    rects
}
