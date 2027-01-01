//! Callouts in the editor (EDIT-160, ADR-0044): the bar and the tint behind a callout's lines, the
//! icon in the room the layout leaves before the title, the chevron that folds a callout with a mark,
//! the dimmed "…" that stands for a folded body, and the rules for the cursor (it skips a folded body,
//! and a jump of find or `:` opens it). The fold state is the mark in the note: a click is an edit like
//! typing, one undo step. What a folded callout hides is in `callout/editor.rs` and `fold.rs`.

use super::{NoteEditor, View};
use crate::callout::editor::{folded_at, head_parts, is_folded};
use crate::callout::model::{mark_in_line, set_mark, Callout};
use crate::callout::{palette, Fold};
use crate::fold_ui::{marker_button, Frame, Painted, MARKER};
use crate::fonts::EditorFonts;
use crate::layout::{paint_icon, Icon};
use crate::markdown;
use crate::theme;
use crate::thesis::Lang;
use eframe::egui::text::{CCursor, CCursorRange, LayoutJob};
use eframe::egui::{self, CornerRadius, FontId, Pos2, Rect, Sense, Shape, Ui, Vec2};
use std::ops::Range;

/// What the editor remembers of its callouts between frames.
#[derive(Default)]
pub(crate) struct CalloutUi {
    /// lines in folded callouts that the next frame opens: a match of find, the target of `:`, a jump of the cursor
    pub open: Vec<usize>,
    /// where the cursor was in the last frame (a char index): the direction it moved in tells where it goes past a folded body
    prev: Option<usize>,
    /// what the last frame drew
    #[cfg(test)]
    pub widgets: Vec<Widget>,
}

/// What the last frame drew for one callout (the tests look at it).
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct Widget {
    /// the head line
    pub head: usize,
    pub chevron: Option<Rect>,
    /// the "…" of a folded body
    pub dots: Option<Rect>,
    /// the box of the callout
    pub area: Rect,
    /// "Add person" of an attendee list
    pub add: Option<Rect>,
}

/// The icon (and the name of the type, with no title) in the room before the title of a line drawn rendered. `line` starts at
/// byte `off` and character `first` of the text.
fn paint_head(painter: &egui::Painter, (galley, pos): (&egui::Galley, Pos2), (off, line, first): (usize, &str, usize), c: &Callout, (lang, base): (Lang, f32)) {
    let Some((_, at, empty)) = title_at(line) else { return };
    let t = palette::tokens(&theme::palette(), c.drawn_kind());
    let room = galley.job.sections.iter().find(|s| s.byte_range.start.0 == off + at).map_or(0.0, |s| s.leading_space);
    let r = galley.pos_from_cursor(CCursor::new(first + line[..at].chars().count()));
    let icon = base * ICON_EM;
    let (left, centre) = (pos.x + r.min.x - room, pos.y + r.center().y);
    paint_icon(painter, Rect::from_min_size(Pos2::new(left, centre - icon / 2.0), Vec2::splat(icon)), Icon::Callout(c.drawn_kind()), t.bar);
    if empty {
        let styled = crate::fonts::styled(true, false);
        let g = painter.layout_no_wrap(c.shown_title(lang), FontId::new(base, styled.family), t.title);
        painter.galley(Pos2::new(left + icon + base * GAP_EM, centre - g.size().y / 2.0), g, t.title);
    }
}

/// The right end of the title line of an attendee list (EDIT-468, EDIT-469): "2 of 4 present" and the "Add person" button.
fn attendee_side(ui: &mut Ui, c: &Callout, (now, lang): (&str, Lang), row: Rect, (id, base): (egui::Id, f32)) -> egui::Response {
    let p = theme::palette();
    let painter = ui.painter().with_clip_rect(ui.clip_rect());
    let label = painter.layout_no_wrap(crate::i18n::tr("attendees-add-person"), FontId::proportional(base * 0.85), p.link);
    let rect = Rect::from_min_size(Pos2::new(row.max.x - label.size().x - 8.0, row.center().y - label.size().y / 2.0), label.size());
    // takes drags too, so the text box under it does not get the press (EDIT-112)
    let resp = crate::clickable::ringed(ui, ui.interact(rect, id.with(("callout-add", c.lines.start)), Sense::click_and_drag()));
    painter.galley(rect.min, label, p.link);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, crate::i18n::tr("attendees-add-person")));
    if let Some(count) = crate::callout::attendees::count_label(now, c, lang) {
        let g = painter.layout_no_wrap(count, FontId::proportional(base * 0.85), p.muted);
        painter.galley(Pos2::new(rect.min.x - g.size().x - base, row.center().y - g.size().y / 2.0), g, p.muted);
    }
    resp
}

/// The room before the title of a callout drawn rendered: the icon and a gap, in text sizes.
const ICON_EM: f32 = 1.2;
const GAP_EM: f32 = 0.5;

/// How far left of the text a callout's bar is.
const BAR_LEFT: f32 = MARKER + 5.0;
/// The width of the bar.
const BAR_WIDTH: f32 = 3.0;

/// The left edge of the bar of a callout of `depth` when the text starts at `text_x`.
pub(crate) fn bar_x(text_x: f32, depth: usize) -> f32 {
    (text_x - BAR_LEFT + 5.0 * depth as f32).min(text_x - 4.0)
}

/// The space between the bar of a callout of `depth` and its text, where the bars of a quote in its body go: from the
/// right edge of the bar and a gap to a gap before the text (EDIT-308).
pub(crate) fn quote_span(text_x: f32, depth: usize) -> (f32, f32) {
    let left = bar_x(text_x, depth) + BAR_WIDTH + 2.0;
    (left, (text_x - 2.0).max(left))
}

/// Make room for the icons before the titles of the callouts drawn rendered (not the lines the cursor
/// is on, `raw`): the section where a title starts gets leading space as wide as the icon, and a
/// callout with no title room for the name of its type, which is painted there as well.
pub(crate) fn make_room(ui: &Ui, job: &mut LayoutJob, fonts: &EditorFonts, raw: Option<&Range<usize>>) {
    if !job.text.contains("[!") {
        return;
    }
    let Some(raw) = raw else { return };
    let callouts = crate::callout::editor::find(&job.text);
    if callouts.is_empty() {
        return;
    }
    let lang = Lang::property(&job.text).unwrap_or_default();
    let base = fonts.rendered.size;
    let lines = markdown::lines_with_offsets(&job.text);
    let mut rooms: Vec<(usize, f32)> = Vec::new();
    for c in callouts.iter().filter(|c| !raw.contains(&c.lines.start)) {
        let Some(&(off, line)) = lines.get(c.lines.start) else { continue };
        let Some((_, at, empty)) = title_at(line) else { continue };
        let mut room = base * (ICON_EM + GAP_EM);
        if empty {
            let font = FontId::new(base, fonts.rendered.styled(true, false).family);
            room += ui.painter().layout_no_wrap(c.shown_title(lang), font, egui::Color32::WHITE).size().x;
        }
        rooms.push((off + at, room));
    }
    rooms.sort_by_key(|r| r.0);
    let mut sections = Vec::with_capacity(job.sections.len() + rooms.len());
    let mut next = 0;
    for mut section in std::mem::take(&mut job.sections) {
        while next < rooms.len() && rooms[next].0 < section.byte_range.end.0 {
            let (at, room) = rooms[next];
            next += 1;
            if at < section.byte_range.start.0 {
                continue;
            }
            if at > section.byte_range.start.0 {
                let mut head = section.clone();
                head.byte_range.end = egui::text::ByteIndex(at);
                sections.push(head);
                section.byte_range.start = egui::text::ByteIndex(at);
            }
            section.leading_space = room;
        }
        sections.push(section);
    }
    job.sections = sections;
}

/// Where the room before the title of the head line `line` goes: the byte of the line where the title
/// starts, or for a head with no title the last character of the line (so that the room has text
/// behind it); whether there is no title. `None` for a line that is no head.
fn title_at(line: &str) -> Option<(usize, usize, bool)> {
    let (markup, title) = head_parts(line)?;
    if title < line.len() {
        return Some((markup.end, title, false));
    }
    let last = line.char_indices().next_back().map(|(i, _)| i)?;
    Some((markup.end, last, true))
}

/// What a frame needs to draw the callouts.
pub(crate) struct Draw<'a> {
    pub frame: &'a Frame,
    pub painted: &'a Painted<'a>,
    /// the lines drawn raw (the cursor's), none without the preview
    pub raw: Option<&'a Range<usize>>,
    pub right: f32,
}

impl NoteEditor {
    /// Open the callouts that hold the lines asked for (find, `:`, a jump): one undo step. True when the text changed.
    pub(super) fn open_callouts(&mut self, ui: &Ui, text: &mut String, hist: &mut crate::undo::History) -> bool {
        let lines = std::mem::take(&mut self.callouts.open);
        if lines.is_empty() {
            return false;
        }
        let callouts = crate::callout::editor::find(text);
        let offsets = markdown::lines_with_offsets(text).into_iter().map(|(o, l)| (o, l.to_string())).collect::<Vec<_>>();
        let mut new = text.clone();
        let mut changed = false;
        for line in lines {
            for c in folded_at(&callouts, line) {
                if let Some((off, head)) = offsets.get(c.lines.start) {
                    changed |= mark_in_line(head).is_some_and(|m| set_mark(&mut new, off + m, Fold::Open));
                }
            }
        }
        changed && self.commit_marks(ui, text, hist, new)
    }

    /// Ask for the callouts that fold the line of char `at` to open at the next frame.
    pub(super) fn queue_open_at_char(&mut self, text: &str, at: usize) {
        self.callouts.open.push(crate::editor_preview::line_of(text, markdown::char_to_byte(text, at)));
    }

    /// The hook for the find bar and the jumps: the match at `m` is in a folded callout: ask for it to open.
    /// True when there is one.
    pub(super) fn reveal_callouts(&mut self, frame: &Frame, text: &str, line_byte: usize) -> bool {
        let line = crate::editor_preview::line_of(text, line_byte);
        let hidden = !folded_at(&frame.callouts, line).is_empty();
        if hidden && !self.callouts.open.contains(&line) {
            self.callouts.open.push(line);
        }
        hidden
    }

    /// Write the other fold mark of the callout whose head is line `head`: an edit like typing.
    fn flip(&mut self, ui: &Ui, text: &mut String, hist: &mut crate::undo::History, head: usize, to: Fold) -> bool {
        let Some((off, line)) = markdown::lines_with_offsets(text).get(head).map(|(o, l)| (*o, l.to_string())) else { return false };
        let Some(mark) = mark_in_line(&line) else { return false };
        let mut new = text.clone();
        set_mark(&mut new, off + mark, to) && self.commit_marks(ui, text, hist, new)
    }

    /// Put `new` (the text with other fold marks) in place of the text as one undo step; the cursor stays.
    fn commit_marks(&mut self, ui: &Ui, text: &mut String, hist: &mut crate::undo::History, new: String) -> bool {
        hist.checkpoint(text);
        let before = std::mem::replace(text, new);
        let cursor = self.selection(ui.ctx()).unwrap_or(CCursorRange::one(CCursor::new(0)));
        hist.checkpoint(text);
        self.record_edit(ui.ctx(), &before, text, cursor);
        self.last_cursor = None;
        ui.ctx().request_repaint();
        true
    }

    /// The cursor never stays in the body of a folded callout (EDIT-160): it goes past the callout the way it was
    /// moving (to the start of the line after it, or to the end of the title going back), unless the selection takes
    /// in the whole body (Ctrl+A) or the body is about to open. `frame` is the folds of the box's text (`view`), `r` the text
    /// box's cursor in chars of the note. True when the cursor moved.
    pub(super) fn keep_cursor_out(&mut self, ui: &Ui, frame: &Frame, view: &View, r: CCursorRange) -> bool {
        let (p, q) = (r.primary.index.0, r.secondary.index.0);
        let before = self.callouts.prev.replace(p);
        if frame.callouts.is_empty() {
            return false;
        }
        let now = view.text();
        let (Some(ps), Some(qs)) = (view.to_slice_char(p), view.to_slice_char(q)) else { return false };
        let (pb, qb) = (markdown::char_to_byte(now, ps), markdown::char_to_byte(now, qs));
        let line = crate::editor_preview::line_of(now, pb);
        let Some(c) = folded_at(&frame.callouts, line).first().copied() else { return false };
        if self.callouts.open.contains(&view.to_note_line(line)) {
            return false;
        }
        let (start, end) = (markdown::line_start_byte(now, c.body.start), markdown::line_start_byte(now, c.body.end).min(now.len()));
        let sel = pb.min(qb)..pb.max(qb);
        if !sel.is_empty() && sel.start <= start && sel.end + 1 >= end {
            return false;
        }
        let forward = before.is_none_or(|b| view.to_slice_char(b).is_none_or(|b| markdown::char_to_byte(now, b) < start));
        let head_end = |c: &Callout| markdown::line_start_byte(now, c.lines.start + 1).saturating_sub(1).min(now.len());
        let to = if forward && c.lines.end < now.split('\n').count() { markdown::line_start_byte(now, c.lines.end) } else { head_end(c) };
        let to = view.to_note_char(markdown::byte_to_char(now, to));
        let secondary = if p == q { to } else { q };
        self.set_selection(ui.ctx(), CCursorRange { primary: CCursor::new(to), secondary: CCursor::new(secondary), h_pos: None });
        self.callouts.prev = Some(to);
        self.vim_scroll = Some(to);
        ui.ctx().request_repaint();
        true
    }

    /// Draw the callouts over the laid-out text: the tint and the bar (the shapes go behind the text, into the slot the
    /// caller made), the icon and the name of a type with no title, the chevron and the "…" of a folded body; a click
    /// on the chevron or the "…" flips the mark in the note. True when the text changed.
    pub(super) fn paint_callouts(&mut self, ui: &mut Ui, draw: &Draw, text: &mut String, hist: &mut crate::undo::History) -> (Vec<Shape>, bool) {
        #[cfg(test)]
        self.callouts.widgets.clear();
        let Draw { frame, painted, raw, right } = *draw;
        let mut shapes = Vec::new();
        if frame.callouts.is_empty() {
            return (shapes, false);
        }
        let Painted { id, view, base, .. } = *painted;
        let (galley, index, pos) = (view.galley(), view.index(), view.pos());
        let clip = ui.clip_rect();
        let painter = ui.painter().with_clip_rect(clip);
        let p = theme::palette();
        let now = view.text();
        let lines = markdown::lines_with_offsets(now);
        let lang = Lang::property(now).unwrap_or_default();
        let row_rect = |line: usize, to_end: bool| -> Option<Rect> {
            let (start, len) = *index.lines.get(line)?;
            let row = galley.rows.get(index.row_of_char(if to_end { start + len } else { start })?)?;
            Some(Rect::from_min_size(pos + row.pos.to_vec2(), row.row.size))
        };
        let mut clicked: Option<(usize, Fold)> = None;
        let mut asked: Option<usize> = None;
        for c in frame.callouts.iter() {
            let head = c.lines.start;
            if head >= index.lines.len() || frame.view.is_hidden(head) {
                continue;
            }
            // the last line that shows: the "…" row of a folded body, else the last line a fold does not hide
            let mut last = if is_folded(c) { c.body.start } else { c.lines.end.min(index.lines.len()) - 1 };
            while last > head && frame.view.is_hidden(last) && !frame.view.veiled.contains(&last) {
                last -= 1;
            }
            let (Some(first_row), Some(last_row)) = (row_rect(head, false), row_rect(last, true)) else { continue };
            let x = bar_x(pos.x, c.depth);
            let area = Rect::from_min_max(Pos2::new(x, first_row.min.y), Pos2::new(right, last_row.max.y.max(first_row.max.y)));
            if area.max.y < clip.min.y || area.min.y > clip.max.y {
                continue;
            }
            let t = palette::tokens(&p, c.drawn_kind());
            shapes.push(Shape::rect_filled(area, 3.0, t.tint));
            shapes.push(Shape::rect_filled(Rect::from_min_size(area.min, Vec2::new(BAR_WIDTH, area.height())), CornerRadius { nw: 3, sw: 3, ne: 0, se: 0 }, t.bar));
            #[cfg(test)]
            let mut w = Widget { head, chevron: None, dots: None, area, add: None };
            // the icon (and the name of the type, with no title) in the room before the title of a line drawn rendered
            let rendered = raw.is_some_and(|r| !r.contains(&head));
            if let (true, Some(&(off, line))) = (rendered, lines.get(head)) {
                paint_head(&painter, (galley, pos), (off, line, index.lines[head].0), c, (lang, base));
            }
            if c.foldable() {
                let rect = Rect::from_center_size(Pos2::new(pos.x - MARKER / 2.0 - 2.0, first_row.center().y), Vec2::splat(MARKER));
                let folded = c.starts_folded();
                if marker_button(ui, id.with(("callout-chevron", head)), rect, folded) {
                    clicked = Some((head, if folded { Fold::Open } else { Fold::Closed }));
                }
                #[cfg(test)]
                {
                    w.chevron = Some(rect);
                }
            }
            let add = (rendered && c.kind == crate::callout::Kind::Attendees).then(|| attendee_side(ui, c, (now, lang), Rect::from_min_max(first_row.min, Pos2::new(right, first_row.max.y)), (id, base)));
            if add.as_ref().is_some_and(egui::Response::clicked) {
                asked = Some(head);
            }
            #[cfg(test)]
            {
                w.add = add.map(|a| a.rect);
            }
            if is_folded(c) && frame.view.veiled.contains(&c.body.start) {
                if let Some(row) = row_rect(c.body.start, false) {
                    let hit = Rect::from_min_max(Pos2::new(area.min.x, row.min.y), Pos2::new(right, row.max.y));
                    // takes drags too, so the text box under it does not get the press (EDIT-112)
                    let resp = ui.interact(hit, id.with(("callout-dots", head)), Sense::click_and_drag());
                    let resp = crate::clickable::ringed(ui, resp);
                    let colour = if resp.hovered() { p.text } else { p.faint };
                    let g = painter.layout_no_wrap("\u{2026}".to_string(), FontId::proportional(base), colour);
                    painter.galley(Pos2::new(pos.x + base * (ICON_EM + GAP_EM), row.center().y - g.size().y / 2.0), g, colour);
                    if resp.on_hover_text("Open the callout").clicked() {
                        clicked = Some((head, Fold::Open));
                    }
                    #[cfg(test)]
                    {
                        w.dots = Some(hit);
                    }
                }
            }
            #[cfg(test)]
            self.callouts.widgets.push(w);
        }
        if let Some(head) = asked {
            self.open_attendee_list(markdown::line_start_byte(text, view.to_note_line(head)));
        }
        let changed = clicked.is_some_and(|(head, to)| self.flip(ui, text, hist, view.to_note_line(head), to));
        (shapes, changed)
    }
}
