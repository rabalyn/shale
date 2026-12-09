//! Query blocks in the editor (QUERY-033, QUERY-036): with the Markdown preview on, a `shale-query` block
//! away from the cursor is drawn as its result over its hidden lines, as a table is drawn as a grid
//! (EDIT-024): its first line is given the height of the result, the others one point. Its lines are
//! raw when the cursor is in them. In vim-style normal mode the block stays drawn though the cursor is
//! in it: `j` and `k` move along its entries, Shift+K peeks the entry, Enter opens the note, and `i`,
//! `a` or `o` go into the lines to edit the query.

use super::{lines_overlap, TableRow};
use crate::fold::View;
use crate::link_preview::Target;
use crate::markdown;
use crate::query_block::store::Shown;
use crate::query_block::ui::{self as block_ui, Look};
use crate::query_block::{self, Block};
use eframe::egui::{self, Rect, Ui, Vec2};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The hint under the block that has the keyboard in normal mode (QUERY-036).
pub const HINT: &str = "i edits the query";

/// Space below a block drawn as its result.
const GAP: f32 = 8.0;

/// A block drawn this frame.
pub(crate) struct Planned {
    pub block: Block,
    /// the text of its lines: the key the layout finds it by
    pub src: String,
    pub height: f32,
    pub look: Look,
    /// the keyboard is on it in normal mode
    pub active: bool,
}

/// What the editor remembers of its query blocks between frames.
#[derive(Default)]
pub(crate) struct QueryUi {
    /// the entry the keys are on: the first line of the block, and the entry
    sel: Option<(usize, usize)>,
    /// the area of every entry drawn in the last frame: a press there does not move the cursor
    pub rows: Vec<Rect>,
    /// the block that has the keyboard (as drawn last frame): its lines and text, and its entries with their rows
    active: Option<Active>,
    /// Enter on an entry: the note to open, and whether in a new tab; taken by the next frame
    pub open: Option<(PathBuf, bool)>,
}

struct Active {
    lines: Range<usize>,
    src: String,
    entries: Vec<(PathBuf, Rect)>,
}

/// What a key does in a block that has the keyboard.
pub(crate) enum Key {
    /// vim gets it
    Pass,
    /// the block took it
    Taken,
    /// the selection ran off the block: vim's cursor goes to the line after it (`true`) or before it
    Leave(bool),
}

impl QueryUi {
    /// The entry the keys are on in the block that starts at line `start` with `n` entries.
    fn selected(&self, start: usize, n: usize) -> Option<usize> {
        (n > 0).then(|| self.sel.filter(|(s, _)| *s == start).map_or(0, |(_, i)| i).min(n - 1))
    }

    /// The blocks to draw: those away from the raw lines `raw` and not folded, and the one the vim cursor (at line
    /// `cursor_line`, in normal mode) is in, which stays drawn.
    /// `found` are the query blocks of the note, `src_of` the text of a block's lines.
    pub fn plan(&self, ctx: &egui::Context, rel: &Path, (found, src_of): (Vec<query_block::Block>, &dyn Fn(&Range<usize>) -> String), (raw, folds, cursor_line): (&Range<usize>, &View, Option<usize>), base: f32) -> Vec<Planned> {
        found
            .into_iter()
            .filter_map(|block| {
                let active = cursor_line.is_some_and(|l| block.lines.contains(&l));
                if folds.hides_any(&block.lines) || (lines_overlap(&block.lines, raw) && !active) {
                    return None;
                }
                let look = Look::of(ctx, rel, &block, base);
                let height = block_ui::height(&look, active) + GAP;
                let src = src_of(&block.lines);
                Some(Planned { block, src, height, look, active })
            })
            .collect()
    }

    /// Draw the blocks over their hidden lines, in the galley of the text, and take in what the pointer did. Gives
    /// the note to open after a double click.
    pub fn paint(&mut self, ui: &mut Ui, view: &super::View, rel: &Path, planned: &[Planned], width: f32) -> Option<(PathBuf, bool)> {
        self.rows.clear();
        self.active = None;
        let (galley, at) = (view.galley(), view.pos());
        let text = view.text().to_string();
        let mut open = None;
        for (start, rows) in hidden(&text, &keys(planned)) {
            let p = &planned[start];
            let first = rows.first().map_or(0, |r| r.0.start);
            let c = galley.pos_from_cursor(egui::text::CCursor::new(markdown::byte_to_char(&text, first)));
            let rect = Rect::from_min_size(at + Vec2::new(c.min.x, c.min.y + 1.0), Vec2::new(width, p.height - GAP));
            let n = match &*p.look.shown {
                Shown::Found { listed, .. } => listed.entries.len(),
                _ => 0,
            };
            let selected = p.active.then(|| self.selected(p.block.lines.start, n)).flatten();
            let hint = p.active.then_some(HINT);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(("query-block", rel, p.block.lines.start)));
            let drawn = block_ui::draw(&mut child, rel, &p.block, &p.look, selected, hint);
            self.rows.extend(drawn.rows.iter().copied());
            if p.active {
                if let Shown::Found { listed, .. } = &*p.look.shown {
                    self.active = Some(Active { lines: p.block.lines.clone(), src: p.src.clone(), entries: listed.entries.iter().map(|e| e.rel.clone()).zip(drawn.rows.iter().copied()).collect() });
                }
            }
            open = open.or(drawn.open);
        }
        open
    }

    /// Is the vim cursor at char `cursor` of `text` in the block that has the keyboard?
    fn holds(&self, text: &str, cursor_line: usize) -> Option<&Active> {
        let a = self.active.as_ref().filter(|a| a.lines.contains(&cursor_line))?;
        (text[crate::table::byte_range(text, &a.lines)] == a.src).then_some(a)
    }

    /// A key of vim's normal mode, with the cursor on line `cursor_line` (QUERY-036): `j`, `k` and the arrows move along the
    /// entries, Enter opens one; the rest is vim's.
    pub fn key(&mut self, k: &crate::vim::VimKey, text: &str, cursor_line: usize) -> Key {
        use crate::vim::VimKey;
        let Some(a) = self.holds(text, cursor_line) else { return Key::Pass };
        let (start, n) = (a.lines.start, a.entries.len());
        let at = self.selected(start, n);
        match (k, at) {
            (VimKey::Char('j') | VimKey::Down, Some(i)) if i + 1 < n => {
                self.sel = Some((start, i + 1));
                Key::Taken
            }
            (VimKey::Char('k') | VimKey::Up, Some(i)) if i > 0 => {
                self.sel = Some((start, i - 1));
                Key::Taken
            }
            (VimKey::Char('j') | VimKey::Down, _) => Key::Leave(true),
            (VimKey::Char('k') | VimKey::Up, _) => Key::Leave(false),
            (VimKey::Enter, Some(i)) => {
                let rel = self.active.as_ref().map(|a| a.entries[i].0.clone());
                self.open = rel.map(|r| (r, false));
                Key::Taken
            }
            _ => Key::Pass,
        }
    }

    /// Where vim's cursor goes when the keys run off the block: the start (a char index) of the line after it, or before it.
    pub fn leave(&self, text: &str, cursor_line: usize, down: bool) -> Option<usize> {
        let a = self.holds(text, cursor_line)?;
        let line = if down { a.lines.end } else { a.lines.start.checked_sub(1)? };
        let (offset, _) = *markdown::lines_with_offsets(text).get(line)?;
        Some(markdown::byte_to_char(text, offset))
    }

    /// The note the entry the keys are on is, and where its row is: what Shift+K peeks (QUERY-036).
    pub fn peek_target(&self, text: &str, cursor_line: usize, from: &Path) -> Option<(Target, Rect)> {
        let a = self.holds(text, cursor_line)?;
        let i = self.selected(a.lines.start, a.entries.len())?;
        let (rel, row) = &a.entries[i];
        Some((Target::Link { target: query_block::target_of(rel), heading: None, from: from.to_path_buf() }, *row))
    }

    /// Is the line `cursor_line` in the block that has the keyboard?
    pub fn is_active(&self, text: &str, cursor_line: usize) -> bool {
        self.holds(text, cursor_line).is_some()
    }
}

/// The folds of the frame without the code blocks that are query blocks drawn as their result, or (`diagrams`: the start
/// lines) Mermaid blocks drawn as their diagram: they get no box and no badge of a code block (EDIT-080), the result is
/// their frame.
pub(crate) fn without_boxes<'a>(frame: &'a crate::fold_ui::Frame, planned: &[Planned], diagrams: &[usize]) -> std::borrow::Cow<'a, crate::fold_ui::Frame> {
    use crate::fold::FoldKind;
    let drawn = |b: &crate::fold::Block| b.kind == FoldKind::Code && (planned.iter().any(|p| p.block.lines.start == b.header) || diagrams.contains(&b.header));
    if !frame.blocks.iter().any(drawn) {
        return std::borrow::Cow::Borrowed(frame);
    }
    let mut out = frame.clone();
    out.blocks = Arc::new(frame.blocks.iter().filter(|b| !drawn(b)).cloned().collect());
    std::borrow::Cow::Owned(out)
}

/// The keys of the layout: the text of each drawn block and its height.
pub(crate) fn keys(planned: &[Planned]) -> Vec<(String, f32)> {
    planned.iter().map(|p| (p.src.clone(), p.height)).collect()
}

/// The rows of the lines of the blocks of `text` that are drawn (their text is one of `keys`), for the layout: the
/// first line of a block gets the whole height (less one point for each other line, which is one point tall), so
/// that the result fits where the hidden text is. For each: the index into `keys` and the rows.
pub(crate) fn hidden(text: &str, keys: &[(String, f32)]) -> Vec<(usize, Vec<TableRow>)> {
    if keys.is_empty() {
        return Vec::new();
    }
    let all = markdown::lines_with_offsets(text);
    let mut out = Vec::new();
    for b in query_block::find(text) {
        let whole = crate::table::byte_range(text, &b.lines);
        let Some(idx) = keys.iter().position(|(k, _)| *k == text[whole.clone()]) else { continue };
        let n = b.lines.len();
        let rows = b
            .lines
            .clone()
            .map(|l| {
                let start = all[l].0;
                let end = all.get(l + 1).map_or(text.len(), |(o, _)| *o);
                (start..end, if l == b.lines.start { (keys[idx].1 - (n - 1) as f32).max(1.0) } else { 1.0 })
            })
            .collect();
        out.push((idx, rows));
    }
    out
}
