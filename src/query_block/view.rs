//! The renderer of a result (QUERY-035): what a query block shows, as a list or a table, in a frame.
//!
//! It is given a [`Shown`] and nothing else: it does not know where the result came from (a search
//! of a note's block, the lane of a board, the view of a Base in #744), and it draws every row the
//! same height, so that [`height`] says before the drawing how much room a result needs (the editor
//! reserves it in the text). What the pointer did comes back in [`Drawn`]; what to do with it is the
//! caller's.

use super::entries::{Cover, Entry, Listed};
use super::store::Shown;
use crate::search_all::MatchLine;
use crate::theme;
use eframe::egui::{self, CornerRadius, FontId, Id, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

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
    /// the notes whose lines are folded away (QUERY-049)
    pub folded: Arc<HashSet<PathBuf>>,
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
    /// the entry whose fold arrow was clicked (QUERY-049): its note
    pub fold: Option<PathBuf>,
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

/// The lines drawn under an entry: all of its matching lines, none while its note is folded
/// (QUERY-049).
fn shown_lines<'a>(entry: &'a Entry, folded: &HashSet<PathBuf>) -> &'a [MatchLine] {
    if folded.contains(&entry.rel) {
        &[]
    } else {
        &entry.lines
    }
}

/// The number of rows of the frame: the lines of words, the header of a table and the entries.
fn rows(shown: &Shown, hint: bool, folded: &HashSet<PathBuf>) -> usize {
    let hint = usize::from(hint);
    match shown {
        Shown::Waiting | Shown::Error(_) | Shown::Missing(_) => 1 + hint,
        Shown::Found { listed, table, .. } => {
            let head = usize::from(*table && !listed.cards && !listed.entries.is_empty());
            let body = if listed.cards { listed.entries.len() * CARD_ROWS } else { listed.entries.iter().map(|e| 1 + shown_lines(e, folded).len()).sum::<usize>() };
            head + group_headings(listed) + body + usize::from(has_summaries(listed)) + usize::from(footer(shown).is_some()) + hint
        }
    }
}

/// The rows a card is tall (QUERY-047).
const CARD_ROWS: usize = 4;

/// Does the group of entry `i` start there: it has a group and the entry before it has another?
fn starts_group(listed: &Listed, i: usize) -> bool {
    listed.entries[i].group.is_some() && (i == 0 || listed.entries[i - 1].group != listed.entries[i].group)
}

/// How many group headings the entries have (QUERY-047).
fn group_headings(listed: &Listed) -> usize {
    (0..listed.entries.len()).filter(|i| starts_group(listed, *i)).count()
}

fn has_summaries(listed: &Listed) -> bool {
    !listed.cards && listed.summaries.iter().any(|s| !s.is_empty())
}

/// The height of the frame of a result, with a hint or without.
pub fn height(shown: &Shown, base: f32, hint: bool, folded: &HashSet<PathBuf>) -> f32 {
    2.0 * PAD + rows(shown, hint, folded) as f32 * row_height(base)
}

/// Paint `g`; its text is part of what Select all of the note copies (TXT-005): the rows of a result are clickable,
/// so they are not dragged over.
fn put(ui: &Ui, clip: Rect, at: Pos2, g: std::sync::Arc<egui::Galley>, colour: egui::Color32) {
    crate::text_select::gather(ui.ctx(), g.rect.translate(at.to_vec2()), None, g.text());
    ui.painter().with_clip_rect(clip).galley(at, g, colour);
}

fn text(ui: &Ui, at: Pos2, clip: Rect, s: &str, size: f32, colour: egui::Color32) {
    let g = ui.painter().layout_no_wrap(s.to_string(), FontId::proportional(size), colour);
    put(ui, clip, Pos2::new(at.x, at.y - g.size().y / 2.0), g, colour);
}

/// Draw the result `shown` in the width the space has; `id` tells it from other blocks.
pub fn show(ui: &mut Ui, id: Id, shown: &Shown, opts: &Options) -> Drawn {
    let hint = opts.hint.as_deref();
    let base = opts.base.max(8.0);
    let row_h = row_height(base);
    let width = ui.available_width();
    let (frame, _) = ui.allocate_exact_size(Vec2::new(width, height(shown, base, hint.is_some(), &opts.folded)), Sense::hover());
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
            if *table && !listed.cards && !listed.entries.is_empty() {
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
                // a heading where a group starts (QUERY-047)
                if starts_group(listed, i) {
                    let r = line(next);
                    next += 1;
                    let name = entry.group.as_deref().filter(|g| !g.is_empty()).unwrap_or("No value");
                    text(ui, Pos2::new(r.left(), r.center().y), r, name, base * 0.95, palette.text);
                    painter.hline(inner.x_range(), r.bottom(), Stroke::new(1.0, palette.border));
                }
                if listed.cards {
                    let r = Rect::from_min_size(line(next).min, Vec2::new(inner.width(), row_h * CARD_ROWS as f32));
                    next += CARD_ROWS;
                    card(ui, id.with(i), (i, r), entry, columns, (base, opts.selected == Some(i)), &mut drawn);
                    continue;
                }
                let r = line(next);
                next += 1;
                row(ui, id.with(i), (i, r), entry, &Cols { title_w, col_w, base, table: *table }, (opts.selected == Some(i), opts.folded.contains(&entry.rel)), &mut drawn);
                for (k, l) in shown_lines(entry, &opts.folded).iter().enumerate() {
                    let r = line(next);
                    next += 1;
                    line_row(ui, id.with((i, k)), (i, r), l, base, &mut drawn);
                }
            }
            if has_summaries(listed) {
                let r = line(next);
                next += 1;
                painter.hline(inner.x_range(), r.top(), Stroke::new(1.0, palette.border));
                text(ui, Pos2::new(r.left(), r.center().y), Rect::from_min_size(r.min, Vec2::new(title_w, row_h)), "Summary", base * 0.85, palette.muted);
                for (c, s) in listed.summaries.iter().enumerate() {
                    let x = r.left() + title_w + c as f32 * col_w;
                    text(ui, Pos2::new(x, r.center().y), Rect::from_min_size(Pos2::new(x, r.top()), Vec2::new((col_w - 8.0).max(0.0), row_h)), s, base * 0.9, palette.text);
                }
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

/// The room of the fold arrow in front of a title, and the indent of the lines under it.
const FOLD_W: f32 = 16.0;

/// One matching line under its note (QUERY-049): the text, the found part marked. The pointer on it
/// counts as the pointer on its entry `i`.
fn line_row(ui: &mut Ui, id: Id, (i, r): (usize, Rect), l: &MatchLine, base: f32, drawn: &mut Drawn) {
    let palette = theme::palette();
    let area = r.expand2(Vec2::new(4.0, 0.0));
    drawn.rows.push(area);
    let resp = ui.interact(area, id, Sense::click());
    crate::clickable::focus_ring(ui, &resp);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &l.text));
    if resp.hovered() {
        ui.painter().rect_filled(area, CornerRadius::same(3), palette.bg_hover);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        drawn.hover = Some((i, r));
    }
    let size = base * 0.9;
    let mut job = egui::text::LayoutJob::default();
    let mut at = 0;
    for m in &l.marks {
        if m.start < at || m.end > l.text.len() || !l.text.is_char_boundary(m.start) || !l.text.is_char_boundary(m.end) {
            continue;
        }
        let plain = egui::TextFormat { font_id: FontId::proportional(size), color: palette.muted, ..Default::default() };
        job.append(&l.text[at..m.start], 0.0, plain);
        let found = egui::TextFormat { font_id: FontId::proportional(size), color: palette.text, background: palette.selection_bg, ..Default::default() };
        job.append(&l.text[m.clone()], 0.0, found);
        at = m.end;
    }
    job.append(&l.text[at..], 0.0, egui::TextFormat { font_id: FontId::proportional(size), color: palette.muted, ..Default::default() });
    let g = ui.painter().layout_job(job);
    let x = r.left() + FOLD_W;
    put(ui, r, Pos2::new(x, r.center().y - g.size().y / 2.0), g, palette.muted);
    let new_tab = resp.middle_clicked() || ui.input(|input| input.modifiers.command);
    if resp.double_clicked() || resp.middle_clicked() {
        drawn.opened = Some((i, new_tab));
    } else if resp.clicked() {
        drawn.clicked = Some((i, r));
    }
}

/// One entry: the title, in a table the cells, and what the pointer did on it.
fn row(ui: &mut Ui, id: Id, (i, r): (usize, Rect), entry: &Entry, cols: &Cols, (selected, folded): (bool, bool), drawn: &mut Drawn) {
    let palette = theme::palette();
    let area = r.expand2(Vec2::new(4.0, 0.0));
    drawn.rows.push(area);
    let resp = ui.interact(area, id, Sense::click());
    crate::clickable::focus_ring(ui, &resp);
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
    // a note with matching lines has an arrow that folds them away (QUERY-049)
    let shift = if entry.lines.is_empty() { 0.0 } else { FOLD_W };
    if !entry.lines.is_empty() {
        let hit = Rect::from_min_size(Pos2::new(r.left() - 2.0, r.top()), Vec2::new(FOLD_W, r.height()));
        let arrow = ui.interact(hit, id.with("fold"), Sense::click());
        crate::clickable::focus_ring(ui, &arrow);
        arrow.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, if folded { "Show the lines" } else { "Fold the lines" }));
        let c = Pos2::new(r.left() + 5.0, r.center().y);
        let s = cols.base * 0.28;
        let points =
            if folded { vec![Pos2::new(c.x - s * 0.6, c.y - s), Pos2::new(c.x - s * 0.6, c.y + s), Pos2::new(c.x + s, c.y)] } else { vec![Pos2::new(c.x - s, c.y - s * 0.6), Pos2::new(c.x + s, c.y - s * 0.6), Pos2::new(c.x, c.y + s)] };
        ui.painter().add(egui::Shape::convex_polygon(points, palette.muted, Stroke::NONE));
        if arrow.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if arrow.clicked() {
            drawn.fold = Some(entry.rel.clone());
        }
    }
    text(ui, Pos2::new(r.left() + shift, r.center().y), Rect::from_min_size(Pos2::new(r.left() + shift, r.top()), Vec2::new((cols.title_w - 8.0 - shift).max(0.0), r.height())), &entry.title, cols.base, palette.link);
    if cols.table {
        for (c, cell) in entry.cells.iter().enumerate() {
            let x = r.left() + cols.title_w + c as f32 * cols.col_w;
            let area = Rect::from_min_size(Pos2::new(x, r.top()), Vec2::new((cols.col_w - 8.0).max(0.0), r.height()));
            // an error cell (QUERY-048): muted, the reason on hover
            match entry.cell_errors.get(c).and_then(|e| e.as_ref()) {
                Some(why) => {
                    text(ui, Pos2::new(x, r.center().y), area, "error", cols.base * 0.9, palette.faint);
                    ui.interact(area, id.with(("error", c)), Sense::hover()).on_hover_text(format!("error: {why}"));
                }
                None => text(ui, Pos2::new(x, r.center().y), area, cell, cols.base * 0.9, palette.text),
            }
        }
    }
    let new_tab = resp.middle_clicked() || ui.input(|input| input.modifiers.command);
    if resp.double_clicked() || resp.middle_clicked() {
        drawn.opened = Some((i, new_tab));
    } else if resp.clicked() {
        drawn.clicked = Some((i, r));
    }
}

/// A card (QUERY-047): the cover image at the left, the title and the properties of the view beside it.
fn card(ui: &mut Ui, id: Id, (i, r): (usize, Rect), entry: &Entry, columns: &[String], (base, selected): (f32, bool), drawn: &mut Drawn) {
    let palette = theme::palette();
    let area = r.shrink2(Vec2::new(0.0, 2.0));
    drawn.rows.push(area);
    let resp = ui.interact(area, id, Sense::click());
    crate::clickable::focus_ring(ui, &resp);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &entry.title));
    let fill = if selected {
        palette.selection_bg
    } else if resp.hovered() {
        palette.bg_hover
    } else {
        palette.bg_secondary
    };
    ui.painter().rect(area, CornerRadius::same(6), fill, Stroke::new(1.0, palette.border), egui::StrokeKind::Inside);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        drawn.hover = Some((i, area));
    }
    let side = area.height() - 8.0;
    let cover_box = Rect::from_min_size(area.min + Vec2::splat(4.0), Vec2::splat(side));
    let mut left = area.left() + 8.0;
    if let Some(cover) = &entry.cover {
        cover_art(ui, id.with("cover"), cover_box, cover, base);
        left = cover_box.right() + 8.0;
    }
    let width = (area.right() - left - 8.0).max(0.0);
    let row_h = row_height(base);
    let at = |n: usize| Rect::from_min_size(Pos2::new(left, area.top() + 2.0 + n as f32 * row_h), Vec2::new(width, row_h));
    text(ui, Pos2::new(left, at(0).center().y), at(0), &entry.title, base, palette.link);
    let mut n = 1;
    for (c, cell) in entry.cells.iter().enumerate() {
        let error = entry.cell_errors.get(c).and_then(|e| e.as_ref());
        if (cell.is_empty() && error.is_none()) || n >= CARD_ROWS {
            continue;
        }
        let name = columns.get(c).map(String::as_str).unwrap_or_default();
        let (shown, colour) = if error.is_some() { ("error".to_string(), palette.faint) } else { (cell.clone(), palette.text) };
        let r = at(n);
        text(ui, Pos2::new(left, r.center().y), r, &format!("{name}: {shown}"), base * 0.85, colour);
        if let Some(why) = error {
            ui.interact(r, id.with(("error", c)), Sense::hover()).on_hover_text(format!("error: {why}"));
        }
        n += 1;
    }
    let new_tab = resp.middle_clicked() || ui.input(|input| input.modifiers.command);
    if resp.double_clicked() || resp.middle_clicked() {
        drawn.opened = Some((i, new_tab));
    } else if resp.clicked() {
        drawn.clicked = Some((i, area));
    }
}

/// The cover of a card in the square `into`: a picture of the vault as an embed shows it, a picture from
/// the web as the setting of CFG-089 says (with it off, a box to click that loads that one picture).
fn cover_art(ui: &mut Ui, id: Id, into: Rect, cover: &Cover, base: f32) {
    let palette = theme::palette();
    let placeholder = |ui: &Ui, words: &str| {
        ui.painter().rect_filled(into, CornerRadius::same(4), palette.code_bg);
        text(ui, Pos2::new(into.left() + 4.0, into.center().y), into.shrink2(Vec2::new(2.0, 0.0)), words, base * 0.75, palette.muted);
    };
    let path = match cover {
        Cover::Local(abs) => abs.clone(),
        Cover::Web(url) => match crate::web_images::look(ui.ctx(), url) {
            crate::web_images::Web::Click => {
                placeholder(ui, &format!("Load from {}", crate::web_images::host_of(url)));
                let load = ui.interact(into, id, Sense::click());
                crate::clickable::focus_ring(ui, &load);
                if load.on_hover_text(format!("Click to load the image from {url}")).clicked() {
                    crate::web_images::allow(ui.ctx(), url);
                }
                return;
            }
            crate::web_images::Web::Loading => return placeholder(ui, "…"),
            crate::web_images::Web::Failed(why) => return placeholder(ui, &why),
            crate::web_images::Web::Ready(path) => path,
        },
    };
    match crate::media::picture(ui.ctx(), &path) {
        crate::media::look::Pic::Ready(tex) => {
            let size = tex.size_vec2();
            let k = (into.width() / size.x.max(1.0)).min(into.height() / size.y.max(1.0));
            let shown = Rect::from_center_size(into.center(), size * k);
            ui.painter().image(tex.id(), shown, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), egui::Color32::WHITE);
        }
        crate::media::look::Pic::Loading(_) => placeholder(ui, "…"),
        crate::media::look::Pic::Broken => placeholder(ui, "no picture"),
    }
}
