//! The renderer of a result (QUERY-035): what a query block shows, as a list or a table, in a frame.
//!
//! It is given a [`Shown`] and nothing else: it does not know where the result came from (a search
//! of a note's block, the lane of a board, the view of a Base in #744), and it draws every row the
//! same height, so that [`height`] says before the drawing how much room a result needs (the editor
//! reserves it in the text). What the pointer did comes back in [`Drawn`]; what to do with it is the
//! caller's.

use super::entries::Entry;
use super::store::Shown;
use crate::theme;
use eframe::egui::{self, CornerRadius, FontId, Id, Pos2, Rect, Sense, Stroke, Ui, Vec2};

/// Room between the frame and what is in it.
const PAD: f32 = 8.0;
/// The share of the width the title column of a table gets.
const TITLE_SHARE: f32 = 0.4;

/// How a result is drawn.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// the size of the text (the rows are a little taller)
    pub base: f32,
    /// the entry the keyboard is on (QUERY-036)
    pub selected: Option<usize>,
    /// a line of words at the end of the frame, in the muted colour ("i edits the query")
    pub hint: Option<String>,
}

/// What the pointer did on the entries of a drawn result.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    /// the frame
    pub rect: Option<Rect>,
    /// the entry the pointer is on, and its row
    pub hover: Option<(usize, Rect)>,
    /// an entry that was clicked once, and its row
    pub clicked: Option<(usize, Rect)>,
    /// an entry that was double clicked (or middle clicked), and whether it opens in a new tab (Ctrl or the middle button)
    pub opened: Option<(usize, bool)>,
    /// the area of every entry drawn (a press there is on the entry, not on the text under it)
    pub rows: Vec<Rect>,
}

/// The height of one row.
pub fn row_height(base: f32) -> f32 {
    (base * 1.6).round()
}

/// The line under the entries that says what is left out or still going on.
fn footer(shown: &Shown) -> Option<String> {
    let Shown::Found { listed, refreshing, translated, .. } = shown else { return None };
    let mut parts = Vec::new();
    // an Obsidian search says what it was read as, so that it can be copied into the search (QUERY-039)
    if let Some(q) = translated {
        parts.push(format!("Searches for: {q}"));
    }
    if listed.entries.is_empty() {
        parts.push("No notes match".to_string());
    }
    if listed.more > 0 {
        parts.push(format!("and {} more", listed.more));
    }
    if listed.partial {
        parts.push("the search was cut short".to_string());
    }
    if *refreshing {
        parts.push("Searching…".to_string());
    }
    (!parts.is_empty()).then(|| parts.join(" – "))
}

/// The number of rows of the frame: the lines of words, the header of a table and the entries.
fn rows(shown: &Shown, hint: bool) -> usize {
    let hint = usize::from(hint);
    match shown {
        Shown::Waiting | Shown::Error(_) | Shown::Missing(_) => 1 + hint,
        Shown::Found { listed, table, .. } => usize::from(*table && !listed.entries.is_empty()) + listed.entries.len() + usize::from(footer(shown).is_some()) + hint,
    }
}

/// The height of the frame of a result, with a hint or without.
pub fn height(shown: &Shown, base: f32, hint: bool) -> f32 {
    2.0 * PAD + rows(shown, hint) as f32 * row_height(base)
}

fn text(ui: &Ui, at: Pos2, clip: Rect, s: &str, size: f32, colour: egui::Color32) {
    let g = ui.painter().layout_no_wrap(s.to_string(), FontId::proportional(size), colour);
    ui.painter().with_clip_rect(clip).galley(Pos2::new(at.x, at.y - g.size().y / 2.0), g, colour);
}

/// Draw the result `shown` in the width the space has; `id` tells it from other blocks.
pub fn show(ui: &mut Ui, id: Id, shown: &Shown, opts: &Options) -> Drawn {
    let hint = opts.hint.as_deref();
    let base = opts.base.max(8.0);
    let row_h = row_height(base);
    let width = ui.available_width();
    let (frame, _) = ui.allocate_exact_size(Vec2::new(width, height(shown, base, hint.is_some())), Sense::hover());
    let palette = theme::palette();
    let painter = ui.painter().clone();
    painter.rect(frame, CornerRadius::same(6), palette.code_bg, Stroke::new(1.0, palette.border), egui::StrokeKind::Inside);
    let inner = frame.shrink(PAD);
    let line = |n: usize| Rect::from_min_size(Pos2::new(inner.left(), inner.top() + n as f32 * row_h), Vec2::new(inner.width(), row_h));
    let mut drawn = Drawn { rect: Some(frame), ..Drawn::default() };
    let words = |ui: &Ui, n: usize, s: &str, colour: egui::Color32| {
        let r = line(n);
        text(ui, Pos2::new(r.left(), r.center().y), r, s, base * 0.9, colour);
    };
    let mut next = 0;
    match shown {
        Shown::Waiting => {
            words(ui, 0, "Searching…", palette.muted);
            next = 1;
        }
        Shown::Error(why) => {
            words(ui, 0, why, palette.link_missing);
            next = 1;
        }
        Shown::Missing(why) => {
            words(ui, 0, why, palette.link_missing);
            next = 1;
        }
        Shown::Found { listed, table, columns, .. } => {
            let title_w = if *table && !columns.is_empty() { (inner.width() * TITLE_SHARE).max(120.0).min(inner.width()) } else { inner.width() };
            let col_w = if *table && !columns.is_empty() { ((inner.width() - title_w) / columns.len() as f32).max(0.0) } else { 0.0 };
            if *table && !listed.entries.is_empty() {
                let r = line(next);
                text(ui, Pos2::new(r.left(), r.center().y), Rect::from_min_size(r.min, Vec2::new(title_w, row_h)), "Note", base * 0.85, palette.muted);
                for (c, name) in columns.iter().enumerate() {
                    let x = r.left() + title_w + c as f32 * col_w;
                    text(ui, Pos2::new(x, r.center().y), Rect::from_min_size(Pos2::new(x, r.top()), Vec2::new(col_w, row_h)), name, base * 0.85, palette.muted);
                }
                painter.hline(inner.x_range(), r.bottom(), Stroke::new(1.0, palette.border));
                next += 1;
            }
            for (i, entry) in listed.entries.iter().enumerate() {
                let r = line(next);
                next += 1;
                row(ui, id.with(i), (i, r), entry, &Cols { title_w, col_w, base, table: *table }, opts.selected == Some(i), &mut drawn);
            }
            if let Some(f) = footer(shown) {
                words(ui, next, &f, palette.muted);
                next += 1;
            }
        }
    }
    if let Some(h) = hint {
        words(ui, next, h, palette.faint);
    }
    drawn
}

/// The measures a row is drawn with.
struct Cols {
    title_w: f32,
    col_w: f32,
    base: f32,
    table: bool,
}

/// One entry: the title, in a table the cells, and what the pointer did on it.
fn row(ui: &mut Ui, id: Id, (i, r): (usize, Rect), entry: &Entry, cols: &Cols, selected: bool, drawn: &mut Drawn) {
    let palette = theme::palette();
    let area = r.expand2(Vec2::new(4.0, 0.0));
    drawn.rows.push(area);
    let resp = ui.interact(area, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &entry.title));
    if selected {
        ui.painter().rect_filled(area, CornerRadius::same(3), palette.selection_bg);
    } else if resp.hovered() {
        ui.painter().rect_filled(area, CornerRadius::same(3), palette.bg_hover);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        drawn.hover = Some((i, r));
    }
    text(ui, Pos2::new(r.left(), r.center().y), Rect::from_min_size(r.min, Vec2::new((cols.title_w - 8.0).max(0.0), r.height())), &entry.title, cols.base, palette.link);
    if cols.table {
        for (c, cell) in entry.cells.iter().enumerate() {
            let x = r.left() + cols.title_w + c as f32 * cols.col_w;
            text(ui, Pos2::new(x, r.center().y), Rect::from_min_size(Pos2::new(x, r.top()), Vec2::new((cols.col_w - 8.0).max(0.0), r.height())), cell, cols.base * 0.9, palette.text);
        }
    }
    let new_tab = resp.middle_clicked() || ui.input(|input| input.modifiers.command);
    if resp.double_clicked() || resp.middle_clicked() {
        drawn.opened = Some((i, new_tab));
    } else if resp.clicked() {
        drawn.clicked = Some((i, r));
    }
}
