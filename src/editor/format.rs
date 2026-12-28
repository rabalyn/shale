//! The format of the editor's text block by block (EDIT-109, EDIT-195): the text is cut into blocks of whole
//! lines at blank lines where nothing is carried over (no open code fence, no front matter, no
//! formula over several lines), each block is formatted on its own, and the result is kept under
//! the block's text and everything else the block's format depends on. An edit of one block formats
//! that block again and puts the others together from what was kept; the result is the same as
//! that of formatting the whole text at once (a cache with one block does that).

use super::*;
use crate::block_cuts::{CutScan, Lookahead};
use crate::markdown::Footnotes;
use std::collections::{HashMap, HashSet};

/// A block is at least this many bytes (it ends at the first fit place after that): a note of
/// thousands of short paragraphs is a few hundred blocks, not thousands.
const MIN_BLOCK: usize = 2_000;

/// What the format needs of a link of the note (the link list of the layouter, in the block's bytes).
#[derive(Clone, PartialEq)]
struct LinkMark {
    range: Range<usize>,
    markdown_style: bool,
    embed: bool,
    /// the note it points to exists
    exists: bool,
    /// the colour of the person it points to (PPL-013); none for a missing link, an embed and a note that is no person
    colour: crate::people::colour::Colour,
}

impl LinkMark {
    /// The mark of a link in the block that starts at byte `start`; `people` is `None` when nobody has a colour.
    fn new((l, exists): &(LinkSpan, bool), start: usize, people: Option<&crate::people::colour::Snapshot>) -> LinkMark {
        let colour = people.filter(|_| *exists && !l.embed).map(|p| p.of_link(&l.target)).unwrap_or_default();
        LinkMark { range: l.range.start.saturating_sub(start)..l.range.end.saturating_sub(start), markdown_style: l.markdown_style, embed: l.embed, exists: *exists, colour }
    }
}

/// The height `images` gives (in place of a row height) a picture that stands inside its line
/// (EDIT-191): its link text is hidden and keeps its row, with `room` points of width for the
/// picture before the rest of it and a row `extra` points taller (at most 127). The value is
/// `-(3 + room in quarter points + extra * 65536)`: never a height of a row (at least 1) or of a
/// hidden text (0 and -1).
pub(crate) fn inline_mark(room: f32, extra: f32) -> f32 {
    -(3.0 + (room.max(1.0) * 4.0).round().min(65535.0) + extra.clamp(0.0, 127.0).round() * 65536.0)
}

/// The room in quarter points and the extra row height in points of a picture inside a line that
/// [`inline_mark`] made.
fn inline_room(h: f32) -> Option<(u16, u16)> {
    (h <= -3.0).then(|| {
        let n = (-h - 3.0) as u32;
        ((n & 0xFFFF) as u16, (n >> 16) as u16)
    })
}

/// A range of the layouter's `images` in the block's bytes (cut to the block): a picture, or the
/// rows of a table or fold. `valid` says the whole range, as given, lies in the text on char boundaries.
#[derive(Clone)]
struct ImageMark {
    range: Range<usize>,
    h: f32,
    valid: bool,
}

impl PartialEq for ImageMark {
    fn eq(&self, other: &Self) -> bool {
        self.range == other.range && self.h.to_bits() == other.h.to_bits() && self.valid == other.valid
    }
}

/// What the note marks besides its links (see [`FormatCache::highlight_marked`]).
#[derive(Clone, Copy, Default)]
pub(crate) struct Marked<'a> {
    /// the citations and references of the note (EDIT-126): the byte ranges in order of the text, each with whether it is fine (a link that resolves) or broken
    pub cites: &'a [(Range<usize>, bool)],
    /// the embeds of formula SVGs that the preview draws as math (EDIT-146), in order of the text
    pub embeds: &'a [EmbedFormula],
}

/// Everything the format of one block depends on besides the fonts.
#[derive(Clone, PartialEq)]
struct Input {
    text: String,
    links: Vec<LinkMark>,
    /// the citations and references of the block with whether each is fine: drawn as a link that resolves, or as a broken one (EDIT-126)
    cites: Vec<(Range<usize>, bool)>,
    /// the formula SVGs of the block (EDIT-146), cut to the block
    embeds: Vec<EmbedFormula>,
    images: Vec<ImageMark>,
    /// the raw lines of the preview in the block's lines (`None`: no preview), cut to the block
    raw: Option<Range<usize>>,
    /// the block has `[^`: footnote marks depend on the labels that are defined
    footnotes: bool,
    /// the labels defined in the note, for a block with `[^`
    defined: u64,
}

impl Input {
    /// Is `other` the same block but for its text, which is not copied into an input that is only looked up (EDIT-195)?
    fn same_but_text(&self, other: &Input) -> bool {
        self.links == other.links && self.cites == other.cites && self.embeds == other.embeds && self.images == other.images && self.raw == other.raw && self.footnotes == other.footnotes && self.defined == other.defined
    }

    /// The key of a block with this text: the text is hashed where it is, not copied.
    fn key(&self, text: &str) -> u64 {
        let mut h = DefaultHasher::new();
        crate::fold_ui::hash_of(text).hash(&mut h);
        // a callout's colour follows the vault's custom types (EDIT-162)
        crate::callout::custom::generation().hash(&mut h);
        for l in &self.links {
            (l.range.start, l.range.end, l.markdown_style, l.embed, l.exists, l.colour).hash(&mut h);
        }
        for (r, ok) in &self.cites {
            (r.start, r.end, ok).hash(&mut h);
        }
        for e in &self.embeds {
            (e.range.start, e.range.end, &e.tex, e.block).hash(&mut h);
        }
        for i in &self.images {
            (i.range.start, i.range.end, i.h.to_bits(), i.valid).hash(&mut h);
        }
        (self.raw.as_ref().map(|r| (r.start, r.end)), self.footnotes, self.defined).hash(&mut h);
        h.finish()
    }
}

/// The format of one block: its sections (in the block's bytes), the formats of its first and last
/// characters (to put sections of equal format together across the cut) and its formulas.
struct Out {
    sections: Vec<egui::text::LayoutSection>,
    first: Option<Fmt>,
    last: Option<Fmt>,
    marks: Vec<MathMark>,
    /// a code block in it is drawn plain until the worker has highlighted it (EDIT-121)
    pending: bool,
    /// which format this is: none other made in this process has the same, so what is laid out for it is found by it (EDIT-193)
    id: u64,
}

/// A code block as it was drawn with its colours.
struct Coloured {
    lang: String,
    body: String,
    spans: Arc<syntax::Spans>,
}

/// Coloured blocks kept for [`Coloured`].
const COLOURED_MAX: usize = 16;

struct Entry {
    input: Input,
    out: Arc<Out>,
}

/// Where a block starts: its byte and its line.
struct Cut {
    byte: usize,
    line: usize,
}

/// The formatted blocks of the last text (EDIT-109), found again by the block's text and what else
/// its format depends on.
pub(crate) struct FormatCache {
    fonts: Option<EditorFonts>,
    blocks: HashMap<u64, Entry>,
    /// `syntax::generation` when the blocks were last looked at (EDIT-121)
    syntax_gen: u64,
    /// `theme::generation` when the blocks were formatted: their formats hold the palette's colours (CFG-062)
    palette_gen: u64,
    /// the last coloured code blocks that were drawn, to show an edited one with the colours of its unchanged lines until the worker is done (EDIT-121)
    coloured: Vec<Coloured>,
    min_block: usize,
    /// the bytes where the blocks of the last text start, and the format each has (EDIT-193)
    starts: Vec<usize>,
    ids: Vec<u64>,
    /// how many blocks were formatted (not found in the cache), for the tests
    #[cfg(test)]
    pub formatted: usize,
}

impl Default for FormatCache {
    fn default() -> Self {
        FormatCache {
            fonts: None,
            blocks: HashMap::new(),
            syntax_gen: 0,
            palette_gen: 0,
            coloured: Vec::new(),
            min_block: MIN_BLOCK,
            starts: Vec::new(),
            ids: Vec::new(),
            #[cfg(test)]
            formatted: 0,
        }
    }
}

impl FormatCache {
    /// A cache whose blocks are at least `min` bytes (tests: small blocks on small notes, or one block).
    #[cfg(test)]
    pub fn with_min_block(min: usize) -> Self {
        FormatCache { min_block: min, ..Default::default() }
    }

    /// The bytes where the blocks of the text of the last [`Self::highlight_marked`] start and which format each has;
    /// its layout is made block by block (EDIT-193).
    pub fn blocks(&self) -> (&[usize], &[u64]) {
        (&self.starts, &self.ids)
    }

    /// [`highlight_with_math`], formatting only the blocks that are not in the cache.
    pub fn highlight(&mut self, text: &str, links: &[(LinkSpan, bool)], fonts: &EditorFonts, images: &[(Range<usize>, f32)], raw_lines: Option<Range<usize>>) -> (LayoutJob, Vec<MathMark>) {
        self.highlight_marked(text, links, Marked::default(), fonts, images, raw_lines)
    }

    /// [`Self::highlight`] with what the note marks besides its links (see [`Marked`]).
    pub fn highlight_marked(&mut self, text: &str, links: &[(LinkSpan, bool)], marked: Marked, fonts: &EditorFonts, images: &[(Range<usize>, f32)], raw_lines: Option<Range<usize>>) -> (LayoutJob, Vec<MathMark>) {
        if self.fonts.as_ref() != Some(fonts) {
            self.blocks.clear();
            self.fonts = Some(fonts.clone());
        }
        // the formats hold the colours of the palette: a theme switch formats every block again (CFG-062)
        let palette_gen = crate::theme::generation();
        if palette_gen != self.palette_gen {
            self.blocks.clear();
            self.palette_gen = palette_gen;
        }
        // a block that was drawn with plain code is formatted again once the worker has finished a block (EDIT-121)
        let syntax_gen = syntax::generation();
        if syntax_gen != self.syntax_gen {
            self.blocks.retain(|_, e| !e.out.pending);
            self.syntax_gen = syntax_gen;
        }
        let Marked { cites, embeds } = marked;
        let cuts = cuts(text, links, self.min_block);
        // the people of the open vault: asked once for the pass, and not at all when no person has a colour (PPL-013)
        let people = crate::people::colour::with_colours();
        self.starts = cuts.iter().map(|c| c.byte).collect();
        let end_of = |n: usize| cuts.get(n + 1).map_or(text.len(), |c| c.byte);
        // the labels the note defines: a block with a footnote mark is formatted for them
        let with_notes: Vec<bool> = (0..cuts.len()).map(|n| text[cuts[n].byte..end_of(n)].contains("[^") || text[cuts[n].byte..end_of(n)].contains("^[")).collect();
        let mut defined = HashSet::new();
        if with_notes.iter().any(|w| *w) {
            defined = markdown::defined_footnotes_in_scope();
            for (n, _) in with_notes.iter().enumerate().filter(|(_, w)| **w) {
                defined.extend(markdown::find_footnotes(&text[cuts[n].byte..end_of(n)]).defined());
            }
        }
        let defined_hash = defined.iter().fold(0u64, |acc, label| {
            let mut h = DefaultHasher::new();
            label.hash(&mut h);
            acc.wrapping_add(h.finish())
        });
        let total_lines = text.matches('\n').count() + 1;
        // the ranges that reach into a block, in the order they were given
        let mut link_order: Vec<usize> = (0..links.len()).collect();
        link_order.sort_by_key(|&i| links[i].0.range.start);
        let mut image_order: Vec<usize> = (0..images.len()).collect();
        image_order.sort_by_key(|&i| images[i].0.start);
        let (mut next_link, mut next_image, mut next_cite) = (0, 0, 0);
        let mut active: Vec<usize> = Vec::new();
        let valid = |r: &Range<usize>| r.end <= text.len() && text.is_char_boundary(r.start) && text.is_char_boundary(r.end);

        let mut coloured = std::mem::take(&mut self.coloured);
        let mut old = std::mem::take(&mut self.blocks);
        let mut blocks: HashMap<u64, Entry> = HashMap::with_capacity(cuts.len());
        let mut parts: Vec<(usize, usize, Arc<Out>)> = Vec::with_capacity(cuts.len());
        for (n, cut) in cuts.iter().enumerate() {
            let (a, b) = (cut.byte, end_of(n));
            let lines = cuts.get(n + 1).map_or(total_lines, |c| c.line) - cut.line;
            let mut mine = Vec::new();
            while next_link < link_order.len() && links[link_order[next_link]].0.range.start < b {
                mine.push(link_order[next_link]);
                next_link += 1;
            }
            mine.sort_unstable();
            let links_here = mine.into_iter().map(|i| LinkMark::new(&links[i], a, people.as_deref())).collect();
            let cites_here: Vec<(Range<usize>, bool)> = {
                let mut mine = Vec::new();
                while next_cite < cites.len() && cites[next_cite].0.start < b {
                    let (r, ok) = &cites[next_cite];
                    next_cite += 1;
                    if r.start >= a && valid(r) {
                        mine.push((r.start - a..r.end.min(b) - a, *ok));
                    }
                }
                mine
            };
            let embeds_here: Vec<EmbedFormula> = embeds[embeds.partition_point(|e| e.range.start < a)..]
                .iter()
                .take_while(|e| e.range.start < b)
                .filter(|e| e.range.end <= b && valid(&e.range))
                .map(|e| EmbedFormula { range: e.range.start - a..e.range.end - a, ..e.clone() })
                .collect();
            while next_image < image_order.len() && images[image_order[next_image]].0.start < b {
                active.push(image_order[next_image]);
                next_image += 1;
            }
            active.retain(|&i| images[i].0.end > a);
            let mut mine = active.clone();
            mine.sort_unstable();
            let images_here = mine
                .into_iter()
                .map(|i| {
                    let (r, h) = &images[i];
                    ImageMark { range: r.start.max(a) - a..r.end.min(b) - a, h: *h, valid: valid(r) }
                })
                .collect();
            let raw = raw_lines.as_ref().map(|r| {
                // cut to the block's lines; a range that touches none of them is the same range for every block
                let (s, e) = (r.start.saturating_sub(cut.line).min(lines), r.end.saturating_sub(cut.line).min(lines));
                if s == e && (s == 0 || s == lines) {
                    0..0
                } else {
                    s..e
                }
            });
            // the text of the block is copied into its input only when the block is formatted: a block found again is
            // looked up by its text where it lies (EDIT-195)
            let slice = &text[a..b];
            let mut input = Input { text: String::new(), links: links_here, cites: cites_here, embeds: embeds_here, images: images_here, raw, footnotes: with_notes[n], defined: if with_notes[n] { defined_hash } else { 0 } };
            let key = input.key(slice);
            let found = |e: &Entry| e.input.text == slice && e.input.same_but_text(&input);
            let out = if let Some(e) = blocks.get(&key).filter(|e| found(e)) {
                e.out.clone()
            } else if let Some(e) = old.remove(&key).filter(|e| found(e)) {
                let out = e.out.clone();
                blocks.insert(key, e);
                out
            } else {
                #[cfg(test)]
                {
                    self.formatted += 1;
                }
                input.text = slice.to_string();
                let out = Arc::new(format_chunk(&input.text, &input, &defined, fonts, &mut coloured));
                blocks.insert(key, Entry { input, out: out.clone() });
                out
            };
            parts.push((a, cut.line, out));
        }
        self.ids = parts.iter().map(|p| p.2.id).collect();
        self.blocks = blocks;
        self.coloured = coloured;
        join(text, &parts, fonts)
    }
}

/// The blocks of `text` by where they start: after a blank line, at least `min` bytes after the
/// block before, and nowhere that something is carried over (EDIT-109, the rule of `block_cuts`,
/// which the block table of the windowed editor reads too): in front matter, in a code fence, in a
/// formula, comment or alignment wrapper of several lines, before a line that would start front
/// matter, or in a link.
fn cuts(text: &str, links: &[(LinkSpan, bool)], min: usize) -> Vec<Cut> {
    let mut cuts = vec![Cut { byte: 0, line: 0 }];
    if text.len() < min.saturating_mul(2).max(1) {
        return cuts;
    }
    let mut inside: Vec<Range<usize>> = links.iter().map(|(l, _)| l.range.clone()).collect();
    inside.sort_by_key(|r| r.start);
    let mut scan = CutScan::new(min, text.len());
    let mut ahead = Lookahead::new(text);
    let (mut next, mut reach, mut offset) = (0, 0, 0);
    for (li, line) in text.split('\n').enumerate() {
        while next < inside.len() && inside[next].start < offset {
            reach = reach.max(inside[next].end);
            next += 1;
        }
        if scan.step(offset, line, reach > offset, &mut ahead) {
            cuts.push(Cut { byte: offset, line: li });
        }
        offset += line.len() + 1;
    }
    cuts
}

/// The job of the text from its blocks: their sections in the bytes of the text, sections of equal
/// format across a cut put together, as they are in a text formatted at once.
fn join(text: &str, parts: &[(usize, usize, Arc<Out>)], fonts: &EditorFonts) -> (LayoutJob, Vec<MathMark>) {
    let mut job = LayoutJob { text: text.to_string(), ..Default::default() };
    job.sections.reserve(parts.iter().map(|p| p.2.sections.len()).sum());
    let mut marks = Vec::new();
    let mut last: Option<Fmt> = None;
    for (at, line, out) in parts {
        let mut sections = out.sections.iter();
        // the section of the same format that goes on over the cut
        if let (Some(a), Some(b)) = (last, out.first) {
            if a == b && a.math == 0 && !a.math_rest {
                if let (Some(into), Some(first)) = (job.sections.last_mut(), sections.next()) {
                    into.byte_range.end = egui::text::ByteIndex(at + first.byte_range.end.0);
                }
            }
        }
        for s in sections {
            job.sections.push(egui::text::LayoutSection { leading_space: s.leading_space, byte_range: egui::text::ByteIndex(at + s.byte_range.start.0)..egui::text::ByteIndex(at + s.byte_range.end.0), format: s.format.clone() });
        }
        marks.extend(out.marks.iter().map(|m| MathMark { range: m.range.start + at..m.range.end + at, lines: m.lines.start + line..m.lines.end + line, ..m.clone() }));
        last = out.last;
    }
    if job.sections.is_empty() {
        job.sections.push(egui::text::LayoutSection { leading_space: 0.0, byte_range: egui::text::ByteIndex(0)..egui::text::ByteIndex(text.len()), format: to_format(Fmt::default(), fonts) });
    }
    (job, marks)
}

/// The part of a link that is drawn strongly: the label of `[label](target)`, the alias or the target of a wiki link without the
/// blanks around it (#1210).
fn shown_part(text: &str, l: &LinkMark) -> Range<usize> {
    if l.markdown_style {
        // [label](target): colour the label
        let start = l.range.start + if l.embed { 2 } else { 1 };
        let label_end = text[start..l.range.end].find("](").map(|p| start + p).unwrap_or(l.range.end);
        start..label_end
    } else {
        let inner_start = l.range.start + if l.embed { 3 } else { 2 };
        let inner_end = l.range.end - 2;
        let inner = &text[inner_start..inner_end];
        let (from, shown) = match inner.find('|') {
            Some(p) => (p + 1, &inner[p + 1..]),
            None => (0, inner),
        };
        // the blanks around the shown text are markup too (#1210): `[[x | Link A ]]` draws `Link A` and nothing else
        let lead = shown.len() - shown.trim_start().len();
        inner_start + from + lead..inner_start + from + lead + shown.trim().len()
    }
}

/// The lines of `text` (0 based) that are Shale's check line (OWN-003); one written in a code block is code.
pub(super) fn check_lines(text: &str) -> Vec<usize> {
    if !text.contains("<!-- shale: check") {
        return Vec::new();
    }
    let fenced = markdown::fenced_code_lines(text);
    let shaped = |(li, l): (usize, &str)| (!fenced.get(li).copied().unwrap_or(false) && crate::own::line::is_shaped(l.trim_end_matches('\r'))).then_some(li);
    text.split('\n').enumerate().filter_map(shaped).collect()
}

/// The preview: hide the markup of the lines that are not raw; the flag goes either way. Shale's check line is dimmed, and hidden as a whole where it is not raw: it
/// keeps one row, which the editor paints its label over (EDIT-466).
fn hide_markup(fmts: &mut [Fmt], text: &str, raw_lines: Option<&Range<usize>>) {
    let checks = check_lines(text);
    for (li, (off, line)) in markdown::lines_with_offsets(text).into_iter().enumerate() {
        let raw = raw_lines.is_none_or(|r| r.contains(&li));
        // the line break belongs to the line, so that it does not make the row taller
        let end = (off + line.len() + 1).min(text.len());
        let check = checks.contains(&li);
        set(fmts, off..end, |f| {
            f.hidden = (f.syn || check) && !raw;
            f.dim |= check;
            f.rendered = !raw;
            f.syn = false
        });
    }
}

/// The tasks and bullets of the lines the preview draws: the marker is hidden, with room for the painted box or dot (EDIT-016).
/// The tick boxes of an attendee list are quoted lines and have one too; a name that is not ticked is muted (EDIT-468).
fn hide_list_markers(fmts: &mut [Fmt], text: &str, raw: &Range<usize>) {
    let in_code = markdown::fenced_code_lines(text);
    let front = markdown::front_matter_lines(text);
    let presence = crate::callout::attendees::box_lines(text, &crate::callout::editor::find(text));
    for (li, (off, line)) in markdown::lines_with_offsets(text).into_iter().enumerate() {
        if raw.contains(&li) || li < front || in_code.get(li).copied().unwrap_or(false) {
            continue;
        }
        let here = presence.get(&li).copied().flatten();
        let cut = here.map_or(0, |_| crate::quote_levels::split_marks(line).1);
        if let Some(m) = crate::task_box::marker_range(&line[cut..]) {
            set(fmts, off + cut + m.start..off + cut + m.end, |f| {
                // (one format over the whole marker, so that it is one run: the room is before its second character)
                f.marker = true;
                f.painted = true;
                f.hidden = true;
                f.rendered = true
            });
            if here == Some(false) {
                set(fmts, off + cut + m.end..off + line.len(), |f| f.absent = true);
            }
        }
    }
}

/// The format of one block (EDIT-109): what [`highlight_with_math`] makes of a whole text, for the text of a block that starts where nothing is carried over.
fn format_chunk(text: &str, input: &Input, defined: &HashSet<String>, fonts: &EditorFonts, coloured: &mut Vec<Coloured>) -> Out {
    let raw_lines = input.raw.clone();
    let mut fmts = vec![Fmt::default(); text.len()];
    let fenced = markdown::fenced_code_lines(text);
    let mut pending = false;
    for block in syntax::fenced_blocks(text) {
        let body = &text[block.body.clone()];
        let shown = syntax::highlight_shown(&block.lang, body);
        pending |= shown.pending;
        let mut spans = shown.spans.clone();
        if shown.pending {
            // an edited block keeps the colours of the lines it did not change until the worker is done (EDIT-121)
            let best = coloured.iter().filter(|c| c.lang == block.lang).filter_map(|c| syntax::carry_over(&c.body, &c.spans, body)).max_by_key(|(_, lines)| *lines);
            spans = Arc::new(best.map(|(s, _)| s).unwrap_or_default());
        } else if !shown.spans.is_empty() && !coloured.iter().any(|c| c.lang == block.lang && c.body == body) {
            if coloured.len() >= COLOURED_MAX {
                coloured.remove(0);
            }
            coloured.push(Coloured { lang: block.lang.clone(), body: body.to_string(), spans: shown.spans.clone() });
        }
        for (r, kind) in spans.iter() {
            set(&mut fmts, block.body.start + r.start..block.body.start + r.end, |f| f.syn_kind = Some(*kind));
        }
    }
    let mut code_ranges: Vec<Range<usize>> = Vec::new();
    let notes = if input.footnotes { markdown::find_footnotes(text) } else { Footnotes::default() };
    let mut in_front = false;
    let wrappers = markdown::align_blocks(text);
    // the head lines of the callouts, with the type each is drawn as (EDIT-160)
    let heads: HashMap<usize, crate::callout::Kind> = crate::callout::editor::find(text).iter().map(|c| (c.lines.start, c.drawn_kind())).collect();
    for (li, (off, line)) in markdown::lines_with_offsets(text).into_iter().enumerate() {
        let lr = off..off + line.len();
        // YAML front matter at the top
        if li == 0 && line.trim() == "---" {
            in_front = true;
            set(&mut fmts, lr, |f| f.dim = true);
            continue;
        }
        if in_front {
            set(&mut fmts, lr.clone(), |f| {
                f.code = true;
                f.dim = true
            });
            if line.trim() == "---" {
                in_front = false;
            }
            continue;
        }
        if fenced.get(li).copied().unwrap_or(false) {
            set(&mut fmts, lr, |f| f.fence = true);
            continue;
        }
        if let Some(level) = markdown::heading_level(line) {
            set(&mut fmts, lr.clone(), |f| f.heading = level as u8);
            let gap = usize::from(line.as_bytes().get(level) == Some(&b' '));
            set(&mut fmts, off..off + level + gap, |f| {
                f.dim = true;
                f.syn = true
            });
        }
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if trimmed.starts_with('>') {
            set(&mut fmts, lr.clone(), |f| f.quote = true);
            // every quote mark is markup, `> > ` as well as `> ` (ZAM-020)
            let (_, marks_end) = crate::quote_levels::split_marks(line);
            set(&mut fmts, off + indent..off + marks_end, |f| {
                f.dim = true;
                f.syn = true
            });
        }
        // the head of a callout (EDIT-160): the quote marks and the marker are markup, the title is bold in the colour of the type
        if let Some(kind) = heads.get(&li) {
            if let Some((markup, title)) = crate::callout::editor::head_parts(line) {
                set(&mut fmts, off + markup.start..off + markup.end, |f| {
                    f.dim = true;
                    f.syn = true
                });
                let rgba = crate::callout::palette::tokens(&theme::palette(), *kind).title.to_srgba_unmultiplied();
                set(&mut fmts, off + title..lr.end, |f| {
                    f.quote = false;
                    f.bold = true;
                    f.fg = Some(rgba)
                });
            }
        }
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            set(&mut fmts, lr.clone(), |f| f.dim = true);
        }
        // a page-break marker is markup all through: the preview hides it for the dashed rule (EDIT-065)
        if markdown::page_break_line(line) {
            set(&mut fmts, lr.clone(), |f| {
                f.dim = true;
                f.syn = true
            });
        }
        // the lines of an alignment wrapper are markup (PDF-028): dimmed like a rule
        if markdown::is_align_edge(&wrappers, li) {
            set(&mut fmts, lr.clone(), |f| f.dim = true);
        }
        if let Some((check, done, _, _)) = markdown::parse_task_line(line) {
            set(&mut fmts, off + indent..off + check + 2, |f| f.marker = true);
            if done {
                set(&mut fmts, off + check + 2..lr.end, |f| f.strike = true);
            }
        } else if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ ") {
            set(&mut fmts, off + indent..off + indent + 1, |f| f.marker = true);
        } else {
            let digits = trimmed.bytes().take_while(|c| c.is_ascii_digit()).count();
            if digits > 0 && trimmed[digits..].starts_with(". ") {
                set(&mut fmts, off + indent..off + indent + digits + 1, |f| f.marker = true);
            }
        }
        // inline code
        let lb = line.as_bytes();
        let mut i = 0;
        let mut local_code = Vec::new();
        while i < lb.len() {
            if lb[i] == b'`' {
                if let Some(e) = line[i + 1..].find('`') {
                    let r = off + i..off + i + e + 2;
                    set(&mut fmts, r.clone(), |f| f.code = true);
                    set(&mut fmts, r.start..r.start + 1, |f| f.syn = true);
                    set(&mut fmts, r.end - 1..r.end, |f| f.syn = true);
                    let inner = off + i + 1;
                    for (sr, kind) in syntax::highlight_inline(&line[i + 1..i + 1 + e]) {
                        set(&mut fmts, inner + sr.start..inner + sr.end, |f| f.syn_kind = Some(kind));
                    }
                    local_code.push(r);
                    i += e + 2;
                    continue;
                }
            }
            i += 1;
        }
        inline_pairs(line, off, &mut fmts, &local_code);
        colour_pairs(line, off, &mut fmts);
        details_pairs(line, off, &mut fmts);
        footnote_pairs(line, off, &mut fmts, defined, notes.is_continuation(li));
        code_ranges.extend(local_code);
    }
    for l in &input.links {
        set(&mut fmts, l.range.clone(), |f| {
            f.dim = true;
            f.syn = true;
            f.italic = false;
        });
        let kind = if l.exists { 1 } else { 2 };
        // colour the shown part (target, or alias) strongly
        let shown = shown_part(text, l);
        set(&mut fmts, l.range.clone(), |f| (f.link, f.person) = (kind, l.colour));
        set(&mut fmts, shown, |f| {
            f.dim = false;
            f.syn = false
        });
    }
    // a citation, a reference or a duplicate label: coloured as a link that resolves or one that does not (EDIT-126)
    for (r, ok) in &input.cites {
        set(&mut fmts, r.clone(), |f| f.link = if *ok { 1 } else { 2 });
    }
    for w in crate::link_preview::links_in(text) {
        if code_ranges.iter().any(|c| c.contains(&w.range.start)) {
            continue;
        }
        set(&mut fmts, w.range.clone(), |f| {
            f.dim = true;
            f.syn = true;
            f.link = 3;
        });
        set(&mut fmts, w.label_range.clone(), |f| {
            f.dim = false;
            f.syn = false
        });
    }
    for (r, _) in markdown::find_tags(text) {
        if !code_ranges.iter().any(|c| c.contains(&r.start)) {
            set(&mut fmts, r, |f| f.tag = true);
        }
    }

    // the `^id` of a block is dimmed syntax (LINK-009)
    for b in markdown::blocks::find(text) {
        set(&mut fmts, b.range, |f| {
            f.dim = true;
            f.syn = true;
        });
    }
    // a comment is dimmed text, with nothing of a link, a tag or a mark in it (EDIT-156)
    for r in markdown::comments::find(text) {
        set(&mut fmts, r, |f| {
            f.dim = true;
            f.link = 0;
            f.tag = false;
            f.highlight = false;
        });
    }
    hide_markup(&mut fmts, text, raw_lines.as_ref());
    if let Some(rl) = raw_lines.as_ref() {
        hide_list_markers(&mut fmts, text, rl);
    }
    // the code blocks the preview draws as boxes (EDIT-080): the lines have no background of their own;
    // the fences are hidden, the closing one with its row, unless the cursor is in the block
    if let Some(rl) = raw_lines.as_ref() {
        let lines = markdown::lines_with_offsets(text);
        let plain: Vec<&str> = lines.iter().map(|(_, l)| *l).collect();
        for fence in syntax::fences(&plain) {
            let raw = fence.open < rl.end && rl.start < fence.end;
            for (n, &(off, line)) in lines.iter().enumerate().take(fence.end).skip(fence.open) {
                let end = (off + line.len() + 1).min(text.len());
                if n == fence.open && !raw {
                    set(&mut fmts, off..end, |f| {
                        f.boxed = true;
                        f.hidden = true;
                        f.rendered = true
                    });
                } else if n + 1 == fence.end && fence.closed && !raw {
                    set(&mut fmts, off..end, |f| {
                        f.boxed = true;
                        f.folded = true
                    });
                } else {
                    set(&mut fmts, off..end, |f| f.boxed = true);
                }
            }
        }
    }
    for ImageMark { range: r, h, valid } in &input.images {
        if *valid {
            if let Some((room, extra)) = inline_room(*h) {
                set(&mut fmts, r.clone(), |f| {
                    f.hidden = true;
                    f.rendered = raw_lines.is_some();
                    f.pic_room = room.max(1);
                    f.math_extra = extra * 4
                });
                // its first character is a section of its own: the room is before the next one
                if let Some(c) = text[r.clone()].chars().next() {
                    set(&mut fmts, r.start..r.start + c.len_utf8(), |f| f.pic_head = true);
                }
            } else if *h < 0.0 {
                // a negative height is text that is hidden and keeps its row: a summary is painted over it (EDIT-081)
                set(&mut fmts, r.clone(), |f| {
                    f.hidden = true;
                    f.rendered = true
                });
            // a height of 0 is text that a fold hides (EDIT-071)
            } else if *h == 0.0 {
                set(&mut fmts, r.clone(), |f| f.folded = true);
            } else {
                set(&mut fmts, r.clone(), |f| f.image_h = h.round().clamp(1.0, 30000.0) as u16);
            }
        }
    }
    // the formulas of the lines the preview draws: typeset, their TeX hidden with room for them in
    // the first row; one that cannot be typeset is shown as code (EDIT-047, EDIT-049)
    let plain: Vec<(Range<usize>, f32)> = input.images.iter().map(|i| (i.range.clone(), i.h)).collect();
    let marks = math_marks(text, fonts.rendered.size, &plain, raw_lines.as_ref(), &input.embeds);
    let line_starts = markdown::lines_with_offsets(text);
    for (n, m) in marks.iter().enumerate() {
        if let (Ok(f), false) = (&m.formula, m.block) {
            let extra = crate::math::paint::room_for(f, m.em).0;
            let (from, to) = (line_starts[m.lines.start].0, line_starts.get(m.lines.end).map_or(text.len(), |(o, _)| *o));
            set(&mut fmts, from..to, |x| x.math_extra = x.math_extra.max((extra * 4.0).ceil() as u16));
        }
        if m.formula.is_ok() {
            let first_end = if m.block { line_starts.get(m.lines.start + 1).map_or(text.len(), |(o, _)| *o) } else { m.range.end };
            set(&mut fmts, m.range.start..first_end.min(m.range.end.max(first_end)), |f| *f = Fmt { math: n as u32 + 1, ..Fmt::default() });
            if m.block {
                let rest_end = line_starts.get(m.lines.end).map_or(text.len(), |(o, _)| *o);
                set(&mut fmts, first_end..rest_end.max(first_end), |f| *f = Fmt { math_rest: true, ..Fmt::default() });
            }
        } else {
            set(&mut fmts, m.range.clone(), |f| *f = Fmt { code: true, rendered: true, heading: f.heading, quote: f.quote, ..Fmt::default() });
        }
    }
    let first = fmts.first().copied();
    let last = text.char_indices().next_back().and_then(|(i, _)| fmts.get(i).copied());
    let mut sections = Vec::new();
    let mut start = 0;
    let mut cur: Option<&Fmt> = None;
    // the room (in quarter points) that the next piece of the link text of a picture inside a line has (EDIT-191)
    let mut room_due = 0u16;
    // the formats are compared where a char starts, by reference: the table has a record for every byte of the note
    for i in (0..=text.len()).filter(|&i| i == text.len() || text.is_char_boundary(i)) {
        let f = fmts.get(i);
        if f != cur || i == text.len() {
            if let Some(&c) = cur {
                if i > start {
                    // the room that a head left goes to the section that comes next, whatever it is, and is not carried further (FRG-217)
                    let carried = f32::from(std::mem::take(&mut room_due)) / 4.0;
                    let (leading_space, format) = match marks.get((c.math as usize).wrapping_sub(1)).map(|m| (m, &m.formula)) {
                        Some((m, Ok(f))) if m.block => (carried, crate::math::paint::block_format(f, m.em)),
                        Some((m, Ok(f))) => {
                            // the first character is a section of its own; the room is before the rest
                            let at = start + crate::math::paint::room_starts(&text[start..i]);
                            sections.push(egui::text::LayoutSection { leading_space: carried, byte_range: egui::text::ByteIndex(start)..egui::text::ByteIndex(at), format: crate::math::paint::hidden_format(f, m.em) });
                            start = at;
                            (f.layout.width, crate::math::paint::hidden_format(f, m.em))
                        }
                        _ if c.pic_room > 0 => {
                            // the first character of a picture inside the line has no room; the next piece of its link text has it (EDIT-191)
                            if c.pic_head {
                                room_due = c.pic_room;
                            }
                            // as small as the hidden TeX of a formula, which no task box or bullet is painted in (`task_box::gaps`)
                            let mut format = to_format(c, fonts);
                            format.font_id.size = crate::math::paint::HIDDEN_SIZE;
                            // a picture taller than the line makes its row taller
                            format.line_height = format.line_height.map(|h| h + c.math_extra as f32 / 4.0);
                            (carried, format)
                        }
                        _ if c.painted => {
                            // the first character is a section of its own: the room is before the rest, as a section that begins a row loses it
                            let at = start + text[start..].chars().next().map_or(0, char::len_utf8);
                            let format = to_format(c, fonts);
                            sections.push(egui::text::LayoutSection { leading_space: carried, byte_range: egui::text::ByteIndex(start)..egui::text::ByteIndex(at), format: format.clone() });
                            start = at;
                            (crate::task_box::room(fonts.rendered.size), format)
                        }
                        _ if c.math_rest => (carried, TextFormat { font_id: FontId::proportional(crate::math::paint::HIDDEN_SIZE), color: Color32::TRANSPARENT, line_height: Some(1.0), ..Default::default() }),
                        _ => (carried, to_format(c, fonts)),
                    };
                    sections.push(egui::text::LayoutSection { leading_space, byte_range: egui::text::ByteIndex(start)..egui::text::ByteIndex(i), format });
                }
            }
            start = i;
            cur = f;
        }
    }
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    Out { sections, first, last, marks, pending, id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// A note with what the blocks must carry over a cut: front matter, fences with blank lines in them, formulas
    /// over several lines, footnotes, links, quotes, lists, a rule, a table, tags and web links.
    const NOTE: &str = "---\ntitle: One\ntags: [a, b]\n---\n\n# Heading one\n\nA paragraph with **bold**, *italic*, `code` and a [[Link]] to [[Missing|alias]] and a #tag.\n\n- an item\n- [ ] a task\n    - a child\n\n> a quote\n> goes on\n\n```rust\nfn main() {\n\n    let x = 1;\n}\n```\n\nText with a footnote[^1] and a web link https://example.com/a and [label](https://example.org).\n\n[^1]: The note,\n    goes on here.\n\n$$\na^2 + b^2\n\n= c^2\n$$\n\nInline $x^2$ math and a ==mark== and ~~strike~~.\n\n---\n\n```math\n\\int_0^1 x\\,dx\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n## Heading two\n\nlast paragraph with \u{e9}\u{fc} and a <mark style=\"background: #ff0\">colour</mark>.\n\n```js\nlet unclosed = 1;\n\nstill code\n";

    fn fonts() -> EditorFonts {
        EditorFonts::uniform(15.0)
    }

    /// What every call of the tests gives besides the text: the links of the text (those that start at an even byte
    /// exist), a picture, a hidden range, a folded range, a hidden-but-kept range and one beyond the text.
    fn inputs(text: &str) -> (Vec<(LinkSpan, bool)>, Images) {
        let links = markdown::find_links(text).into_iter().map(|l| (l.range.start % 2 == 0, l)).map(|(e, l)| (l, e)).collect();
        let n = text.len();
        let at = |p: usize| (0..=n).find(|i| *i >= p && text.is_char_boundary(*i)).unwrap_or(n);
        let images = vec![(at(n / 5)..at(n / 5 + 9), 40.0), (at(n / 3)..at(n / 3 + 300), 0.0), (at(n / 2)..at(n / 2 + 30), -1.0), (at(n * 3 / 4)..at(n * 3 / 4 + 5), 17.5), (n + 5..n + 9, 0.0)];
        (links, images)
    }

    type Images = Vec<(Range<usize>, f32)>;
    type Marks = Vec<(Range<usize>, bool, Range<usize>, u32, Color32, Option<String>)>;

    /// The formulas of a job, for a comparison (a typeset formula has a number of its own, so it is its outcome).
    fn marks_of(marks: &[MathMark]) -> Marks {
        marks.iter().map(|m| (m.range.clone(), m.block, m.lines.clone(), m.em.to_bits(), m.color, m.formula.as_ref().err().cloned())).collect()
    }

    /// `text` formatted by `cache` and as a whole text (one block), which must be the same.
    fn check(cache: &mut FormatCache, text: &str, raw: Option<Range<usize>>) {
        // long code blocks are coloured by the worker (EDIT-121): fill the cache first, so no block is plain or half carried over
        for b in syntax::fenced_blocks(text) {
            syntax::highlight(&b.lang, &text[b.body.clone()]);
        }
        let (links, images) = inputs(text);
        let (job, marks) = cache.highlight(text, &links, &fonts(), &images, raw.clone());
        let (whole, whole_marks) = FormatCache::with_min_block(usize::MAX).highlight(text, &links, &fonts(), &images, raw.clone());
        assert_eq!(job.text, whole.text);
        assert_eq!(job.sections.len(), whole.sections.len(), "{raw:?} {text:?}");
        for (a, b) in job.sections.iter().zip(&whole.sections) {
            assert_eq!(a, b, "{raw:?} {text:?}");
        }
        assert_eq!(marks_of(&marks), marks_of(&whole_marks), "{raw:?} {text:?}");
    }

    /// The notes of the tests: [`NOTE`] and what an edit of it makes, each by what it changes.
    fn variants() -> Vec<String> {
        let mut out = vec![NOTE.to_string(), String::new(), "x".to_string(), "\n\n\n".to_string(), NOTE.replace('\n', "\r\n"), format!("{NOTE}\n\n"), NOTE.repeat(3)];
        // a character typed or deleted in a paragraph, a heading, a code block, a formula, bold text and a link
        for (from, to) in [("paragraph with", "paragraph W with"), ("# Heading one", "# Heading on"), ("let x = 1", "let x = 12"), ("a^2", "a^3"), ("bold", "bol"), ("[[Link]]", "[[Lin]]")] {
            out.push(NOTE.replacen(from, to, 1));
        }
        // a blank line taken away or put in: two blocks become one, one becomes two
        out.push(NOTE.replacen("one\n\n", "one\n", 1));
        out.push(NOTE.replacen("- an item\n", "- an item\n\n", 1));
        out.push(NOTE.replacen("# Heading one\n\n", "# Heading one\n", 1));
        // a fence opened or closed above: the fence state of every later block changes
        out.push(NOTE.replacen("# Heading one\n", "# Heading one\n```\n", 1));
        out.push(NOTE.replacen("fn main() {\n", "fn main() {\n```\n", 1));
        out.push(NOTE.replacen("```rust\n", "", 1));
        out.push(NOTE.replacen("}\n```\n", "}\n", 1));
        out.push(NOTE.replacen("\n```js\n", "\n~~~js\n", 1));
        // formulas: an opening `$$` lost, one added, a closing one lost
        out.push(NOTE.replacen("$$\na^2", "a^2", 1));
        out.push(NOTE.replacen("= c^2\n$$", "= c^2", 1));
        out.push(NOTE.replacen("# Heading one\n", "# Heading one\n$$\n", 1));
        // front matter closed, opened, with a fence in it, or a rule that looks like it
        out.push(NOTE.replacen("tags: [a, b]\n---\n", "tags: [a, b]\n", 1));
        out.push(NOTE.replacen("tags: [a, b]\n", "tags: [a, b]\n```\n", 1));
        out.push(NOTE.replacen("---\ntitle", "title", 1));
        out.push(format!("intro\n\n{NOTE}"));
        // an alignment wrapper over several blocks of a note, one with its closing line lost, one in a fence
        out.push(NOTE.replacen("# Heading one\n", "<div align=\"center\">\n\n# Heading one\n", 1) + "\n</div>\n");
        out.push(NOTE.replacen("# Heading one\n", "<div align=\"right\">\n\n# Heading one\n", 1));
        out.push(NOTE.replacen("# Heading one\n", "```\n<div align=\"center\">\n</div>\n```\n# Heading one\n", 1));
        // footnotes: the definition changed or lost, a reference in another block
        out.push(NOTE.replacen("[^1]: The note,", "[^2]: The note,", 1));
        out.push(NOTE.replacen("Heading one\n\nA paragraph", "Heading one\n\nA paragraph[^1]", 1));
        out.push(NOTE.replacen("[^1]: The note,\n    goes on here.\n", "", 1));
        // a tab, an indented fence, a text without its last newline
        out.push(NOTE.replacen("- an item", "\t- an item", 1));
        out.push(NOTE.replacen("```rust", "  ```rust", 1));
        out.push(NOTE.trim_end().to_string());
        out
    }

    // spec: EDIT-109
    #[test]
    fn edit_109_the_blocks_put_together_are_the_format_of_the_whole_text() {
        let raws = [None, Some(0..0), Some(0..1), Some(7..8), Some(12..14), Some(20..60), Some(3..3), Some(200..201)];
        // blocks of every size, from one line to the whole note; the cache is kept through all the texts
        for min in [0, 1, 40, 150, 600, usize::MAX] {
            let mut cache = FormatCache::with_min_block(min);
            for text in variants() {
                for raw in &raws {
                    check(&mut cache, &text, raw.clone());
                }
            }
            // and the other way round, through the same cache
            for text in variants().into_iter().rev() {
                check(&mut cache, &text, raws[3].clone());
            }
        }
    }

    // spec: EDIT-156, EDIT-230
    #[test]
    fn edit_156_a_comment_over_a_blank_line_is_never_cut_and_is_dimmed_as_one() {
        let text = "one\n\n%%\nfirst\n\nsecond\n\nthird\n%%\n\nlast\n";
        let inside = text.find("%%").unwrap()..text.rfind("%%").unwrap();
        for c in cuts(text, &[], 0) {
            assert!(!(inside.start < c.byte && c.byte <= inside.end), "a cut at {} is in the comment", c.byte);
        }
        let (job, _) = highlight_with_math(text, &[], &fonts(), &[], None);
        let faint = theme::palette().faint;
        for word in ["first", "second", "third"] {
            let at = text.find(word).unwrap();
            let s = job.sections.iter().find(|s| s.byte_range.start.0 <= at && at < s.byte_range.end.0).unwrap();
            assert_eq!(s.format.color, faint, "{word}");
        }
    }

    // spec: EDIT-109, EDIT-230
    #[test]
    fn edit_109_a_cut_is_never_made_where_something_is_carried_over() {
        // every cut of every text is at the start of a line after a blank one, outside fences, front matter, formulas and links
        for text in variants() {
            let (links, _) = inputs(&text);
            let found = cuts(&text, &links, 0);
            let fenced = markdown::fenced_code_lines(&text);
            let lines = markdown::lines_with_offsets(&text);
            let math = markdown::find_math(&text);
            let front = markdown::front_matter_lines(&text);
            for c in found.iter().skip(1) {
                assert_eq!(lines[c.line].0, c.byte);
                assert!(lines[c.line - 1].1.trim().is_empty() && !fenced[c.line - 1] && c.line >= front, "{:?}", &text[..c.byte]);
                assert!(!math.iter().any(|m| m.lines.start < c.line && c.line < m.lines.end), "a cut in a formula");
                assert!(!links.iter().any(|(l, _)| l.range.start < c.byte && c.byte < l.range.end), "a cut in a link");
                assert_ne!(lines[c.line].1.trim(), "---");
            }
        }
        // and the note really is cut into blocks when they are small
        assert!(cuts(NOTE, &[], 0).len() > 8);
    }

    // spec: PDF-028, EDIT-109, EDIT-110
    #[test]
    fn a_wrapper_longer_than_a_block_is_kept_whole_and_both_its_lines_are_dimmed() {
        let text = format!("intro\n\n<div align=\"center\">\n\n{}</div>\n\nafter\n", "paragraph in the wrapper\n\n".repeat(10));
        let (links, _) = inputs(&text);
        let lines = markdown::lines_with_offsets(&text);
        let close = lines.iter().position(|l| l.1 == "</div>").unwrap();
        // with blocks of one line, no cut falls between the two lines of the wrapper; the ones around are cut
        let found = cuts(&text, &links, 0);
        assert!(found.iter().all(|c| !(2 < c.line && c.line <= close)), "a cut inside the wrapper");
        assert!(found.len() > 1);
        // and a cache of the smallest blocks formats like the whole text: both lines dimmed, the text between not
        let mut cache = FormatCache::with_min_block(0);
        let (job, _) = cache.highlight(&text, &links, &fonts(), &[], Some(0..0));
        let dim = |at: usize| job.sections.iter().find(|s| s.byte_range.start.0 <= at && at < s.byte_range.end.0).unwrap().format.color;
        assert_eq!(dim(lines[2].0), crate::theme::palette().faint, "the opening line");
        assert_eq!(dim(lines[close].0), crate::theme::palette().faint, "the closing line");
        assert_ne!(dim(lines[4].0), crate::theme::palette().faint);
        check(&mut cache, &text, Some(0..0));
    }

    /// The height of a job laid out in a window.
    fn height_of(job: &LayoutJob) -> (f32, usize) {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(900.0, 700.0))), ..Default::default() };
        let mut out = (0.0, 0);
        let mut done = ctx.run_ui(raw, |ui| {
            let g = ui.painter().layout_job(job.clone());
            out = (g.size().y, g.rows.len());
        });
        done.textures_delta.clear();
        out
    }

    // spec: EDIT-121
    #[test]
    fn edit_121_a_long_code_block_is_plain_at_first_and_coloured_when_the_worker_is_done_with_the_same_height() {
        let code: String = (0..syntax::ASYNC_LINES + 10).map(|i| format!("const fmt119_{i}: number = {i};\n")).collect();
        let text = format!("intro\n\n```ts\n{code}```\n\nafter\n");
        let keyword = crate::theme::palette().syntax(syntax::Kind::Keyword);
        let coloured = |job: &LayoutJob| job.sections.iter().any(|s| s.format.color == keyword);
        let mut cache = FormatCache::default();
        let (plain, _) = cache.highlight(&text, &[], &fonts(), &[], Some(0..0));
        assert!(!coloured(&plain), "plain monospace at first");
        let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let done = loop {
            let (job, _) = cache.highlight(&text, &[], &fonts(), &[], Some(0..0));
            if coloured(&job) || std::time::Instant::now() > end {
                break job;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!(coloured(&done), "coloured after the worker: the cache of the block was invalidated");
        assert_eq!(done.text, plain.text);
        assert_eq!(height_of(&done), height_of(&plain), "colour does not change the layout");
        // once coloured it is kept: nothing is formatted again
        let before = cache.formatted;
        cache.highlight(&text, &[], &fonts(), &[], Some(0..0));
        assert_eq!(cache.formatted, before);
        // a short block is coloured at once
        let short = "```ts\nconst a = 1;\n```\n";
        let (job, _) = FormatCache::default().highlight(short, &[], &fonts(), &[], Some(0..0));
        assert!(coloured(&job));
    }

    // spec: EDIT-121
    #[test]
    fn edit_121_an_edit_in_a_long_coloured_block_keeps_the_colours_of_the_other_lines_until_the_worker_is_done() {
        let code: String = (0..200).map(|i| format!("const typed121_{i}: number = {i};\n")).collect();
        let doc = |code: &str| format!("```ts\n{code}```\n");
        let keyword = crate::theme::palette().syntax(syntax::Kind::Keyword);
        let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let mut cache = FormatCache::default();
        let settled = |cache: &mut FormatCache, text: &str| loop {
            let (job, _) = cache.highlight(text, &[], &fonts(), &[], Some(0..0));
            let all = text.matches("const ").count();
            let coloured = job.sections.iter().filter(|s| s.format.color == keyword).count();
            if coloured >= all || std::time::Instant::now() > end {
                return job;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        let before = settled(&mut cache, &doc(&code));
        // one line is edited
        let edited = code.replacen("typed121_100: number = 100", "typed121_100: number = 1000", 1);
        assert_ne!(edited, code);
        let (now, _) = cache.highlight(&doc(&edited), &[], &fonts(), &[], Some(0..0));
        let keywords_at = |job: &LayoutJob| -> Vec<usize> { job.sections.iter().filter(|s| s.format.color == keyword).map(|s| job.text[..s.byte_range.start.0].matches('\n').count()).collect() };
        let shown = keywords_at(&now);
        assert!(!shown.contains(&101), "the changed line is plain");
        assert_eq!(shown.len(), 199, "every other line keeps its colour");
        assert_eq!(height_of(&now), height_of(&before), "the same height");
        // then the worker's result applies
        let done = settled(&mut cache, &doc(&edited));
        assert_eq!(keywords_at(&done).len(), 200);
        assert_eq!(done.text, now.text);
    }

    // spec: EDIT-109
    #[test]
    fn edit_109_an_edit_formats_the_block_it_is_in_and_a_cursor_move_the_blocks_it_leaves_and_enters() {
        let note: String = (0..300).map(|n| format!("Paragraph {n} with **bold** text and a [[link {n}]] in it.\n- an item\n\n")).collect();
        let mut cache = FormatCache::with_min_block(400);
        let all = |c: &mut FormatCache, t: &str, raw: Option<Range<usize>>| {
            let before = c.formatted;
            let links: Vec<_> = markdown::find_links(t).into_iter().map(|l| (l, true)).collect();
            c.highlight(t, &links, &fonts(), &[], raw);
            c.formatted - before
        };
        let first = all(&mut cache, &note, Some(10..11));
        assert!(first > 20, "{first} blocks");
        assert_eq!(all(&mut cache, &note, Some(10..11)), 0, "the same text and cursor formats nothing");
        // a typed character: the block it is in, and no more (the blocks after it still end where they did)
        let typed = note.replacen("Paragraph 150 with", "Paragraph 150x with", 1);
        let n = all(&mut cache, &typed, Some(10..11));
        assert!((1..=3).contains(&n), "{n} blocks for one typed character of {first}");
        // the cursor moves to another line: the block it was in and the one it enters
        let n = all(&mut cache, &typed, Some(500..501));
        assert!((1..=3).contains(&n), "{n} blocks for a cursor move of {first}");
        // and back
        assert_eq!(all(&mut cache, &typed, Some(10..11)), n);
    }

    // spec: EDIT-109
    #[test]
    fn edit_109_other_fonts_and_other_defined_footnotes_format_the_blocks_again() {
        let note: String = (0..40).map(|n| format!("Paragraph {n} with a note[^a] in it.\n\n")).collect();
        let mut cache = FormatCache::with_min_block(100);
        let run = |c: &mut FormatCache, t: &str, f: &EditorFonts| {
            let before = c.formatted;
            c.highlight(t, &[], f, &[], Some(0..0));
            c.formatted - before
        };
        let n = run(&mut cache, &note, &fonts());
        assert!(n > 5);
        assert_eq!(run(&mut cache, &note, &fonts()), 0);
        assert_eq!(run(&mut cache, &note, &EditorFonts::uniform(20.0)), n, "other fonts");
        // the labels the note defines are part of what a block with a mark depends on
        let defined = format!("{note}[^a]: here\n");
        for text in [&defined, &note] {
            let (job, _) = cache.highlight(text, &[], &EditorFonts::uniform(20.0), &[], Some(0..0));
            let (whole, _) = FormatCache::with_min_block(usize::MAX).highlight(text, &[], &EditorFonts::uniform(20.0), &[], Some(0..0));
            assert!(job.sections == whole.sections);
        }
    }

    /// The format of the first byte of `word` in `text` of the job.
    fn format_of(job: &LayoutJob, text: &str, word: &str) -> TextFormat {
        job.format_at_byte(egui::text::ByteIndex(text.find(word).unwrap_or_else(|| panic!("{word} in the text")))).clone()
    }

    /// The links of `text`, each existing but `[[Nobody]]`.
    fn existing_links(text: &str) -> Vec<(LinkSpan, bool)> {
        markdown::find_links(text).into_iter().map(|l| (l.target != "Nobody", l)).map(|(e, l)| (l, e)).collect()
    }

    // spec: PPL-013
    #[test]
    fn ppl_013_a_link_to_a_person_is_drawn_in_the_colour_of_the_person_by_name_alias_or_path() {
        use crate::people::colour::{testing, Mode};
        let (_v, _d) = testing::people_vault("editor-links", Mode::Auto);
        let text = "See [[Anna Berg]], [[Annie|the alias]], [[Adressbuch/Anna Berg|the path]], [[Bob Berg]], [[Notes/Other]], [[Nobody]] and ![[Anna Berg]].\n";
        let (links, p) = (existing_links(text), theme::palette());
        let mut cache = FormatCache::default();
        let (job, _) = cache.highlight(text, &links, &fonts(), &[], None);
        let blue = testing::blue().text(&p).unwrap();
        for word in ["Anna Berg]]", "the alias", "the path"] {
            let f = format_of(&job, text, word);
            assert_eq!((f.color, f.underline.color), (blue, blue.gamma_multiply(0.5)), "{word}");
        }
        // a person with no colour, a note that is no person and a link that is missing: as before
        let same = |word: &str, colour: Color32| {
            let f = format_of(&job, text, word);
            assert_eq!((f.color, f.underline.color), (colour, colour.gamma_multiply(0.5)), "{word}");
        };
        same("Bob Berg", p.link);
        same("Notes/Other", p.link);
        same("Nobody", p.link_missing);
        // the text of the note is the same: nothing is added to it
        assert_eq!(job.text, text);
    }

    // spec: PPL-013, PPL-011
    #[test]
    fn ppl_013_with_the_setting_off_no_link_is_coloured_and_a_change_of_the_colours_formats_the_blocks_again() {
        use crate::people::colour::{testing, Mode, State};
        let (v, _d) = testing::people_vault("editor-off", Mode::Auto);
        let text = "See [[Anna Berg]] here.\n";
        let (links, p) = (existing_links(text), theme::palette());
        let mut cache = FormatCache::default();
        let run = |c: &mut FormatCache| {
            let before = c.formatted;
            let (job, _) = c.highlight(text, &links, &fonts(), &[], None);
            (format_of(&job, text, "Anna Berg]]").color, c.formatted - before)
        };
        let blue = testing::blue().text(&p).unwrap();
        assert_eq!(run(&mut cache), (blue, 1));
        // the same colours: the block is found again
        assert_eq!(run(&mut cache), (blue, 0));
        // the setting is `off`: the colours are gone, the block is formatted again (and only it)
        State::new().refresh(Some(&v), Mode::Off, &testing::books());
        assert_eq!(run(&mut cache), (p.link, 1));
        assert_eq!(run(&mut cache), (p.link, 0));
    }

    /// The text a preview line shows: what is not hidden (transparent) in the laid-out job.
    fn shown_text(text: &str) -> String {
        let links: Vec<_> = markdown::find_links(text).into_iter().map(|l| (l, true)).collect();
        let (job, _) = FormatCache::default().highlight(text, &links, &fonts(), &[], Some(99..99));
        job.sections.iter().filter(|s| s.format.color != Color32::TRANSPARENT).map(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0]).collect()
    }

    // spec: EDIT-476, CAL-056
    #[test]
    fn edit_476_the_preview_shows_no_angle_brackets_and_an_event_link_looks_like_a_link() {
        assert_eq!(shown_text("a <https://a.org/x> b <ada@b.org> c"), "a https://a.org/x b ada@b.org c");
        assert_eq!(shown_text("`<https://a.org>`"), "<https://a.org>", "code keeps its brackets");
        assert_eq!(shown_text("**Join:** <https://a.org/x>"), "Join: https://a.org/x");
        let event = "go [Open in calendar](shale://event/u1) now";
        assert_eq!(shown_text(event), "go Open in calendar now");
        let link = theme::palette().link;
        for (text, word) in [("x <https://a.org> y", "https"), (event, "Open")] {
            let (job, _) = FormatCache::default().highlight(text, &[], &fonts(), &[], Some(99..99));
            let at = text.find(word).unwrap();
            assert!(job.sections.iter().any(|s| s.byte_range.start.0 <= at && at < s.byte_range.end.0 && s.format.color == link), "{text:?}");
        }
        // on the line of the cursor the text is as written
        let (job, _) = FormatCache::default().highlight("<https://a.org>", &[], &fonts(), &[], Some(0..1));
        assert!(job.sections.iter().all(|s| s.format.color != Color32::TRANSPARENT));
    }

    // spec: EDIT-016, LINK-001, #1210
    #[test]
    fn edit_016_a_wiki_link_with_blanks_around_its_bar_shows_only_the_trimmed_alias() {
        for spaced in ["a [[x | Link A]] b", "a [[x |Link A ]] b", "a [[ x |  Link A  ]] b", "a [[x#Head | Link A]] b", "a [[x\t|\tLink A]] b"] {
            assert_eq!(shown_text(spaced), "a Link A b", "{spaced:?}");
        }
        assert_eq!(shown_text("a [[x|Link A]] b"), "a Link A b");
        assert_eq!(shown_text("a [[ Target ]] b"), "a Target b", "no alias: the target without its blanks");
        assert_eq!(shown_text("a  [[x | Link A]]  b"), "a  Link A  b", "the text around the link stays as typed");
    }

    /// The x of the cursor before the last `probe` in `text` (or at its end when `probe` is empty), in the real layout of the preview line.
    fn x_of(text: &str, probe: &str) -> f32 {
        let links: Vec<_> = markdown::find_links(text).into_iter().map(|l| (l, true)).collect();
        let (mut job, _) = FormatCache::default().highlight(text, &links, &fonts(), &[], Some(99..99));
        job.wrap.max_width = 100_000.0;
        let at = if probe.is_empty() { text.len() } else { text.rfind(probe).unwrap() };
        let chars = text[..at].chars().count();
        let ctx = egui::Context::default();
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(900.0, 700.0))), ..Default::default() };
        let mut x = None;
        let mut out = ctx.run_ui(raw, |ui| {
            let galley = ui.ctx().fonts_mut(|f| f.layout_job(job.clone()));
            x = Some(galley.pos_from_cursor(egui::text::CCursor::new(chars)).min.x);
        });
        out.textures_delta.clear();
        x.unwrap()
    }

    // spec: EDIT-016, LINK-001, #1210
    #[test]
    fn edit_016_hidden_markup_takes_no_width_so_the_text_after_it_sits_where_it_does_without_the_markup() {
        // (marked line, the same line without the markup, where to look, whether the text after the markup is looked at too)
        let cases: [(&str, &str, &str, bool); 9] = [
            ("- [[261212_Sebastian Reisinger and more|Sebastian]] x", "- Sebastian x", "Sebastian", true),
            ("- [[a long target name of thirty chars]] x", "- a long target name of thirty chars x", "target", true),
            ("**bold** x", "bold x", "bold", false),
            ("*it* x", "it x", "it", false),
            ("~~s~~ x", "s x", "s", true),
            ("==mark== x", "mark x", "mark", true),
            ("`code` x", "code x", "code", false),
            ("[label](https://a.very.long/url/of/forty/characters) x", "label x", " x", true),
            ("## H x", "H x", "H", false),
        ];
        for (marked, plain, probe, tail) in cases {
            let room = 1.0;
            let (a, b) = (x_of(marked, probe), x_of(plain, probe));
            assert!((a - b).abs() <= room, "{marked:?}: the text is at x {a}, without the markup at {b}");
            if tail {
                let (a, b) = (x_of(marked, ""), x_of(plain, ""));
                assert!((a - b).abs() <= room, "{marked:?}: the line ends at x {a}, without the markup at {b}");
            }
        }
    }
    /// The sections of `text` in the preview (no raw line) with the room `marks` ask for, in blocks of at least `min` bytes.
    fn rooms(text: &str, marks: &[(Range<usize>, f32)], min: usize) -> Vec<(usize, f32)> {
        let (job, _) = FormatCache::with_min_block(min).highlight(text, &[], &fonts(), marks, Some(99..99));
        job.sections.iter().map(|s| (s.byte_range.start.0, s.leading_space)).collect()
    }

    // spec: FRG-217
    #[test]
    fn frg_217_the_room_a_head_leaves_goes_to_the_section_that_comes_next_whatever_it_is_and_no_further() {
        let room = inline_mark(20.0, 0.0);
        // a lone head before plain words: the words have the room
        assert_eq!(rooms("[x tail", &[(0..1, room)], usize::MAX), [(0, 0.0), (1, 20.0)]);
        // a lone head at the end of the text: nothing to give it to, nothing leaks
        assert_eq!(rooms("ab [", &[(3..4, room)], usize::MAX), [(0, 0.0), (3, 0.0)]);
        // a lone head before an inline formula: the first piece of the formula has the room, nothing after it
        let sections = rooms("[$x^2$] z", &[(0..1, room)], usize::MAX);
        assert!(sections.contains(&(1, 20.0)), "{sections:?}");
        assert!(sections.iter().filter(|(at, _)| *at >= 6).all(|(_, room)| *room == 0.0), "{sections:?}");
        // a lone head at the end of a block: the next block has none of it
        let sections = rooms("ab [\n\n# cd\nef\n", &[(3..4, room)], 5);
        assert!(sections.contains(&(4, 20.0)), "{sections:?}");
        assert!(sections.iter().filter(|(at, _)| *at >= 6).all(|(_, room)| *room == 0.0), "{sections:?}");
    }
}
