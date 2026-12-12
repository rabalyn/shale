//! Page Up and Page Down in the editor, and vim's Ctrl+F, Ctrl+B, Ctrl+D and Ctrl+U (EDIT-294, #1209).
//!
//! egui's text box does not know the page keys (its cursor movement stops at the arrows, Home and End), so they did nothing in edit
//! mode, and vim-lite dropped them with the other bare keys it does not use. The editor does them itself, to the selection of the note
//! (in chars of the note, so a windowed note is no different from a whole one): the cursor goes a visible page up or down, by the
//! height of the rows (a wrapped line counts by its rows, folded lines have none), keeping its column as the arrow keys do, and the
//! view scrolls by as much as the cursor moved, so the cursor stays where it was on the screen.

use super::NoteEditor;
use crate::vim::Mode;
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange},
    Event, Key, Ui, Vec2,
};

/// The part of a page that Page Up, Page Down, Ctrl+F and Ctrl+B move by (a page is the visible height less one row).
pub(super) const WHOLE: f32 = 1.0;
/// The part of a page that Ctrl+U and Ctrl+D move by, as in vim. One constant: `WHOLE` makes them whole pages.
pub(super) const HALF: f32 = 0.5;

/// One key of the page movements.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Page {
    down: bool,
    /// how much of a page (`WHOLE` or `HALF`)
    part: f32,
    /// Shift: the selection grows
    shift: bool,
}

/// The page movement an event is: Page Up / Page Down with no modifier but Shift. (Ctrl+Page Up / Page Down are the tab keys, NAV-018;
/// vim's Ctrl+F, Ctrl+B, Ctrl+D and Ctrl+U are keymap actions the app reads, and come in by `NoteEditor::request_page`, KEY-081.)
pub(super) fn page_of(e: &Event) -> Option<Page> {
    let Event::Key { key, pressed: true, modifiers: m, .. } = e else { return None };
    let plain = !(m.ctrl || m.command || m.alt || m.mac_cmd);
    match key {
        Key::PageDown | Key::PageUp if plain => Some(Page { down: *key == Key::PageDown, part: WHOLE, shift: m.shift }),
        _ => None,
    }
}

/// How many rows a page of a view `height` high with rows `row` high is: the whole view less one row, and at least one.
pub(super) fn page_rows(height: f32, row: f32) -> usize {
    ((height / row.max(1.0)).floor() as usize).saturating_sub(1).max(1)
}

impl NoteEditor {
    /// The editor has the keyboard for the page keys: a cell of a table that is edited in the grid has its own text box.
    fn pages_wanted(&self, ctx: &egui::Context) -> bool {
        ctx.memory(|m| m.has_focus(self.id)) && self.grid.cell.is_none()
    }

    /// A page key of the keymap (vim normal mode's Ctrl+F, Ctrl+B, Ctrl+D, Ctrl+U): done at the start of the next frame of the editor.
    pub(crate) fn request_page(&mut self, down: bool, half: bool) {
        self.pages.push(Page { down, part: if half { HALF } else { WHOLE }, shift: false });
    }

    /// Take the Page Up and Page Down keys of this frame out of the input and queue them.
    fn take_page_keys(&mut self, ui: &Ui) {
        if !self.pages_wanted(ui.ctx()) {
            return;
        }
        let mut got = Vec::new();
        ui.input_mut(|i| {
            i.events.retain(|e| {
                let page = page_of(e);
                got.extend(page);
                page.is_none()
            })
        });
        self.pages.extend(got);
    }

    /// Do the queued page keys to the cursor, with the layout of the last frame (the rows are the same as long as the text does not
    /// change, which a page key does not do).
    pub(super) fn do_pages(&mut self, ui: &Ui, text: &str) {
        self.take_page_keys(ui);
        let pages = std::mem::take(&mut self.pages);
        if !self.pages_wanted(ui.ctx()) {
            self.page_pending = None;
            return;
        }
        self.finish_pending(ui, text);
        if !pages.is_empty() {
            self.page_keep = None;
        }
        for page in pages {
            self.page_once(ui, text, page);
        }
    }

    /// The cursor of the note (vim's own outside insert mode) and the column it wants.
    fn page_start(&self, ui: &Ui) -> Option<(CCursorRange, Option<f32>)> {
        let ctx = ui.ctx();
        if self.in_vim_keys() {
            let c = self.vim.cursor;
            let h = self.page_col.filter(|(at, _)| *at == c).map(|(_, h)| h);
            return Some((CCursorRange::one(CCursor::new(c)), h));
        }
        let now = self.selection(ctx)?;
        Some((now, now.h_pos.or(self.page_col.filter(|(at, _)| *at == now.primary.index.0).map(|(_, h)| h))))
    }

    /// Vim's keys have the cursor (normal and visual mode): the cursor is vim's.
    fn in_vim_keys(&self) -> bool {
        self.vim_enabled && self.vim.mode != Mode::Insert
    }

    /// One page key: the cursor goes to the char a page above or below, and the view follows by the same distance.
    fn page_once(&mut self, ui: &Ui, text: &str, page: Page) {
        let Some(view) = self.view.clone() else { return };
        let Some((now, wanted)) = self.page_start(ui) else { return };
        let from = now.primary.index.0;
        let (to, h, laid_out) = self.page_target(ui, &view, (from, wanted), page);
        let to = self.put_cursor(ui, text, now, (to, h), page.shift);
        // (a target that is outside the slice is only about where it should be: the column is made right when the slice holds it)
        self.page_pending = h.filter(|_| !laid_out).map(|h| (to, h));
        if !laid_out {
            ui.ctx().request_repaint();
        }
        self.pending_cursor = None;
        self.vim_scroll = Some(to);
        self.held.min_scroll = true;
        self.page_keep.get_or_insert(from);
    }

    /// The cursor (or the moving end of the selection, with `extend`) goes to the char `to` of the note, with the column `h`; the char it
    /// is at (vim puts the cursor on a char of the line).
    fn put_cursor(&mut self, ui: &Ui, text: &str, now: CCursorRange, (to, h): (usize, Option<f32>), extend: bool) -> usize {
        let to = if self.in_vim_keys() {
            self.vim.set_cursor(text, to);
            self.vim_apply_cursor(ui, text);
            self.vim.cursor
        } else {
            let other = if extend { now.secondary } else { CCursor::new(to) };
            self.set_selection(ui.ctx(), CCursorRange { primary: CCursor::new(to), secondary: other, h_pos: h });
            self.last_selection = Some((to, other.index.0));
            to
        };
        self.page_col = h.map(|h| (to, h));
        to
    }

    /// A page key whose target was outside the slice of the window put the cursor about where it belongs, and the view went there: now that
    /// the slice holds it, the cursor goes to the char of its row that is in its column.
    fn finish_pending(&mut self, ui: &Ui, text: &str) {
        let Some((at, h)) = self.page_pending else { return };
        let Some(view) = self.view.clone() else { return };
        let Some((now, _)) = self.page_start(ui) else { return };
        if now.primary.index.0 != at {
            self.page_pending = None;
            return;
        }
        let Some(rect) = view.char_rect(at) else { return };
        self.page_pending = None;
        if rect.height() < 1.0 {
            return;
        }
        let row = rect.height();
        let to = visible_char_at(&view, view.pos().x + h, (rect.center().y, row), true);
        let extend = now.primary != now.secondary;
        self.put_cursor(ui, text, now, (to, Some(h)), extend);
    }

    /// The char of the note a page from `from`, the column it was made for, and whether the layout of the slice made it (not the table of
    /// the blocks: then the char is only about right).
    fn page_target(&self, ui: &Ui, view: &super::view::View, (from, wanted): (usize, Option<f32>), page: Page) -> (usize, Option<f32>, bool) {
        let clip = ui.clip_rect();
        let Some(rect) = view.char_rect(from) else {
            // the cursor is not in the slice: the table of the heights of the blocks says where a page from it is
            return (self.page_by_blocks(from, (clip.height() * page.part - 16.0).max(16.0), page.down), wanted, false);
        };
        let row = rect.height().max(1.0);
        let step = ((page_rows(clip.height(), row) as f32 * page.part).round().max(1.0)) * row;
        let y = if page.down { rect.center().y + step } else { rect.center().y - step };
        let h = wanted.unwrap_or(rect.min.x - view.pos().x);
        let (top, bottom) = (view.pos().y, view.pos().y + view.galley().rect.max.y);
        let in_slice = (y >= top || view.base().char == 0) && (y < bottom || view.base().end == usize::MAX);
        if !in_slice {
            return (self.page_by_blocks(from, step, page.down), Some(h), false);
        }
        let y = y.clamp(top, (bottom - 1.0).max(top));
        (visible_char_at(view, view.pos().x + h, (y, row), page.down), Some(h), true)
    }

    /// The char a height `step` above or below the char `from` is at, by the table of the blocks (a cursor or a target outside the
    /// slice: the rows are not laid out there); the start or the end of the note when the step leaves it.
    fn page_by_blocks(&self, from: usize, step: f32, down: bool) -> usize {
        let blocks = self.win.blocks();
        let total = blocks.total_chars();
        let at = blocks.at_char(from.min(total));
        let inside = if at.chars == 0 { 0.0 } else { (from.min(total) - at.char.min(from)) as f32 / at.chars as f32 };
        let y = at.y + at.height * inside + if down { step } else { -step };
        if y <= 0.0 {
            return 0;
        }
        if y >= blocks.total_height() {
            return total;
        }
        let hit = blocks.at_y(y);
        let share = if hit.height > 0.0 { ((y - hit.y) / hit.height).clamp(0.0, 1.0) } else { 0.0 };
        hit.char + (hit.chars as f32 * share) as usize
    }
}

/// The char of the note under the point (`x`, `y`) of the screen that is in a row with a height: the rows that a fold hides have none,
/// and a cursor in one would unfold the fold (EDIT-075), so a point on such a row moves on in the direction of the key, and when that
/// finds nothing the other way (`row` is the height of a row of the text).
fn visible_char_at(view: &super::view::View, x: f32, (y, row): (f32, f32), down: bool) -> usize {
    let (top, bottom) = (view.pos().y, (view.pos().y + view.galley().rect.max.y - 1.0).max(view.pos().y));
    let seen = |y: f32| {
        let c = view.char_at(egui::pos2(x, y.clamp(top, bottom)));
        (c, view.char_rect(c).is_none_or(|r| r.height() >= 1.0))
    };
    for dir in [if down { 1.0 } else { -1.0 }, if down { -1.0 } else { 1.0 }] {
        for n in 0..32 {
            let (c, shown) = seen(y + dir * row * 0.5 * n as f32);
            if shown {
                return c;
            }
        }
    }
    seen(y).0
}

/// The scroll that keeps the cursor where it was on the screen: the visible rectangle moved by what the cursor moved by.
pub(super) fn follow(clip: egui::Rect, old: egui::Rect, new: egui::Rect) -> egui::Rect {
    clip.translate(Vec2::new(0.0, new.min.y - old.min.y))
}
