//! The editor's side of its right-click menu (EDIT-321): where it opens, and what its picks do to the text box.

use super::{NoteEditor, TableCx, View};
use crate::editor::menu::popup::{self, Pick, Target, What};
use crate::markdown;
use eframe::egui::{self, text::CCursorRange, Pos2, Ui, ViewportCommand};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

impl NoteEditor {
    /// Draw the grids of the tables, then open the menu where `right_click` was: not in the box of a table cell being edited.
    pub(super) fn paint_tables_and_menu(&mut self, ui: &mut Ui, (view, text): (&View, &str), cx: &TableCx, rel: &Path, right_click: Option<Pos2>) {
        let grid = self.paint_tables(ui, view, cx, rel, right_click);
        self.cell_table_menu(ui.ctx(), (text, rel));
        self.show_table_menu(ui.ctx(), (text, rel));
        if let Some(p) = right_click.filter(|_| grid != Some(None)) {
            self.open_menu(ui, text, rel, (view, p), grid.flatten());
        }
    }

    /// A right click at `p`. Outside the selection the cursor goes to the clicked place, inside it the selection stays:
    /// The selection is the one the press found. `cell` is the place in a table
    /// drawn as a grid, where the cursor stays where it is.
    pub(super) fn open_menu(&mut self, ui: &Ui, text: &str, rel: &Path, (view, p): (&View, Pos2), cell: Option<usize>) {
        let sel = match cell {
            Some(byte) => byte..byte,
            None => {
                let click = view.char_at(p);
                let kept = self.menu_before.take().map(|r| {
                    let (a, b) = (r.primary.index.0, r.secondary.index.0);
                    a.min(b)..a.max(b)
                });
                let sel = match kept.filter(|r| !r.is_empty() && r.start <= click && click <= r.end) {
                    Some(r) => markdown::char_to_byte(text, r.start)..markdown::char_to_byte(text, r.end),
                    None => {
                        let at = crate::editor::menu::snap(text, markdown::char_to_byte(text, click));
                        at..at
                    }
                };
                ui.ctx().memory_mut(|m| m.request_focus(self.id));
                self.select_after_change(ui, text, sel.clone());
                sel
            }
        };
        popup::open(ui.ctx(), p, Target { editor: self.id, rel: rel.to_path_buf(), text: Arc::new(text.to_string()), sel, grid: cell.is_some() });
    }

    /// Do the entry `pick` to the note at the next frame.
    pub fn menu_pick(&mut self, pick: Pick) {
        self.menu_request = Some(pick);
    }

    /// Put the selection where the menu was opened, for what the app does there itself.
    pub fn menu_place(&mut self, ctx: &egui::Context, text: &str, sel: Range<usize>) {
        let chars = (markdown::byte_to_char(text, sel.start), markdown::byte_to_char(text, sel.end));
        self.set_selection(ctx, CCursorRange::two(egui::text::CCursor::new(chars.0), egui::text::CCursor::new(chars.1)));
        self.last_selection = Some((chars.1, chars.0));
        self.keep_selection = Some((chars, 3));
    }

    /// The selection of what a dialog of the app put into the note (EDIT-506): as [`menu_place`](Self::menu_place). Vim outside insert
    /// mode has a cursor, not a selection, and it goes to the start.
    pub fn place_after_dialog(&mut self, ctx: &egui::Context, text: &str, sel: Range<usize>) {
        if !self.vim_enabled || self.vim.mode == crate::vim::Mode::Insert {
            return self.menu_place(ctx, text, sel);
        }
        self.menu_place(ctx, text, sel.start..sel.start);
        let at = markdown::byte_to_char(text, sel.start);
        self.vim.reset(text, at);
        self.vim_expected = Some((at, at));
    }

    /// The pick of the last frame. An entry is done to the text the menu was opened on, or not at all. True when the text changed.
    pub(super) fn apply_menu(&mut self, ui: &mut Ui, text: &mut String, hist: &mut crate::undo::History) -> bool {
        // before the text box sees a right press
        if ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary)) {
            self.menu_before = self.selection(ui.ctx());
        }
        popup::take_keys(ui, self.id);
        let Some(Pick { what, mut at }) = self.menu_request.take() else { return false };
        if !popup::carry(&mut at, text) {
            return false;
        }
        self.request_focus = true;
        ui.ctx().memory_mut(|m| m.request_focus(self.id));
        ui.ctx().request_repaint();
        let command = match what {
            What::Entry(entry) => {
                let Some((new, r)) = crate::editor::menu::apply(entry, text, at.sel) else { return false };
                if new == *text {
                    self.select_after_change(ui, text, r);
                    return false;
                }
                self.commit(ui, text, new, r, hist);
                return true;
            }
            What::SelectAll => {
                self.select_after_change(ui, text, 0..text.len());
                return false;
            }
            What::Cut => ViewportCommand::RequestCut,
            What::Copy => ViewportCommand::RequestCopy,
            What::Paste => {
                self.select_after_change(ui, text, at.sel);
                crate::media::clipboard::request_paste(ui.ctx());
                return false;
            }
            What::CopyCode => {
                self.fold.copy_code = true;
                self.select_after_change(ui, text, at.sel);
                return false;
            }
            // the app's own (a picker, the formula builder, a template)
            What::Formula | What::Cite | What::Reference | What::Label | What::Template(_) | What::LinkList(_) | What::LinkDownload(_) | What::TurnIntoNote | What::ChangeType(_) | What::Group | What::GroupPeople => return false,
        };
        self.select_after_change(ui, text, at.sel);
        ui.ctx().send_viewport_cmd(command);
        false
    }
}
