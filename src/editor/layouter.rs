//! The layout of the note for egui's text box (EDIT-105, EDIT-193): what the layouter reads, gathered in one place, and the
//! layouter itself, which gives the text box the galley of the text it is asked about.

use super::{callout_ui, chip_ui, cite, format, links_with_names, make_room_for_numbers, mermaid_ui, query_ui, remap_images, shifted_links, table_rows, EmbedFormula, Marked, MathMark, NumberMark};
use crate::fonts::EditorFonts;
use crate::markdown::{self, LinkSpan};
use crate::vault::Vault;
use eframe::egui::{self, Galley, Ui};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

/// What the layouter of the text box reads: the planned embeds, tables, queries and diagrams of the frame, the folds, the
/// links, the fonts; and what it leaves for the painters after the box: the marks of the laid-out text.
pub(super) struct NoteLayouter<'a> {
    pub image_keys: &'a [(String, f32)],
    pub fold: &'a crate::fold_ui::Frame,
    /// the raw lines of the preview
    pub preview: &'a Option<Range<usize>>,
    pub table_keys: &'a [(String, f32)],
    pub query_keys: &'a [(String, f32)],
    pub diagram_keys: &'a [(String, f32)],
    pub car_shown: &'a [Option<usize>],
    pub card_h: Option<f32>,
    pub embed_keys: &'a [(String, f32)],
    pub embed_tex: &'a [(String, bool)],
    pub thesis: &'a Arc<crate::thesis::View>,
    pub numbered_default: bool,
    pub book_numbers: Option<&'a std::collections::HashMap<usize, String>>,
    pub book_key: u64,
    pub links_key: u64,
    pub fonts: &'a EditorFonts,
    pub links: &'a [(LinkSpan, bool)],
    pub links_text: &'a str,
    /// the chips of the rendered lines of the slice, planned for `links_text` (FRG-217)
    pub chips: &'a chip_ui::Plan,
    pub vault: &'a Vault,
    pub rel: &'a Path,
    pub parse: &'a mut crate::editor_cache::Parse,
    pub layout_cache: &'a mut crate::editor_cache::LayoutCache,
    pub cite_cache: &'a mut cite::Cache,
    /// the citations and references, the formulas and the heading numbers of the text laid out last
    pub cite_marks: Arc<Vec<cite::CiteMark>>,
    pub number_marks: Arc<Vec<NumberMark>>,
    pub formula_marks: Arc<Vec<MathMark>>,
    /// the chips laid out in room of their own in the text laid out last (FRG-217): the painter draws them
    pub chip_marks: Arc<Vec<chip_ui::ChipMark>>,
    /// where the text box starts in the note: the raw lines of the preview are lines of the note
    pub base: super::Base,
    /// what the numbers of the headings of the slice need of the rest of the note
    pub number_part: crate::editor_cache::NumberPart,
}

impl NoteLayouter<'_> {
    /// The galley of the text `buf` the text box asks for, at `wrap_width`: the laid-out note of the cache when nothing it
    /// depends on changed.
    pub(super) fn lay_out(&mut self, ui: &Ui, buf: &dyn egui::TextBuffer, wrap_width: f32) -> Arc<Galley> {
        let (image_keys, fold, preview, table_keys, query_keys, diagram_keys, car_shown, card_h) = (self.image_keys, self.fold, self.preview, self.table_keys, self.query_keys, self.diagram_keys, self.car_shown, self.card_h);
        let (embed_keys, embed_tex, thesis, numbered_default, book_numbers, book_key, links_key) = (self.embed_keys, self.embed_tex, self.thesis, self.numbered_default, self.book_numbers, self.book_key, self.links_key);
        let (fonts, links, links_text, vault, rel) = (self.fonts, self.links, self.links_text, self.vault, self.rel);
        let (parse, layout_cache, cite_cache) = (&mut *self.parse, &mut *self.layout_cache, &mut *self.cite_cache);
        // the raw lines in the lines of the text box
        let preview = &preview.as_ref().map(|r| self.base.to_slice_line_range(r));
        let s = buf.as_str();
        let mut ranges: Vec<(Range<usize>, f32)> = remap_images(s, image_keys).into_iter().map(|(r, h, _)| (r, h)).collect();
        // the lines a fold hides (EDIT-071): rows of no height
        let folds = fold.at(s);
        if let Some(raw) = &preview {
            ranges.extend(table_rows(s, &parse.tables(s), table_keys, raw, &folds.view).into_iter().flat_map(|g| g.rows));
        }
        ranges.extend(query_ui::hidden(s, query_keys).into_iter().flat_map(|(_, rows)| rows));
        ranges.extend(mermaid_ui::hidden(s, diagram_keys).into_iter().flat_map(|(_, rows)| rows));
        ranges.extend(folds.view.byte_ranges(s).into_iter().map(|r| (r, 0.0)));
        // the first line of a folded callout's body keeps its row: the "…" is painted over it (EDIT-160)
        ranges.extend(folds.view.veiled_bytes(s).into_iter().map(|r| (r, -1.0)));
        // the slides of a carousel that are not shown (EDIT-144)
        ranges.extend(crate::carousel::hidden_lines(s, car_shown).into_iter().map(|r| (r, 0.0)));
        // a folded front matter: its first line hidden, the summary is painted over its row
        ranges.extend(folds.veiled(s, card_h));
        // the chips that have room of their own: not where a grid, a query, a diagram, a fold or a carousel covers the text (FRG-217)
        let chip_marks = chip_ranges(self.chips.at(links_text, s), &ranges);
        ranges.extend(chip_marks.iter().map(|m| (m.range.clone(), format::inline_mark(m.room, 0.0))));
        // what the layout depends on, the cursor only by the raw lines it makes (EDIT-105)
        let ctx = ui.ctx();
        let settled = crate::fonts::settled(ctx);
        let marks = cite_cache.get(s, thesis);
        let cite_ranges = cite::ranges(&marks);
        let embeds: Vec<EmbedFormula> =
            remap_images(s, embed_keys).into_iter().map(|(range, _, n)| EmbedFormula { block: !crate::reader::embed_is_in_a_line(s, &range), tex: embed_tex[n].0.clone(), display: embed_tex[n].1, range }).collect();
        let key = crate::editor_cache::LayoutKey {
            embeds,
            cites: crate::fold_ui::hash_of(&format!("{cite_ranges:?}")),
            text: s.to_string(),
            links: links_key,
            fonts: fonts.clone(),
            font_set: settled.unwrap_or(0),
            atlas: crate::fonts::atlas(ctx),
            pixels_per_point: ctx.pixels_per_point().to_bits(),
            wrap_width: wrap_width.to_bits(),
            numbered_default,
            book_numbers: book_key,
            scope: markdown::defined_footnotes_in_scope(),
            raw: preview.clone(),
            ranges,
            syntax_gen: if s.contains("```") || s.contains("~~~") { crate::syntax::generation() } else { 0 },
            palette_gen: crate::theme::generation(),
            number_part: self.number_part.clone(),
        };
        let laid = layout_cache.get(key, settled.is_some(), |key, formats, stitcher, numbers_memo| {
            // The cached links belong to the text from the start of the frame; if the text box
            // changed it this frame, find them again (cheap for normal notes).
            let fresh;
            let use_links: &[(LinkSpan, bool)] = if s == links_text {
                links
            } else {
                fresh = shifted_links(links_text, links, s).unwrap_or_else(|| links_with_names(s, vault, rel));
                &fresh
            };
            let (mut job, formulas) = formats.highlight_marked(s, use_links, Marked { cites: &cite_ranges, embeds: &key.embeds }, fonts, &key.ranges, preview.clone());
            numbers_memo.part = key.number_part.clone();
            let numbers = make_room_for_numbers(ui, &mut job, fonts, numbered_default, preview.as_ref(), book_numbers, (numbers_memo, key.font_set));
            callout_ui::make_room(ui, &mut job, fonts, preview.as_ref());
            job.wrap.max_width = wrap_width;
            // laid out block by block and stitched: a typed key lays out the one block it is in (EDIT-193)
            let galley = stitcher.layout(ctx, job, formats.blocks(), key.font_set);
            crate::editor_cache::Laid { galley, formulas: Arc::new(formulas), numbers: Arc::new(numbers) }
        });
        self.cite_marks = marks;
        self.chip_marks = Arc::new(chip_marks);
        self.formula_marks = laid.formulas;
        self.number_marks = laid.numbers;
        laid.galley
    }
}

/// The chips of `marks` that no other range of the layout covers (a chip does not share its text with a grid, a fold or a picture).
fn chip_ranges(marks: Vec<chip_ui::ChipMark>, ranges: &[(Range<usize>, f32)]) -> Vec<chip_ui::ChipMark> {
    marks.into_iter().filter(|m| !ranges.iter().any(|(r, _)| r.start < m.range.end && m.range.start < r.end)).collect()
}
