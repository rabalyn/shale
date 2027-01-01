//! What the editor paints over and after its text box: the pictures and players in place of embed links, the tables as grids, the
//! line numbers and the one cursor (EDIT-052, EDIT-024, EDIT-018, EDIT-039).

use super::{after_relink, gutter_numbers, line_height_at, remap_images, table_rows, Art, EditorAction, NoteEditor, NumberAt, Shown, View, GUTTER_GAP};
use crate::markdown;
use crate::theme;
use crate::vault::Vault;
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange},
    Color32, Pos2, Rect, Stroke, Ui, Vec2,
};
use std::ops::Range;
use std::path::Path;

/// What painting the embeds of a frame reads.
#[derive(Clone, Copy)]
pub(super) struct EmbedDraw<'a> {
    pub images: &'a [(Range<usize>, f32, Art, Vec2)],
    pub image_keys: &'a [(String, f32)],
    pub outside_embeds: &'a [(Range<usize>, bool)],
    /// the image shown of a carousel has the row of its buttons below it: (the embed's number, the carousel's)
    pub bars: &'a [(usize, usize)],
    pub cars: &'a [crate::carousel::Carousel],
    pub car_shown: &'a [Option<usize>],
    /// the pictures that show their link just now, with their drawn width (`Embeds::as_text`)
    pub as_text: &'a [(Range<usize>, f32)],
    pub base_size: f32,
    pub max_w: f32,
    pub vault: &'a Vault,
    pub rel: &'a Path,
}

/// One embed to paint: what it is, where, and in which link.
#[derive(Clone, Copy)]
struct ArtAt<'a> {
    art: &'a Art,
    size: &'a Vec2,
    rect: Rect,
    id: egui::Id,
    r: &'a Range<usize>,
    now_text: &'a str,
    view: &'a View,
}

/// What the tables of a frame are drawn from.
#[derive(Clone, Copy)]
pub(super) struct TableCx<'a> {
    pub preview: &'a Option<Range<usize>>,
    pub tables: &'a [Shown],
    pub table_keys: &'a [(String, f32)],
    pub folds: &'a crate::fold::View,
}

impl NoteEditor {
    /// Paint the inline pictures over their (invisible) link text, with their handles, captions and carousel bars, and write the
    /// size the user chose this frame into the link (EDIT-052).
    pub(super) fn paint_embeds(&mut self, ui: &mut Ui, view: &View, d: &EmbedDraw, (text, changed, action, hist): (&mut String, &mut bool, &mut Option<EditorAction>, &mut crate::undo::History)) {
        let EmbedDraw { images, image_keys, outside_embeds, bars, cars, car_shown, as_text, base_size, max_w, .. } = *d;
        // (taken in every frame: a request for a note without a picture must not wait for one)
        let width_step = self.width_step.take().map(|w| w.0);
        if images.is_empty() && as_text.is_empty() {
            return;
        }
        let painter = ui.painter().with_clip_rect(ui.clip_rect());
        let now_text = view.text().to_string();
        // sizes the user chose this frame: (link range, width in points)
        let mut resized: Vec<(Range<usize>, u32)> = Vec::new();
        // the pictures and videos that can be resized, with their drawn width
        let mut sized: Vec<(Range<usize>, f32)> = as_text.to_vec();
        for (r, _, idx) in remap_images(&now_text, image_keys) {
            let (_, _, art, size) = &images[idx];
            let id = self.id.with(("media-card", idx));
            let c = view.galley().pos_from_cursor(CCursor::new(markdown::byte_to_char(&now_text, r.start)));
            let min = view.pos() + Vec2::new(c.min.x, c.min.y + 3.0);
            let rect = Rect::from_min_size(min, *size);
            if !self.paint_art(ui, &painter, &ArtAt { art, size, rect, id, r: &r, now_text: &now_text, view }, (d, &mut resized)) {
                continue;
            }
            if super::embeds::resizable(art) {
                sized.push((r.clone(), size.x));
            }
            // the link as the caption below the picture; a click on it follows the link (EDIT-053)
            if let Some(link) = markdown::find_links(&now_text[r.clone()]).into_iter().next() {
                let found = outside_embeds.iter().find(|(range, _)| *range == images[idx].0).map(|(_, found)| *found);
                // a figure with a label has its number before the caption (EDIT-127)
                let line = view.to_note_line(now_text[..r.start].matches('\n').count());
                let numbered = self.thesis.labels.entries.iter().find(|e| e.kind == crate::markdown::citations::Kind::Figure && e.source == self.thesis.index && e.line == line).map(|e| crate::thesis::caption_label(e, self.thesis.lang));
                if let Some(a) = Self::paint_caption(ui, &link, rect, (base_size, max_w), id.with("caption"), found, numbered.as_deref()) {
                    *action = Some(a);
                }
                // a click on a diagram opens its tab at the page the link names (EXT-388; click and drag, as the caption: the text box under it would take a plain click)
                if matches!(art, Art::Diagram(_)) {
                    let resp = crate::clickable::ringed(ui, ui.interact(rect, id.with("diagram-open"), egui::Sense::click_and_drag()));
                    if resp.on_hover_text(crate::i18n::tr("diagram-embed-open")).clicked() {
                        *action = Some(EditorAction::OpenLink { target: link.target.clone(), heading: link.heading.clone(), new_tab: false, at: Some(link.range.start) });
                    }
                }
            }
            // the buttons, the position and the dots of a carousel below its image; ← and → while the pointer is over it and the text has no keyboard (EDIT-144)
            if let Some(&(_, k)) = bars.iter().find(|(i, _)| *i == idx) {
                let (len, shown) = (cars[k].slides.len(), car_shown[k].unwrap_or(0));
                let bar = Rect::from_min_size(Pos2::new(rect.min.x, rect.max.y + crate::caption::height(base_size) + 3.0), Vec2::new(rect.width().max(260.0).min(max_w), crate::carousel::BAR_HEIGHT));
                let bar_id = id.with("carousel-bar");
                let mut at = ui.scope_builder(egui::UiBuilder::new().max_rect(bar), |ui| crate::carousel::bar(ui, bar_id, shown, len)).inner;
                if !ui.ctx().memory(|m| m.has_focus(self.id)) {
                    at = crate::carousel::arrow_keys(ui, rect.union(bar), rect, at, len);
                }
                if at != shown {
                    self.embeds.carousel.insert(k, at);
                    ui.ctx().request_repaint();
                }
            }
        }
        if let Some(by) = width_step {
            resized.extend(self.stepped(ui.ctx(), view, text, &sized, by));
        }
        // the size goes into the link (`![[pic.png|300]]`, EDIT-052)
        let mut cursor = self.selection(ui.ctx());
        let mut selection = self.last_selection;
        let mut relinked = false;
        // a new width is a step of its own for Ctrl+Z, apart from the typing before it
        let before = (!resized.is_empty()).then(|| {
            self.flush_typing(ui.ctx(), text, hist);
            text.clone()
        });
        for (range, w) in resized.into_iter().rev() {
            // (`range` is a place in the text box: the note is changed at the place it has in the note)
            let range_in_note = view.to_note_bytes(range.clone());
            if text.get(range_in_note.clone()) == now_text.get(range.clone()) {
                let link = markdown::embed_with_width(&text[range_in_note.clone()], w);
                let link = markdown::fit_to_row(text, range_in_note.start, &link).into_owned();
                // the cursor and the selection move with the text (EDIT-052)
                let old = markdown::byte_to_char(text, range_in_note.start)..markdown::byte_to_char(text, range_in_note.end);
                let new_len = link.chars().count();
                for c in cursor.iter_mut().flat_map(|r| [&mut r.primary, &mut r.secondary]) {
                    *c = CCursor::new(after_relink(c.index.0, &old, new_len));
                }
                if let Some((a, b)) = selection.as_mut() {
                    (*a, *b) = (after_relink(*a, &old, new_len), after_relink(*b, &old, new_len));
                }
                text.replace_range(range_in_note, &link);
                *changed = true;
                relinked = true;
            }
        }
        if let Some(before) = before.filter(|_| relinked) {
            hist.checkpoint(text);
            if let Some(r) = cursor {
                self.record_edit(ui.ctx(), &before, text, r);
            }
            self.last_selection = selection;
        }
    }

    /// The new width of the picture on the cursor's line: the one whose link has the cursor, else the first.
    fn stepped(&self, ctx: &egui::Context, view: &View, text: &str, sized: &[(Range<usize>, f32)], by: f32) -> Option<(Range<usize>, u32)> {
        let cursor = markdown::char_to_byte(text, self.selection(ctx)?.primary.index.0);
        let line = |at: usize| text.get(..at).map(|t| t.matches('\n').count());
        let mut on_line = sized.iter().map(|s| (view.to_note_bytes(s.0.clone()), s)).filter(|(note, _)| line(note.start) == line(cursor));
        let first = on_line.next()?;
        let (_, (range, width)) = std::iter::once(first.clone()).chain(on_line).find(|(note, _)| note.contains(&cursor)).unwrap_or(first);
        Some((range.clone(), (width + by).max(crate::media::embed::MIN_WIDTH).round() as u32))
    }

    /// The embed `at` painted in its rectangle, with the handles it has. False when there is nothing to paint (a hidden slide).
    fn paint_art(&mut self, ui: &mut Ui, painter: &egui::Painter, at: &ArtAt, (d, resized): (&EmbedDraw, &mut Vec<(Range<usize>, u32)>)) -> bool {
        let ArtAt { art, size, rect, id, r, now_text, view } = *at;
        let EmbedDraw { base_size, max_w, vault, rel, .. } = *d;
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        match art {
            Art::Hidden => return false,
            Art::Tex(tex) => {
                painter.image(tex.id(), rect, uv, Color32::WHITE);
                let shown = crate::media::embed::Shown { rect, at: view.to_note_byte(r.start), aspect: size.y / size.x, min_w: crate::media::embed::MIN_WIDTH, max_w, buttons: rect };
                let did = self.embeds.controls(ui, id, self.media.opacity(), &shown);
                if let Some(w) = did.resized {
                    resized.push((r.clone(), w.round() as u32));
                }
                if did.natural {
                    resized.push((r.clone(), tex.size_vec2().x.round() as u32));
                }
                if did.fullscreen {
                    self.embeds.full = Some(crate::media::embed::Full::Image(tex.clone()));
                }
            }
            Art::Inline(tex) => {
                // in the room of the hidden link text, its bottom a little below the baseline like a letter (EDIT-191)
                let at = markdown::byte_to_char(now_text, r.start.min(now_text.len()));
                let Some((x, baseline)) = crate::math::paint::place_in_row(view.galley(), at, |height| height * 0.75) else { return false };
                // the hidden link text is a little wider than the picture's room: the picture is centred in the link's place
                let end = view.galley().pos_from_cursor(CCursor::new(markdown::byte_to_char(now_text, r.end.min(now_text.len())))).min.x;
                let x = x + ((end - x - size.x) / 2.0).max(0.0);
                let rect = crate::embed_size::inline_rect(view.pos() + Vec2::new(x, baseline), line_height_at(now_text, r.start, base_size), *size);
                match tex {
                    Some(tex) => {
                        painter.image(tex.id(), rect, uv, Color32::WHITE);
                    }
                    None => {
                        painter.rect_filled(rect, egui::CornerRadius::same(2), theme::palette().bg_hover);
                    }
                }
                return false;
            }
            Art::Scene(scene, at) => {
                let bg = if self.dark_canvas { Color32::from_rgb(18, 18, 18) } else { Color32::WHITE };
                painter.rect_filled(rect, 6.0, bg);
                let pics = crate::drawing::pictures::textures(ui.ctx(), scene, vault, at);
                crate::drawing::paint_thumbnail(painter, scene, rect.shrink(4.0), self.dark_canvas, &pics);
            }
            Art::Diagram(held) => crate::diagram_embed::paint(painter, ui.ctx(), rect, held),
            Art::Audio(abs) => {
                // the player is worked with the mouse alone: the keyboard stays with the text (MEDIA-004)
                crate::media::widget::paint(ui, rect, &self.media, abs, rel, id, crate::media::widget::Keyboard::Leaves);
                if crate::media::is_video(abs) {
                    let shown = crate::media::embed::Shown { rect, at: view.to_note_byte(r.start), aspect: size.y / size.x, min_w: crate::media::widget::VIDEO_MIN_WIDTH, max_w, buttons: crate::media::widget::video_art_rect(rect) };
                    let did = self.embeds.controls(ui, id.with("embed"), self.media.opacity(), &shown);
                    if let Some(w) = did.resized {
                        resized.push((r.clone(), w.round() as u32));
                    }
                    if did.natural {
                        let natural = self.media.view(ui.ctx(), abs).video_size.map_or(crate::media::widget::VIDEO_MAX_WIDTH, |(w, _)| crate::media::widget::video_natural_width(w));
                        resized.push((r.clone(), natural.round() as u32));
                    }
                    if did.fullscreen {
                        self.embeds.full = Some(crate::media::embed::Full::Video(abs.clone()));
                    }
                }
            }
            Art::Download(abs) => {
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| crate::media::widget::show_not_downloaded(ui, &self.media, abs));
            }
            Art::Notice(text) => {
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| crate::media::widget::show_notice(ui, text));
            }
            Art::Web(tex) => {
                painter.image(tex.id(), rect, uv, Color32::WHITE);
            }
            Art::WebClick(url, words) => {
                painter.rect_filled(rect, egui::CornerRadius::same(4), theme::palette().bg_hover);
                let resp = crate::clickable::ringed(ui, ui.interact(rect, id.with("web-click"), egui::Sense::click_and_drag()));
                painter.text(rect.center(), egui::Align2::CENTER_CENTER, words, egui::FontId::proportional(base_size * 0.9), theme::palette().link);
                if crate::clickable::pointer(resp.on_hover_text(url)).clicked() {
                    crate::web_images::allow(ui.ctx(), url);
                }
            }
            Art::Loading(name, sized) => {
                if *sized {
                    painter.rect_filled(rect, egui::CornerRadius::same(4), theme::palette().bg_hover);
                }
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| crate::media::widget::show_loading(ui, name));
            }
            Art::Code(code) => {
                painter.rect_filled(rect, egui::CornerRadius::same(4), theme::palette().bg_secondary);
                painter.rect_stroke(rect, egui::CornerRadius::same(4), Stroke::new(1.0, theme::palette().border), egui::StrokeKind::Inside);
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(8.0, 0.0))), |ui| crate::text_view::paint::code_block(ui, code, base_size * 0.9, id.with("code")));
            }
            Art::Pdf(tex, total) => {
                painter.image(tex.id(), rect, uv, Color32::WHITE);
                painter.rect_stroke(rect, 0.0, Stroke::new(1.0, theme::palette().border), egui::StrokeKind::Outside);
                let label = if *total > 1 { format!("PDF · page 1 of {total}") } else { "PDF".to_string() };
                let g = painter.layout_no_wrap(label, theme::mark_font(), Color32::WHITE);
                let tag = Rect::from_min_size(rect.min + Vec2::new(6.0, 6.0), g.size() + Vec2::new(10.0, 4.0));
                painter.rect_filled(tag, 4.0, Color32::from_black_alpha(170));
                painter.galley(tag.min + Vec2::new(5.0, 2.0), g, Color32::WHITE);
            }
        }
        true
    }

    /// Paint the tables over their hidden text (EDIT-024): grids with their buttons, and the menu of a formula in a cell.
    /// The tables of the note that are away from the cursor, laid out: they are drawn as grids (EDIT-024).
    pub(super) fn grid_tables(&mut self, ctx: &egui::Context, (text, vault, rel): (&str, &crate::vault::Vault, &Path), (raw, lines): (&Range<usize>, &Range<usize>), folds: &crate::fold::View) -> Vec<super::Shown> {
        let (base_size, width) = self.table_room;
        let mut tables = Vec::new();
        let found = self.win.summary(text).tables.clone();
        for (ordinal, b) in found.iter().enumerate() {
            if super::lines_overlap(&b.lines, raw) || folds.hides_any(&b.lines) || b.lines.start < lines.start || b.lines.end > lines.end {
                continue;
            }
            let src = text[self.bytes_of_lines(text, &b.lines)].to_string();
            let sizes = self.grid.sizes(ordinal, &b.meta.sizes);
            let laid = crate::table::layout(ctx, &b.table, sizes, base_size, width, &|l| vault.exists(&l.target, Some(rel)));
            let cells = b.meta.cells.unwrap_or(self.table_cell_edit);
            tables.push(super::Shown { height: laid.size().y + super::TABLE_GAP, src, laid, cells, block: b.clone(), ordinal });
        }
        tables
    }

    pub(super) fn paint_tables(&mut self, ui: &mut Ui, view: &View, tc: &TableCx, rel: &Path, right_click: Option<Pos2>) -> Option<Option<usize>> {
        let TableCx { preview, tables, table_keys, folds } = *tc;
        self.grid.begin_frame();
        // the right click on a grid: the end of the clicked cell's text in the note, or none in the box of a cell being edited
        let mut clicked = None;
        if let Some(raw) = preview.as_ref().filter(|_| !tables.is_empty()) {
            let painter = ui.painter().with_clip_rect(ui.clip_rect());
            let now_text = view.text().to_string();
            // (the raw lines are lines of the note)
            let raw = view.base().to_slice_line_range(raw);
            for g in table_rows(&now_text, &self.parse.tables(&now_text), table_keys, &raw, folds) {
                let c = view.galley().pos_from_cursor(CCursor::new(markdown::byte_to_char(&now_text, g.rows[0].0.start)));
                let origin = view.pos() + Vec2::new(c.min.x, c.min.y + 1.0);
                let t = &tables[g.key];
                let ordinal = t.ordinal;
                crate::table::paint(&painter, origin, &t.laid);
                // the cell being edited has its own text box: its formula is the one under the pointer in that text (EDIT-151)
                if let Some(p) = right_click {
                    if self.grid.edited_math_hit(ordinal, p).is_some() {
                        clicked = Some(None);
                    } else if let Some((row, col, _)) = t.laid.cell_at(origin, p) {
                        clicked = Some(crate::table::cell_end(&now_text, &t.block, row, col).map(|b| view.to_note_byte(b)));
                    }
                }
                let hit = right_click.and_then(|p| match self.grid.edited_math_hit(ordinal, p) {
                    Some(h) => h.map(|h| (p, h)),
                    None => crate::reader::table_math_hit(&t.laid, origin, p, &crate::table::byte_range(&now_text, &t.block.lines)).map(|h| (p, h)),
                });
                if let Some((p, hit)) = hit {
                    crate::formula_menu::open(ui.ctx(), p, rel, hit);
                }
                let shown = crate::table_grid::Shown { id: self.id, ordinal, origin, laid: &t.laid, table: &t.block.table, meta: &t.block.meta, cells: t.cells };
                self.grid.show(ui, &shown);
                self.table_buttons(ui, origin, &t.laid, ordinal, &t.block.meta, t.cells);
            }
        }
        self.grid.end_frame();
        clicked
    }

    /// Underline the `{{…}}` of a template note that is no placeholder in the warning colour, with the hover text that it stays as
    /// written (EDIT-298). Only the rows on the screen are read; a mark that wraps over two rows is not drawn.
    fn paint_unknown_placeholders(&self, ui: &mut Ui, view: &View, text: &str) {
        let Some(aid) = self.assist.template.aid() else { return };
        let marks = aid.unknown(text, view.visible_bytes(ui.clip_rect()));
        if marks.is_empty() {
            return;
        }
        let hint = aid.unknown_hint();
        for r in marks {
            let (Some(a), Some(b)) = (view.byte_rect(r.start), view.byte_rect(r.end)) else { continue };
            if (a.min.y - b.min.y).abs() > 1.0 || b.min.x <= a.min.x {
                continue;
            }
            let y = a.max.y - 1.0;
            ui.painter().line_segment([Pos2::new(a.min.x, y), Pos2::new(b.min.x, y)], Stroke::new(1.5, theme::palette().warn));
            let rect = Rect::from_min_max(a.min, Pos2::new(b.min.x, a.max.y));
            ui.interact(rect, self.id.with(("tpl-unknown", r.start)), egui::Sense::hover()).on_hover_text(hint.clone());
        }
    }

    /// The pulse of the line a jump landed on (EDIT-335): the whole rows of it, across the column, in the slot behind the text.
    fn pulse_line(&mut self, ui: &Ui, view: &View, (rel, text): (&std::path::Path, &str), column: egui::Rangef, slot: egui::layers::ShapeIdx) {
        let ends_of = |c: usize| {
            let byte = markdown::char_to_byte(text, c);
            let start = text[..byte].rfind('\n').map_or(0, |i| i + 1);
            let end = text[byte..].find('\n').map_or(text.len(), |i| byte + i);
            (c - text[start..byte].chars().count(), c + text[byte..end].chars().count())
        };
        let around = |(start, end): (usize, usize)| {
            let (first, last) = (view.char_rect(start)?, view.char_rect(end)?);
            Some(egui::Rect::from_x_y_ranges(column, first.min.y..=last.max.y))
        };
        self.landing.pulse(ui, (rel, text.len()), slot, ends_of, around);
    }

    /// One pass of the landing of a jump from elsewhere (EDIT-333) and of its pulse (EDIT-335), after the text was drawn;
    /// `text_box` is the response of the text box, `slot` the place behind the text for the pulse.
    fn land(&mut self, ui: &Ui, view: &View, note: (&std::path::Path, &str), text_box: &egui::Response, slot: Option<egui::layers::ShapeIdx>) {
        if let Some((c, _)) = self.landing.target() {
            let loading = crate::media::look::Looks::of(ui.ctx()).busy();
            self.landing.step(ui, note.0, view.char_rect(c), loading);
        }
        if let Some(slot) = slot {
            self.pulse_line(ui, view, note, text_box.rect.x_range(), slot);
        }
    }

    /// The one cursor, in the shape of the mode (EDIT-039, EDIT-040), blinking (EDIT-041), and the scroll to a place the
    /// editor was asked to jump to. `out` is the response of the text box and its selection in chars of the note, `text` the note.
    /// The marks of a template note's unknown placeholders are painted first, over the same text (EDIT-298).
    pub(super) fn paint_cursor(&mut self, ui: &mut Ui, view: &View, out: (&egui::Response, Option<CCursorRange>), (text, vim_line, rel): (&str, Option<usize>, &std::path::Path), base_size: f32, pulse_slot: Slot) {
        self.paint_unknown_placeholders(ui, view, text);
        let (resp, cursor_range) = out;
        // the one cursor, in the shape of the mode (EDIT-039, EDIT-040), blinking (EDIT-041)
        self.vim_cursor_rect = None;
        let normal = self.vim_enabled && self.vim.mode == crate::vim::Mode::Normal;
        // (a query block that keeps its result drawn has the cursor on its entries, not on its hidden lines)
        let in_block = vim_line.is_some_and(|l| self.query.is_active(text, l));
        let at = if normal { Some(self.vim.cursor) } else { cursor_range.map(|r| r.primary.index.0) }.filter(|_| !in_block);
        if let Some((c, here)) = at.filter(|_| resp.has_focus()).and_then(|c| view.char_rect(c).map(|here| (c, here))) {
            let next = view.char_rect(c + 1).unwrap_or(here);
            let w = if (next.min.y - here.min.y).abs() < 1.0 && next.min.x > here.min.x { next.min.x - here.min.x } else { base_size * 0.55 };
            let ch = Rect::from_min_size(here.min, Vec2::new(w, here.height()));
            let now = ui.input(|i| i.time);
            let moved = match self.cursor_seen {
                Some((seen, t)) if seen == (c, normal) && !resp.changed() => t,
                _ => now,
            };
            self.cursor_seen = Some(((c, normal), moved));
            let cur = ui.visuals().text_cursor.clone();
            let (shown, next_toggle) = crate::cursor_style::blink_phase(self.cursor_style.blink && cur.blink, (now - moved).min(crate::cursor_style::since_input(ui.ctx())), cur.on_duration, cur.off_duration);
            if shown {
                let shape = if normal { self.cursor_style.normal_shape } else { self.cursor_style.shape };
                shape.paint(ui.painter(), ch);
            }
            if let Some(t) = next_toggle {
                ui.ctx().request_repaint_after_secs(t as f32);
            }
            self.caret_rect = Some(ch);
            if normal {
                self.vim_cursor_rect = Some(ch);
            }
        } else {
            self.cursor_seen = None;
        }
        // a key that waited for the view to reach a far cursor was given to the box: the cursor is at the edge the view came to (EDIT-299)
        if let Some(edge) = self.held_edge.1.take() {
            // (the rectangle egui's TextEdit scrolls to for its cursor, text_cursor_state::cursor_rect, with the row height of its font)
            let row_height = ui.fonts_mut(|f| f.row_height(&egui::TextStyle::Body.resolve(ui.style())));
            if let Some(rect) = self.selection(ui.ctx()).and_then(|r| view.cursor_scroll_rect(r.primary.index.0, row_height)) {
                ui.scroll_to_rect_animation(rect, Some(edge), egui::style::ScrollAnimation::none());
            }
        }
        // a jump to a place outside the slice stays until the slice holds it (the view scrolled there, EDIT-251)
        if let Some(c) = self.pending_cursor.or(self.vim_scroll) {
            if let Some(screen) = view.char_rect(c) {
                // a jump that came from far away is made exact without the smooth scroll: the heights it moves through are settling
                let animation = if self.jump_tries > 0 { egui::style::ScrollAnimation::none() } else { ui.style().scroll_animation };
                let min = std::mem::take(&mut self.held.min_scroll);
                let keep = self.page_keep.take();
                (self.pending_cursor, self.vim_scroll, self.jump_tries) = (None, None, 0);
                // (a scroll to another place that is asked for now ends the landing of an earlier jump; the same place is asked for
                // again when a fold over it was opened)
                if self.landing.target().is_some_and(|(place, _)| place != c) {
                    self.landing.give_way();
                }
                let top = std::mem::take(&mut self.scroll_to_top);
                if self.landing.take_asked() {
                    // a jump from elsewhere: it is scrolled to until the heights above it are known (EDIT-333)
                    self.landing.start(rel, c, if top { egui::Align::TOP } else { egui::Align::Center });
                } else if top {
                    ui.scroll_to_rect_animation(screen, Some(egui::Align::TOP), animation);
                } else if min {
                    // a page key: the view moves by as much as the cursor did, so that it stays where it was on the screen (EDIT-294)
                    let want = keep.and_then(|from| view.char_rect(from)).map_or(screen, |old| super::page_keys::follow(ui.clip_rect(), old, screen));
                    ui.scroll_to_rect_animation(want, None, animation);
                } else {
                    ui.scroll_to_rect_animation(screen.expand(60.0), Some(egui::Align::Center), animation);
                }
            } else {
                self.jump_tries += 1;
                if self.jump_tries > 20 {
                    (self.pending_cursor, self.vim_scroll, self.jump_tries) = (None, None, 0);
                    self.held.min_scroll = false;
                    self.page_keep = None;
                }
            }
        }
        self.land(ui, view, (rel, text), resp, pulse_slot);
    }
}

/// The numbers of the lines in the gutter left of the text (EDIT-018): those of the rows near the screen.
pub(super) fn paint_line_numbers(ui: &Ui, view: &View, (resp, cursor_range): (&egui::Response, Option<CCursorRange>), (number_font, quote_room, front): (&egui::FontId, f32, usize)) {
    let (galley, pos, now_text) = (view.galley(), view.pos(), view.text());
    // the numbers are those of the lines of the note
    let cursor_line = cursor_range.filter(|_| resp.has_focus()).and_then(|r| view.to_slice_char(r.primary.index.0)).map(|c| {
        let b = markdown::char_to_byte(now_text, c);
        view.to_note_line(markdown::line_index::line_of(now_text, b))
    });
    let painter = ui.painter().with_clip_rect(ui.clip_rect());
    let clip = ui.clip_rect();
    // a number far off the screen is not laid out (EDIT-105)
    for (n, at) in gutter_numbers(galley, &(clip.min.y - 60.0 - pos.y..clip.max.y + 60.0 - pos.y)) {
        let line = view.to_note_line(n - 1);
        // (the front matter has no numbers, and the first line after it is 1, EDIT-334)
        let Some(n) = markdown::line_numbers::shown(front, line) else { continue };
        let colour = if Some(line) == cursor_line { theme::palette().muted } else { theme::palette().faint };
        let g = painter.layout_no_wrap(n.to_string(), number_font.clone(), colour);
        let ascent = g.rows.first().and_then(|r| r.row.glyphs.first()).map(|gl| gl.pos.y).unwrap_or(g.size().y * 0.8);
        let y = match at {
            NumberAt::Baseline(y) => y - ascent,
            NumberAt::Top(y) => y + 3.0,
        };
        let x = pos.x - quote_room - GUTTER_GAP - g.size().x;
        painter.galley(Pos2::new(x, pos.y + y), g, colour);
    }
}

/// The tint behind the front matter of the note `rel` and the number of its lines (XWIKI-139); none when the note has no front matter
/// or its push state has no tint (in sync, no mark, dimmed).
pub(super) fn front_tint(ui: &Ui, text: &str, rel: &Path) -> Option<(Color32, usize)> {
    let tint = crate::push_status::front::tint(ui.ctx(), rel)?;
    Some(markdown::front_matter_lines(text)).filter(|n| *n > 0).map(|n| (tint, n))
}

/// A place in the layer behind the text, taken now and painted later.
type Slot = Option<egui::layers::ShapeIdx>;

/// The places behind the text that are painted later: the tint of the front matter with its place (XWIKI-139), and the place of
/// the pulse of the line a jump landed on (EDIT-335) when one is `pulsing`.
pub(super) fn back_slots(ui: &Ui, text: &str, rel: &Path, pulsing: bool) -> ((Option<(Color32, usize)>, Slot), Slot) {
    let front = front_tint(ui, text, rel);
    let slot = |wanted: bool| wanted.then(|| ui.painter().add(egui::Shape::Noop));
    ((front, slot(front.is_some())), slot(pulsing))
}

/// Paint the tint into the place that `back_slots` made.
pub(super) fn paint_front(ui: &Ui, slot: Option<egui::layers::ShapeIdx>, tint: Option<(Color32, usize)>, view: &View, right: f32) {
    if let (Some(slot), Some(f)) = (slot, tint) {
        ui.painter().set(slot, egui::Shape::Vec(front_shapes(view, f, right)));
    }
}

/// The box behind the front matter, from its first row to its last, as wide as the text box: a folded front matter has one row (its
/// summary line or its card) and the box is that row (XWIKI-139). Nothing when the window of the note starts below the front matter.
pub(super) fn front_shapes(view: &View, (tint, lines): (Color32, usize), right: f32) -> Vec<egui::Shape> {
    let Some(first) = view.to_slice_line(0) else { return Vec::new() };
    let index = view.index();
    let last = view.to_slice_line(lines - 1).unwrap_or(index.lines.len() - 1);
    let row = |line: usize| {
        let r = view.galley().pos_from_cursor(CCursor::new(index.lines[line].0));
        Rect::from_min_max(view.pos() + r.min.to_vec2(), view.pos() + r.max.to_vec2())
    };
    let (top, bottom) = (row(first), row(last));
    let rect = Rect::from_min_max(Pos2::new(view.pos().x, top.min.y), Pos2::new(right, bottom.max.y));
    vec![egui::Shape::rect_filled(rect, 4.0, tint)]
}
