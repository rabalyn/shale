//! The markdown editor: a text box that colours markdown as you type, shows links in
//! blue (note exists) or red (note missing), follows links on click and suggests note
//! names after `[[`.

mod block_memo;
#[cfg(test)]
mod block_memo_tests;
mod callout_ui;
#[cfg(test)]
mod callout_ui_tests;
#[cfg(test)]
mod carousel_ui_tests;
mod chip_ui;
#[cfg(test)]
mod chip_ui_tests;
#[cfg(test)]
mod citation_ui_tests;
mod cite;
mod context_menu;
#[cfg(test)]
mod context_menu_tests;
mod embeds;
#[cfg(test)]
mod empty_list_ui_tests;
mod find_ui;
mod format;
#[cfg(test)]
mod front_ui_tests;
mod held_keys;
#[cfg(test)]
mod insert_assist_ui_tests;
mod layouter;
#[cfg(test)]
mod link_at_ui_tests;
#[cfg(test)]
mod link_prefix_ui_tests;
#[cfg(test)]
mod link_rows_ui_tests;
pub(crate) mod menu;
mod mermaid_ui;
mod page_keys;
#[cfg(test)]
mod page_keys_tests;
mod paint;
#[cfg(test)]
mod paperless_ui_tests;
mod query_ui;
mod quote_ui;
#[cfg(test)]
mod quote_ui_tests;
mod requests;
#[cfg(test)]
mod selection_tests;
#[cfg(test)]
mod stale_places_tests;
mod table_menu;
pub(crate) mod view;
#[cfg(test)]
mod view_tests;
#[cfg(test)]
mod virtual_selection_tests;
#[cfg(test)]
mod web_image_ui_tests;
mod window;
#[cfg(test)]
mod window_tests;

pub(crate) use format::{FormatCache, Marked};

use crate::colour_tags;
use crate::fonts::EditorFonts;
#[cfg(test)]
use crate::link_assist::link_query;
use crate::markdown::{self, LinkSpan};
use crate::syntax;
use crate::theme;
use crate::vault::Vault;
use eframe::egui::{self, text::LayoutJob, Color32, FontFamily, FontId, Galley, Key, Modifiers, Pos2, Rect, Shape, Stroke, TextFormat, Ui, Vec2};
use egui::text::{CCursor, CCursorRange};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use embeds::Embeds;
use layouter::NoteLayouter;
use paint::{paint_line_numbers, EmbedDraw, TableCx};
pub(crate) use view::{Base, BoxOut, Sel, View};
use window::Placed;

/// A template's text for the note and, with a merged front matter, its new front matter (TPL-012, TPL-080).
struct TemplateEdit {
    /// the note it was made for: it goes into no other (TPL-100)
    rel: std::path::PathBuf,
    /// the bytes of the note the text replaces (the selection it was started on)
    replace: Range<usize>,
    text: String,
    /// the byte of `text` where the cursor goes
    cursor: usize,
    /// how many bytes the note's front matter takes now, and the one that replaces it
    front: Option<(usize, String)>,
    /// the note as it was when the places above were taken
    seen: String,
}

/// Links to put into the text at the start of the next frame (EDIT-210).
struct LinkEdit {
    /// the note they are for
    rel: std::path::PathBuf,
    /// the char index, in the text of this frame, they go to, with that text; none: the cursor
    at: Option<(usize, String)>,
    links: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Hash)]
struct Fmt {
    heading: u8,
    bold: bool,
    italic: bool,
    code: bool,
    fence: bool,
    /// a line of a code block that the preview draws as a box (EDIT-080): no background of its own
    boxed: bool,
    /// 0 none, 1 existing link, 2 missing link, 3 web link
    link: u8,
    /// the colour of the person that a link of kind 1 names, none for any other text (PPL-013)
    person: crate::people::colour::Colour,
    dim: bool,
    tag: bool,
    strike: bool,
    /// the name of a person who is not ticked in an attendee list: muted (EDIT-469)
    absent: bool,
    quote: bool,
    marker: bool,
    /// the marker of a task or bullet the preview draws as a painted box or dot: hidden, with room for it (EDIT-016)
    painted: bool,
    highlight: bool,
    /// markup (`#`, `**`, `[[`, …) that the markdown preview hides; cleared again in the layout
    syn: bool,
    /// markup hidden by the markdown preview (EDIT-016)
    hidden: bool,
    /// > 0: this text is an image link shown as a picture; the row is this many points tall
    image_h: u16,
    /// the link text of a picture that stands inside its line (EDIT-191), when not 0: hidden, with
    /// room this wide for the picture, in quarter points
    pic_room: u16,
    /// the first character of that link text: it has no room, the piece after it has
    pic_head: bool,
    /// the text of a line that a fold hides: rows of no height (EDIT-071)
    folded: bool,
    /// the background of `<mark style="background: …">` text (EDIT-028)
    bg: Option<[u8; 4]>,
    /// inside a marker that Shale wrote for a group (EDIT-479): 1 its text, 2 its word and date
    own_mark: u8,
    /// the colour of `<span style="color: …">` text
    fg: Option<[u8; 4]>,
    /// the text of a line the preview draws rendered: it has the rendered font (CFG-032)
    rendered: bool,
    /// highlighted code: what this piece of a code block or code span is (EDIT-032)
    syn_kind: Option<crate::syntax::Kind>,
    /// text inside `<u>…</u>` (EDIT-051)
    under: bool,
    /// text inside `<sub>` (1) or `<sup>` (2): smaller and lowered or raised (EDIT-051)
    script: u8,
    /// footnotes (EDIT-050): 1 the label of a reference, 2 the label of a definition (both raised
    /// once the line is drawn rendered), 3 the text of a definition (a little smaller)
    fnote: u8,
    /// the TeX of a formula that the preview draws typeset: 1 + its number among the marks; the
    /// text is hidden and the section has room for the formula (EDIT-048)
    math: u32,
    /// the second and later lines of a display formula that takes several lines: one point tall
    math_rest: bool,
    /// the text of a line with a formula that reaches below it has line boxes this much taller, in
    /// quarter points (EDIT-048)
    math_extra: u16,
}

/// The height of a line of the text at byte `at` of `text`, in points: 1.5 text sizes of `base`, the size of the heading when
/// the line is one (EDIT-191: the small-icon limit and the room of an inline picture are those of this line).
pub(crate) fn line_height_at(text: &str, at: usize, base: f32) -> f32 {
    let start = text[..at.min(text.len())].rfind('\n').map_or(0, |p| p + 1);
    let level = markdown::heading_level(&text[start..]).map_or(1.0, |level| heading_scale(level as u8));
    base * level * 1.5
}

pub fn heading_scale(level: u8) -> f32 {
    match level {
        1 => 1.75,
        2 => 1.5,
        3 => 1.3,
        4 => 1.15,
        5 | 6 => 1.05,
        _ => 1.0,
    }
}

fn set(fmts: &mut [Fmt], r: Range<usize>, f: impl Fn(&mut Fmt)) {
    let end = r.end.min(fmts.len());
    for x in &mut fmts[r.start.min(end)..end] {
        f(x);
    }
}

/// Toggle-style inline markers inside one line (`**bold**`, `*it*`, `~~s~~`, `==h==`).
fn inline_pairs(line: &str, off: usize, fmts: &mut [Fmt], code: &[Range<usize>]) {
    let b = line.as_bytes();
    // a marker after a backslash is text (EDIT-171); the backslash is markup
    let escaped = |i: usize| i > 0 && b[i - 1] == b'\\' && !(i > 1 && b[i - 2] == b'\\');
    let in_code = |i: usize| code.iter().any(|r| r.contains(&(off + i))) || escaped(i);
    for (i, _) in line.bytes().enumerate().filter(|(i, c)| *c == b'\\' && b.get(i + 1).is_some_and(u8::is_ascii_punctuation) && !escaped(*i) && !code.iter().any(|r| r.contains(&(off + i)))) {
        set(fmts, off + i..off + i + 1, |f| {
            f.dim = true;
            f.syn = true
        });
    }
    for (marker, kind) in [("**", 0u8), ("__", 0), ("~~", 1), ("==", 2)] {
        let mut i = 0;
        while let Some(p) = line[i..].find(marker) {
            let s = i + p;
            if in_code(s) {
                i = s + 2;
                continue;
            }
            if let Some(q) = line[s + 2..].find(marker) {
                let e = s + 2 + q;
                if q > 0 && !in_code(e) {
                    set(fmts, off + s..off + s + 2, |f| {
                        f.dim = true;
                        f.syn = true
                    });
                    set(fmts, off + e..off + e + 2, |f| {
                        f.dim = true;
                        f.syn = true
                    });
                    set(fmts, off + s + 2..off + e, |f| match kind {
                        0 => f.bold = true,
                        1 => f.strike = true,
                        _ => f.highlight = true,
                    });
                    i = e + 2;
                    continue;
                }
            }
            break;
        }
    }
    // single * or _ italics (not part of ** and not list markers)
    for m in *b"*_" {
        let mut i = 0;
        while i < b.len() {
            let is_single = |j: usize| b[j] == m && !escaped(j) && (j == 0 || b[j - 1] != m) && (j + 1 >= b.len() || b[j + 1] != m);
            if is_single(i) && !in_code(i) && i + 1 < b.len() && b[i + 1] != b' ' {
                if m == b'_' && i > 0 && b[i - 1].is_ascii_alphanumeric() {
                    i += 1;
                    continue;
                }
                let mut j = i + 1;
                let mut found = None;
                while j < b.len() {
                    if is_single(j) && b[j - 1] != b' ' {
                        found = Some(j);
                        break;
                    }
                    j += 1;
                }
                if let Some(j) = found {
                    set(fmts, off + i..off + i + 1, |f| {
                        f.dim = true;
                        f.syn = true
                    });
                    set(fmts, off + j..off + j + 1, |f| {
                        f.dim = true;
                        f.syn = true
                    });
                    set(fmts, off + i + 1..off + j, |f| f.italic = true);
                    i = j + 1;
                    continue;
                }
            }
            i += 1;
        }
    }
}

/// The tags of coloured highlights and font colours (EDIT-028): the tags are dimmed markup, the text
/// between them gets the colour. Outer runs come first so that inner ones win.
fn colour_pairs(line: &str, off: usize, fmts: &mut [Fmt]) {
    let mut runs = colour_tags::find(line);
    runs.sort_by_key(|r| std::cmp::Reverse(r.inner().len()));
    for r in runs {
        for t in [r.open.clone(), r.close.clone()] {
            set(fmts, off + t.start..off + t.end, |f| {
                f.dim = true;
                f.syn = true
            });
        }
        let inner = off + r.inner().start..off + r.inner().end;
        match r.kind {
            colour_tags::Kind::Mark => {
                let stamp = crate::people::groups::markers::own_stamp(&line[r.inner()], r.rgba, &crate::people::groups::markers::Words::current());
                let end = inner.end;
                set(fmts, inner.clone(), |f| {
                    f.bg = Some(r.rgba);
                    f.own_mark = u8::from(stamp.is_some());
                });
                if let Some(at) = stamp {
                    set(fmts, inner.start + at..end, |f| f.own_mark = 2);
                }
            }
            colour_tags::Kind::Font => set(fmts, inner, |f| f.fg = Some(r.rgba)),
            colour_tags::Kind::Underline => set(fmts, inner, |f| f.under = true),
            colour_tags::Kind::Sub => set(fmts, inner, |f| f.script = 1),
            colour_tags::Kind::Sup => set(fmts, inner, |f| f.script = 2),
            colour_tags::Kind::Kbd => set(fmts, inner, |f| f.code = true),
        }
    }
}

/// The tags of a `<details>` block (EDIT-188): `<details>`, `<summary>` and their closing tags are markup, hidden as the
/// tags of `<kbd>` are (EDIT-173), and the title between the summary tags is bold.
fn details_pairs(line: &str, off: usize, fmts: &mut [Fmt]) {
    let (tags, title) = markdown::details::tags_in_line(line);
    for t in tags {
        set(fmts, off + t.start..off + t.end, |f| {
            f.dim = true;
            f.syn = true
        });
    }
    if let Some(t) = title {
        set(fmts, off + t.start..off + t.end, |f| f.bold = true);
    }
}

/// Footnotes in a line (EDIT-050, EDIT-167): `[^` and `]` of a reference to a defined footnote are markup,
/// its label is a footnote mark; the marker of a definition is the same with `]:`, and the text after
/// it (and the indented lines that go on with it) is footnote text. `defined` are the labels that
/// have a definition; `continuation` says the whole line goes on with a definition.
fn footnote_pairs(line: &str, off: usize, fmts: &mut [Fmt], defined: &std::collections::HashSet<String>, continuation: bool) {
    let markup = |fmts: &mut [Fmt], r: Range<usize>| {
        set(fmts, r, |f| {
            f.dim = true;
            f.syn = true
        })
    };
    // an inline footnote `^[text]` (EDIT-167): its brackets are markup, its text a footnote mark; what is
    // inside it is no reference
    let inline = if continuation || markdown::footnote_def_marker(line).is_some() { Vec::new() } else { markdown::inline_notes_in_line(line) };
    for (r, text) in &inline {
        markup(fmts, off + r.start..off + text.start);
        markup(fmts, off + text.end..off + r.end);
        set(fmts, off + text.start..off + text.end, |f| f.fnote = 1);
    }
    for (r, label) in markdown::footnote_refs_in_line(line) {
        if !defined.contains(&label) || inline.iter().any(|(n, _)| n.contains(&r.start)) {
            continue;
        }
        markup(fmts, off + r.start..off + r.start + 2);
        markup(fmts, off + r.end - 1..off + r.end);
        set(fmts, off + r.start + 2..off + r.end - 1, |f| f.fnote = 1);
    }
    if let Some((_, m)) = markdown::footnote_def_marker(line) {
        markup(fmts, off + m.start..off + m.start + 2);
        markup(fmts, off + m.end - 2..off + m.end);
        set(fmts, off + m.start + 2..off + m.end - 2, |f| f.fnote = 2);
        set(fmts, off + m.end..off + line.len(), |f| f.fnote = 3);
    } else if continuation {
        set(fmts, off..off + line.len(), |f| f.fnote = 3);
    }
}

/// The selection of the text box and `last_selection` from before a press on a task box.
type BoxHold = (Option<CCursorRange>, Option<(usize, usize)>);

/// Build the coloured layout for the editor (without inline pictures).
#[cfg(test)]
pub fn highlight(text: &str, links: &[(LinkSpan, bool)], base: f32) -> LayoutJob {
    highlight_preview(text, links, &EditorFonts::uniform(base), &[], None)
}

/// The coloured layout for the editor: the given byte ranges (image links) are shrunk to
/// invisible text on a row tall enough for the picture that is painted there afterwards. With
/// `raw_lines` (line numbers) the markdown preview is on (EDIT-016): the markup of every line
/// outside that range is hidden (invisible, about one point wide); the text itself stays the
/// same so that cursor, clicks and vim keep their indices. A height of 0 in `images` is text that
/// a fold hides: its rows have no height (EDIT-071); a negative one is text that is hidden and keeps its row (EDIT-081).
pub fn highlight_preview(text: &str, links: &[(LinkSpan, bool)], fonts: &EditorFonts, images: &[(Range<usize>, f32)], raw_lines: Option<Range<usize>>) -> LayoutJob {
    highlight_with_math(text, links, fonts, images, raw_lines).0
}

/// A formula of the note that the Markdown preview draws (EDIT-048): its lines are not raw.
#[derive(Clone)]
pub(crate) struct MathMark {
    /// the formula with its delimiters, bytes of the text
    pub range: Range<usize>,
    /// it takes whole lines: centred in a row of its own
    pub block: bool,
    pub lines: Range<usize>,
    /// the TeX without delimiters, whether it was written as display math (for a formula SVG: its flag) and whether it is the embed of a formula SVG: what a right click on it works with (EDIT-151)
    pub tex: String,
    pub display: bool,
    pub svg: bool,
    /// the size of the text it stands in
    pub em: f32,
    pub color: Color32,
    pub formula: crate::math::Typeset,
}

/// The embed of a formula SVG that the preview draws as math (EDIT-146): its link in the text, the
/// TeX the file holds, and whether the embed is alone on its line (display math, centred).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EmbedFormula {
    pub range: Range<usize>,
    pub tex: String,
    pub block: bool,
    /// the `display` flag of the file (EDIT-145): the delimiters Copy as text of EDIT-151 gives it
    pub display: bool,
}

/// The formulas that the preview draws (EDIT-048): those of the note whose lines are not raw (with
/// `raw_lines` the preview is on; without it every line is raw), left alone where a table's grid or
/// a picture takes the text's place. The size is that of the text of the line (a heading's is bigger).
/// `embeds` are the formula SVGs among the embeds of the note (EDIT-146): math like `$…$`, the one alone on
/// its line like `$$…$$`.
pub(crate) fn math_marks(text: &str, base: f32, images: &[(Range<usize>, f32)], raw_lines: Option<&Range<usize>>, embeds: &[EmbedFormula]) -> Vec<MathMark> {
    let Some(raw) = raw_lines else { return Vec::new() };
    let lines = markdown::lines_with_offsets(text);
    let mut out = Vec::new();
    let found = markdown::find_math(text).into_iter().map(|m| (m.range, text[m.tex].to_string(), m.display, m.block, m.lines, (m.display, false))).chain(embeds.iter().filter(|e| e.range.end <= text.len()).map(|e| {
        let line = lines.partition_point(|(o, _)| *o <= e.range.start).saturating_sub(1);
        (e.range.clone(), e.tex.clone(), e.block, e.block, line..line + 1, (e.display, true))
    }));
    for (range, tex, display, block, mark_lines, (written, svg)) in found {
        if (mark_lines.start < raw.end && raw.start < mark_lines.end) || images.iter().any(|(r, _)| r.start < range.end && range.start < r.end) {
            continue;
        }
        let line = lines.get(mark_lines.start).map_or("", |(_, l)| *l);
        let (em, color) = match markdown::heading_level(line) {
            _ if block => (base * crate::math::DISPLAY_SCALE, theme::palette().text),
            Some(level) => (base * heading_scale(level as u8), theme::palette().heading),
            _ if line.trim_start().starts_with('>') => (base, theme::palette().quote),
            _ => (base, theme::palette().text),
        };
        let formula = crate::math::typeset(&tex, em, display);
        out.push(MathMark { range, block, lines: mark_lines, tex, display: written, svg, em, color, formula });
    }
    out.sort_by_key(|m| m.range.start);
    out
}

/// [`highlight_preview`] and the formulas it drew typeset, which are painted over their hidden TeX. The text is
/// formatted block by block (EDIT-109); this call has no blocks kept from an earlier text.
pub(crate) fn highlight_with_math(text: &str, links: &[(LinkSpan, bool)], fonts: &EditorFonts, images: &[(Range<usize>, f32)], raw_lines: Option<Range<usize>>) -> (LayoutJob, Vec<MathMark>) {
    format::FormatCache::default().highlight(text, links, fonts, images, raw_lines)
}

/// A heading number to draw (LINK-014): where its title starts in the text, the number and the font.
pub(crate) struct NumberMark {
    pub title: usize,
    pub number: String,
    pub font: FontId,
}

/// Make room for the numbers of the headings in `job`: the section where a heading's title starts
/// gets leading space as wide as the number and a space, so the text is the buffer's text only and
/// every cursor position stays what it is. `raw_lines` are the lines drawn raw (as in
/// [`highlight_preview`]). The marks say where to draw the numbers.
pub(crate) fn make_room_for_numbers(
    ui: &Ui,
    job: &mut LayoutJob,
    fonts: &EditorFonts,
    vault_default: bool,
    raw_lines: Option<&Range<usize>>,
    book: Option<&HashMap<usize, String>>,
    (memo, font_set): (&mut crate::editor_cache::NumberMemo, u64),
) -> Vec<NumberMark> {
    let mut marks = Vec::new();
    if !memo.part.numbered.unwrap_or_else(|| markdown::headings_numbered(&job.text, vault_default)) {
        return marks;
    }
    // the headings and the widths of their numbers are kept while the text and the fonts are as they were (EDIT-195)
    let line_base = memo.part.line;
    let (headings, widths) = memo.of(&job.text);
    let look = (fonts, font_set, ui.ctx().pixels_per_point().to_bits());
    // where each title starts and the room its number takes, in the order of the text
    let mut rooms: Vec<(usize, f32)> = Vec::new();
    for h in headings {
        // in a book the numbers are the export's (BOOK-025)
        let Some(number) = (match book {
            Some(book) => book.get(&(h.line + line_base)).cloned(),
            None => h.number.clone(),
        }) else {
            continue;
        };
        if h.title_at >= h.line_end {
            continue;
        }
        let raw = raw_lines.is_none_or(|r| r.contains(&h.line));
        let (room, font) = widths.of(look, &number, h.level, raw, || {
            let font = to_format(Fmt { heading: h.level as u8, rendered: !raw, ..Fmt::default() }, fonts).font_id;
            (ui.painter().layout_no_wrap(format!("{number} "), font.clone(), Color32::WHITE).size().x, font)
        });
        rooms.push((h.title_at, room));
        marks.push(NumberMark { title: h.title_at, number, font });
    }
    // the sections are cut at the titles in one pass (EDIT-105): a note of thousands of headings is not searched for each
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
    marks
}

/// Paint the numbers of the headings in the room [`make_room_for_numbers`] made, muted, on the
/// baseline of the heading's text.
fn paint_numbers(ui: &Ui, marks: &[NumberMark], view: &View, hidden: &[Range<usize>]) {
    let painter = ui.painter().with_clip_rect(ui.clip_rect());
    let clip = ui.clip_rect();
    let (galley, index, galley_pos) = (view.galley(), view.index(), view.pos());
    let (top, bottom) = (clip.min.y - galley_pos.y, clip.max.y - galley_pos.y);
    let text = view.text();
    // the marks are in the order of their headings: the char index of each is found going on from the last (EDIT-105)
    let (mut byte, mut chars) = (0, 0);
    for m in marks {
        let title = m.title.min(text.len());
        let Some(between) = text.get(byte..title) else { continue };
        chars += between.chars().count();
        byte = title;
        let c = chars;
        if hidden.iter().any(|h| h.contains(&m.title)) || index.off_screen(c, top, bottom) {
            continue;
        }
        let r = galley.pos_from_cursor(CCursor::new(c));
        let Some(row) = index.row_of_char(c).and_then(|i| galley.rows.get(i)) else {
            continue;
        };
        let baseline = row.row.glyphs.iter().filter(|g| g.font_height > 2.0).map(|g| g.pos.y).reduce(f32::max).unwrap_or(row.rect().height() * 0.78);
        let number = painter.layout_no_wrap(m.number.clone(), m.font.clone(), theme::palette().muted);
        let ascent = number.rows.first().and_then(|r| r.row.glyphs.first()).map(|gl| gl.pos.y).unwrap_or(number.size().y * 0.8);
        let room = painter.layout_no_wrap(format!("{} ", m.number), m.font.clone(), theme::palette().muted).size().x;
        painter.galley(galley_pos + Vec2::new(r.min.x - room, row.pos.y + baseline - ascent), number, theme::palette().muted);
    }
}

/// Draw the formulas of the preview over the room their hidden TeX has (EDIT-048), and say why one
/// that could not be typeset is shown as code when the pointer is on it (EDIT-049).
fn paint_math(ui: &Ui, marks: &[MathMark], view: &View, resp: &egui::Response) {
    let painter = ui.painter().with_clip_rect(ui.clip_rect());
    let (galley, pos, text) = (view.galley(), view.pos(), view.text());
    let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|_| resp.hovered());
    let under = pointer.map(|p| galley.cursor_from_pos(p - pos).index.0);
    for m in marks {
        if m.range.end > text.len() {
            continue;
        }
        let at = markdown::byte_to_char(text, m.range.start);
        match &m.formula {
            Ok(f) if m.block => crate::math::paint::paint_block_in_galley(&painter, galley, pos, at, (pos.x, resp.rect.right()), f, m.color),
            Ok(f) => crate::math::paint::paint_in_galley(&painter, galley, pos, at, f, m.color),
            Err(why) => {
                if under.is_some_and(|c| (at..markdown::byte_to_char(text, m.range.end)).contains(&c)) {
                    resp.clone().on_hover_text(format!("This formula cannot be typeset: {why}"));
                }
            }
        }
    }
}

#[cfg(test)]
thread_local! {
    /// how often the menu key made the editor search its text (DEV-130)
    static MENU_SEARCHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The formula of the preview under the point `p` of the screen (the galley is at `pos`, the column ends at `right`): where it is
/// drawn, or for one that did not typeset, the code that shows it (EDIT-151).
fn math_mark_hit(marks: &[MathMark], view: &View, right: f32, p: Pos2) -> Option<crate::formula_menu::Hit> {
    let (galley, pos, text) = (view.galley(), view.pos(), view.text());
    let under = char_under(galley, pos, p).map(|c| markdown::char_to_byte(text, c));
    let m = marks.iter().filter(|m| m.range.end <= text.len()).find(|m| {
        let at = markdown::byte_to_char(text, m.range.start);
        match &m.formula {
            Ok(f) if m.block => crate::math::paint::rect_block_in_galley(galley, pos, at, (pos.x, right), f).is_some_and(|r| r.contains(p)),
            Ok(f) => crate::math::paint::rect_in_galley(galley, pos, at, f).is_some_and(|r| r.expand(1.0).contains(p)),
            Err(_) => under.is_some_and(|b| m.range.contains(&b)),
        }
    })?;
    // (the place of the formula in the note: the menu changes the note)
    Some(crate::formula_menu::Hit::new(&text[m.range.clone()], &m.tex, m.display, m.svg, view.to_note_bytes(m.range.clone()), 0))
}

/// The formula under the point `p` of the screen in the text of a table cell being edited in the grid (EDIT-151, EDIT-030): the
/// galley of the cell's text box is at `pos`; the formula is found by the character under the pointer (a `$…$`, a `$$…$$` or the
/// embed of a formula SVG, EDIT-145). A point beside the text, or on other text, has none.
pub(crate) fn cell_math_hit(galley: &Galley, pos: Pos2, p: Pos2) -> Option<crate::formula_menu::Hit> {
    let text = galley.text();
    let at = markdown::char_to_byte(text, char_under(galley, pos, p)?);
    crate::formula_menu::hit_at_byte(text, at, crate::math::svg::embedded)
}

/// What the preview paints over lines whose own text it hides and that keep their row: the rule of a page break (EDIT-065) and the label of Shale's check
/// line (EDIT-466), neither on a line a fold hides.
fn paint_line_marks(ui: &Ui, view: &View, right: f32, raw_lines: Option<&Range<usize>>, folded: &[Range<usize>]) {
    paint_page_breaks(ui, view, right, raw_lines);
    paint_check_labels(ui, view, raw_lines, folded);
}

fn paint_check_labels(ui: &Ui, view: &View, raw_lines: Option<&Range<usize>>, folded: &[Range<usize>]) {
    let Some(raw) = raw_lines else { return };
    let (galley, pos, text) = (view.galley(), view.pos(), view.text());
    let checks = format::check_lines(text);
    if checks.is_empty() {
        return;
    }
    let painter = ui.painter().with_clip_rect(ui.clip_rect());
    let lines = markdown::lines_with_offsets(text);
    let visible = view.visible_lines(ui.clip_rect());
    for li in checks.into_iter().filter(|li| !raw.contains(&view.to_note_line(*li)) && visible.contains(&view.to_note_line(*li))) {
        let off = lines[li].0;
        if folded.iter().any(|f| f.contains(&off)) {
            continue;
        }
        let r = galley.pos_from_cursor(CCursor::new(markdown::byte_to_char(text, off)));
        let at = Pos2::new(pos.x + r.min.x, pos.y + r.center().y);
        painter.text(at, egui::Align2::LEFT_CENTER, crate::i18n::tr("editor-check-line"), FontId::proportional(r.height() * 0.6), theme::palette().faint);
    }
}

/// Draw the page-break markers of the preview (EDIT-065) as the dashed rule with its label in the
/// row their hidden HTML leaves; a marker on a raw line is the HTML as written.
fn paint_page_breaks(ui: &Ui, view: &View, right: f32, raw_lines: Option<&Range<usize>>) {
    let Some(raw) = raw_lines else { return };
    let painter = ui.painter().with_clip_rect(ui.clip_rect());
    let (galley, pos, text) = (view.galley(), view.pos(), view.text());
    let lines = markdown::lines_with_offsets(text);
    // (the lines of the note: the raw lines are, and a break far off the screen is not painted)
    let visible = view.visible_lines(ui.clip_rect());
    for li in markdown::page_break_lines(text).into_iter().filter(|li| !raw.contains(&view.to_note_line(*li)) && visible.contains(&view.to_note_line(*li))) {
        let r = galley.pos_from_cursor(CCursor::new(markdown::byte_to_char(text, lines[li].0)));
        crate::reader::paint_page_break(&painter, pos.x, right, pos.y + r.center().y);
    }
}

/// A heading title as the outline shows it (LINK-013): the editor's inline styling (bold, italic,
/// code, strike, highlight, `<mark>` colours, links by their shown text) with the markup left out
/// of the text altogether, not just hidden.
pub fn outline_job(title: &str, links: &[(LinkSpan, bool)], base: f32) -> LayoutJob {
    inline_job(title, links, base).0
}

/// [`outline_job`] and, for each of its sections, the bytes of `title` it was made from (the markup the
/// preview hides is left out of both). One line drawn as the preview draws a line away from the
/// cursor: the outline and the hits of the search show their text this way (NAV-056).
pub fn inline_job(title: &str, links: &[(LinkSpan, bool)], base: f32) -> (LayoutJob, Vec<Range<usize>>) {
    // the formula SVGs that the caller named (EDIT-146) are math in a heading, like $…$
    let embeds: Vec<EmbedFormula> =
        links.iter().filter(|(l, ok)| l.embed && *ok).filter_map(|(l, _)| crate::math::svg::embedded(&l.target).map(|f| EmbedFormula { range: l.range.clone(), tex: f.tex.clone(), block: false, display: f.display })).collect();
    let fonts = EditorFonts::uniform(base);
    let job = if embeds.is_empty() { highlight_preview(title, links, &fonts, &[], Some(1..1)) } else { FormatCache::default().highlight_marked(title, links, Marked { cites: &[], embeds: &embeds }, &fonts, &[], Some(1..1)).0 };
    let mut out = LayoutJob::default();
    let mut sources = Vec::new();
    for (n, s) in job.sections.iter().enumerate() {
        let hidden = s.format.color == Color32::TRANSPARENT && s.format.font_id.size <= 1.0;
        // a formula keeps its hidden TeX and the room for it, to be painted over (EDIT-048), and so does a task's
        // marker: the room is before its second section, the first is its first character (EDIT-016)
        let room_next = job.sections.get(n + 1).is_some_and(|next| next.leading_space > 0.0);
        if hidden && !crate::math::paint::is_hidden_formula(&s.format) && s.leading_space == 0.0 && !room_next {
            continue;
        }
        let start = out.text.len();
        out.text.push_str(&job.text[s.byte_range.start.0..s.byte_range.end.0]);
        out.sections.push(egui::text::LayoutSection { leading_space: s.leading_space, byte_range: egui::text::ByteIndex(start)..egui::text::ByteIndex(out.text.len()), format: s.format.clone() });
        sources.push(s.byte_range.start.0..s.byte_range.end.0);
    }
    (out, sources)
}

/// Where a cursor end at char `at` is after the link at chars `link` was rewritten to `new_len`
/// chars (EDIT-052): before the link it stays, behind it it moves by the change in length, inside
/// it goes to the end of the new link.
fn after_relink(at: usize, link: &Range<usize>, new_len: usize) -> usize {
    if at <= link.start {
        at
    } else if at >= link.end {
        at - link.len() + new_len
    } else {
        link.start + new_len
    }
}

/// The selection `(moving end, other end)` as the text box keeps it, so that the keyboard coming back
/// to the text leaves the cursor at the end it was (`CCursorRange::two` takes the smaller end first).
/// (the front matter, bytes of the text after it)
fn front_matter_extent(text: &str) -> (String, usize) {
    let at: usize = text.split_inclusive('\n').take(markdown::front_matter_lines(text)).map(str::len).sum();
    (text[..at].to_string(), text.len() - at)
}

/// The byte of `now` that the byte `at` of `seen` is: the same one in the same text, moved with the body when only the properties above it changed
/// (a save stamps them), none in any other text (EDIT-509).
fn carried(seen: &str, now: &str, at: usize) -> Option<usize> {
    if seen == now {
        return Some(at);
    }
    let (old, new) = (front_matter_extent(seen).0.len(), front_matter_extent(now).0.len());
    (at >= old && seen[old..] == now[new..]).then(|| at - old + new)
}

fn moving_first(moving: usize, other: usize) -> CCursorRange {
    CCursorRange { primary: CCursor::new(moving), secondary: CCursor::new(other), h_pos: None }
}

/// Where a heading of the outline is in its note, when a right click on a formula in it opens a menu (EDIT-151).
pub struct OutlineSite<'a> {
    pub rel: &'a Path,
    /// the bytes of the line the heading is in the note **as it is when asked** (a right click), never those of the text the outline was
    /// made from, which may be 0.5 s old (PERF-063); none when the heading is gone
    pub line: &'a dyn Fn() -> Option<Range<usize>>,
}

/// A heading as the outline shows it: [`outline_job`] laid out as a clickable label, with its
/// formulas painted typeset over the room their hidden TeX has (EDIT-048). A right click on one of them
/// opens the menu of a formula when `site` says where the heading is (EDIT-151); a left click is the label's.
pub fn outline_label(ui: &mut Ui, job: LayoutJob, base: f32, site: Option<OutlineSite>) -> egui::Response {
    let mut job = job;
    job.wrap.max_width = ui.available_width();
    let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
    let (rect, resp) = ui.allocate_exact_size(galley.size(), egui::Sense::click());
    let resp = crate::clickable::button_like(ui, resp);
    ui.painter().galley(rect.min, galley.clone(), theme::palette().text);
    // a formula is two sections: its first character, and the rest with the room before it
    let sections = &galley.job.sections;
    // what is drawn: the formula as written in the heading, its TeX, its display flag, whether it is an SVG, and where it is painted
    let mut drawn: Vec<(String, String, bool, bool, egui::Rect)> = Vec::new();
    for (n, s) in sections.iter().enumerate().filter(|(n, s)| *n > 0 && s.leading_space > 0.0 && crate::math::paint::is_hidden_formula(&s.format)) {
        let start = sections[n - 1].byte_range.start.0;
        let shown = &galley.text()[start..s.byte_range.end.0];
        // the TeX of a formula SVG is in its file; the scope the caller set names it (EDIT-146)
        let (tex, display, svg) = match markdown::find_links(shown).first().filter(|l| l.embed && l.range.start == 0).and_then(|l| crate::math::svg::embedded(&l.target)) {
            Some(svg) => (svg.tex.clone(), svg.display, true),
            None => (shown.trim_matches('$').to_string(), shown.starts_with("$$"), false),
        };
        // the outline paints a formula SVG inline: its display flag is for the copy of the menu and for the builder
        if let Ok(f) = crate::math::typeset(&tex, base, display && !svg) {
            let at = markdown::byte_to_char(galley.text(), start);
            crate::math::paint::paint_in_galley(ui.painter(), &galley, rect.min, at, &f, theme::palette().text);
            if let Some(r) = crate::math::paint::rect_in_galley(&galley, rect.min, at, &f) {
                drawn.push((shown.to_string(), tex, display, svg, r));
            }
        }
    }
    if let Some(site) = site.filter(|_| resp.secondary_clicked()) {
        if let Some(p) = resp.interact_pointer_pos() {
            if let (Some(i), Some(line)) = (drawn.iter().position(|d| d.4.expand(1.0).contains(p)), (site.line)()) {
                let (source, tex, display, svg, _) = &drawn[i];
                let nth = drawn[..i].iter().filter(|d| d.0 == *source).count();
                crate::formula_menu::open(ui.ctx(), p, site.rel, crate::formula_menu::Hit::new(source, tex, *display, *svg, line, nth));
            }
        }
    }
    resp
}

/// The font size of hidden markup (EDIT-016): every glyph still advances by its width at its size, so at one point a long
/// hidden link target left a visible gap before its alias (#1210); at this size a hundred characters take about half a pixel.
const HIDDEN_FONT: f32 = 0.01;

/// What the look of the links of the note `rel` depends on besides its text: the notes of the vault, and the colours of the people that
/// links name (PPL-013). The colours change with the index, and with the setting or a colour that is set, which only move the
/// generation of the snapshot (EDIT-194: a key typed into prose changes neither).
fn links_key(vault: &Vault, rel: &Path) -> u64 {
    let mut h = DefaultHasher::new();
    vault.index_epoch().hash(&mut h);
    rel.hash(&mut h);
    crate::people::colour::generation().hash(&mut h);
    h.finish()
}

/// The colour of a dimmed piece of the text that is a link of kind `link` (0 none) to `person`, or plain text.
fn dim_colour(link: u8, person: Option<Color32>) -> Color32 {
    match link {
        1 | 3 => person.unwrap_or(theme::palette().link).gamma_multiply(0.45),
        2 => theme::palette().link_missing.gamma_multiply(0.45),
        _ => theme::palette().faint,
    }
}

/// The marker of a person added to a group says on hover why it is there (PPL-075).
fn added_mark_tip(resp: &egui::Response, text: &str, byte: usize) {
    if let Some(tip) = crate::people::groups::added_tip(text, byte) {
        resp.clone().on_hover_text(tip);
    }
}

/// What a `<mark>` behind the text changes (EDIT-479, EDIT-480): the background it gives back, a colour that can be read on it (a link,
/// a person, faint or grey text too) and the small word and date of a marker behind the name.
fn on_mark_look(f: &Fmt, color: &mut Color32, font_id: &mut FontId) -> Option<Color32> {
    let mut marked = None;
    if let Some(bg) = f.bg {
        let ink = if f.own_mark == 2 { theme::palette().muted } else { *color };
        let (under, text) = crate::themes::on_mark(bg, theme::palette().bg_primary, ink, f.own_mark > 0, f.fg.is_some());
        marked = Some(under);
        // (the dimmed tags of a mark or a span inside a mark stay faint: they are markup, not text)
        if !f.dim {
            *color = text;
        }
    }
    if f.own_mark == 2 {
        font_id.size *= 0.8;
    }
    marked
}

fn to_format(f: Fmt, fonts: &EditorFonts) -> TextFormat {
    let area = if f.rendered { &fonts.rendered } else { &fonts.raw };
    let (family, base) = (area.family.clone(), area.size);
    if f.folded {
        return TextFormat { font_id: FontId::new(1.0, family), color: Color32::TRANSPARENT, line_height: Some(0.0), ..Default::default() };
    }
    if f.image_h > 0 {
        return TextFormat { font_id: FontId::new(1.0, family), color: Color32::TRANSPARENT, line_height: Some(f.image_h as f32), ..Default::default() };
    }
    let size = base * heading_scale(f.heading) * if f.fnote == 3 { FOOTNOTE_TEXT } else { 1.0 };
    if f.hidden {
        return TextFormat { font_id: FontId::new(HIDDEN_FONT, family), color: Color32::TRANSPARENT, line_height: Some(size * 1.5), ..Default::default() };
    }
    let mono = f.code || f.fence;
    // bold and italic in the font's own faces where it has them (CFG-039)
    let styled = area.styled(f.bold, f.italic || f.quote);
    let font_id = if mono { FontId::new(base * 0.92 * heading_scale(f.heading), FontFamily::Monospace) } else { FontId::new(size, styled.family.clone()) };
    let mut color = if f.heading > 0 { theme::palette().heading } else { theme::palette().text };
    if f.quote {
        color = theme::palette().quote;
    }
    if f.bold && !crate::fonts::is_shale_bold(&styled.family) {
        color = theme::palette().text_strong;
    }
    if mono {
        color = f.syn_kind.map_or(theme::palette().code, |k| theme::palette().syntax(k));
    }
    if f.marker {
        color = theme::palette().accent;
    }
    if f.tag {
        color = theme::palette().tag;
    }
    if f.fnote == 1 || f.fnote == 2 {
        color = theme::palette().link;
    }
    if f.strike {
        color = theme::palette().done;
    }
    // a font colour (EDIT-029)
    if let Some([r, g, b, a]) = f.fg {
        color = Color32::from_rgba_unmultiplied(r, g, b, a);
    }
    // a link to a person is drawn in the person's colour; the underline below follows `color` (PPL-013)
    let person = if f.link == 1 { crate::people::colour::look(&f.person).map(|l| l.text) } else { None };
    match f.link {
        1 | 3 => color = person.unwrap_or(theme::palette().link),
        2 => color = theme::palette().link_missing,
        _ => {}
    }
    if f.dim {
        color = dim_colour(f.link, person);
    }
    if f.absent {
        color = theme::palette().muted;
    }
    let mut font_id = font_id;
    let marked = on_mark_look(&f, &mut color, &mut font_id);
    let mut tf = TextFormat { font_id, color, italics: if mono { f.italic || f.quote } else { styled.fake_italic }, line_height: Some(size * 1.5 + f.math_extra as f32 / 4.0), ..Default::default() };
    if (f.fence && !f.boxed) || (f.code && !f.dim) {
        tf.background = theme::palette().code_bg;
    }
    if f.highlight {
        tf.background = theme::palette().highlight_bg;
    }
    if let Some(under) = marked {
        tf.background = under;
    }
    if f.tag {
        tf.background = theme::palette().tag_bg;
    }
    if f.link > 0 && !f.dim {
        tf.underline = Stroke::new(1.0, color.gamma_multiply(0.5));
    }
    if f.strike && !f.dim {
        tf.strikethrough = Stroke::new(1.0, theme::palette().done);
    }
    if f.bold && (mono || styled.fake_bold) {
        tf.extra_letter_spacing = 0.3;
    }
    if f.under && !f.dim {
        tf.underline = Stroke::new(1.0, color);
    }
    // sub and superscript, and the mark of a footnote on a rendered line: smaller, and placed at the
    // bottom or the top of the row, which needs the text not to have a line height of its own
    let script = if f.script > 0 {
        f.script
    } else if f.rendered && (f.fnote == 1 || f.fnote == 2) {
        2
    } else {
        0
    };
    if script > 0 && !f.dim {
        tf.font_id.size *= SCRIPT_SCALE;
        tf.line_height = None;
        tf.valign = if script == 2 { egui::Align::TOP } else { egui::Align::BOTTOM };
    }
    tf
}

/// The size of sub and superscript and of the mark of a footnote, in parts of the text (EDIT-051, EDIT-050).
pub const SCRIPT_SCALE: f32 = 0.7;
/// The size of the text of a footnote definition, in parts of the text (EDIT-050).
pub const FOOTNOTE_TEXT: f32 = 0.9;

/// Something shown in place of an embed link in the editor.
enum Art {
    Tex(egui::TextureHandle),
    /// a picture with a small size in its link that stands inside its line, drawn in the room its hidden link text keeps, with no
    /// handles and no caption (EDIT-191); no picture yet: a faint tile where it will be (MEDIA-029)
    Inline(Option<egui::TextureHandle>),
    /// a drawing and its path (its pictures are found from there)
    Scene(Arc<crate::drawing::Scene>, std::path::PathBuf),
    /// a page of a diagram an add-on's format opens (EXT-388), painted from its display list
    Diagram(Arc<crate::diagram_embed::Embedded>),
    /// first page of a PDF, and its page count
    Pdf(egui::TextureHandle, usize),
    /// the player of a sound file (MEDIA-001): the file, and the card's number among the embeds
    Audio(std::path::PathBuf),
    /// a picture that is still a Git LFS pointer: the "Download" strip in its place (SYNC-020)
    Download(std::path::PathBuf),
    /// an outside file that cannot be shown: what is wrong, in a strip in its place (MEDIA-016)
    Notice(String),
    /// a file that is still looked up or decoded on a worker: a quiet strip with its name (MEDIA-024);
    /// `true` when the box has the size the picture will have (MEDIA-029): a faint tile with the name in it
    Loading(String, bool),
    /// a slide of a carousel that is not the one shown: nothing is painted, its line is hidden (EDIT-144)
    Hidden,
    /// an image from the web (#741, EDIT-176): its picture, drawn as it is, without the handles of a file's
    Web(egui::TextureHandle),
    /// an image from the web that waits for a click: its address and the words of the box
    WebClick(String, String),
    /// the lines of a text file, as a code block with line numbers (EDIT-205)
    Code(crate::text_view::embed::Code),
}

/// The name of a file, for the strip that stands in for it.
fn file_name_of(abs: &std::path::Path) -> String {
    abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The actions of a properties card that the window carries out: the edits of the fields, the contact match and the answers to
/// values that wait (NAV-085).
fn edits_the_note(a: &crate::reader::ReaderAction) -> bool {
    use crate::reader::ReaderAction as R;
    matches!(a, R::SetProperty { .. } | R::RemoveProperty(_) | R::AddProperty { .. } | R::DeclareType { .. } | R::MatchContact(_) | R::Waiting(..))
}

/// What the editor asks the app to do.
pub enum EditorAction {
    /// a document of the Paperless list was picked and its link written: download it when the note or the vault says so (DMS-039)
    PaperlessPick { id: u64, title: String, link: String, flip: bool },
    /// a file of a link source was picked for download and its web link written: fetch it (EXT-441)
    LinkDownload(Box<crate::link_file::Request>),
    OpenLink {
        target: String,
        heading: Option<String>,
        new_tab: bool,
        /// the byte of the note's text where the clicked link starts (LINK-043); none when the link is not a link of the note's text
        at: Option<usize>,
    },
    /// A web link: open it in the default browser.
    OpenUrl(String),
    /// A click on an address an add-on knows (`link_chip`, FRG-206): open the thing it names in the window of the add-on. Shift+click and the middle button open the browser.
    OpenChip(String),
    /// A date of the front matter's card: show this day (a day number, `time`) in the calendar (EDIT-081)
    OpenDay(i64),
    /// The folded front matter's edited card (EDIT-187): a change of a property or of a type, which the window applies
    /// as the reading view's card does (EDIT-180)
    Property(crate::reader::ReaderAction),
    /// A file was copied into the vault; the file list should be refreshed.
    FilesChanged,
    /// `[[p Name` picked "new contact": make a contact note in the people folder
    CreatePerson(String),
    /// `[[Name` picked "＋ Create “Name”" (EDIT-001): the link `[[Name]]` is written, make the note now; the
    /// window names it like a click on a red link (LINK-005) and points the link at it. `cursor` is the char
    /// index just after the link, where the text cursor is.
    CreateLinkedNote { name: String, cursor: usize },
    /// `[[Note#^` picked a block without an ID: write ` ^id` at the end of its line in `note`, as long as the line still reads `text` (LINK-009)
    AddBlockId { note: String, line: usize, text: String, id: String },
    /// pasted pictures / files were saved in the media folder (EDIT-019): refresh the file list and say what was saved
    Pasted(String),
    /// something the person asked of the editor was not done: say why
    Say(String),
    /// ask for a contact group to insert (EDIT-484)
    InsertGroup,
    /// the pasted text has headings, all of them `##` or deeper: ask whether to lift them (EDIT-038);
    /// the text is held back and comes back with [`NoteEditor::pending_paste`]
    AskLiftHeadings(String),
    /// "Copy into the vault" on the caption of an outside embed: copy the file of this link target
    /// and point the note's links at the copy (MEDIA-021)
    CopyOutside(String),
    /// "Choose a bibliography file in Settings" in the list of citations that has no bibliography (EDIT-124)
    OpenVaultSettings,
}

/// The links of `text` with whether what they name exists.
fn links_with_names(text: &str, vault: &Vault, rel: &Path) -> Vec<(LinkSpan, bool)> {
    markdown::find_links(text)
        .into_iter()
        .map(|l| {
            let ok = vault.exists(&l.target, Some(rel));
            (l, ok)
        })
        .collect()
}

/// The links of `new` from those of `old` (`links`), when the change is a key typed into plain prose: the
/// links after the changed lines move and none is found again (EDIT-194, `Span::plain_for_index`).
fn shifted_links(old: &str, links: &[(LinkSpan, bool)], new: &str) -> Option<Vec<(LinkSpan, bool)>> {
    let span = markdown::line_edit::Span::between(old, new).filter(|s| s.plain_for_index(old, new))?;
    Some(
        links
            .iter()
            .map(|(l, ok)| {
                let mut l = l.clone();
                l.range = span.shift_range(&l.range).expect("a link outside the changed lines");
                l.target_range = span.shift_range(&l.target_range).expect("a link outside the changed lines");
                (l, *ok)
            })
            .collect(),
    )
}

/// Typing that is not a step of the note's history yet (EDIT-196): the note, when it began and when the last key came.
struct Typing {
    rel: std::path::PathBuf,
    first: f64,
    last: f64,
}

/// How long typing rests before it is a step of the history, in seconds (as egui's undo of the text box merged it).
const TYPING_REST: f64 = 1.0;
/// Typing that never rests is a step after this many seconds.
const TYPING_LONGEST: f64 = 30.0;

/// The note an editor shows: its vault path and the undo histories (the note's is found by the path).
pub struct Note<'a> {
    pub rel: &'a Path,
    pub undo: &'a mut crate::undo::Histories,
}

pub struct NoteEditor {
    pub id: egui::Id,
    /// The width of the text column (points) of the last frame the editor laid out: the PDF export
    /// sizes embeds in proportion to it (PDF-005).
    pub column: Option<f32>,
    /// the typing since the last step of the note's history (EDIT-196)
    typing: Option<Typing>,
    /// the footnotes and tables of the text, found once for each version of it (EDIT-104)
    parse: crate::editor_cache::Parse,
    /// the laid-out note, kept while nothing it depends on changes (EDIT-105)
    pub(crate) layout: crate::editor_cache::LayoutCache,
    /// the lines and rows of the last galley the editor painted over (EDIT-105)
    index: Option<(Arc<Galley>, Arc<crate::galley_index::GalleyIndex>)>,
    /// `[[`, `[[p ` and `[!` helpers of the text box
    pub assist: crate::link_assist::LinkAssist,
    /// the document of the note (its labels, the bibliography in effect): the citations and
    /// references are marked, completed and peeked from it (EDIT-124 to EDIT-126)
    pub thesis: Arc<crate::thesis::View>,
    /// the citations and references of the text, found again when the text or the document changes
    cite_cache: cite::Cache,
    /// the citation or reference whose peek was pinned with Ctrl+click: the byte it stands at and where the pointer was
    peeked: Option<(usize, Pos2)>,
    /// The fix of the malformed label that starts at this byte, done by the next frame (EDIT-199)
    label_fix: Option<usize>,
    /// an entry of the right-click menu to do at the start of the next frame (EDIT-321)
    menu_request: Option<crate::editor::menu::popup::Pick>,
    /// the selection a right press found: the text box moves its cursor to the press and drops it (EDIT-321)
    menu_before: Option<CCursorRange>,
    /// The landing of a jump that opened a place from elsewhere (EDIT-333).
    pub landing: crate::landing::Landing,
    /// Put the cursor here (char index) on the next frame and scroll to it.
    pub pending_cursor: Option<usize>,
    /// The key "Paste as Markdown" was pressed: the next frame pastes the clipboard's web page as Markdown (CLIP-056).
    paste_markdown: bool,
    /// With `pending_cursor`: the end (char index) of a selection that starts there, so the text it covers is marked (EDIT-152).
    pub pending_mark_end: Option<usize>,
    /// The next scroll to `pending_cursor` puts its line at the top of the view (a heading link, LINK-015).
    pub scroll_to_top: bool,
    /// The line of the text at the top of the visible part, as of the last frame (LINK-028).
    pub top_line: Option<usize>,
    /// Draw the numbers of the headings (LINK-014, CFG-042): the setting; a note's front matter overrides it.
    pub numbered_headings: bool,
    pub request_focus: bool,
    /// Text to paste at the cursor in the next frame: the answer to [`EditorAction::AskLiftHeadings`] (EDIT-038).
    pub pending_paste: Option<String>,
    /// What pastes put into the note later (MEDIA-033, EDIT-019): the links of files that are in the vault now, or a text that was held back.
    /// Put in by the next frame of the note named; the window puts in what no frame took.
    pub pending_insert: Vec<(std::path::PathBuf, crate::media::paste_in::Insert)>,
    /// Copies of outside media that arrived in the vault: the note (by path) and the links (by
    /// target) to point at them in the next frame of that note (MEDIA-021).
    pub pending_relink: Option<(std::path::PathBuf, Vec<(String, std::path::PathBuf)>)>,
    /// Frames left to ask again when the request was not granted (a dialog that has just closed
    /// still blocks the keyboard for the window behind it for a frame).
    focus_retry: u8,
    /// Where the text was drawn last frame, seen from the note: the layer between the note and the text box (EDIT-240)
    view: Option<View>,
    /// Where the text of the text box starts in the note, in this frame (EDIT-240)
    base: Base,
    /// the block table of the note and the window of the last frame (EDIT-245)
    win: window::Windowed,
    /// the region of the last `show` that changed the text (EDIT-283)
    edit_region: Option<crate::note_blocks::EditRegion>,
    /// the width the text box wrapped at in the last frame (the background pass lays blocks out at it)
    wrap_seen: f32,
    /// what the background pass keeps for itself, so that it does not take the caches of the frame away
    probe: Option<Box<window::Probe>>,
    /// the frames a jump to a place outside the slice has waited for the view to arrive there
    jump_tries: u8,
    /// the edge of the view that the jump of a held key to a far cursor came to, and, once the key was given to the box, the edge the
    /// cursor is made exact at (EDIT-299)
    held_edge: (Option<egui::Align>, Option<egui::Align>),
    /// an input method is composing text in the box: the window stays where it is
    composing: bool,
    /// the keys that wait for the next frame, and how many lines the keys of this frame may move the cursor by (EDIT-260, EDIT-261)
    held: held_keys::Held,
    /// Tests: the window holds the whole note (the editor the differential tests compare the window with, EDIT-253)
    #[cfg(test)]
    pub(crate) whole_window: bool,
    /// Tests: leave this many first lines of the note out of the text box (EDIT-243)
    #[cfg(test)]
    pub(crate) skip_lines: usize,
    /// Tests: the background measuring does not run (a test that counts the work of the view alone, #1168)
    #[cfg(test)]
    pub(crate) no_background: bool,
    /// The place of the text box in the last frame: where a file dropped from the file list lands (EDIT-210)
    pub last_area: Option<Rect>,
    /// Draw embedded images, drawings and PDFs inside the editor (set from the app's settings).
    pub inline_images: bool,
    /// Draw embedded drawings on a dark canvas (set from the app's settings).
    pub dark_canvas: bool,
    /// The app's media player, which the players of sound embeds draw from (MEDIA-001).
    pub media: crate::media::MediaPlayer,
    /// Resizing and fullscreen of shown pictures and videos (EDIT-052, MEDIA-012).
    pub embeds: crate::media::embed::Embeds,
    /// Show a gutter with line numbers (set from the app's settings, EDIT-018).
    pub line_numbers: bool,
    /// Draw the markdown rendered except around the cursor (EDIT-016, set from the app's settings).
    pub live_preview: bool,
    /// Lines before and after the cursor line that stay raw in the preview (EDIT-017).
    pub preview_raw_lines: u32,
    /// The raw lines of the last frame (kept while the mouse button is down, so a click lands on
    /// the text it was aimed at).
    preview_raw: Range<usize>,
    last_cursor: Option<(usize, usize)>,
    /// vim-lite editing is on (set from the app's settings)
    pub vim_enabled: bool,
    pub vim: crate::vim::Vim,
    /// the editor had the keyboard last frame / when it lost it (seconds)
    vim_was_focused: bool,
    vim_lost_at: Option<f64>,
    /// the cursor range vim put into the text box last (a different one means a mouse click)
    vim_expected: Option<(usize, usize)>,
    /// scroll this char into view after the text box was drawn
    vim_scroll: Option<usize>,
    /// the page keys of this frame, done at its start (EDIT-294)
    pages: Vec<page_keys::Page>,
    /// Ctrl+O (true) and Ctrl+I (false) taken by the app this frame: vim's jump list goes back or forward (EDIT-303)
    jump_requests: Vec<bool>,
    /// the char a page key moved the cursor from: the view scrolls by as much as the cursor moved since
    page_keep: Option<usize>,
    /// the char the last page key went to and the column (x in the box) it keeps for the next one
    page_col: Option<(usize, f32)>,
    /// a page key went to a char outside the slice of the window: the char and the column it is to be put in when the slice holds it
    page_pending: Option<(usize, f32)>,
    /// `gt` was typed this frame: follow the link under vim's cursor (EDIT-023)
    vim_follow: bool,
    /// the key "follow the link under the cursor" was pressed there (EDIT-023)
    follow_at: Option<(usize, u64)>,
    /// The action "Picture at the cursor: wider / narrower" asked for this change of its width.
    /// With the frame it was asked in: see `drop_old_requests`.
    pub(crate) width_step: Option<(f32, u64)>,
    /// where vim's block cursor was drawn this frame (normal mode with the keyboard): the link preview hangs below it (EDIT-033)
    pub vim_cursor_rect: Option<Rect>,
    /// The character at the cursor as it was last drawn with the keyboard in the text, in any mode (EXT-438).
    pub caret_rect: Option<Rect>,
    /// the shapes and the blinking of the text cursor (EDIT-039…EDIT-041)
    pub cursor_style: crate::cursor_style::CursorStyle,
    /// where Esc from insert mode puts the cursor (EDIT-043)
    pub esc_cursor: crate::vim::EscCursor,
    /// where the cursor was drawn last frame (char, normal mode) and when it moved there (seconds)
    cursor_seen: Option<((usize, bool), f64)>,
    /// The formatting toolbar above the text (EDIT-026)
    bar: crate::format_bar::FormatBar,
    /// A toolbar command to do to the text at the start of the next frame of the editor (EDIT-027)
    format_request: Option<crate::format::Cmd>,
    /// Replace or Replace all of the find bar, done by the next `show` (EDIT-139)
    replace_request: Option<crate::find_bar::Replace>,
    /// The thesis bar under the formatting toolbar (EDIT-130)
    thesis_bar: crate::thesis_bar::ThesisBar,
    /// A thesis-bar change to do to the text at the start of the next frame, with the selection it was asked on (EDIT-131)
    thesis_request: Option<(crate::thesis_bar::edit::Op, Range<usize>)>,
    /// The change the formula builder's Insert made to the text of the note, done at the start of the next frame (EDIT-150)
    formula_request: Option<crate::formula_builder::Edit>,
    /// Links dropped from the file list or inserted from its menu, put into the text at the start of the next frame; one undo step
    /// (EDIT-210, EDIT-214, EDIT-217)
    link_request: Option<LinkEdit>,
    /// A template's text to put into the note at the start of the next frame; one undo step (TPL-012, TPL-080)
    template_request: Option<TemplateEdit>,
    /// Why a request of the last frame was not done, for a message (EDIT-509)
    refused: Option<String>,
    /// The selection (char indices, as the text box has them) when the editor last had the keyboard:
    /// a press on the toolbar takes the keyboard away, and the text box then drops its selection
    last_selection: Option<(usize, usize)>,
    /// Chars of the front matter and bytes of the body at the end of the last frame: a save that adds
    /// `created:` and `modified:` (VAULT-045) changes the first between two frames, and the cursor follows
    fm_seen: Option<(String, usize)>,
    /// The selection a toolbar command left and the frames it is still put into the text box for: the
    /// text box drops it in the frame it loses the keyboard, and the keyboard comes back a frame later
    keep_selection: Option<((usize, usize), u8)>,
    /// the painted task boxes of the last frame (rect, byte of the check), for the press that ticks one (EDIT-007)
    task_boxes: Vec<(Rect, usize)>,
    /// how many bytes of the note stood behind the text box in the last frame: what is typed in the box leaves them as they are (EDIT-508)
    box_tail: usize,
    /// the query blocks drawn as their result, and the keys of normal mode in them (QUERY-033, QUERY-036)
    query: query_ui::QueryUi,
    /// a press on a painted task box is on: the selection the text box had before it, put back each frame (EDIT-007)
    box_hold: Option<BoxHold>,
    /// a button of a table grid was clicked: the table (by its number in the note) and the change
    /// to make at the start of the next frame (EDIT-025, EDIT-030)
    table_edit: Option<(usize, crate::table::Change)>,
    /// the menu of a table cell that the menu key opened
    table_menu: Option<table_menu::TableMenu>,
    /// the size of the note's text and the width a table has, as drawn last
    table_room: (f32, f32),
    /// editing cells and resizing in the grids of tables (EDIT-030, EDIT-031)
    grid: crate::table_grid::TableGrid,
    /// a click on a table's grid edits a cell, for tables that do not say otherwise (set from the app's settings, EDIT-030)
    pub table_cell_edit: bool,
    /// the text box had the keyboard before the pointer went down (a click on a table button takes
    /// it away, and it is given back)
    focus_before_press: bool,
    /// the folded blocks of the notes this editor showed, and what is drawn for them (EDIT-070…EDIT-079)
    pub(crate) fold: crate::fold_ui::FoldUi,
    /// a folded front matter shows a summary line, and a note opens with it folded: the setting
    /// "properties in the editor" is not Raw (EDIT-081, set from the app's settings)
    pub properties_view: crate::config::PropertiesView,
    /// the most lines of the properties card before it is clipped (CFG-088)
    pub card_lines: usize,
    /// The find bar of this tab (EDIT-135) and the match to scroll to after the next layout (EDIT-136)
    pub find: crate::find_bar::FindBar,
    find_scroll: Option<Range<usize>>,
    /// the folded callouts that open at the next frame, the cursor's place, what was drawn (EDIT-160)
    pub(crate) callouts: callout_ui::CalloutUi,
    /// the quote bars the last frame drew (ZAM-020)
    #[cfg(test)]
    pub(crate) quote_bars: Vec<quote_ui::Bar>,
}

impl NoteEditor {
    pub fn new(id: egui::Id) -> Self {
        NoteEditor {
            id,
            column: None,
            typing: None,
            parse: Default::default(),
            layout: Default::default(),
            index: None,
            assist: crate::link_assist::LinkAssist::new(id),
            thesis: Arc::default(),
            cite_cache: Default::default(),
            peeked: None,
            label_fix: None,
            menu_request: None,
            menu_before: None,
            landing: Default::default(),
            pending_cursor: None,
            paste_markdown: false,
            pending_mark_end: None,
            scroll_to_top: false,
            top_line: None,
            numbered_headings: false,
            request_focus: false,
            pending_paste: None,
            pending_insert: Vec::new(),
            pending_relink: None,
            focus_retry: 0,
            view: None,
            base: Base::WHOLE,
            win: Default::default(),
            edit_region: None,
            jump_tries: 0,
            held_edge: (None, None),
            wrap_seen: 0.0,
            probe: None,
            composing: false,
            held: Default::default(),
            #[cfg(test)]
            whole_window: false,
            #[cfg(test)]
            skip_lines: 0,
            #[cfg(test)]
            no_background: false,
            last_area: None,
            inline_images: false,
            dark_canvas: true,
            media: crate::media::MediaPlayer::default(),
            embeds: Default::default(),
            line_numbers: false,
            live_preview: false,
            preview_raw_lines: 0,
            preview_raw: 0..0,
            last_cursor: None,
            vim_enabled: false,
            vim: crate::vim::Vim::default(),
            vim_was_focused: false,
            vim_lost_at: None,
            vim_expected: None,
            vim_scroll: None,
            pages: Vec::new(),
            jump_requests: Vec::new(),
            page_keep: None,
            page_col: None,
            page_pending: None,
            table_edit: None,
            table_menu: None,
            table_room: (14.0, 600.0),
            grid: Default::default(),
            table_cell_edit: true,
            focus_before_press: false,
            fold: Default::default(),
            properties_view: crate::config::PropertiesView::Folded,
            card_lines: crate::config::DEFAULT_CARD_LINES,
            vim_follow: false,
            follow_at: None,
            width_step: None,
            vim_cursor_rect: None,
            caret_rect: None,
            cursor_style: crate::cursor_style::CursorStyle::default(),
            esc_cursor: crate::vim::EscCursor::default(),
            cursor_seen: None,
            bar: Default::default(),
            format_request: None,
            replace_request: None,
            thesis_bar: Default::default(),
            thesis_request: None,
            formula_request: None,
            link_request: None,
            template_request: None,
            refused: None,
            last_selection: None,
            fm_seen: None,
            keep_selection: None,
            task_boxes: Vec::new(),
            box_tail: 0,
            query: Default::default(),
            box_hold: None,
            find: Default::default(),
            find_scroll: None,
            callouts: Default::default(),
            #[cfg(test)]
            quote_bars: Vec::new(),
        }
    }

    /// The selection of the text box as char indices (the moving end first; a cursor has both equal):
    /// the box's while it has the keyboard, else the one it had last; none before one was placed.
    pub fn selection_chars(&self, ctx: &egui::Context) -> Option<(usize, usize)> {
        let focused = ctx.memory(|m| m.has_focus(self.id));
        let in_box = self.selection(ctx).map(|r| (r.primary.index.0, r.secondary.index.0));
        if focused {
            in_box
        } else {
            self.last_selection.or(in_box)
        }
    }

    /// Put the selection of a note that is opened again (NAV-038) into the text box, as the one it
    /// had last, without scrolling to it and without taking the keyboard: the text box shows it
    /// when it gets the keyboard (EDIT-042). It is kept inside the text (`text` may be shorter now).
    pub fn restore_selection_chars(&mut self, ctx: &egui::Context, text: &str, (a, b): (usize, usize)) {
        let n = text.chars().count();
        let (a, b) = (a.min(n), b.min(n));
        self.set_selection(ctx, moving_first(a, b));
        self.last_selection = Some((a, b));
        if self.vim_enabled {
            self.vim.set_cursor(text, a);
        }
    }

    /// The selection of the text box as bytes (a cursor is an empty range); the whole text's end when it has none yet.
    pub fn selection_bytes(&self, ctx: &egui::Context, text: &str) -> Range<usize> {
        match self.selection_chars(ctx) {
            Some((p, s)) => {
                let (a, b) = (self.byte_of_char(text, p), self.byte_of_char(text, s));
                a.min(b)..a.max(b)
            }
            None => text.len()..text.len(),
        }
    }

    /// How many times the toolbar worked out its pressed buttons (tests, PERF-052).
    #[cfg(test)]
    pub(crate) fn bar_pressed_made(&self) -> usize {
        self.bar.pressed_made()
    }

    /// Draw the formatting toolbar (EDIT-026); a click is done to the text by the next `show`.
    /// While a table cell is edited in the grid the bar works on the text of the cell (EDIT-030).
    /// `colours` are the current colours of the two colour buttons, which the vault remembers (NAV-040): they
    /// are put into the bar before it is drawn and taken back from it after. What the app has to do itself is returned.
    pub fn toolbar(&mut self, ui: &mut Ui, text: &str, palettes: &crate::format_bar::Palettes, colours: &mut [[u8; 3]; 2]) -> Option<crate::format_bar::Act> {
        let in_cell = self.grid.cell.is_some();
        let (shown, sel) = match &self.grid.cell {
            Some(c) => (c.buf.as_str(), c.selection_bytes()),
            None => self.bar_part(ui.ctx(), text),
        };
        self.bar.set_colours(*colours);
        let bar = ui.scope(|ui| self.bar.show(ui, shown, sel, in_cell, palettes));
        *colours = self.bar.colours();
        // a press on the bar (or on its popups) takes the keyboard from the cell's box: that does not end the editing
        let pressed = ui.input(|i| i.pointer.any_down() || i.pointer.any_released());
        // (a row of a menu closes it in the frame of its release: the pick itself holds too)
        self.grid.hold = in_cell && (bar.inner.is_some() || self.bar.keys_open() || pressed && (ui.rect_contains_pointer(bar.response.rect) || egui::Popup::is_any_open(ui.ctx())));
        self.bar_pick(ui, bar.inner?, in_cell)
    }

    /// Do what the toolbar or the list of its keys chose, as far as it is the editor's; the rest is the app's.
    fn bar_pick(&mut self, ui: &mut Ui, act: crate::format_bar::Act, in_cell: bool) -> Option<crate::format_bar::Act> {
        use crate::format_bar::Act;
        use crate::note_entries::What;
        let cmd = match act {
            Act::Do(What::Cmd(cmd)) => cmd,
            // in a cell the typed list of notes is the way there
            Act::Do(What::LinkNote) if in_cell => crate::format::Cmd::WikiLink,
            Act::Do(What::LinkNote) => {
                self.open_link_list(crate::link_assist::NOTES);
                return None;
            }
            Act::Do(What::LinkPerson) if !in_cell => {
                self.open_link_list(crate::link_assist::PEOPLE);
                return None;
            }
            Act::Do(What::Source(owner)) => {
                self.open_link_list(&owner);
                return None;
            }
            Act::Do(What::Insert(owner)) => {
                self.open_link_download(&owner);
                return None;
            }
            other => return Some(other),
        };
        self.format_request = Some(cmd);
        // the click took the keyboard from the text box: give it back
        self.request_focus = !in_cell;
        ui.ctx().request_repaint();
        None
    }

    /// The key "Insert menu" or "Link menu" (KEY-090): the list opens with the keyboard in it, at the cursor or at the toolbar's button.
    pub fn key_insert_menu(&mut self, link: bool) {
        self.thesis_bar.close_keys();
        self.bar.key_list(link);
        self.request_focus = self.grid.cell.is_none();
    }

    /// Is a list of a menu key open, of the toolbar or of the thesis bar?
    pub fn insert_keys_open(&self) -> bool {
        self.bar.keys_open() || self.thesis_bar.keys_open()
    }

    pub fn close_insert_keys(&mut self) {
        self.bar.close_keys();
        self.thesis_bar.close_keys();
    }

    /// Once a frame before the list is drawn: an entry never goes into a note that changed or was left meanwhile.
    pub fn keep_insert_keys(&mut self, note: u64, frame: u64) {
        self.bar.keep_keys(note, frame);
        self.thesis_bar.keep_keys(note, frame);
    }

    /// One frame of the list of the key while the toolbar is hidden: it stands below the cursor.
    pub fn insert_keys_without_toolbar(&mut self, ui: &mut Ui, palettes: &crate::format_bar::Palettes) -> Option<crate::format_bar::Act> {
        let in_cell = self.grid.cell.is_some();
        let at = self.caret_rect.or(self.vim_cursor_rect).map_or_else(|| ui.cursor().min, |r| r.left_bottom());
        let act = self.bar.keys_at(ui, at, in_cell, palettes);
        self.grid.hold |= in_cell && (act.is_some() || self.bar.keys_open());
        self.bar_pick(ui, act?, in_cell)
    }

    /// The keyboard goes back to a text box that has none (EDIT-042): it dropped its selection while it had
    /// none, so the one it had last is put back (vim-lite keeps its own cursor).
    fn restore_selection(&self, ctx: &egui::Context, text: &str) {
        if self.vim_enabled || self.keep_selection.is_some() || ctx.memory(|m| m.has_focus(self.id)) {
            return;
        }
        if let Some((a, b)) = self.last_selection {
            let n = text.chars().count();
            self.set_selection(ctx, moving_first(a.min(n), b.min(n)));
        }
    }

    /// The key of a toolbar button (KEY-015): the same as a click on it. A button that is greyed out in a cell does nothing.
    pub fn key_format(&mut self, cmd: crate::format::Cmd) {
        let in_cell = self.grid.cell.is_some();
        if crate::format_bar::enabled_in(cmd, in_cell) {
            self.format_request = Some(cmd);
            self.request_focus = !in_cell;
        }
    }

    /// The key of a fold command (KEY-030…KEY-033): done to the folds at the start of the next frame.
    pub fn key_fold(&mut self, cmd: crate::fold::FoldCmd) {
        self.fold.request = Some(cmd);
    }

    /// The key "Paste as Markdown" (CLIP-056): done at the next frame.
    pub fn key_paste_markdown(&mut self) {
        self.paste_markdown = true;
    }

    /// The key "copy the code block at the cursor" (KEY-035): done at the next frame (EDIT-092).
    pub fn key_copy_code(&mut self) {
        self.fold.copy_code = true;
    }

    /// The key "follow the link under the cursor", at the char `at`: done at the next frame (EDIT-023).
    pub fn key_follow(&mut self, at: usize, frame: u64) {
        self.follow_at = Some((at, frame));
    }

    /// The line (from 0) the cursor is in: vim's cursor in normal mode, else the text box's.
    /// The folds follow the cursor: a front matter or a block that the cursor entered is opened, but not by a key that only moved it (EDIT-081). Returns
    /// the line of the cursor while the text box has the keyboard.
    fn follow_cursor_in_folds(&mut self, ui: &Ui, text: &str, rel: &Path, frame: &crate::fold_ui::Frame, focused: bool, had_cmd: bool) -> Option<usize> {
        let typed = !had_cmd && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Key { key: Key::Backspace | Key::Delete | Key::Enter, pressed: true, .. })));
        let cursor_line = focused.then(|| self.cursor_line(ui, text));
        self.fold.follow_cursor(rel, frame, cursor_line, typed);
        cursor_line
    }

    fn cursor_line(&self, ui: &Ui, text: &str) -> usize {
        let normal = self.vim_enabled && self.vim.mode != crate::vim::Mode::Insert && !self.vim.visual();
        let char = if normal { Some(self.vim.cursor) } else { self.text_cursor(ui).map(|c| c.0) };
        self.line_at(text, self.byte_of_char(text, char.unwrap_or(0)))
    }

    /// The key of the main part of a colour button (KEY-015): its current colour is applied as a click on it does (EDIT-054).
    pub fn key_colour(&mut self, highlight: bool) {
        let [mark, font] = self.bar.colours();
        self.key_format(if highlight { crate::format::Cmd::HighlightColour(Some(mark)) } else { crate::format::Cmd::FontColour(Some(font)) });
    }

    /// The key of a toolbar button that opens a popup (KEY-015); the heading and callout menus are greyed out in a cell.
    pub fn key_menu(&mut self, menu: crate::format_bar::Menu) {
        if !matches!(menu, crate::format_bar::Menu::Heading | crate::format_bar::Menu::Callout) || self.grid.cell.is_none() {
            self.bar.open(menu);
        }
    }

    /// Draw the thesis bar (EDIT-130) under the formatting toolbar; the request a click made. While a table cell is
    /// edited in the grid the bar works on the text of the cell, where only the formula button is on (EDIT-150).
    pub fn thesis_toolbar(&mut self, ui: &mut Ui, text: &str, in_book: bool, captions_in: Option<crate::thesis_bar::TopNote>, look: crate::thesis_bar::Look) -> Option<crate::thesis_bar::Request> {
        let in_cell = self.grid.cell.is_some();
        let info = thesis_info(&self.grid, || self.selection_bytes(ui.ctx(), text), text, in_book, captions_in);
        let bar = ui.scope(|ui| self.thesis_bar.show(ui, &info, look));
        // a press on this bar does not end the editing of the cell either
        let pressed = ui.input(|i| i.pointer.any_down() || i.pointer.any_released());
        self.grid.hold |= in_cell && pressed && (ui.rect_contains_pointer(bar.response.rect) || egui::Popup::is_any_open(ui.ctx()));
        bar.inner
    }

    /// One frame of the list of a thesis key while the bar is not shown: it stands below the cursor.
    pub fn thesis_keys_without_toolbar(&mut self, ui: &mut Ui, text: &str, in_book: bool, captions_in: Option<crate::thesis_bar::TopNote>, look: crate::thesis_bar::Look) -> Option<crate::thesis_bar::Request> {
        let at = self.caret_rect.or(self.vim_cursor_rect).map_or_else(|| ui.cursor().min, |r| r.left_bottom());
        let info = thesis_info(&self.grid, || self.selection_bytes(ui.ctx(), text), text, in_book, captions_in);
        self.thesis_bar.keys_at(ui, at, &info, look)
    }

    /// Is the list of a key of the thesis bar open?
    pub fn thesis_keys_open(&self) -> bool {
        self.thesis_bar.keys_open()
    }

    /// The key of a menu of the thesis bar (KEY-015, KEY-090): its list opens, where its entries make sense: not in a
    /// table cell, Part only where a part can be set.
    pub fn key_thesis_menu(&mut self, ctx: &egui::Context, menu: crate::thesis_bar::Menu, text: &str, in_book: bool) {
        if self.grid.cell.is_some() || menu == crate::thesis_bar::Menu::Part && !crate::thesis_bar::edit::part_applies(text, self.selection_bytes(ctx, text), in_book) {
            return;
        }
        self.bar.close_keys();
        self.thesis_bar.key_list(menu);
        self.request_focus = true;
    }

    /// Whether a table cell is edited in the grid (the thesis bar's buttons but the formula one are off then).
    pub fn in_cell(&self) -> bool {
        self.grid.cell.is_some()
    }

    /// The selection a button of the thesis bar was pressed on, as bytes of the note: where its question's answer goes.
    pub fn button_selection(&self, ctx: &egui::Context, text: &str) -> Range<usize> {
        self.selection_bytes(ctx, text)
    }

    /// Where the formula builder opens: the formula at the cursor of the note, or of the table cell being edited (EDIT-150).
    pub fn formula_place(&self, ctx: &egui::Context, text: &str) -> crate::formula_builder::Place {
        use crate::formula_builder::{Place, Target};
        match &self.grid.cell {
            Some(c) => Place::at(Target::Cell { table: c.table, row: c.row, col: c.col }, &c.buf, c.selection_bytes()),
            None => Place::at(Target::Note, text, self.selection_bytes(ctx, text)),
        }
    }

    /// The markdown of the cell `(table, row, col)` while it is edited in the grid: where Edit formula… of a formula in it finds it (EDIT-151).
    pub fn cell_text(&self, cell: (usize, usize, usize)) -> Option<String> {
        self.grid.cell.as_ref().filter(|c| (c.table, c.row, c.col) == cell).map(|c| c.buf.clone())
    }

    /// Do a change of the thesis bar to the note's text at the next frame, as one undo step (EDIT-131); `at` is the selection it was asked on.
    pub fn thesis_op(&mut self, op: crate::thesis_bar::edit::Op, at: Range<usize>) {
        self.thesis_request = Some((op, at));
    }

    /// The Insert of the formula builder (EDIT-150): in the note it is done at the next frame as one undo step; in a cell
    /// the cell's text is replaced (the cell stays edited when it still is).
    pub fn insert_formula(&mut self, ctx: &egui::Context, e: crate::formula_builder::Edit) {
        use crate::formula_builder::Target;
        match e.target.clone() {
            Target::Note => self.formula_request = Some(e),
            Target::Cell { table, row, col } => {
                self.grid.set_cell_text(ctx, self.id, (table, row, col), &e.result, e.range.start + e.with.len());
                self.table_edit = Some((table, crate::table::Change::Cell { row, col, text: e.result }));
            }
        }
        ctx.request_repaint();
    }

    /// Does the note's text (or the cell being edited) have the keyboard, or does no text field
    /// have it? Then the Alt keys of the note view are for the note (KEY-014).
    pub fn owns_keyboard(&self, ctx: &egui::Context) -> bool {
        !ctx.egui_wants_keyboard_input() || ctx.memory(|m| m.has_focus(self.id)) || self.grid.cell.is_some()
    }

    /// Does an open list of suggestions take keys now (KEY-089)?
    pub fn suggestions_take_keys(&self) -> bool {
        self.assist.takes_keys() || self.insert_keys_open()
    }

    /// Do a toolbar command to the text: one undo step (EDIT-021), the result selected, the keyboard
    /// back in the text box, and vim-lite in a mode that takes keys (EDIT-027). True when the text changed.
    fn apply_format(&mut self, ui: &Ui, text: &mut String, cmd: crate::format::Cmd, hist: &mut crate::undo::History) -> bool {
        self.request_focus = true;
        let sel = self.selection_bytes(ui.ctx(), text);
        let Some((new, r)) = crate::format::apply(cmd, text, sel) else { return false };
        self.commit(ui, text, new, r, hist);
        true
    }

    /// Put `new` in place of the text as one undo step, with `r` (bytes of `new`) selected and the keyboard back in the text box.
    fn commit(&mut self, ui: &Ui, text: &mut String, new: String, r: Range<usize>, hist: &mut crate::undo::History) {
        hist.checkpoint(text);
        *text = new;
        hist.checkpoint(text);
        self.select_after_change(ui, text, r);
    }

    /// Select `r` (bytes) after a change of the text by the program (vim-lite: its cursor goes to the start).
    fn select_after_change(&mut self, ui: &Ui, text: &str, r: Range<usize>) {
        let (cs, ce) = (markdown::byte_to_char(text, r.start), markdown::byte_to_char(text, r.end));
        let normal = self.vim_enabled && self.vim.mode != crate::vim::Mode::Insert;
        // normal mode has a cursor, not a selection
        let sel = if normal { (cs, cs) } else { (cs, ce) };
        self.last_selection = Some((sel.1, sel.0));
        self.keep_selection = Some((sel, 3));
        if normal {
            self.vim.reset(text, cs);
            self.vim_apply_cursor(ui, text);
        }
    }

    /// Do a change of the thesis bar (EDIT-131, EDIT-132) as one undo step. A change that leaves the text as it is (the jump to an
    /// existing block) only moves the selection. True when the text changed.
    fn apply_thesis(&mut self, ui: &Ui, text: &mut String, op: &crate::thesis_bar::edit::Op, sel: Range<usize>, hist: &mut crate::undo::History) -> bool {
        self.request_focus = true;
        let Some((new, r)) = crate::thesis_bar::edit::apply(op, text, sel) else { return false };
        if new == *text {
            self.select_after_change(ui, text, r);
            return false;
        }
        self.commit(ui, text, new, r, hist);
        true
    }

    /// The Insert of the formula builder in the note (EDIT-150): one undo step, the cursor behind the formula.
    fn apply_formula(&mut self, ui: &Ui, text: &mut String, e: &crate::formula_builder::Edit, hist: &mut crate::undo::History) -> bool {
        self.request_focus = true;
        if e.range.end > text.len() || !text.is_char_boundary(e.range.start) || !text.is_char_boundary(e.range.end) {
            return false;
        }
        let mut new = text.clone();
        new.replace_range(e.range.clone(), &e.with);
        let at = e.range.start + e.with.len();
        self.commit(ui, text, new, at..at, hist);
        true
    }

    /// The one-click fix of the malformed label that starts at byte `at` (EDIT-199): the caption after the embed goes
    /// into the link (`![[a.svg|Caption]]{#fig:caption}`), as one undo step; the cursor stands behind the label. The label is
    /// found again in the text as it is now, so a text that changed since the peek is not fixed by a stale range. True when
    /// the text changed.
    fn apply_label_fix(&mut self, ui: &Ui, text: &mut String, at: usize, hist: &mut crate::undo::History) -> bool {
        let Some((range, to)) = markdown::citations::malformed_labels(text).into_iter().find(|m| m.range.start == at).and_then(|m| m.fix) else { return false };
        let mut new = text.clone();
        new.replace_range(range.clone(), &to);
        hist.checkpoint(text);
        let before = std::mem::replace(text, new);
        let cursor = CCursorRange::one(CCursor::new(markdown::byte_to_char(text, range.start + to.len())));
        hist.checkpoint(text);
        self.record_edit(ui.ctx(), &before, text, cursor);
        self.last_cursor = None;
        // the click on the button took the keyboard from the text box: give it back
        ui.ctx().memory_mut(|m| m.request_focus(self.id));
        ui.ctx().request_repaint();
        true
    }

    /// Put `links` into the text of the note `rel` at the next frame: at the char index `at` of the text, or at the cursor when none (EDIT-210, EDIT-217).
    pub fn insert_links(&mut self, rel: &Path, at: Option<usize>, links: String) {
        self.link_request = Some(LinkEdit { rel: rel.to_path_buf(), at: at.map(|at| (at, self.win.text().to_string())), links });
    }

    /// Put the text of a template into the note at the next frame, in place of the bytes `replace` (the selection it was started on)
    /// and with the cursor at `cursor` (a byte of `text`), as one undo step (TPL-012). `seen` is the note `replace` was taken from.
    pub fn insert_template(&mut self, (rel, seen): (&Path, &str), replace: Range<usize>, text: String, cursor: usize) {
        self.template_request = Some(TemplateEdit { rel: rel.to_path_buf(), replace, text, cursor, front: None, seen: seen.to_string() });
    }

    /// [`insert_template`](Self::insert_template) that also replaces the first `front` bytes of the note (its front matter) with the new
    /// front matter, as the same undo step (TPL-080). `replace` is a range of the note as it is, and lies behind the front matter.
    pub fn insert_template_merged(&mut self, (rel, seen): (&Path, &str), replace: Range<usize>, text: String, cursor: usize, front: (usize, String)) {
        self.template_request = Some(TemplateEdit { rel: rel.to_path_buf(), replace, text, cursor, front: Some(front), seen: seen.to_string() });
    }

    /// The text char index under the pointer `p` in the text of the last frame; the end of the text below it (EDIT-210).
    pub fn char_at(&self, p: Pos2) -> Option<usize> {
        self.view.as_ref().map(|v| v.char_at(p))
    }

    /// The galley of the last frame and where it is on the screen (tests).
    #[cfg(test)]
    pub(crate) fn last_layout(&self) -> Option<(Arc<Galley>, Pos2)> {
        self.view.as_ref().map(|v| (v.galley().clone(), v.pos()))
    }

    /// Insert the links at their place (the cursor when none) as one undo step, with the cursor behind them (EDIT-210, EDIT-214). A note that changed
    /// since the drop takes them only when the place is certain (EDIT-509).
    fn apply_links(&mut self, ui: &Ui, text: &mut String, LinkEdit { at, links, rel: _ }: &LinkEdit, hist: &mut crate::undo::History) -> bool {
        self.request_focus = true;
        let byte = match at {
            None => self.selection_bytes(ui.ctx(), text).end,
            Some((c, seen)) => match carried(seen, text, markdown::char_to_byte(seen, *c)) {
                Some(byte) => byte,
                None => {
                    self.refused = Some(crate::i18n::tr("insert-changed"));
                    return false;
                }
            },
        };
        let links = markdown::fit_to_row(text, byte, links);
        let Some(new) = crate::file_drag::links::insert_at(text, byte, &links) else { return false };
        let end = byte + new.len() - text.len();
        let before = text.clone();
        self.commit(ui, text, new, end..end, hist);
        // a step of its own for the text box's Ctrl+Z: all the links together
        let cursor = CCursor::new(markdown::byte_to_char(text, end));
        self.record_edit(ui.ctx(), &before, text, CCursorRange::one(cursor));
        true
    }

    /// Do the insertion of a template (TPL-012) as one undo step: `ins` replaces `replace` and the cursor stands `cursor` bytes into it. A note that
    /// changed since the request takes it only when nothing but the properties changed and they are not to be replaced (EDIT-509).
    fn apply_template(&mut self, ui: &Ui, text: &mut String, req: TemplateEdit, hist: &mut crate::undo::History) -> bool {
        self.request_focus = true;
        let TemplateEdit { replace, text: ins, cursor, front, seen, rel: _ } = req;
        let place = if front.is_some() && *text != seen { None } else { carried(&seen, text, replace.start).zip(carried(&seen, text, replace.end)) };
        let Some((start, end)) = place else {
            self.refused = Some(crate::i18n::tr("insert-changed"));
            return false;
        };
        let replace = start..end;
        // the front matter that is replaced is at the top: the text goes behind it
        let (old_front, new_front) = front.map_or((0, String::new()), |(n, f)| (n.min(text.len()), f));
        let fits = old_front <= replace.start && replace.start <= replace.end && replace.end <= text.len() && text.is_char_boundary(replace.start) && text.is_char_boundary(replace.end);
        let r = if fits {
            replace
        } else {
            let end = self.selection_bytes(ui.ctx(), text).end.max(old_front);
            end..end
        };
        let mut new = String::with_capacity(text.len() + ins.len() + new_front.len());
        new.push_str(&new_front);
        new.push_str(&text[old_front..r.start]);
        let from = new.len();
        new.push_str(&ins);
        new.push_str(&text[r.end..]);
        let mut at = from + cursor.min(ins.len());
        while !new.is_char_boundary(at) {
            at -= 1;
        }
        let before = text.clone();
        self.commit(ui, text, new, at..at, hist);
        let cursor = CCursor::new(markdown::byte_to_char(text, at));
        self.record_edit(ui.ctx(), &before, text, CCursorRange::one(cursor));
        true
    }

    /// The table cell being edited in the grid: (row, column) (testing aid).
    #[cfg(test)]
    pub(crate) fn editing_cell(&self) -> Option<(usize, usize)> {
        self.grid.cell.as_ref().map(|c| (c.row, c.col))
    }

    /// The cells of the block selected with Shift+arrow keys, as (row, column) (testing aid).
    #[cfg(test)]
    pub(crate) fn selected_cells(&self) -> Vec<(usize, usize)> {
        self.grid.cell.as_ref().and_then(|c| c.block).map_or(vec![], |b| b.cells())
    }

    /// The id of the box of the cell being edited (testing aid).
    #[cfg(test)]
    pub(crate) fn cell_box_id(&self) -> egui::Id {
        crate::table_grid::TableGrid::cell_id(self.id)
    }

    /// Is a cell of a table grid being edited, or a block of cells selected? The grid then has
    /// the keyboard even when no widget has it (NAV-037).
    pub fn grid_has_keyboard(&self) -> bool {
        self.grid.cell.is_some()
    }

    /// Is the `[!` file picker popup on screen?
    pub fn picker_visible(&self) -> bool {
        self.assist.picker_visible()
    }

    /// Short description of the picker state (testing aid).
    pub fn debug_state(&self) -> String {
        self.assist.debug_state()
    }

    /// The raw lines of the markdown preview for this frame.
    fn preview_lines(&mut self, ui: &Ui, text: &str) -> Range<usize> {
        let focused = ui.ctx().memory(|m| m.has_focus(self.id));
        let sel = focused.then(|| self.selection_in(ui.ctx(), text)).flatten();
        let want = crate::editor_preview::raw_lines_by(|b| self.line_at(text, b), sel, self.preview_raw_lines as usize);
        if want != self.preview_raw && ui.input(|i| i.pointer.primary_down() || i.pointer.primary_released()) {
            // a click or drag must not move the text under the pointer; catch up afterwards
            ui.ctx().request_repaint();
        } else {
            self.preview_raw = want;
        }
        self.preview_raw.clone()
    }

    /// Typing goes into the text (vim-lite off, or in insert mode).
    fn typing(&self) -> bool {
        !self.vim_enabled || self.vim.mode == crate::vim::Mode::Insert
    }

    /// Ctrl+O (`back`) or Ctrl+I: vim's jump list goes back or forward in this frame's keys (EDIT-303).
    pub(crate) fn request_jump(&mut self, back: bool) {
        self.jump_requests.push(back);
    }

    /// This editor has the keyboard in vim normal mode, not typing a `:` or `/` command: the
    /// keys of the "Editor normal mode" scope (EDIT-015) are looked up before vim sees them.
    pub fn vim_normal_keys(&self, ctx: &egui::Context) -> bool {
        self.vim_enabled && self.vim.mode == crate::vim::Mode::Normal && !self.vim.typing_command() && ctx.memory(|m| m.has_focus(self.id))
    }

    /// The note of the entry vim's keys are on in a query block that keeps its result drawn, and the row of it: what
    /// Shift+K peeks (QUERY-036).
    pub fn query_peek(&self, text: &str, rel: &Path) -> Option<(crate::link_preview::Target, Rect)> {
        let line = crate::editor_preview::line_of(text, markdown::char_to_byte(text, self.vim.cursor));
        self.query.peek_target(text, line, rel)
    }

    /// The vim mode (or command) for the status bar, while this editor has the keyboard.
    pub fn vim_status(&self) -> Option<String> {
        (self.vim_enabled && self.vim_was_focused).then(|| self.vim.status())
    }

    fn text_cursor(&self, ui: &Ui) -> Option<(usize, usize)> {
        self.selection(ui.ctx()).map(|r| (r.primary.index.0, r.secondary.index.0))
    }

    /// Put vim's cursor or selection into the text box.
    /// The cursor was put somewhere (a jump, a click on the card of the front matter): vim's cursor goes there in the same frame, so
    /// that nothing reads the old place (EDIT-084); a selection of vim's ends. In insert mode the box's cursor is the one that counts.
    fn vim_goes_along(&mut self, text: &str, cursor: usize) {
        if !self.vim_enabled || self.vim.mode == crate::vim::Mode::Insert {
            return;
        }
        if self.vim.visual() {
            self.vim.reset(text, cursor);
        } else {
            self.vim.move_to(text, cursor);
        }
    }

    fn vim_apply_cursor(&mut self, ui: &Ui, text: &str) {
        let range = if self.vim.visual() {
            let (a, b) = self.vim.selection(text);
            // the cursor is drawn at the moving end
            if self.vim.cursor >= self.vim.anchor() {
                CCursorRange::two(CCursor::new(a), CCursor::new(b))
            } else {
                CCursorRange::two(CCursor::new(b), CCursor::new(a))
            }
        } else {
            CCursorRange::one(CCursor::new(self.vim.cursor))
        };
        self.set_selection(ui.ctx(), range);
        self.vim_expected = Some((range.primary.index.0, range.secondary.index.0));
    }

    /// Vim-lite for this frame: outside insert mode every key goes to vim instead of the text.
    /// Returns true when the text changed.
    fn vim_frame(&mut self, ui: &mut Ui, text: &mut String, hist: &mut crate::undo::History) -> bool {
        use crate::vim::{Effects, Mode, VimKey};
        let jump_keys: Vec<VimKey> = std::mem::take(&mut self.jump_requests).into_iter().map(|back| if back { VimKey::JumpBack } else { VimKey::JumpForward }).collect();
        let focused = ui.ctx().memory(|m| m.has_focus(self.id));
        let now = ui.input(|i| i.time);
        if focused && !self.vim_was_focused {
            // the note got the keyboard: normal mode (a blink of lost focus keeps insert mode)
            let blink = self.vim.mode == Mode::Insert && self.vim_lost_at.is_some_and(|t| now - t < 0.5);
            if !blink {
                hist.checkpoint(text);
                let cur = self.text_cursor(ui).map(|c| c.0).unwrap_or(0);
                self.vim.reset(text, cur);
                self.vim_apply_cursor(ui, text);
            }
        }
        if !focused && self.vim_was_focused {
            self.vim_lost_at = Some(now);
        }
        self.vim_was_focused = focused;
        if !focused {
            return false;
        }
        if self.vim.mode == Mode::Insert {
            // Esc back to normal mode (an open popup took its Esc already, above)
            // (a picture shown fullscreen takes this Esc first, KEY-062)
            if !self.assist.is_open() && !self.assist.picker_visible() && self.embeds.full.is_none() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                let cur = self.text_cursor(ui).map(|c| c.0).unwrap_or(0);
                self.vim.leave_insert(text, cur, self.esc_cursor);
                self.vim_apply_cursor(ui, text);
            }
            return false;
        }
        // where the text box has the cursor: a click there moves vim's cursor (and ends visual)
        if let Some(tc) = self.text_cursor(ui) {
            if Some(tc) != self.vim_expected {
                if self.vim.visual() {
                    self.vim.reset(text, tc.0);
                } else {
                    self.vim.move_to(text, tc.0);
                }
                self.vim_apply_cursor(ui, text);
            }
        }
        // take every key that would type or move in the text box; Ctrl/Alt chords stay
        let paste_pending = self.vim.paste_pending;
        let typing_command = self.vim.typing_command();
        // a picture shown fullscreen takes the Esc (KEY-062)
        let fullscreen = self.embeds.full.is_some();
        let (mut keys, pastes) = take_vim_events(ui, paste_pending, typing_command, fullscreen);
        // Ctrl+O and Ctrl+I came from the app's key map (EDIT-303): before the typed keys of this frame
        keys.splice(0..0, jump_keys);
        let mut fx = Effects::default();
        for p in pastes {
            self.vim.paste(&p, text, &mut fx);
        }
        let mut typed_after = String::new();
        for k in keys {
            if self.vim.mode == Mode::Insert {
                // keys after `i` in the same frame are typed (scripted input sends them together)
                if let VimKey::Char(ch) = k {
                    typed_after.push(ch);
                }
                continue;
            }
            // the block of a query the cursor is in stays drawn: j, k and Enter go along its entries (QUERY-036)
            if !self.vim.visual() && !self.vim.pending() && !self.vim.typing_command() {
                let line = crate::editor_preview::line_of(text, markdown::char_to_byte(text, self.vim.cursor));
                match self.query.key(&k, text, line) {
                    query_ui::Key::Pass => {}
                    query_ui::Key::Taken => continue,
                    query_ui::Key::Leave(down) => {
                        if let Some(c) = self.query.leave(text, line, down) {
                            self.vim.set_cursor(text, c);
                            fx.moved = true;
                        }
                        continue;
                    }
                }
            }
            self.vim.key(k, text, hist, &mut fx);
        }
        if let Some(c) = fx.copy.take() {
            ui.ctx().copy_text(c);
        }
        if fx.request_paste {
            crate::media::clipboard::request_paste(ui.ctx());
        }
        self.vim_apply_cursor(ui, text);
        self.vim_follow = fx.follow_link;
        if !typed_after.is_empty() {
            ui.input_mut(|i| i.events.push(egui::Event::Text(typed_after)));
        }
        if fx.moved || fx.changed {
            self.vim_scroll = Some(self.vim.cursor);
        }
        if fx.jumped {
            // a jump into a folded callout opens it (EDIT-160)
            self.queue_open_at_char(text, self.vim.cursor);
        }
        if fx.fold.is_some() {
            self.fold.request = fx.fold;
        }
        if self.vim.mode != Mode::Insert {
            // no input method outside insert mode: keys must arrive as they are
            ui.ctx().output_mut(|o| o.ime = None);
        }
        fx.changed
    }

    /// Pasted files are copied into the vault by the window (MEDIA-033); a pasted picture becomes a link to the file saved in the media folder
    /// (EDIT-019): the paste event is turned into a paste of the link, so the text box (or vim's `p`) puts it in as any other paste. Other pastes
    /// are left alone.
    fn paste_media(&mut self, ui: &mut Ui, vault: &Vault, text: &str, rel: &Path, in_row: &dyn Fn() -> bool) -> Option<EditorAction> {
        let said = if std::mem::take(&mut self.paste_markdown) { self.paste_markdown_now(ui, vault, crate::media::clipboard_html) } else { None };
        if ui.ctx().memory(|m| m.has_focus(self.id)) {
            if let Some(files) = crate::media::clipboard::claim_files(ui.ctx()) {
                self.paste_files(ui, text, rel, files);
            }
        }
        self.paste_media_with(ui, vault, text, rel, in_row, crate::media::clipboard_image).or(said)
    }

    /// A pasted text that names files is not pasted yet: the window asks what to do with it (EDIT-019). The place of the paste is the one that
    /// every answer uses.
    fn ask_paths(&mut self, ui: &Ui, text: &str, rel: &Path, pasted: String, files: Vec<std::path::PathBuf>) {
        let at = self.paste_range(ui, text);
        let linewise = self.vim_enabled && self.vim.paste_pending;
        let (text_at, put) = if linewise {
            let (chars, put) = self.vim.paste_spot(&pasted, text);
            let byte = markdown::char_to_byte(text, chars);
            (byte..byte, put)
        } else {
            (at.clone(), pasted)
        };
        let to = crate::media::paste_in::To::Note { rel: rel.to_path_buf(), text: text.to_string(), at, line: linewise };
        let text = crate::media::paste_in::Insert { before: text.to_string(), at: text_at, line: false, links: vec![put] };
        crate::media::clipboard::ask(ui.ctx(), crate::media::paste_in::Question { files, to, text });
    }

    /// The selection (or cursor) in bytes; the end of the text without one.
    fn paste_range(&self, ui: &Ui, text: &str) -> Range<usize> {
        let (a, b) = self.selection(ui.ctx()).map_or((text.chars().count(), text.chars().count()), |c| {
            let (a, b) = (c.primary.index.0, c.secondary.index.0);
            (a.min(b), a.max(b))
        });
        markdown::char_to_byte(text, a)..markdown::char_to_byte(text, b)
    }

    /// Hand the pasted files to the window, which copies them and puts their links where the cursor is now.
    fn paste_files(&mut self, ui: &Ui, text: &str, rel: &Path, files: Vec<std::path::PathBuf>) {
        let at = self.paste_range(ui, text);
        // vim's `p` puts a link on a line of its own below the cursor line (as it does with a line of text)
        let line = self.vim_enabled && std::mem::take(&mut self.vim.paste_pending);
        let to = crate::media::paste_in::To::Note { rel: rel.to_path_buf(), text: text.to_string(), at, line };
        crate::media::clipboard::submit(ui.ctx(), crate::media::paste_in::Request { item: crate::media::paste_in::Item::Files(files), to });
    }

    /// Paste as Markdown (CLIP-056): the clipboard's web page, through the converter of the clips, is pasted at the
    /// cursor as text (a paste event, so the text box, undo and vim's `p` treat it as any other paste). Says what is
    /// wrong when there is no web page on the clipboard.
    fn paste_markdown_now(&mut self, ui: &mut Ui, vault: &Vault, clipboard_html: impl Fn() -> Option<String>) -> Option<EditorAction> {
        if !ui.ctx().memory(|m| m.has_focus(self.id)) {
            return None;
        }
        let Some(html) = clipboard_html().filter(|h| !h.trim().is_empty()) else {
            return Some(EditorAction::Pasted("The clipboard has no web page text to paste as Markdown".into()));
        };
        // pictures of the page that are in its text are saved into the vault: that is the one write of this paste (SYNC-147)
        let mut tree = None;
        if html.contains("data:") && !crate::media::take_tree(&mut tree, &vault.root) {
            return Some(EditorAction::Pasted(crate::i18n::tr("paste-tree-busy")));
        }
        match crate::clip::paste_markdown(tree.as_ref(), &html, &vault.root, crate::time::now()) {
            Ok(md) if md.is_empty() => Some(EditorAction::Pasted("The clipboard's web page has no text to paste".into())),
            Ok(md) => {
                ui.input_mut(|i| i.events.push(egui::Event::Paste(md)));
                None
            }
            Err(e) => Some(EditorAction::Pasted(format!("Could not paste as Markdown: {e}"))),
        }
    }

    /// `paste_media` with the clipboard's picture given: a pasted text that is only an `<img>` tag
    /// (a picture copied in a browser) is replaced by that picture if the clipboard has one.
    fn paste_media_with(&mut self, ui: &mut Ui, vault: &Vault, text: &str, rel: &Path, in_row: &dyn Fn() -> bool, clipboard_image: impl Fn() -> Option<Result<egui::ColorImage, String>>) -> Option<EditorAction> {
        if !ui.ctx().memory(|m| m.has_focus(self.id)) {
            return None;
        }
        // vim's `p` puts a link on a line of its own below the cursor line (as it does with a line of text)
        let linewise = self.vim_enabled && self.vim.paste_pending;
        let date = crate::media::local_date();
        let mut messages: Vec<String> = Vec::new();
        let mut named: Option<(String, Vec<std::path::PathBuf>)> = None;
        // the lock on the vault's files, tried once and only for a paste that writes (SYNC-147): a plain text is pasted whatever the lock is doing
        let mut tree: Option<crate::git::TreeGuard> = None;
        let mut busy = false;
        ui.input_mut(|i| {
            i.events.retain_mut(|e| {
                if let egui::Event::Paste(t) = e {
                    if crate::media::is_lone_img_tag(t) {
                        match clipboard_image() {
                            Some(Ok(img)) => *e = egui::Event::PasteImage(std::sync::Arc::new(img)),
                            Some(Err(err)) => {
                                messages.push(format!("Could not paste the picture: {err}"));
                                return false;
                            }
                            None => {}
                        }
                    }
                }
                let link = match e {
                    egui::Event::PasteImage(_) if !crate::media::take_tree(&mut tree, &vault.root) => {
                        busy = true;
                        return false;
                    }
                    egui::Event::PasteImage(img) => match crate::media::paste_image_to_link(tree.as_ref().expect("taken in the arm above"), &vault.root, img, date) {
                        Ok(link) => {
                            messages.push("Saved the pasted picture to the media folder".into());
                            Some(link)
                        }
                        Err(err) => {
                            messages.push(format!("Could not paste the picture: {err}"));
                            return false;
                        }
                    },
                    // a text that names files is held until the person has said what to do with it
                    egui::Event::Paste(t) if named.is_none() => match crate::media::pasted_paths(t).filter(|p| crate::media::may_be_files(p)) {
                        Some(files) => {
                            named = Some((std::mem::take(t), files));
                            return false;
                        }
                        None => None,
                    },
                    _ => None,
                };
                if let Some(mut link) = link {
                    // (vim's own line below the cursor is no row)
                    if !linewise && in_row() {
                        link = markdown::escape_bars(&link);
                    }
                    if linewise {
                        link.push('\n');
                    }
                    *e = egui::Event::Paste(link);
                }
                true
            })
        });
        drop(tree);
        if let Some((pasted, files)) = named {
            self.ask_paths(ui, text, rel, pasted, files);
        }
        if busy {
            messages.push(crate::i18n::tr("paste-tree-busy"));
        }
        (!messages.is_empty()).then(|| EditorAction::Pasted(messages.join(". ")))
    }

    /// A pasted text with headings, all `##` or deeper, is not pasted yet: the editor asks the app
    /// whether to lift them (EDIT-038). Text without headings or with a `#` is left alone, and so is every paste
    /// into a `note` whose headings carry meaning (a board, a chat note).
    fn hold_paste_without_h1(&mut self, ui: &mut Ui, note: &str) -> Option<EditorAction> {
        if !ui.ctx().memory(|m| m.has_focus(self.id)) || (self.vim_enabled && self.vim.paste_pending) || markdown::headings_are_structure(note) {
            return None;
        }
        let mut held = None;
        ui.input_mut(|i| {
            i.events.retain(|e| match e {
                egui::Event::Paste(t) if held.is_none() && markdown::lift_headings(t).is_some() => {
                    held = Some(t.clone());
                    false
                }
                _ => true,
            })
        });
        held.map(EditorAction::AskLiftHeadings)
    }

    /// The wiki link (with whether its note exists) or else the web link at a byte of the text;
    /// embedded images (`is_image` says which ranges are drawn as one) are not links.
    fn link_at(&mut self, (text, vault, rel): (&str, &Vault, &Path), byte: usize, is_image: &dyn Fn(&Range<usize>) -> bool) -> (Option<(LinkSpan, bool)>, Option<crate::lists::WebLink>) {
        let link = self.win.links(text, byte..byte + 1, vault, rel).into_iter().find(|(l, _)| l.range.contains(&byte) && !is_image(&l.range));
        let web = if link.is_none() { self.win.web_links(text, byte..byte + 1).into_iter().find(|w| w.range.contains(&byte)) } else { None };
        (link, web)
    }

    /// `gt` in vim normal mode, or the key "follow the link under the cursor": the click's action for the link there (EDIT-023).
    fn keyed_follow(&mut self, (text, vault, rel): (&str, &Vault, &Path), is_image: &dyn Fn(&Range<usize>) -> bool) -> Option<EditorAction> {
        let by_vim = std::mem::take(&mut self.vim_follow).then_some(self.vim.cursor);
        let at = by_vim.or(self.follow_at.take().map(|f| f.0))?;
        let (link, web) = self.link_at((text, vault, rel), markdown::char_to_byte(text, at), is_image);
        Self::follow_action(link.as_ref(), web.as_ref(), false)
    }

    /// The menus of a formula and of a link to the Paperless server: a right click on a formula opens its menu at the pointer
    /// (EDIT-151), the menu key the one of what the cursor is in, below the cursor (UX-003).
    fn note_menus(&mut self, ctx: &egui::Context, view: &View, (text, vault, rel): (&str, &Vault, &Path), (resp, cursor): (&egui::Response, Option<CCursorRange>), (right_click, marks): (Option<Pos2>, &[MathMark])) {
        use crate::clickable::menu_key;
        if let Some((p, hit)) = right_click.and_then(|p| math_mark_hit(marks, view, resp.rect.right(), p).map(|h| (p, h))) {
            crate::formula_menu::open(ctx, p, rel, hit);
        }
        // (the searches below read the text: only for a frame with the key)
        let Some(cursor) = cursor.filter(|_| resp.has_focus() && menu_key::pressed(ctx)) else { return };
        #[cfg(test)]
        MENU_SEARCHES.with(|c| c.set(c.get() + 1));
        let byte = self.byte_of_char(text, cursor.primary.index.0);
        let Some(pos) = view.byte_rect(byte).map(|r| r.left_bottom()) else { return };
        let (_, web) = self.link_at((text, vault, rel), byte, &|_| false);
        if let Some(web) = web.filter(|w| crate::dms::links::recognise_in(ctx, &w.url).is_some()) {
            if menu_key::take(ctx) {
                crate::dms::links::open_menu_by_key(ctx, pos, rel, &web.url);
            }
        } else if self.raw_table_menu(ctx, pos, (text, byte, rel), &|l| vault.exists(&l.target, Some(rel))) {
            // (a cell of a table has its own menu, with the entries of its formula)
        } else if let Some(hit) = crate::formula_menu::hit_at_byte(text, byte, crate::math::svg::embedded) {
            if menu_key::take(ctx) {
                crate::formula_menu::open_by_key(ctx, pos, rel, hit);
            }
        }
    }

    /// The caption of an embed shown inside the editor (EDIT-053), one line of muted text below
    /// `art` (the picture's rectangle), shortened to the room it has. A click on it opens the
    /// link's target. `outside` is None for a file of the vault, else whether the outside file is
    /// there: the caption says on hover that it is not synced (MEDIA-023), and of a file that is
    /// there it has "Copy into the vault" at its right end (MEDIA-021).
    fn paint_caption(ui: &mut Ui, link: &LinkSpan, art: Rect, (base_size, max_w): (f32, f32), id: egui::Id, outside: Option<bool>, numbered: Option<&str>) -> Option<EditorAction> {
        let size = crate::caption::size(base_size);
        let font = egui::FontId::proportional(size);
        let width = |t: &str, ui: &Ui| ui.painter().layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE).size().x;
        // the action has its room at the right end of the line: a narrow picture's line is as wide as the caption and the action need
        let copy = (outside == Some(true)).then(|| ui.painter().layout_no_wrap(crate::media::outside::COPY_LABEL.to_string(), font.clone(), theme::palette().muted));
        let reserved = copy.as_ref().map_or(0.0, |g| g.size().x + 10.0);
        let room = art.width().max(160.0 + reserved).min(max_w);
        let said = crate::caption::text(link);
        let said = numbered.map_or(said.clone(), |n| format!("{n}: {said}"));
        let shown = crate::caption::fit(&said, (room - reserved).max(40.0), |t| width(t, ui));
        let galley = ui.painter().layout_no_wrap(shown, font, theme::palette().muted);
        let rect = Rect::from_min_size(Pos2::new(art.min.x, art.max.y + crate::caption::GAP), galley.size());
        // click and drag, as the player's controls: the text box under it would take a plain click
        let mut resp = crate::clickable::pointer(ui.interact(rect, id, egui::Sense::click_and_drag()));
        crate::clickable::focus_ring(ui, &resp);
        if outside.is_some() {
            resp = resp.on_hover_text(crate::media::outside::NOT_SYNCED);
        }
        let hovered = resp.hovered();
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let colour = if hovered { theme::palette().link } else { theme::palette().muted };
        ui.painter().with_clip_rect(ui.clip_rect()).galley(rect.min, galley, colour);
        let mut action = resp.clicked().then(|| EditorAction::OpenLink { target: link.target.clone(), heading: link.heading.clone(), new_tab: false, at: Some(link.range.start) });
        if let Some(g) = copy {
            let rect = Rect::from_min_size(Pos2::new(art.min.x + room - g.size().x, art.max.y + crate::caption::GAP), g.size());
            let button = ui.interact(rect, id.with("copy-into-vault"), egui::Sense::click_and_drag());
            let button = crate::clickable::ringed(ui, button);
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, crate::media::outside::COPY_LABEL));
            let button = button.on_hover_text("Copy the file into the vault, in the media folder, and link the copy. Files outside the vault are not synced.");
            if button.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let colour = if button.hovered() { theme::palette().link } else { theme::palette().muted };
            ui.painter().with_clip_rect(ui.clip_rect()).galley(rect.min, g, colour);
            if button.clicked() {
                action = Some(EditorAction::CopyOutside(link.target.clone()));
            }
        }
        action
    }

    /// What the pointer on a web address says: the lines of the card of an address an add-on knows (FRG-206; none for any other), and the words under them about what a click does.
    fn web_card(url: &str, ctrl_to_follow: bool) -> (Vec<String>, String) {
        let card = crate::link_chip::card(url);
        let hint = match (card.is_empty(), ctrl_to_follow) {
            (false, true) => crate::i18n::tr("link-chip-hint-editor-ctrl"),
            (false, false) => crate::i18n::tr("link-chip-hint-editor"),
            (true, true) => "Ctrl+click to open in your browser".to_string(),
            (true, false) => "Click to open in your browser · Ctrl+click to edit".to_string(),
        };
        (card, hint)
    }

    /// The pointer on the web link `w` of the text, drawn in the row `at.0` with the pointer at `at.1`: its stay opens the card of the address when
    /// it has one (EXT-438), else the tooltip says what a click does. True for a document of the vault's Paperless server, which has a preview in
    /// the tooltip and a menu (DMS-058, DMS-059).
    fn web_hover(resp: &egui::Response, at: (Option<Rect>, f32), w: &crate::lists::WebLink, ctrl_to_follow: bool) -> bool {
        // a link to a calendar event says what and when it is; nothing is fetched (CAL-056)
        if crate::event_link::is_address(&w.url) {
            let hint = if ctrl_to_follow { crate::i18n::tr("calendar-link-hint-ctrl") } else { crate::i18n::tr("calendar-link-hint") };
            resp.clone().on_hover_ui_at_pointer(|ui| {
                crate::event_link::hover_ui(ui, &w.url);
                ui.label(egui::RichText::new(hint).color(theme::palette().muted));
            });
            return false;
        }
        if let Some(row) = at.0 {
            let anchor = Rect::from_min_max(Pos2::new(at.1, row.min.y), Pos2::new(at.1, row.max.y));
            crate::link_preview::report_hover(&resp.ctx, crate::link_preview::Hover { target: crate::link_preview::Target::Web { url: w.url.clone() }, anchor });
        }
        let (card, hint) = Self::web_card(&w.url, ctrl_to_follow);
        let paperless = crate::dms::links::recognise_in(&resp.ctx, &w.url);
        if !crate::link_preview::card_is_open(&resp.ctx, &w.url) {
            resp.clone().on_hover_ui_at_pointer(|ui| {
                if let Some(doc) = &paperless {
                    crate::dms::links::preview_ui(ui, &crate::dms::links::peek_in(ui.ctx(), doc), &w.label);
                }
                crate::link_chip::card_ui(ui, &card, &w.url);
                ui.label(egui::RichText::new(hint).color(theme::palette().muted));
            });
        }
        paperless.is_some()
    }

    /// What following a link does: the one place a click and `gt` (EDIT-023) share.
    fn follow_action(link: Option<&(LinkSpan, bool)>, web: Option<&crate::lists::WebLink>, new_tab: bool) -> Option<EditorAction> {
        match (web, link) {
            // (an address an add-on knows opens there; with Shift or the middle button, as a link of a note opens in a new tab, it opens the browser)
            (Some(w), _) if !new_tab && crate::link_chip::chip(&w.url).is_some() => Some(EditorAction::OpenChip(w.url.clone())),
            (Some(w), _) => Some(EditorAction::OpenUrl(w.url.clone())),
            (None, Some((l, _))) => Some(EditorAction::OpenLink { target: l.target.clone(), heading: l.heading.clone(), new_tab, at: Some(l.range.start) }),
            (None, None) => None,
        }
    }

    /// The copies of outside media are in the vault: point the note's links at them (MEDIA-021).
    /// One step of its own for Ctrl+Z, and the cursor and the selection move with the text as they
    /// do when a link is resized (EDIT-052). True when a link changed.
    fn apply_relink(&mut self, ui: &Ui, text: &mut String, hist: &mut crate::undo::History, done: &[(String, std::path::PathBuf)]) -> bool {
        let Some(r) = crate::media::copy_in::relink(text, done) else { return false };
        hist.checkpoint(text);
        let before = std::mem::replace(text, r.text);
        let at = |c: CCursor| CCursor::new(r.changes.iter().rev().fold(c.index.0, |at, (range, len)| after_relink(at, range, *len)));
        let cursor = self.selection(ui.ctx()).map_or(CCursorRange::one(CCursor::new(before.chars().count())), |c| CCursorRange::two(at(c.primary), at(c.secondary)));
        if let Some((a, b)) = self.last_selection.as_mut() {
            (*a, *b) = (at(CCursor::new(*a)).index.0, at(CCursor::new(*b)).index.0);
        }
        hist.checkpoint(text);
        self.record_edit(ui.ctx(), &before, text, cursor);
        self.last_cursor = None;
        true
    }

    /// The files of a paste are in the vault: put their links where the paste was made (MEDIA-033), as one step of its own for Ctrl+Z. The
    /// cursor goes behind them when it was at that place, else it moves with the text.
    pub(super) fn apply_insert(&mut self, ui: &Ui, text: &mut String, hist: &mut crate::undo::History, insert: &crate::media::paste_in::Insert) -> bool {
        let selection = self.selection(ui.ctx());
        let at_end = text.chars().count();
        let cursor = selection.map_or(at_end, |c| c.primary.index.0);
        let placed = insert.place(text, markdown::char_to_byte(text, cursor));
        let range = markdown::byte_to_char(text, placed.at.start)..markdown::byte_to_char(text, placed.at.end);
        let len = placed.text.chars().count();
        let at = |c: usize| if c >= range.start && c <= range.end { range.start + len } else { after_relink(c, &range, len) };
        let new_cursor = selection.map_or(CCursorRange::one(CCursor::new(range.start + len)), |c| CCursorRange::two(CCursor::new(at(c.primary.index.0)), CCursor::new(at(c.secondary.index.0))));
        hist.checkpoint(text);
        let before = text.clone();
        text.replace_range(placed.at, &placed.text);
        hist.checkpoint(text);
        self.record_edit(ui.ctx(), &before, text, new_cursor);
        self.last_cursor = None;
        true
    }

    /// Change the table with this number in the note (EDIT-025, EDIT-030, EDIT-031). With `step`
    /// the change is one undoable step of its own; without, it is part of the editing of a cell,
    /// whose step starts before its first change (and is made when it ends). The cursor stays
    /// where it was in the text: what moved is the text behind the table.
    fn apply_table_edit(&mut self, ui: &Ui, text: &mut String, hist: &mut crate::undo::History, n: usize, change: &crate::table::Change, step: bool) -> bool {
        let Some(b) = crate::table::find_tables(text).into_iter().nth(n) else { return false };
        let r = crate::table::byte_range(text, &b.lines);
        let Some(new) = crate::table::change_block(&text[r.clone()], b.has_meta, &b.meta, change) else { return false };
        if new == text[r.clone()] {
            return false;
        }
        if step {
            hist.checkpoint(text);
        } else if let Some(c) = self.grid.cell.as_mut().filter(|c| c.before.is_none()) {
            hist.checkpoint(text);
            c.before = Some(text.clone());
        }
        let before = text.clone();
        let (end, grown) = (markdown::byte_to_char(text, r.end), new.chars().count() as isize - text[r.clone()].chars().count() as isize);
        text.replace_range(r, &new);
        // the cursor stays where it was in the text: what moved is the text behind the table
        let at = |c: CCursor| if c.index.0 >= end { CCursor::new((c.index.0 as isize + grown).max(0) as usize) } else { c };
        let cursor = self.selection(ui.ctx()).map_or(CCursorRange::one(CCursor::new(markdown::byte_to_char(&before, before.len()))), |r| CCursorRange::two(at(r.primary), at(r.secondary)));
        if step {
            hist.checkpoint(text);
            self.record_edit(ui.ctx(), &before, text, cursor);
        } else {
            self.set_selection(ui.ctx(), cursor);
        }
        self.last_cursor = None;
        true
    }

    /// The editing of a cell ended (EDIT-030): everything it typed becomes one undo step.
    fn end_cell_edit(&mut self, ui: &Ui, text: &str, hist: &mut crate::undo::History, before: Option<String>, give_back: bool) {
        if let Some(b) = before.filter(|b| b != text) {
            hist.checkpoint(text);
            let cursor = self.selection(ui.ctx()).unwrap_or(CCursorRange::one(CCursor::new(0)));
            self.record_edit(ui.ctx(), &b, text, cursor);
        }
        if give_back {
            ui.ctx().memory_mut(|m| m.request_focus(self.id));
        }
    }

    /// Make a change that the program made to the text (not the person typing it) a step of its
    /// own in the text box's undo history (Ctrl+Z, Ctrl+Y): the text before it and the text after
    /// it become undo points, so the change neither merges with the typing around it nor goes
    /// unnoticed by the undo. The cursor is set to `cursor` (EDIT-025).
    fn record_edit(&self, ctx: &egui::Context, before: &str, after: &str, cursor: CCursorRange) {
        self.sel().record_edit(ctx, before, after, cursor);
    }

    /// The buttons of a table grid while the pointer is over it (EDIT-025): add a column after the
    /// last one (right of the header) and a row after the last (under the grid); for the hovered
    /// column (above the grid) and row (right of the grid) insert after it and delete it. A click
    /// only sets `table_edit`; the cursor does not enter the table.
    fn table_buttons(&mut self, ui: &mut Ui, origin: Pos2, laid: &crate::table::Laid, ordinal: usize, meta: &crate::table::Meta, cells: bool) {
        use crate::table::{Change, Edit};
        let size = laid.size();
        let key = self.id.with("table-buttons");
        let grid = Rect::from_min_size(origin, size);
        let zone = Rect::from_min_max(grid.min - Vec2::new(0.0, TABLE_BTN + 4.0), grid.max + Vec2::new(TABLE_SIDE, TABLE_BTN + 6.0));
        let Some(p) = ui.input(|i| i.pointer.hover_pos()).filter(|p| zone.contains(*p)) else {
            ui.ctx().data_mut(|d| d.insert_temp(key, Vec::<(String, Rect)>::new()));
            return;
        };
        let at = |sizes: &[f32], v: f32| {
            let mut sum = 0.0;
            sizes
                .iter()
                .position(|s| {
                    sum += s;
                    v < sum
                })
                .unwrap_or(sizes.len() - 1)
        };
        let (row, col) = (at(&laid.heights, p.y - origin.y), at(&laid.widths, p.x - origin.x));
        let (ncols, data) = (laid.widths.len(), laid.heights.len() - 1);
        let row_top = origin.y + laid.heights[..row].iter().sum::<f32>();
        let col_mid = origin.x + laid.widths[..col].iter().sum::<f32>() + laid.widths[col] / 2.0;
        let side = grid.right() + 4.0;
        let centre = |top: f32, h: f32| top + (h - TABLE_BTN) / 2.0;
        let button = |x: f32, y: f32| Rect::from_min_size(Pos2::new(x, y), Vec2::splat(TABLE_BTN));
        let last_row = if data == 0 { Edit::InsertRow(None) } else { Edit::InsertRow(Some(data - 1)) };
        let after_row = if row == 0 { Edit::InsertRow(None) } else { Edit::InsertRow(Some(row - 1)) };
        // (name, where, glyph, tooltip, the change; none: not possible)
        let buttons: [(&str, Rect, &str, &str, Option<Edit>); 6] = [
            ("add-column", button(side, centre(origin.y, laid.heights[0])), "+", "Add a column at the end", Some(Edit::InsertColumn(ncols - 1))),
            ("add-row", Rect::from_min_size(Pos2::new(grid.left(), grid.bottom() + 2.0), Vec2::new(size.x, TABLE_BTN)), "+", "Add a row at the end", Some(last_row)),
            ("insert-row", button(side + TABLE_BTN + 4.0, centre(row_top, laid.heights[row])), "+", "Add a row below this one", Some(after_row)),
            (
                "delete-row",
                button(side + 2.0 * TABLE_BTN + 6.0, centre(row_top, laid.heights[row])),
                "\u{d7}",
                if row == 0 {
                    "The header row cannot be deleted"
                } else if data <= 1 {
                    "The last row cannot be deleted"
                } else {
                    "Delete this row"
                },
                (row > 0 && data > 1).then(|| Edit::DeleteRow(row - 1)),
            ),
            ("insert-column", button(col_mid - TABLE_BTN - 1.0, grid.top() - TABLE_BTN - 2.0), "+", "Add a column after this one", Some(Edit::InsertColumn(col))),
            ("delete-column", button(col_mid + 1.0, grid.top() - TABLE_BTN - 2.0), "\u{d7}", if ncols <= 1 { "The last column cannot be deleted" } else { "Delete this column" }, (ncols > 1).then_some(Edit::DeleteColumn(col))),
        ];
        let mut placed = Vec::new();
        for (name, rect, glyph, tip, edit) in buttons {
            // click and drag: else the text box under the button would take the drag (and the cursor)
            let resp = ui.interact(rect, self.id.with(("table-button", ordinal, name)), egui::Sense::CLICK | egui::Sense::DRAG);
            let fill = if edit.is_some() && resp.hovered() { theme::palette().bg_active } else { theme::palette().bg_secondary };
            let colour = match (edit.is_some(), glyph == "+") {
                (false, _) => theme::palette().faint,
                (true, true) => theme::palette().text,
                (true, false) => theme::palette().link_missing,
            };
            let painter = ui.painter();
            painter.rect(rect, 3.0, fill, Stroke::new(1.0, theme::palette().border), egui::StrokeKind::Inside);
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(13.0), colour);
            resp.clone().on_hover_text(tip);
            if (resp.is_pointer_button_down_on() || resp.clicked()) && self.focus_before_press {
                // a click on a button must not take the keyboard from the text
                ui.ctx().memory_mut(|m| m.request_focus(self.id));
            }
            if let (true, Some(e)) = (resp.clicked(), edit) {
                self.table_edit = Some((ordinal, Change::Edit(e)));
                ui.ctx().request_repaint();
            }
            placed.push((name.to_string(), rect));
        }
        // the table's own mode (EDIT-030): top right, above the button that adds a column
        let rect = button(side, grid.top() - TABLE_BTN - 2.0);
        let resp = ui.interact(rect, self.id.with(("table-button", ordinal, "mode")), egui::Sense::CLICK | egui::Sense::DRAG);
        let painter = ui.painter();
        painter.rect(rect, 3.0, if resp.hovered() { theme::palette().bg_active } else { theme::palette().bg_secondary }, Stroke::new(1.0, theme::palette().border), egui::StrokeKind::Inside);
        if cells {
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, "md", egui::FontId::proportional(9.0), theme::palette().text);
        } else {
            // a small grid
            let r = rect.shrink(4.0);
            let line = Stroke::new(1.0, theme::palette().text);
            painter.rect_stroke(r, 0.0, line, egui::StrokeKind::Inside);
            painter.line_segment([Pos2::new(r.center().x, r.top()), Pos2::new(r.center().x, r.bottom())], line);
            painter.line_segment([Pos2::new(r.left(), r.center().y), Pos2::new(r.right(), r.center().y)], line);
        }
        resp.clone().on_hover_text(if cells { "Edit the table as raw markdown" } else { "Edit the cells in the grid" });
        if (resp.is_pointer_button_down_on() || resp.clicked()) && self.focus_before_press {
            ui.ctx().memory_mut(|m| m.request_focus(self.id));
        }
        if resp.clicked() {
            self.table_edit = Some((ordinal, Change::Meta(crate::table::Meta { cells: Some(!cells), sizes: meta.sizes.clone() })));
            ui.ctx().request_repaint();
        }
        placed.push(("mode".to_string(), rect));
        ui.ctx().data_mut(|d| d.insert_temp(key, placed));
    }

    /// Opens the list of the link source `owner` (an owner of [`crate::link_prefix::entries`]) at the caret or selection in the next frame (EXT-444). The note is
    /// untouched until the pick.
    pub fn open_link_list(&mut self, owner: &str) {
        self.assist.ask_at(owner);
    }

    /// Opens the list of people for the attendee list whose head line holds byte `head` (EDIT-468).
    pub fn open_attendee_list(&mut self, head: usize) {
        self.assist.ask_attendee(head);
    }

    /// [`NoteEditor::open_link_list`] with Download chosen: "insert from" a source that offers it (`insert` of its entry, EXT-445).
    pub fn open_link_download(&mut self, owner: &str) {
        self.assist.ask_download_at(owner);
    }

    /// Give the editor the settings of the window before it is drawn: the tab of a note and the
    /// peek of a card of a board (BOARD-013) edit the same way.
    pub fn apply_settings(&mut self, cfg: &crate::config::Config, vault_settings: &crate::vault_state::VaultSettings, media: &crate::media::MediaPlayer) {
        self.inline_images = cfg.inline_images;
        self.line_numbers = cfg.line_numbers;
        self.numbered_headings = cfg.numbered_headings;
        self.live_preview = cfg.live_preview;
        self.preview_raw_lines = cfg.preview_raw_lines;
        self.properties_view = cfg.properties_in_editor;
        self.card_lines = cfg.properties_card_lines;
        self.table_cell_edit = cfg.table_cell_edit;
        self.vim_enabled = cfg.vim_mode;
        self.cursor_style = crate::cursor_style::CursorStyle { shape: cfg.cursor_shape, normal_shape: cfg.normal_cursor_shape, blink: cfg.cursor_blink };
        self.esc_cursor = cfg.esc_cursor;
        self.assist.apply_settings(cfg, vault_settings);
        self.dark_canvas = cfg.interface.dark_canvas;
        self.media = media.clone();
    }

    /// Show the editor. Returns (text changed, action).
    pub fn show(&mut self, ui: &mut Ui, text: &mut String, vault: &Vault, note: Note, fonts: &EditorFonts, ctrl_to_follow: bool) -> (bool, Option<EditorAction>) {
        self.follow_front_matter(ui.ctx(), text);
        let (painted, rel) = (crate::editor::menu::preview::begin(ui), note.rel);
        let shown = self.frame_start(ui, text, vault, note, fonts, ctrl_to_follow);
        self.fm_seen = Some(front_matter_extent(text));
        self.paint_menu_preview(ui, painted, (rel, text), fonts);
        shown
    }

    /// The peek that Ctrl+click pinned (EDIT-125): drawn by the mark until Esc or another click closes it.
    fn show_pinned_peek(&mut self, ui: &Ui, marks: &[cite::CiteMark], base: Base, clicked_away: bool) {
        let Some((at, pos)) = self.peeked else { return };
        let Some(mark) = marks.iter().find(|m| base.to_note_byte(m.range.start) == at) else {
            self.peeked = None;
            return;
        };
        let view = self.thesis.clone();
        let mut fix = false;
        egui::Area::new(self.id.with("peek")).order(egui::Order::Foreground).fixed_pos(pos + Vec2::new(0.0, 14.0)).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                fix = cite::peek_ui(ui, mark, &view, true);
                crate::editor::menu::popup::more_entries(ui);
                ui.label(egui::RichText::new("Esc closes").color(theme::palette().faint));
            });
        });
        if fix {
            self.label_fix = Some(at);
            self.peeked = None;
            ui.ctx().request_repaint();
        } else if clicked_away {
            self.peeked = None;
        }
    }

    /// The front matter changed between two frames while the body stayed (a save added `created:` and
    /// `modified:`, VAULT-045): the cursor, the selection and the steps of the text box's undo history
    /// move with the text, and the change is no undo step, so Ctrl+Z does not take the properties away
    /// (which the next save would put back).
    fn follow_front_matter(&mut self, ctx: &egui::Context, text: &str) {
        let now = front_matter_extent(text);
        let Some(before) = self.fm_seen.take().filter(|(fm, body)| *body == now.1 && *fm != now.0) else { return };
        self.fm_seen = Some(now.clone());
        let (old_chars, new_chars) = (before.0.chars().count(), now.0.chars().count());
        let shift = |i: usize| if i >= old_chars { (i + new_chars).saturating_sub(old_chars) } else { i.min(new_chars) };
        self.sel().follow_front_matter(ctx, &shift, (&before.0, &now.0), text);
        self.last_selection = self.last_selection.map(|(a, b)| (shift(a), shift(b)));
        if self.vim_enabled {
            // every place vim remembers, in insert mode as well: the cursor, the start of visual mode, the jump list, and where the text box was expected to have the cursor
            self.vim.follow(text, &shift);
            self.vim_expected = self.vim_expected.map(|(a, b)| (shift(a), shift(b)));
        }
    }

    /// The typing of the note as steps of its history (EDIT-196, ADR-0035 step 2): typing that rests for a second (or goes
    /// on for 30) becomes one step; Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z in the text box take one step back or forth, with the
    /// typing so far a step of its own first. True when the keys changed the text; the cursor goes where the step was.
    fn typing_history(&mut self, ui: &Ui, text: &mut String, rel: &Path, hist: &mut crate::undo::History, focused: bool) -> bool {
        let now = ui.input(|i| i.time);
        // the text the first typing of a note goes on from: it can only be typed into while the box has the keyboard
        if focused {
            hist.seed(text);
        }
        if let Some(t) = &self.typing {
            if t.rel != rel {
                self.typing = None;
            } else if now - t.last >= TYPING_REST || now - t.first >= TYPING_LONGEST {
                self.flush_typing(ui.ctx(), text, hist);
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(TYPING_REST - (now - t.last)));
            }
        }
        if !focused {
            return false;
        }
        // (also with vim: `u` and these keys walk one history, and the box never gets to its own undo points, EDIT-508)
        let (redo, undo) = ui.input_mut(|i| (i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || i.consume_key(Modifiers::COMMAND, Key::Y), i.consume_key(Modifiers::COMMAND, Key::Z)));
        if !redo && !undo {
            return false;
        }
        self.flush_typing(ui.ctx(), text, hist);
        // (outside insert mode the cursor goes where `u` puts it, and a half-typed one does not go on at the new place, EDIT-508)
        let command = self.vim_enabled && self.vim.mode != crate::vim::Mode::Insert;
        if command {
            self.vim.drop_pending();
        }
        let cursor = self.text_cursor(ui).map(|c| c.0).filter(|_| !command);
        let Some(m) = (if redo { hist.redo_step(text) } else { hist.undo_step(text) }) else { return false };
        // the cursor stays where it was in the text, moved by the step; in the place the step changed it goes behind it
        self.pending_cursor = Some(match cursor {
            Some(c) if c < m.at => c,
            Some(c) if c > m.at + m.removed => c + m.inserted - m.removed,
            Some(_) => m.at + m.inserted,
            None => m.landing,
        });
        true
    }

    /// The typing so far is a step of the history; the text box's own undo points, which this replaces, are dropped (they
    /// hold a copy of the whole text each).
    fn flush_typing(&mut self, ctx: &egui::Context, text: &str, hist: &mut crate::undo::History) {
        hist.checkpoint(text);
        if self.typing.take().is_some() {
            self.sel().drop_undo_points(ctx);
        }
    }

    /// What an action asked of the editor is done by its next frame or never: an editor that was not drawn then (another view
    /// of its tab, another tab) must not change the note or leave it when the person comes back.
    fn drop_old_requests(&mut self, frame: u64) {
        self.follow_at = self.follow_at.filter(|f| frame <= f.1 + 1);
        self.width_step = self.width_step.filter(|w| frame <= w.1 + 1);
    }

    /// The editor follows the note of this frame. When it is another one, or something else than this editor changed its body, the text box's own undo
    /// points go: they are texts of the note before (EDIT-508).
    fn follow_note(&mut self, ctx: &egui::Context, rel: &Path, text: &str) {
        if self.win.is_another(rel, text) && self.sel().has_state(ctx) {
            self.sel().drop_undo_points(ctx);
        }
        self.win.follow_text(rel, text);
    }

    fn frame_start(&mut self, ui: &mut Ui, text: &mut String, vault: &Vault, note: Note, fonts: &EditorFonts, ctrl_to_follow: bool) -> (bool, Option<EditorAction>) {
        let Note { rel, undo } = note;
        self.drop_old_requests(ui.ctx().cumulative_frame_nr());
        // where the text box starts in the note is known after the edits of the keys: see `place_window` (EDIT-245)
        let note_top = ui.cursor().min.y;
        // the size of what is not text of a line: pictures' captions, tables, the line numbers
        let base_size = if self.live_preview { fonts.rendered.size } else { fonts.raw.size };
        let mut action = None;
        let mut changed = false;
        // the footnotes with a definition are marks in the grids of tables too (EDIT-050)
        self.follow_note(ui.ctx(), rel, text);
        // the revision of the text this call got: its region is handed out from this one only
        let from = self.win.rev();
        let _defined = markdown::DefinedFootnotes::set((*self.win.summary(text).defined).clone());
        let focused = ui.ctx().memory(|m| m.has_focus(self.id));
        if focused || !ui.input(|i| i.pointer.any_down()) {
            self.focus_before_press = focused;
        }
        // the keys that act on the cursor, in the order they came: the box gets those it can handle right in this frame (EDIT-260)
        self.do_pages(ui, text);
        changed |= self.order_events(ui, text, rel, note_top);
        changed |= self.apply_requests(ui, text, rel, undo, focused);
        if let Some(why) = self.refused.take() {
            action = Some(EditorAction::Say(why));
        }

        // the selection a toolbar command left: the text box drops it while it has no keyboard
        if let Some(((a, b), left)) = self.keep_selection {
            self.set_selection(ui.ctx(), CCursorRange::two(CCursor::new(a), CCursor::new(b)));
            let focused = ui.ctx().memory(|m| m.has_focus(self.id));
            self.keep_selection = (left > 1 && !(focused && left < 3)).then_some(((a, b), left - 1));
        }

        // Keys for the `[[` list and the `[!` picker must be taken before the text box sees them.
        self.assist.id = self.id;
        self.assist.base = self.base;
        // Esc closes the peek that Ctrl+click pinned before it closes anything else (EDIT-125)
        if self.peeked.is_some() && crate::overlay::take_esc(ui.ctx(), self.id.with("pinned-peek")) {
            self.peeked = None;
        }
        let mut keys = self.assist.take_keys(ui, text, vault);
        changed |= keys.changed;
        if keys.action.is_some() {
            action = keys.action.take();
        }
        let media_handled = keys.handled;
        // the links a paste makes are written for the place: in a table row their bar is escaped (LINK-085); looked up only when there is a link to write
        let at = self.selection_chars(ui.ctx()).map(|(p, s)| p.min(s));
        let note: &str = text;
        let in_row = || markdown::in_table_row(note, at.and_then(|c| note.char_indices().nth(c)).map_or(note.len(), |(b, _)| b));
        if let Some(a) = self.paste_media(ui, vault, note, rel, &in_row) {
            action = Some(a);
        }
        if let Some(a) = self.hold_paste_without_h1(ui, note) {
            action = Some(a);
        }
        if let Some(t) = self.pending_paste.take() {
            ui.ctx().memory_mut(|m| m.request_focus(self.id));
            ui.input_mut(|i| i.events.push(egui::Event::Paste(t)));
        }

        if self.vim_enabled && self.vim_frame(ui, text, undo.of(rel)) {
            changed = true;
        }

        // Smart lists and headings: Enter continues a list or a carousel (EDIT-206), Tab / Shift+Tab indent or change levels,
        // Alt+Up / Alt+Down move lines.
        if !media_handled && !keys.picker_open && !keys.picking && ui.ctx().memory(|m| m.has_focus(self.id)) {
            changed |= self.smart_edit_keys(ui, text, rel, undo);
        }

        // the folds of this frame; a fold command first (EDIT-073): one that hides the cursor's line puts the cursor on the header
        let mut fold = self.fold.begin_at(rel, text, self.properties_view, if changed { (0, None) } else { self.win.rev_edit() });
        let mut had_cmd = false;
        if let Some(cmd) = self.fold.request.take() {
            had_cmd = true;
            let line = self.cursor_line(ui, text);
            if let Some(header) = self.fold.apply(rel, &fold, cmd, line) {
                let at = markdown::line_start_byte(text, header);
                let end = text[at..].find('\n').map_or(text.len(), |p| at + p);
                self.pending_cursor = Some(markdown::byte_to_char(text, end));
            }
            fold = self.fold.begin_at(rel, text, self.properties_view, if changed { (0, None) } else { self.win.rev_edit() });
            ui.ctx().request_repaint();
        }

        // the current match of the find bar: unfolded, selected, scrolled to after the layout (EDIT-135)
        if self.find_reveal(ui, rel, &fold, text) {
            fold = self.fold.begin_at(rel, text, self.properties_view, if changed { (0, None) } else { self.win.rev_edit() });
        }
        if let Some(c) = self.pending_cursor {
            // a jump into a folded callout opens it (EDIT-160)
            self.reveal_callouts(&fold, text, markdown::char_to_byte(text, c));
            let range = match self.pending_mark_end.take() {
                Some(end) => CCursorRange::two(CCursor::new(c), CCursor::new(end)),
                None => CCursorRange::one(CCursor::new(c)),
            };
            self.set_selection(ui.ctx(), range);
            self.vim_goes_along(text, c);
            // the selection the keyboard comes back to is this one, not that of the note this editor showed before (TPL-091)
            self.last_selection = Some((range.primary.index.0, range.secondary.index.0));
            ui.ctx().memory_mut(|m| m.request_focus(self.id));
            // a note opened just now may not have the keyboard in the first frame: ask again
            self.focus_retry = 3;
        } else if self.request_focus && !self.assist.place_open() {
            self.restore_selection(ui.ctx(), text);
            ui.ctx().memory_mut(|m| m.request_focus(self.id));
            self.focus_retry = 3;
        } else if self.focus_retry > 0 && !self.assist.place_open() {
            if ui.ctx().memory(|m| m.has_focus(self.id)) {
                self.focus_retry = 0;
            } else {
                self.restore_selection(ui.ctx(), text);
                ui.ctx().memory_mut(|m| m.request_focus(self.id));
                self.focus_retry -= 1;
            }
        }
        self.request_focus = false;

        let pre = Pre { changed, action, focused, media_handled, fold, had_cmd, note_top, base_size, from, probe: None };
        self.show_text(ui, text, vault, Note { rel, undo }, (fonts, ctrl_to_follow), pre)
    }

    /// What the link lists do after the text box ran. A pick of a list at a place is one step of the note's history, also in a
    /// note whose text box never had the keyboard (EDIT-468).
    fn assist_after(&mut self, ui: &mut Ui, (rel, text): (&Path, &mut String), vault: &Vault, output: &egui::text_edit::TextEditOutput, (media_handled, undo): (bool, &mut crate::undo::Histories)) -> (bool, Option<EditorAction>) {
        let picking = self.assist.place_open();
        if picking {
            undo.of(rel).checkpoint(text);
        }
        let (changed, action) = self.assist.after_or_at(ui, (rel, text), vault, output, self.typing(), media_handled);
        if let Some(before) = self.assist.tick_written.take() {
            undo.of(rel).checkpoint(&before);
            undo.of(rel).checkpoint(text);
        }
        if picking && changed {
            undo.of(rel).checkpoint(text);
        }
        (changed, action)
    }

    /// Keeps the region of this call, which got the text of revision `from`, and says whether the call changed the text: the text box did
    /// (`boxed`), or something that wrote it after the box, past the table of blocks (`late`) (EDIT-283).
    fn keep_region(&mut self, rel: &Path, text: &str, from: u64, (boxed, late): (bool, bool)) -> bool {
        let changed = boxed || late;
        self.edit_region = changed.then(|| self.win.region_of_call(rel, text, from, late)).flatten();
        changed
    }

    /// The second part of a frame: the window, the layout of its text, the text box and everything painted over it. `probe` is the
    /// one block a background pass lays out to learn its height (EDIT-250): nothing is shown or handled then.
    fn show_text(&mut self, ui: &mut Ui, text: &mut String, vault: &Vault, note: Note, (fonts, ctrl_to_follow): (&EditorFonts, bool), pre: Pre) -> (bool, Option<EditorAction>) {
        let Note { rel, undo } = note;
        let Pre { mut changed, mut action, focused, media_handled, fold, had_cmd, note_top, base_size, from, probe } = pre;
        // the footnotes with a definition are marks in the grids of tables too (EDIT-050)
        // (the table followed the text at the start of the frame; only a writer since, which says so in `changed`, makes it follow again: the whole
        // note is not compared twice in a frame, EDIT-290)
        let _ = (probe.is_none() && changed).then(|| self.win.follow_text(rel, text));
        let _defined = markdown::DefinedFootnotes::set((*self.win.summary(text).defined).clone());
        // Inline embeds: pictures, drawings and PDFs are shown in place of their link unless the
        // cursor is inside the link.
        // the carousels of the note, the image each shows (none: the cursor is in it, its lines are raw) and the embed of that image (EDIT-144)
        let cars = if self.inline_images { self.win.summary(text).carousels.to_vec() } else { Vec::new() };
        // the caption under each shown embed (EDIT-053) is part of its row
        let caption_h = crate::caption::height(base_size);
        // line numbers (EDIT-018): a gutter wide enough for the last number, left of the text
        let number_font = egui::FontId::monospace((base_size * 0.8).round());
        let numbers_w = if self.line_numbers {
            let digits = (self.line_count(text) - self.front_lines(text)).to_string().len().max(2);
            ui.painter().layout_no_wrap("0".repeat(digits), number_font.clone(), theme::palette().faint).size().x + GUTTER_GAP
        } else {
            0.0
        };
        // the room for the bars of the quote levels, between the numbers and the text (ZAM-020)
        let quote_room = if self.live_preview { quote_ui::room_for(self.win.summary(text).quote) } else { 0.0 };
        let gutter = numbers_w + quote_room;
        // the widest a shown embed can be (where the text can go)
        let max_w = (ui.available_width() - gutter - 8.0).max(80.0);
        self.column = Some(max_w);
        // the window: the part of the note the text box shows (EDIT-245), now that the keys that edit the text are done
        let Placed { base, space, lines, chars } = match probe {
            Some(block) => self.probe_window(text, block),
            None => self.place_window(ui, (rel, text), fonts, &fold, note_top, max_w.floor()),
        };
        let _ = probe.is_none().then(|| self.place_box(ui.ctx(), base, chars, text.len().saturating_sub(base.end)));
        // the links of the blocks of the slice, in the bytes of the note (EDIT-282): the rest of the note is not read
        let (window_links, links_text, links) = self.window_links(text, base, vault, rel);
        // the folds of the slice, in its lines: for the layout and the painters, after the planning (which is of the note)
        let slice_fold = if base.is_whole() { fold.clone() } else { self.slice_folds(&fold, &text[base.byte..base.end.min(text.len())], lines.clone()) };
        // a folded front matter drawn as a card: the room its row has to give it (EDIT-081)
        let card_full = if fold.shows_card(crate::properties_ui::waiting::waits(ui.ctx(), rel)) { crate::properties_ui::card_height(ui, text, vault, rel, max_w) } else { None };
        // clipped at the line limit, or in full when the user switched to that (EDIT-084)
        let card_limit = crate::properties_ui::clip_height(ui, self.card_lines);
        let card_h = card_full.map(|full| self.fold.card_height(rel, full, card_limit));
        // the raw lines of the markdown preview (EDIT-016, EDIT-017); embeds on them are raw too
        let preview = self.live_preview.then(|| self.preview_lines(ui, text));
        // a block that the background pass lays out and that has no table, code fence or embed has nothing to plan: the planning of the whole
        // note is left out (EDIT-286)
        let planning = preview.as_ref().filter(|_| probe.is_none() || text[base.byte..base.end.min(text.len())].contains(['|', '`', '!']));
        // the formula SVGs among the embeds: the preview draws their TeX as math, never the picture (EDIT-146)
        let svg_embeds = if preview.is_some() { crate::math::svg::embeds_of(&window_links, |t| vault.resolve(t, Some(rel)).map(|r| vault.abs(&r))) } else { Default::default() };
        let _formula_scope = crate::math::svg::Scope::set(svg_embeds.clone());
        let (embed_keys, embed_tex): (Vec<_>, Vec<_>) =
            window_links.iter().filter(|(l, ok)| l.embed && *ok).filter_map(|(l, _)| svg_embeds.get(&l.target).map(|f| ((text[l.range.clone()].to_string(), 0.0), (f.tex.clone(), f.display)))).unzip();
        // the tables away from the cursor are drawn as grids (EDIT-024); their text is hidden
        self.table_room = (base_size, (ui.available_width() - gutter - 8.0 - TABLE_SIDE).max(120.0));
        let tables = planning.map_or_else(Vec::new, |raw| self.grid_tables(ui.ctx(), (text, vault, rel), (raw, &lines), &fold.view));
        let table_keys: Vec<(String, f32)> = tables.iter().map(|t| (t.src.clone(), t.height)).collect();
        // the query blocks away from the cursor, and the one vim's cursor is in (normal mode), are drawn as their result (QUERY-033, QUERY-036)
        let vim_line = (focused && self.vim_enabled && self.vim.mode == crate::vim::Mode::Normal && !self.vim.visual() && !self.vim.typing_command()).then(|| self.line_at(text, markdown::char_to_byte(text, self.vim.cursor)));
        // (what is planned for the slice only: the layout finds the blocks again in its text by their source, in order; the blocks come from the
        // block table, the rest of the note is not read, EDIT-290)
        let found = self.win.summary(text);
        let in_slice = |l: &Range<usize>| lines.start <= l.start && l.end <= lines.end;
        let src_of = |l: &Range<usize>| text[self.bytes_of_lines(text, l)].to_string();
        let planned = match planning {
            Some(raw) => self.query.plan(ui.ctx(), rel, (found.queries.iter().filter(|b| in_slice(&b.lines)).cloned().collect(), &src_of), (raw, &fold.view, vim_line), base_size),
            None => Vec::new(),
        };
        let query_keys = query_ui::keys(&planned);
        // the Mermaid blocks away from the cursor whose diagram is ready are drawn (MERM-001, MERM-007)
        let diagrams = match planning {
            Some(raw) => mermaid_ui::plan(ui.ctx(), (found.diagrams.iter().filter(|b| in_slice(&b.lines)).cloned().collect(), &src_of), (raw, &fold.view), max_w),
            None => mermaid_ui::Plan::default(),
        };
        let diagram_keys = mermaid_ui::keys(&diagrams);
        let diagram_starts = mermaid_ui::drawn_starts(&diagrams);
        let Embeds { mut images, mut outside_embeds, car_shown, car_links, as_text } = if self.inline_images && planning.is_some() == preview.is_some() {
            self.plan_embeds(ui, &embeds::EmbedCx { text, vault, rel, preview: &preview, fold: &fold, cars: &cars, links: &window_links, base_line: base.line, base_size, caption_h, max_w, base_byte: base.byte, base_end: base.end })
        } else {
            Embeds::default()
        };
        images.sort_by_key(|i| i.0.start);
        // the image shown of a carousel has the row of its buttons below it: (the embed's number, the carousel's)
        let mut bars: Vec<(usize, usize)> = Vec::new();
        for (range, k) in &car_links {
            if let Some(i) = images.iter().position(|(r, ..)| r == range) {
                images[i].1 += crate::carousel::BAR_HEIGHT;
                bars.push((i, *k));
            }
        }
        // the label of a figure after its embed (`{#fig:x}`, EDIT-128) is part of the picture's row: hidden with the link
        for (range, ..) in images.iter_mut() {
            *range = cite::with_label(text, range.clone());
        }
        for (range, _) in outside_embeds.iter_mut() {
            *range = cite::with_label(text, range.clone());
        }
        // The embeds shown as pictures, by their link text (in order). When typing changes the
        // text in the middle of a frame, the pictures are found again in the new text, so they
        // stay pictures instead of flashing back to link text for a frame.
        let image_keys: Vec<(String, f32)> = images.iter().map(|(r, h, _, _)| (text[r.clone()].to_string(), *h)).collect();
        // the chips of the rendered lines (FRG-217): planned for the probe of the background pass too, whatever its shortcut above leaves out, because a chip changes
        // where a line wraps
        let chips = chip_ui::plan(&chip_ui::Cx { ui, text, base, preview: &preview, fold: &fold, fonts, column: max_w }, &mut self.win);
        let numbered_default = self.numbered_headings;
        self.assist.thesis = self.thesis.clone();
        let thesis = self.thesis.clone();
        let book_numbers = thesis.heading_numbers().cloned();
        let book_key = crate::fold_ui::hash_of(&format!("{:?}", book_numbers.as_ref().map(|m| m.iter().collect::<std::collections::BTreeMap<_, _>>())));
        self.assist.arm(text, media_handled);
        let links_key = links_key(vault, rel);
        let sel = Sel { id: self.id, base };
        let number_part = self.number_part(text, base);
        // the carousels of the slice, which the layout finds again in its text in order
        let car_shown_here: Vec<Option<usize>> = cars.iter().zip(&car_shown).filter(|(c, _)| lines.start <= c.lines.start && c.lines.end <= lines.end).map(|(_, shown)| *shown).collect();
        let note_fold = fold;
        let fold = slice_fold;
        let mut lay = NoteLayouter {
            image_keys: &image_keys,
            fold: &fold,
            preview: &preview,
            table_keys: &table_keys,
            query_keys: &query_keys,
            diagram_keys: &diagram_keys,
            car_shown: &car_shown_here,
            card_h,
            embed_keys: &embed_keys,
            embed_tex: &embed_tex,
            thesis: &thesis,
            numbered_default,
            book_numbers: book_numbers.as_ref(),
            book_key,
            links_key,
            fonts,
            links: &links,
            links_text: &links_text,
            chips: &chips,
            vault,
            rel,
            parse: &mut self.parse,
            layout_cache: &mut self.layout,
            cite_cache: &mut self.cite_cache,
            cite_marks: Arc::default(),
            number_marks: Arc::default(),
            formula_marks: Arc::default(),
            chip_marks: Arc::default(),
            base,
            number_part,
        };
        // a block laid out in the background: its height is all that is wanted (EDIT-250)
        if let Some(block) = probe {
            let slice = &text[base.byte..base.end.min(text.len())];
            let galley = lay.lay_out(ui, &slice, self.wrap_seen);
            drop(lay);
            self.win.measured(block, galley.rect.height());
            return (false, None);
        }
        let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap_width: f32| lay.lay_out(ui, buf, wrap_width);

        // the boxes of the code blocks go behind the text: their place in the layer is taken now, filled below
        // the matches of the find bar go behind the text too (EDIT-136)
        let callout_slot = (!fold.callouts.is_empty()).then(|| ui.painter().add(Shape::Noop));
        let quote_slot = preview.is_some().then(|| ui.painter().add(Shape::Noop));
        let find_slot = self.find.open.then(|| ui.painter().add(Shape::Noop));
        let box_slot = (preview.is_some() && fold.blocks.iter().any(|b| b.kind == crate::fold::FoldKind::Code)).then(|| ui.painter().add(Shape::Noop));
        // the tint of the push state behind the front matter goes behind the text too (XWIKI-139)
        // and so does the pulse of the line a jump landed on (EDIT-335)
        let ((front, front_slot), pulse_slot) = paint::back_slots(ui, text, rel, self.landing.pulsing().is_some());
        // egui's text box edits the note's text through `NoteText`, which finds the byte of a char by counting (PERF-075)
        let mut buffer = crate::text_buffer::NoteText::between(text, base.byte, base.end);
        let edit = egui::TextEdit::multiline(&mut buffer)
            .id(self.id)
            .frame(egui::Frame::NONE)
            .desired_width(f32::INFINITY)
            .desired_rows(if base.is_whole() { 20 } else { 1 })
            .event_filter(egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true })
            .layouter(&mut layouter);
        // egui's pipe is not drawn: the one cursor is painted below, in the chosen shape (EDIT-039)
        // a press on a painted task box ticks the task and leaves the cursor and selection where they were (EDIT-007)
        if ui.input(|i| i.pointer.primary_pressed()) && ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| crate::task_box::check_under(&self.task_boxes, p).is_some() || self.query.rows.iter().any(|r| r.contains(p))) {
            let before = sel.get(ui.ctx());
            self.box_hold = Some((before, self.last_selection));
        }
        let pipe = std::mem::replace(&mut ui.visuals_mut().text_cursor.stroke, Stroke::NONE);
        let output = window::spaced(ui, space, |ui| {
            if gutter > 0.0 {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(gutter);
                    edit.show(ui)
                })
                .inner
            } else {
                edit.show(ui)
            }
        });
        let (end_now, made) = (buffer.end(), buffer.edits().to_vec());
        self.wrap_seen = output.galley.job.wrap.max_width;
        ui.visuals_mut().text_cursor.stroke = pipe;
        // the box's own edits are known to the byte: the table of blocks follows them, and the slice's end moves
        self.win.edited(text, &made);
        if self.base.end != usize::MAX {
            self.base.end = end_now;
        }
        let NoteLayouter { number_marks, formula_marks, cite_marks, chip_marks, .. } = lay;
        self.sel().take(ui.ctx(), view::Press::of(ui, &output.response.response));
        let resp = &output.response.response;
        if resp.changed() {
            changed = true;
            // typed, pasted or deleted in the text box: a step of the history once it rests (EDIT-196)
            if !self.vim_enabled {
                let now = ui.input(|i| i.time);
                let first = self.typing.as_ref().filter(|t| t.rel == rel).map_or(now, |t| t.first);
                self.typing = Some(Typing { rel: rel.to_path_buf(), first, last: now });
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(TYPING_REST));
            }
        }

        // (what writes the text from here on writes it past the table of blocks: `late`)
        let boxed = std::mem::take(&mut changed);

        // the text box moved the cursor to the press: put the selection back
        let held = self.box_hold.take().filter(|_| ui.input(|i| i.pointer.primary_down() || i.pointer.primary_released()));
        if let Some((range, last)) = held {
            self.sel().set_opt(ui.ctx(), range);
            self.last_selection = last;
            self.box_hold = ui.input(|i| i.pointer.primary_down()).then_some((range, last));
        }
        let holding = self.box_hold.is_some() || held.is_some();
        self.last_area = Some(resp.rect);
        let index = match &self.index {
            Some((galley, index)) if Arc::ptr_eq(galley, &output.galley) => index.clone(),
            _ => {
                let index = Arc::new(crate::galley_index::GalleyIndex::new(&output.galley));
                self.index = Some((output.galley.clone(), index.clone()));
                index
            }
        };
        // the galley of the text box seen from the note: from here on a position of the note is converted by the view (EDIT-240)
        let view = View::new(base, (output.galley.clone(), output.galley_pos), index);
        self.view = Some(view.clone());
        // the heights of the blocks that were laid out are the ones the space above and below the window is made of (EDIT-247)
        self.measure_window(&view);
        // (the editor's selection of the note: the box's own holds an end outside its slice at the slice's edge, EDIT-262)
        let cursor_range = output.cursor_range.and_then(|_| self.selection(ui.ctx()));
        let shown_folds = fold.at(view.text());
        let hidden_bytes = shown_folds.view.byte_ranges(view.text());
        paint_numbers(ui, &number_marks, &view, &hidden_bytes);
        // the chips of the addresses an add-on knows, in the room the layout left for them (FRG-217)
        chip_ui::paint(ui, &chip_marks, &view);
        // the line at the top of the view, for the outline: two binary searches over what is laid out (LINK-028)
        self.top_line = view.top_line(ui.clip_rect());
        if let Some(slot) = find_slot {
            // a table drawn as a grid paints over its text: its matches are counted and not painted
            let grids: Vec<Range<usize>> = tables.iter().map(|t| self.bytes_of_lines(text, &t.block.lines)).collect();
            let shapes = self.find_shapes(ui, &view, text.len(), &grids);
            ui.painter().set(slot, Shape::Vec(shapes));
        }
        self.find_scroll_to(ui, &view);
        paint_math(ui, &formula_marks, &view, resp);
        // a right click on a formula opens its menu (EDIT-151): at the press, the text box moves its cursor there and the line shows its text then
        let right_click = ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary).then(|| i.pointer.interact_pos()).flatten()).filter(|p| resp.rect.contains(*p) && ui.ctx().layer_id_at(*p) == Some(ui.layer_id()));
        self.note_menus(ui.ctx(), &view, (text, vault, rel), (resp, cursor_range), (right_click, &formula_marks));
        paint_line_marks(ui, &view, resp.rect.right(), preview.as_ref(), &hidden_bytes);
        // (the byte of each check is a byte of the note)
        let task_boxes: Vec<(Rect, usize)> = crate::task_box::paint_in_galley(&ui.painter().with_clip_rect(ui.clip_rect()), (view.galley(), view.index()), view.pos()).into_iter().map(|(r, at)| (r, view.to_note_byte(at))).collect();
        if let Some(r) = cursor_range.filter(|_| resp.has_focus() && self.keep_selection.is_none() && !holding) {
            self.last_selection = Some((r.primary.index.0, r.secondary.index.0));
        }
        self.task_boxes = task_boxes.clone();
        // paint the inline pictures over their (invisible) link text
        let draw = EmbedDraw { images: &images, image_keys: &image_keys, outside_embeds: &outside_embeds, bars: &bars, cars: &cars, car_shown: &car_shown, as_text: &as_text, base_size, max_w, vault, rel };
        self.paint_embeds(ui, &view, &draw, (&mut *text, &mut changed, &mut action, undo.of(rel)));
        // paint the tables over their hidden text
        self.paint_tables_and_menu(ui, (&view, text), &TableCx { preview: &preview, tables: &tables, table_keys: &table_keys, folds: &shown_folds.view }, rel, right_click);
        // the result of the query blocks, over their hidden lines (QUERY-033)
        if let Some((note, new_tab)) = self.query.paint(ui, &view, rel, &planned, max_w) {
            action = Some(EditorAction::OpenLink { target: crate::query_block::target_of(&note), heading: None, new_tab, at: None });
        }
        if let Some((note, new_tab)) = self.query.open.take() {
            action = Some(EditorAction::OpenLink { target: crate::query_block::target_of(&note), heading: None, new_tab, at: None });
        }
        // the diagrams of the Mermaid blocks, over their hidden lines (MERM-007)
        mermaid_ui::paint(ui, &view, &diagrams, base_size, max_w);
        self.embeds.show_full(self.id, ui.ctx(), &self.media, rel);
        if self.line_numbers {
            paint_line_numbers(ui, &view, (resp, cursor_range), (&number_font, quote_room, self.front_lines(text)));
        }
        // when the cursor moved into or out of an image link, lay out again next frame
        if self.inline_images || self.live_preview {
            let now = cursor_range.map(|r| (r.primary.index.0, r.secondary.index.0));
            if now != self.last_cursor {
                self.last_cursor = now;
                ui.ctx().request_repaint();
            }
        }
        self.paint_cursor(ui, &view, (resp, cursor_range), (text, vim_line, rel), base_size, pulse_slot);

        // the cursor never stays in text a fold hides (EDIT-075): what hides it is unfolded, and the
        // next frame scrolls to the cursor
        if let Some(r) = cursor_range.filter(|_| resp.has_focus()) {
            let now: &str = text;
            let (p, q) = (self.byte_of_char(now, r.primary.index.0), self.byte_of_char(now, r.secondary.index.0));
            let line = self.line_at(now, p);
            if self.fold.reveal(rel, &note_fold, (now, line, self.win.rev_edit()), p.min(q)..p.max(q)) {
                self.vim_scroll = Some(r.primary.index.0);
                ui.ctx().request_repaint();
            }
            // nor in the body of a folded callout (EDIT-160): it goes past it
            self.keep_cursor_out(ui, &shown_folds, &view, r);
        }
        // the front matter and the cursor (EDIT-081)
        let cursor_line = self.follow_cursor_in_folds(ui, text, rel, &note_fold, resp.has_focus(), had_cmd);
        paint::paint_front(ui, front_slot, front, &view, resp.rect.right());
        // the boxes of the code blocks (EDIT-080)
        if let Some(slot) = box_slot {
            let shapes = crate::code_box::shapes(ui, &query_ui::without_boxes(&shown_folds, &planned, &diagram_starts), (view.galley(), view.index()), view.pos(), resp.rect.right(), base_size);
            ui.painter().set(slot, Shape::Vec(shapes));
        }
        // the markers and the badges of the folds (EDIT-071, EDIT-074)
        let painted =
            crate::fold_ui::Painted { id: self.id, view: &view, rel, area: resp.rect, base: base_size, vault, card: card_h.zip(card_full).map(|(shown, full)| crate::fold_ui::CardBox { width: max_w, shown, full, limit: card_limit }) };
        match self.fold.paint(ui, &fold, &painted) {
            Some(crate::reader::ReaderAction::OpenLink { target, heading, new_tab, at }) => action = Some(EditorAction::OpenLink { target, heading, new_tab, at }),
            Some(crate::reader::ReaderAction::OpenDay(day)) => action = Some(EditorAction::OpenDay(day)),
            Some(a) if edits_the_note(&a) => action = Some(EditorAction::Property(a)),
            _ => {}
        }
        // the callouts: bar, tint, icon, chevron and the "…" of a folded body (EDIT-160)
        if let Some(slot) = callout_slot {
            let draw = callout_ui::Draw { frame: &shown_folds, painted: &painted, raw: preview.as_ref(), right: resp.rect.right() };
            let (shapes, flipped) = self.paint_callouts(ui, &draw, text, undo.of(rel));
            ui.painter().set(slot, Shape::Vec(shapes));
            changed |= flipped;
        }
        // the bars of the quote levels (ZAM-020)
        if let Some(slot) = quote_slot {
            let bars = quote_ui::bars(ui, &callout_ui::Draw { frame: &shown_folds, painted: &painted, raw: preview.as_ref(), right: resp.rect.right() });
            ui.painter().set(slot, Shape::Vec(quote_ui::shapes(&bars)));
            #[cfg(test)]
            {
                self.quote_bars = bars;
            }
        }
        // the copy button of the code boxes (EDIT-090) and the key that copies the block at the cursor (EDIT-092)
        if std::mem::take(&mut self.fold.copy_code) {
            let all: Vec<&str> = text.split('\n').collect();
            if let Some((open, code)) = cursor_line.and_then(|l| crate::code_box::code_at(&all, l)) {
                crate::code_box::copy(ui, crate::code_box::copy_id(self.id, rel, open), code);
            }
        }
        if box_slot.is_some() {
            for (line, rect) in crate::code_box::buttons(ui, &query_ui::without_boxes(&shown_folds, &planned, &diagram_starts), &painted, cursor_line.and_then(|l| view.to_slice_line(l))) {
                match self.fold.widgets.iter_mut().find(|w| w.line == line) {
                    Some(w) => w.copy = Some(rect),
                    None => self.fold.widgets.push(crate::fold_ui::Widget { line, marker: None, badge: None, copy: Some(rect) }),
                }
            }
        }

        if let Some(line) = self.fold.goto.take() {
            let now: &str = text;
            self.pending_cursor = Some(markdown::byte_to_char(now, markdown::line_start_byte(now, line)));
        }

        // --- hover / click on links and checkboxes
        let hover = ui.input(|i| i.pointer.hover_pos());
        let modifiers = ui.input(|i| i.modifiers);
        let follow_ok = !ctrl_to_follow || modifiers.command;
        if let Some(hp) = hover.filter(|p| resp.rect.contains(*p)) {
            // a painted task box (EDIT-016): a click ticks the task
            let box_hit = crate::task_box::check_under(&task_boxes, hp);
            if box_hit.is_some() {
                // it senses a click like a link does (LAY-038)
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let box_ticked = box_hit.filter(|_| resp.clicked()).is_some_and(|check| markdown::toggle_task_at(text, check));
            changed |= box_ticked;
            if let Some((under, byte)) = view.char_under(hp).map(|c| (c, self.byte_of_char(text, c))) {
                let (link, web) = self.link_at((text, vault, rel), byte, &|r| images.iter().any(|(i, ..)| i == r));
                // a note that is there: the pointer's stay on its link opens the preview (EDIT-168), below the row of the link
                if let Some((l, true)) = &link {
                    if let Some(row) = view.char_rect(under) {
                        let anchor = Rect::from_min_max(Pos2::new(hp.x, row.min.y), Pos2::new(hp.x, row.max.y));
                        crate::link_preview::report_hover(ui.ctx(), crate::link_preview::Hover { target: crate::link_preview::Target::Link { target: l.target.clone(), heading: l.heading.clone(), from: rel.to_path_buf() }, anchor });
                    }
                }
                added_mark_tip(resp, text, byte);
                // a citation or a reference: its entry or number in a tooltip, and Ctrl+click keeps it open (EDIT-125)
                if let Some(mark) = view.to_slice_byte(byte).and_then(|b| cite::at(&cite_marks, b)) {
                    let (shown, doc) = (mark.clone(), self.thesis.clone());
                    resp.clone().on_hover_ui_at_pointer(|ui| {
                        cite::peek_ui(ui, &shown, &doc, false);
                    });
                    // a right click on a label with a fix keeps the peek open too: it has the button of the fix (EDIT-199)
                    if (resp.clicked() && modifiers.command) || (resp.secondary_clicked() && mark.fix.is_some()) {
                        self.peeked = Some((view.to_note_byte(mark.range.start), hp));
                    }
                }
                if let Some(w) = &web {
                    if follow_ok {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let paperless = Self::web_hover(resp, (view.char_rect(under), hp.x), w, ctrl_to_follow);
                    if paperless && resp.secondary_clicked() {
                        crate::dms::links::open_menu(ui.ctx(), hp, rel, &w.url);
                    }
                }
                if let Some((l, exists)) = &link {
                    if follow_ok {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let tip = if *exists { format!("Open “{}”", l.target) } else { format!("Create note “{}”", l.target) };
                    let hint = if ctrl_to_follow { "Ctrl+click to follow" } else { "Ctrl+click to edit the link text" };
                    let colour = if *exists { theme::palette().link } else { theme::palette().link_missing };
                    let image = vault.look_media(ui.ctx(), &l.target, Some(rel)).file(vault).filter(|(p, _)| crate::media::is_image(p)).map(|(_, abs)| abs);
                    // several files share the name, or a red path has several candidates (LINK-008, LINK-012)
                    let note = vault.link_hint(&l.target, Some(rel));
                    // (the tooltip gives way to an open preview, EDIT-168)
                    if !crate::link_preview::is_open(ui.ctx()) {
                        resp.clone().on_hover_ui_at_pointer(|ui| {
                            if let Some(img) = image.as_ref().and_then(|p| crate::media::image_widget(ui.ctx(), p, 320.0, 240.0)) {
                                ui.add(img);
                            }
                            ui.label(egui::RichText::new(tip).color(colour));
                            if let Some(n) = &note {
                                ui.label(egui::RichText::new(n).color(theme::palette().text));
                            }
                            ui.label(egui::RichText::new(hint).color(theme::palette().muted));
                        });
                    }
                }
                if resp.clicked() && (link.is_some() || web.is_some()) {
                    // Plain click follows (unless the setting asks for Ctrl); with the default
                    // setting, Ctrl+click just places the cursor so the link can be edited.
                    let follow = if ctrl_to_follow { modifiers.command } else { !modifiers.command };
                    if follow {
                        action = Self::follow_action(link.as_ref(), web.as_ref(), modifiers.shift || ui.input(|i| i.pointer.middle_down()));
                    }
                } else if resp.clicked() && !box_ticked {
                    if let Some(t) = markdown::find_tasks(text).into_iter().find(|t| byte + 1 >= t.check_offset && byte <= t.check_offset + 1) {
                        changed |= markdown::toggle_task_at(text, t.check_offset);
                    }
                }
            }
        }
        self.show_pinned_peek(ui, &cite_marks, base, resp.clicked() && !modifiers.command);
        action = self.keyed_follow((text, vault, rel), &|r| images.iter().any(|(i, ..)| i == r)).or(action);
        if resp.middle_clicked() {
            if let Some(hp) = hover {
                if let Some(byte) = view.char_under(hp).map(|c| markdown::char_to_byte(text, c)) {
                    if let Some((l, _)) = self.win.links(text, byte..byte + 1, vault, rel).into_iter().find(|(l, _)| l.range.contains(&byte)) {
                        action = Some(EditorAction::OpenLink { target: l.target.clone(), heading: l.heading.clone(), new_tab: true, at: Some(l.range.start) });
                    }
                }
            }
        }

        let (c, a) = self.assist_after(ui, (rel, text), vault, &output, (media_handled, undo));
        changed |= c;
        if a.is_some() {
            action = a;
        }
        changed = self.keep_region(rel, text, from, (boxed, changed));
        self.measure_in_background(ui, text, vault, rel, fonts);
        (changed, action)
    }
}

/// What the first part of a frame hands to the second (see [`NoteEditor::show_text`]).
struct Pre {
    changed: bool,
    action: Option<EditorAction>,
    focused: bool,
    media_handled: bool,
    /// the folds of the whole note
    fold: crate::fold_ui::Frame,
    had_cmd: bool,
    /// where the editor starts on the screen
    note_top: f32,
    base_size: f32,
    /// the revision of the table at the start of the frame
    from: u64,
    /// the one block a background pass lays out to learn its height (EDIT-250): nothing is shown or handled then
    probe: Option<usize>,
}

/// A table drawn as a grid this frame (EDIT-024): its source text, the height reserved for it, its
/// layout, whether a click edits a cell (EDIT-030) and the table.
struct Shown {
    src: String,
    height: f32,
    laid: crate::table::Laid,
    cells: bool,
    block: crate::table::Block,
    /// which table of the note it is (the layout of the window finds the tables of its slice, whose count starts again at 0)
    ordinal: usize,
}

/// Room right of a grid for its buttons (EDIT-025).
const TABLE_SIDE: f32 = 3.0 * TABLE_BTN + 14.0;
/// Side of a button of a grid.
const TABLE_BTN: f32 = 16.0;

/// Space below a table drawn as a grid (EDIT-024).
const TABLE_GAP: f32 = 8.0;

/// Whether the lines of a table and the raw lines (EDIT-017) share a line.
/// What the thesis bar needs to know: of the note, or of the table cell being edited in the grid.
fn thesis_info<'a>(grid: &'a crate::table_grid::TableGrid, selection: impl FnOnce() -> Range<usize>, text: &'a str, in_book: bool, captions_in: Option<crate::thesis_bar::TopNote<'a>>) -> crate::thesis_bar::Info<'a> {
    let (shown, sel) = match &grid.cell {
        Some(c) => (c.buf.as_str(), c.selection_bytes()),
        None => (text, selection()),
    };
    crate::thesis_bar::Info { text: shown, sel, cell: grid.cell.is_some(), in_book, note: text, captions_in }
}

fn lines_overlap(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

/// A line of a table drawn as a grid: its byte range and the height of its row.
type TableRow = (Range<usize>, f32);
/// The text of the lines of a range of lines of the note (what the layout finds a planned block by, EDIT-290).
type Source<'a> = &'a dyn Fn(&Range<usize>) -> String;

/// A table drawn as a grid: which of the keys it is (its number among the tables of the note is the key's `Shown::ordinal`) and the rows of its lines.
struct GridTable {
    key: usize,
    rows: Vec<TableRow>,
}

/// The tables of `text` that are drawn as grids: those away from the raw lines whose text is one
/// of `keys` (the source text of a table and the height reserved for its grid). For each: the
/// index into `keys` and the byte range and row height of each of its lines. The first line gets
/// the whole height (less one point for every other line, which are one point tall), so the
/// grid fits where the hidden text is; the line breaks belong to their lines, so no row is
/// taller than that (EDIT-024).
fn table_rows(text: &str, tables: &[crate::table::Block], keys: &[(String, f32)], raw: &Range<usize>, folds: &crate::fold::View) -> Vec<GridTable> {
    if keys.is_empty() {
        return vec![];
    }
    let all = markdown::lines_with_offsets(text);
    let mut out = Vec::new();
    // (a table is found again by its source, the n-th of equal sources after the one before it: tables with the same text are not one table)
    let mut from = 0;
    for b in tables.iter() {
        if lines_overlap(&b.lines, raw) || folds.hides_any(&b.lines) {
            continue;
        }
        let whole = crate::table::byte_range(text, &b.lines);
        let Some(at) = keys[from.min(keys.len())..].iter().position(|(k, _)| *k == text[whole.clone()]) else { continue };
        let idx = from + at;
        from = idx + 1;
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
        out.push(GridTable { key: idx, rows });
    }
    out
}

/// Space between the line numbers and the text (EDIT-018).
const GUTTER_GAP: f32 = 14.0;

/// Where a line number sits on its row, relative to the galley.
#[derive(Debug, Clone, Copy, PartialEq)]
enum NumberAt {
    /// On the baseline of the row's text.
    Baseline(f32),
    /// At the top of a row without visible text (an embed shown as a picture).
    Top(f32),
}

/// The line numbers of a laid-out note (EDIT-018): one per line of the file, on the first row of
/// that line (rows that come from wrapping get none), for the lines whose number is at a height of `band`
/// (the galley's coordinates). A number far off the screen is not laid out (EDIT-105): the rows above the band
/// are only counted, and the rows below it are not looked at (PERF-071), so a key in a note of 2 000 lines does
/// not look at the glyphs of its 3 500 rows.
fn gutter_numbers(galley: &Galley, band: &Range<f32>) -> Vec<(usize, NumberAt)> {
    let mut out = Vec::new();
    let mut starts_line = true;
    let mut line = 0;
    for row in &galley.rows {
        if starts_line {
            line += 1;
            let (top, height) = (row.pos.y, row.rect().height());
            if top > band.end {
                break;
            }
            // the hidden lines of a table drawn as a grid are one point tall: no number
            // (a number is at most a row and a half below the top of its row, so a row far above the band holds none)
            if height < 2.5 || top + 2.0 * height < band.start {
                starts_line = row.ends_with_newline;
                continue;
            }
            // hidden text (embeds, hidden markup) is laid out in a tiny font: not a baseline
            let baseline = row.row.glyphs.iter().filter(|g| g.font_height > 2.0).map(|g| g.pos.y).reduce(f32::max);
            let at = match baseline {
                Some(b) => NumberAt::Baseline(top + b),
                None if row.row.glyphs.is_empty() => NumberAt::Baseline(top + height * 0.78),
                None => NumberAt::Top(top),
            };
            let (NumberAt::Baseline(y) | NumberAt::Top(y)) = at;
            if (band.start..=band.end).contains(&y) {
                out.push((line, at));
            }
        }
        starts_line = row.ends_with_newline;
    }
    out
}

/// Find the embeds that are shown as pictures again in (possibly edited) text: walks the embed
/// links of `text` in order and matches them with `keys` (link text, row height) in order.
/// Returns (byte range in `text`, row height, index into `keys`).
fn remap_images(text: &str, keys: &[(String, f32)]) -> Vec<(Range<usize>, f32, usize)> {
    if keys.is_empty() {
        return vec![];
    }
    let mut out = Vec::new();
    let mut j = 0;
    // the embeds, and the images from the web (#741), in the order of the text
    let mut found: Vec<Range<usize>> = markdown::find_links(text).into_iter().filter(|l| l.embed).map(|l| l.range).collect();
    found.extend(crate::web_images::images(text).into_iter().map(|w| w.range));
    found.sort_by_key(|r| r.start);
    for range in found {
        if j >= keys.len() {
            break;
        }
        // (the label of a figure after the embed is part of it, EDIT-127)
        let range = cite::with_label(text, range);
        let here = &text[range.clone()];
        // skip keys whose link was removed by the edit
        if let Some(k) = keys[j..].iter().position(|(t, _)| t == here) {
            j += k;
            out.push((range, keys[j].1, j));
            j += 1;
        }
    }
    out
}

/// The character index whose glyph is under `p`, if the pointer is really over text.
pub fn char_under(galley: &Galley, galley_pos: Pos2, p: Pos2) -> Option<usize> {
    let local = p - galley_pos;
    let c = galley.cursor_from_pos(local);
    let idx = c.index.0;
    for k in [idx, idx.saturating_sub(1)] {
        let a = galley.pos_from_cursor(CCursor::new(k));
        let b = galley.pos_from_cursor(CCursor::new(k + 1));
        if (a.min.y - b.min.y).abs() > 0.5 {
            continue;
        }
        let r = Rect::from_min_max(Pos2::new(a.min.x.min(b.min.x), a.min.y), Pos2::new(a.min.x.max(b.min.x), a.max.y));
        if r.expand2(Vec2::new(0.5, 0.0)).contains(local.to_pos2()) {
            return Some(k);
        }
    }
    None
}

/// The keys of vim's frame, taken out of the input so the text box does not see them: the typed text, Esc, Enter, Backspace, the
/// arrows and Ctrl+R (EDIT-021); the other Ctrl chords stay. The paste events that vim's `p` asked for are the second part.
fn take_vim_events(ui: &mut Ui, paste_pending: bool, typing_command: bool, fullscreen: bool) -> (Vec<crate::vim::VimKey>, Vec<String>) {
    use crate::vim::VimKey;
    ui.input_mut(|i| {
        let (mut keys, mut pastes) = (Vec::new(), Vec::new());
        i.events.retain(|e| match e {
            egui::Event::Key { key: Key::Escape, .. } if fullscreen => true,
            egui::Event::Text(t) => {
                keys.extend(t.chars().map(VimKey::Char));
                false
            }
            // Ctrl+R redoes (EDIT-021); the other Ctrl chords stay
            egui::Event::Key { key: Key::R, pressed, modifiers, .. } if (modifiers.ctrl || modifiers.command) && !modifiers.alt && !modifiers.shift && !typing_command => {
                if *pressed {
                    keys.push(VimKey::Redo);
                }
                false
            }
            // Ctrl+Home and Ctrl+End go to the ends of the note; while a `:` or `/` line is typed they do nothing
            egui::Event::Key { key: key @ (Key::Home | Key::End), pressed, modifiers, .. } if (modifiers.ctrl || modifiers.command) && !modifiers.alt && !modifiers.shift => {
                if *pressed {
                    keys.push(if *key == Key::Home { VimKey::NoteStart } else { VimKey::NoteEnd });
                }
                false
            }
            egui::Event::Key { key, pressed, modifiers, .. } if !(modifiers.ctrl || modifiers.command || modifiers.alt || modifiers.mac_cmd) => {
                if *pressed {
                    let k = match key {
                        Key::Escape => Some(VimKey::Esc),
                        Key::Enter => Some(VimKey::Enter),
                        Key::Backspace => Some(VimKey::Backspace),
                        Key::ArrowLeft => Some(VimKey::Left),
                        Key::ArrowRight => Some(VimKey::Right),
                        Key::ArrowUp => Some(VimKey::Up),
                        Key::ArrowDown => Some(VimKey::Down),
                        Key::Home => Some(VimKey::Home),
                        Key::End => Some(VimKey::End),
                        _ => None,
                    };
                    keys.extend(k);
                }
                false
            }
            egui::Event::Paste(p) if paste_pending => {
                pastes.push(p.clone());
                false
            }
            egui::Event::Ime(_) => false,
            _ => true,
        });
        (keys, pastes)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, RawInput};
    use std::path::PathBuf;

    pub(super) struct Harness {
        pub(super) ctx: egui::Context,
        pub(super) time: f64,
        pub(super) texts: Vec<String>,
        /// where each text of the last frame was painted (to click on it)
        pub(super) rects: Vec<(String, Rect)>,
    }

    /// The texts painted in the last frame (to see whether line numbers were drawn).
    fn painted_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        fn walk(s: &egui::Shape, out: &mut Vec<String>) {
            match s {
                egui::Shape::Text(t) => out.push(t.galley.job.text.clone()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        shapes.iter().for_each(|c| walk(&c.shape, &mut out));
        out
    }

    /// The painted texts of the last frame with their screen rectangles.
    fn painted_rects(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
        fn walk(s: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match s {
                egui::Shape::Text(t) => out.push((t.galley.job.text.clone(), t.visual_bounding_rect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        shapes.iter().for_each(|c| walk(&c.shape, &mut out));
        out
    }

    impl Harness {
        /// Frames until the pictures the editor asked for are looked up and decoded (on workers, MEDIA-024).
        pub(super) fn settle(&mut self, ed: &mut NoteEditor, text: &mut String, vault: &Vault, rel: &Path) {
            let looks = crate::media::look::Looks::of(&self.ctx);
            let mut idle = 0;
            let end = std::time::Instant::now() + test_dir::HANG_GUARD;
            while std::time::Instant::now() < end {
                self.frame(ed, text, vault, rel, vec![]);
                idle = if looks.busy() { 0 } else { idle + 1 };
                if idle >= 3 {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("the pictures did not load");
        }

        pub(super) fn frame(&mut self, ed: &mut NoteEditor, text: &mut String, vault: &Vault, rel: &Path, events: Vec<Event>) -> (bool, Option<EditorAction>) {
            let (changed, action, _) = self.frame_shapes(ed, text, vault, rel, events);
            (changed, action)
        }

        /// As [`Self::frame`], with what the frame painted and the parts of the screen it was cut to.
        pub(super) fn frame_shapes(&mut self, ed: &mut NoteEditor, text: &mut String, vault: &Vault, rel: &Path, events: Vec<Event>) -> (bool, Option<EditorAction>, Vec<egui::epaint::ClippedShape>) {
            self.time += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))), time: Some(self.time), events, ..Default::default() };
            let mut changed = false;
            let mut action = None;
            let mut out = self.ctx.run_ui(raw, |ui| {
                crate::overlay::begin_frame(ui.ctx());
                egui::CentralPanel::default().show(ui, |ui| {
                    // another focusable widget, like the real app's title box and sidebars
                    let mut other = String::from("title");
                    ui.add(egui::TextEdit::singleline(&mut other).id(egui::Id::unique("other-widget")));
                    let (c, a) = ed.show(ui, text, vault, Note { rel, undo: &mut crate::undo::Histories::default() }, &EditorFonts::uniform(15.0), false);
                    let mut other2 = String::from("after");
                    ui.add(egui::TextEdit::singleline(&mut other2).id(egui::Id::unique("other-widget-2")));
                    changed |= c;
                    if a.is_some() {
                        action = a;
                    }
                });
            });
            out.textures_delta.clear();
            self.texts = painted_texts(&out.shapes);
            self.rects = painted_rects(&out.shapes);
            (changed, action, out.shapes)
        }

        /// Press and release the mouse on the text painted last frame as `label` (two frames).
        pub(super) fn click_text(&mut self, ed: &mut NoteEditor, text: &mut String, vault: &Vault, rel: &Path, label: &str) -> (bool, Option<EditorAction>) {
            let p = self.rects.iter().find(|(t, _)| t == label).unwrap_or_else(|| panic!("“{label}” is not on screen: {:?}", self.texts)).1.center();
            self.frame(ed, text, vault, rel, click_events(p, true));
            self.frame(ed, text, vault, rel, click_events(p, false))
        }
    }

    fn click_events(p: Pos2, pressed: bool) -> Vec<Event> {
        vec![Event::PointerMoved(p), Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]
    }

    pub(super) fn vault_for_tests(tag: &str) -> (Vault, test_dir::TestDir) {
        let d = test_dir::TestDir::new(&format!("ed-{tag}"));
        crate::userguide::write_demo_vault(&d).unwrap();
        (Vault::open(&d).unwrap(), d)
    }

    fn click_word(h: &mut Harness, ed: &mut NoteEditor, text: &mut String, v: &Vault, rel: &Path, word: &str) -> Option<EditorAction> {
        let (galley, pos) = ed.last_layout().unwrap();
        let ch = markdown::byte_to_char(text, text.find(word).unwrap()) + 1;
        let p = pos + galley.pos_from_cursor(CCursor::new(ch)).center().to_vec2() + Vec2::new(3.0, 0.0);
        h.frame(ed, text, v, rel, click_events(p, true));
        let (_, a) = h.frame(ed, text, v, rel, click_events(p, false));
        a
    }

    /// Run one frame of the editor alone; returns what it copied and whether it asked for a paste.
    fn vim_frame(ctx: &egui::Context, t: &mut f64, ed: &mut NoteEditor, text: &mut String, v: &Vault, undo: &mut crate::undo::Histories, events: Vec<Event>) -> (Option<String>, bool) {
        *t += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))), time: Some(*t), events, ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ed.show(ui, text, v, Note { rel: Path::new("Start here.md"), undo }, &EditorFonts::uniform(15.0), false);
            });
        });
        out.textures_delta.clear();
        let copied = out.platform_output.commands.iter().find_map(|c| match c {
            egui::OutputCommand::CopyText(s) => Some(s.clone()),
            _ => None,
        });
        let paste = out.viewport_output.values().any(|vo| vo.commands.iter().any(|c| matches!(c, egui::ViewportCommand::RequestPaste)));
        (copied, paste)
    }

    // spec: EDIT-010, EDIT-011, EDIT-012, EDIT-013, EDIT-014, EDIT-134
    #[test]
    fn vim_lite_in_the_real_editor() {
        let (v, _d) = vault_for_tests("vim");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut undo = crate::undo::Histories::default();
        let mut ed = NoteEditor::new(egui::Id::unique("vim-ed"));
        ed.vim_enabled = true;
        ed.esc_cursor = crate::vim::EscCursor::StepBack;
        let mut text = String::from("alpha beta\ngamma delta\nsee [[Ide");
        let cursor = |ctx: &egui::Context, ed: &NoteEditor| egui::text_edit::TextEditState::load(ctx, ed.id).and_then(|s| s.cursor.char_range()).map(|r| r.primary.index.0).unwrap();
        let typed = |s: &str| vec![Event::Text(s.into())];
        let key = |k: Key| vec![Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }];
        ed.pending_cursor = Some(0);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![]);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![]);
        assert_eq!(ed.vim_status().as_deref(), Some("NORMAL"), "a note that gets the keyboard is in normal mode");
        // motions move the text box's cursor and type nothing
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("w"));
        assert_eq!(cursor(&ctx, &ed), 6);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("j"));
        assert_eq!(cursor(&ctx, &ed), 17, "same column on the next line");
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, key(Key::ArrowUp));
        assert_eq!(cursor(&ctx, &ed), 6, "arrow keys are motions too");
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, key(Key::Enter));
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, key(Key::Backspace));
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("q Q"));
        assert_eq!(text, "alpha beta\ngamma delta\nsee [[Ide", "no key types in normal mode");
        assert_eq!(cursor(&ctx, &ed), 16, "Enter = j, Backspace = h");
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("l"));
        // i: typing; Esc: back to normal on the typed character
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("i"));
        assert_eq!(ed.vim_status().as_deref(), Some("INSERT"));
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("X"));
        assert_eq!(text, "alpha beta\ngamma Xdelta\nsee [[Ide");
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, key(Key::Escape));
        assert_eq!((ed.vim_status().as_deref(), cursor(&ctx, &ed)), (Some("NORMAL"), 17));
        // visual + d: the selection goes to the clipboard
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("0"));
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("v"));
        assert_eq!(ed.vim_status().as_deref(), Some("VISUAL"));
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("w"));
        let (copied, _) = vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("d"));
        assert_eq!(copied.as_deref(), Some("gamma X"));
        assert_eq!(text, "alpha beta\ndelta\nsee [[Ide");
        // p asks the window for the clipboard and puts what arrives after the cursor
        let (_, asked) = vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("p"));
        assert!(asked, "p sends RequestPaste");
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![Event::Paste("ZZ".into())]);
        assert_eq!(text, "alpha beta\ndZZelta\nsee [[Ide");
        // :line and /search
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed(":3"));
        assert_eq!(ed.vim_status().as_deref(), Some(":3"), "the command shows while it is typed");
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, key(Key::Enter));
        assert_eq!(cursor(&ctx, &ed), 19, "start of line 3 (\"see [[Ide\")");
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("/BETA"));
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, key(Key::Enter));
        assert_eq!(cursor(&ctx, &ed), 6);
        // the [[ suggestions stay closed in normal mode and open while typing
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("G$"));
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![]);
        assert!(!ed.assist.ac_active, "no suggestions in normal mode, although the cursor is in [[Ide");
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("A"));
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![]);
        assert!(ed.assist.ac_active, "insert mode: the suggestions open");
    }

    // spec: EDIT-300, EDIT-301, EDIT-302, EDIT-303, EDIT-304
    #[test]
    fn counts_operators_text_objects_and_jumps_in_the_real_editor() {
        let (v, _d) = vault_for_tests("vim-ops");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut undo = crate::undo::Histories::default();
        let mut ed = NoteEditor::new(egui::Id::unique("vim-ops-ed"));
        ed.vim_enabled = true;
        let mut text = String::from("say \"hi there\" now\nsecond line\nthird");
        let cursor = |ctx: &egui::Context, ed: &NoteEditor| egui::text_edit::TextEditState::load(ctx, ed.id).and_then(|s| s.cursor.char_range()).map(|r| r.primary.index.0).unwrap();
        let typed = |s: &str| vec![Event::Text(s.into())];
        let key = |k: Key| vec![Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }];
        ed.pending_cursor = Some(8);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![]);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![]);
        assert_eq!(ed.vim_status().as_deref(), Some("NORMAL"));
        // ci" typed as one frame of text events: the string goes, insert mode takes the next keys
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("ci\""));
        assert_eq!((text.as_str(), ed.vim_status().as_deref()), ("say \"\" now\nsecond line\nthird", Some("INSERT")));
        assert_eq!(ed.vim.last_command(), Some("ci\""));
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("X"));
        assert_eq!(text, "say \"X\" now\nsecond line\nthird");
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, key(Key::Escape));
        // a count and an operator show while they wait, 2dd takes two lines, u brings them back in one step
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("2d"));
        assert_eq!(ed.vim_status().as_deref(), Some("NORMAL  2d"));
        let (copied, _) = vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("d"));
        assert_eq!((text.as_str(), copied.as_deref()), ("third", Some("say \"X\" now\nsecond line\n")));
        assert_eq!(ed.vim.last_command(), Some("2dd"));
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("u"));
        assert_eq!(text, "say \"X\" now\nsecond line\nthird");
        // counts on motions, and the jump list: gg, G, then Ctrl+O and Ctrl+I as the app asks for them
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("gg"));
        let top = cursor(&ctx, &ed);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("2j"));
        assert_eq!(ed.vim.last_command(), Some("2j"));
        assert_eq!(cursor(&ctx, &ed), text.find("third").unwrap(), "two lines down, in the same column");
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("gg"));
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("G"));
        let last = cursor(&ctx, &ed);
        assert_ne!(last, top);
        ed.request_jump(true);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![]);
        assert_eq!(cursor(&ctx, &ed), top, "Ctrl+O goes back");
        assert_eq!(ed.vim.last_command(), Some("<C-o>"));
        ed.request_jump(false);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![]);
        assert_eq!(cursor(&ctx, &ed), last, "Ctrl+I goes forward");
        assert_eq!(text, "say \"X\" now\nsecond line\nthird", "no key typed anything");
    }

    /// One frame of the editor alone in vim mode; returns the action it asked for.
    fn vim_action_frame(ctx: &egui::Context, t: &mut f64, ed: &mut NoteEditor, text: &mut String, v: &Vault, undo: &mut crate::undo::Histories, events: Vec<Event>) -> Option<EditorAction> {
        *t += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))), time: Some(*t), events, ..Default::default() };
        let mut action = None;
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                action = ed.show(ui, text, v, Note { rel: Path::new("Start here.md"), undo }, &EditorFonts::uniform(15.0), false).1;
            });
        });
        out.textures_delta.clear();
        action
    }

    // spec: EDIT-023
    #[test]
    fn vim_gt_follows_the_link_under_the_cursor_like_a_click() {
        let (v, _d) = vault_for_tests("vim-gt");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut undo = crate::undo::Histories::default();
        let mut ed = NoteEditor::new(egui::Id::unique("vim-gt"));
        ed.vim_enabled = true;
        let mut text = String::from("plain [[Notes and links#Top]] and [site](https://example.org/x) or https://bare.example\n\ngg here");
        let typed = |s: &str| vec![Event::Text(s.into())];
        // the text box's cursor, as a click would leave it
        let put_cursor = |ctx: &egui::Context, ed: &NoteEditor, c: usize| {
            let mut st = egui::text_edit::TextEditState::load(ctx, ed.id).unwrap_or_default();
            st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(c))));
            st.store(ctx, ed.id);
        };
        let at = |text: &str, w: &str| markdown::byte_to_char(text, text.find(w).unwrap()) + 1;
        ed.pending_cursor = Some(0);
        vim_action_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![]);
        vim_action_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![]);
        // a wiki link: the same action a click gives, heading included
        put_cursor(&ctx, &ed, at(&text, "Notes and links"));
        match vim_action_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("gt")) {
            Some(EditorAction::OpenLink { target, heading, new_tab, .. }) => assert_eq!((target.as_str(), heading.as_deref(), new_tab), ("Notes and links", Some("Top"), false)),
            _ => panic!("gt on a wiki link did not open it"),
        }
        // the markdown link and the bare URL
        put_cursor(&ctx, &ed, at(&text, "site"));
        match vim_action_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("gt")) {
            Some(EditorAction::OpenUrl(u)) => assert_eq!(u, "https://example.org/x"),
            _ => panic!("gt on a web link did not open it"),
        }
        put_cursor(&ctx, &ed, at(&text, "bare"));
        match vim_action_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("gt")) {
            Some(EditorAction::OpenUrl(u)) => assert_eq!(u, "https://bare.example"),
            _ => panic!("gt on a bare URL did not open it"),
        }
        // off a link: nothing happens, no `g` is left waiting, and gg still goes to the top
        put_cursor(&ctx, &ed, at(&text, "plain"));
        assert!(vim_action_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("gt")).is_none());
        assert_eq!(ed.vim_status().as_deref(), Some("NORMAL"));
        put_cursor(&ctx, &ed, at(&text, "here"));
        assert!(vim_action_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("gg")).is_none());
        assert_eq!(ed.vim.cursor, 0, "gg still goes to the first line");
    }

    // spec: EDIT-020, EDIT-021
    #[test]
    fn dd_u_and_ctrl_r_in_the_real_editor() {
        let (v, _d) = vault_for_tests("vim-undo");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut undo = crate::undo::Histories::default();
        let mut ed = NoteEditor::new(egui::Id::unique("vim-undo-ed"));
        ed.vim_enabled = true;
        let mut text = String::from("one\ntwo\nthree");
        let cursor = |ctx: &egui::Context, ed: &NoteEditor| egui::text_edit::TextEditState::load(ctx, ed.id).and_then(|s| s.cursor.char_range()).map(|r| r.primary.index.0).unwrap();
        let typed = |s: &str| vec![Event::Text(s.into())];
        let key = |k: Key, modifiers: Modifiers| vec![Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers }];
        ed.pending_cursor = Some(0);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![]);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![]);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("j"));
        // dd: the line goes to the clipboard, the cursor to the line that took its place
        let (copied, _) = vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("dd"));
        assert_eq!((text.as_str(), copied.as_deref(), cursor(&ctx, &ed)), ("one\nthree", Some("two\n"), 4));
        // u brings it back, Ctrl+R deletes it again
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("u"));
        assert_eq!((text.as_str(), cursor(&ctx, &ed)), ("one\ntwo\nthree", 4));
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, key(Key::R, Modifiers::CTRL));
        assert_eq!(text, "one\nthree", "Ctrl+R redoes and types nothing");
        // an insert session, with everything typed in it, is one step
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("j"));
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("A"));
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("X"));
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("Y"));
        assert_eq!(text, "one\nthreeXY");
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, key(Key::Escape, Modifiers::NONE));
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("u"));
        assert_eq!(text, "one\nthree", "the whole session is undone at once");
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("u"));
        assert_eq!(text, "one\ntwo\nthree");
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("u"));
        assert_eq!(ed.vim_status().as_deref(), Some("Already at oldest change"));
    }

    // spec: EDIT-022
    #[test]
    fn u_still_undoes_after_the_app_was_restarted() {
        let (v, d) = vault_for_tests("vim-undo-restart");
        let typed = |s: &str| vec![Event::Text(s.into())];
        let start = |root: &Path, now: u64| {
            let mut undo = crate::undo::Histories::default();
            undo.open_vault(root, now);
            let mut ed = NoteEditor::new(egui::Id::unique("vim-restart"));
            ed.vim_enabled = true;
            ed.pending_cursor = Some(0);
            (undo, ed, egui::Context::default())
        };
        let now = 1_800_000_000;
        let (mut undo, mut ed, ctx) = start(&d, now);
        let mut text = String::from("one\ntwo\nthree");
        let mut t = 0.0;
        for events in [vec![], vec![], typed("j"), typed("dd"), typed("x")] {
            vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, events);
        }
        assert_eq!(text, "one\nhree");
        // the app quits (the note is saved by its own path) and starts again
        undo.flush_all();
        let (mut undo, mut ed, ctx) = start(&d, now + 3600);
        let mut t = 0.0;
        for events in [vec![], vec![], typed("u")] {
            vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, events);
        }
        assert_eq!(text, "one\nthree", "the x of the first session is undone");
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("u"));
        assert_eq!(text, "one\ntwo\nthree", "and the dd");
    }

    // spec: EDIT-021
    #[test]
    fn two_editors_of_the_same_note_share_the_history() {
        let (v, _d) = vault_for_tests("vim-undo-tabs");
        let mut undo = crate::undo::Histories::default();
        let mut text = String::from("one two");
        let typed = |s: &str| vec![Event::Text(s.into())];
        let (ctx1, ctx2) = (egui::Context::default(), egui::Context::default());
        let (mut t1, mut t2) = (0.0, 0.0);
        let (mut ed1, mut ed2) = (NoteEditor::new(egui::Id::unique("tab1")), NoteEditor::new(egui::Id::unique("tab2")));
        for ed in [&mut ed1, &mut ed2] {
            ed.vim_enabled = true;
            ed.pending_cursor = Some(0);
        }
        for _ in 0..2 {
            vim_frame(&ctx1, &mut t1, &mut ed1, &mut text, &v, &mut undo, vec![]);
            vim_frame(&ctx2, &mut t2, &mut ed2, &mut text, &v, &mut undo, vec![]);
        }
        vim_frame(&ctx1, &mut t1, &mut ed1, &mut text, &v, &mut undo, typed("x"));
        assert_eq!(text, "ne two");
        // the other tab undoes what this one did, then this one redoes it
        vim_frame(&ctx2, &mut t2, &mut ed2, &mut text, &v, &mut undo, typed("u"));
        assert_eq!(text, "one two");
        vim_frame(&ctx1, &mut t1, &mut ed1, &mut text, &v, &mut undo, vec![Event::Key { key: Key::R, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::CTRL }]);
        assert_eq!(text, "ne two");
    }

    // spec: LINK-005
    #[test]
    fn clicking_links_in_the_editor() {
        let (v, _d) = vault_for_tests("click");
        let rel = Path::new("Start here.md");
        let mut text = String::from("Go to [[Notes and links]] or make [[Brand new]] now");
        let mut ed = NoteEditor::new(egui::Id::unique("t"));
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        match click_word(&mut h, &mut ed, &mut text, &v, rel, "Notes and links") {
            Some(EditorAction::OpenLink { target, .. }) => assert_eq!(target, "Notes and links"),
            _ => panic!("clicking a blue link did nothing"),
        }
        match click_word(&mut h, &mut ed, &mut text, &v, rel, "Brand new") {
            Some(EditorAction::OpenLink { target, .. }) => assert_eq!(target, "Brand new"),
            _ => panic!("clicking a red link did nothing"),
        }
        // clicking plain text does not follow anything
        assert!(click_word(&mut h, &mut ed, &mut text, &v, rel, "make").is_none());
    }

    // spec: EDIT-018
    #[test]
    fn edit_018_one_number_per_file_line_on_its_first_row() {
        let (v, _d) = vault_for_tests("gutter");
        let rel = Path::new("Start here.md");
        let long = "a long line that wraps ".repeat(30);
        let mut text = format!("# Title\n{long}\n\nlast");
        let mut ed = NoteEditor::new(egui::Id::unique("gutter-rows"));
        ed.line_numbers = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        let (galley, _) = ed.last_layout().unwrap();
        assert!(galley.rows.len() > 5, "the long line wraps");
        let numbers = gutter_numbers(&galley, &(f32::MIN..f32::MAX));
        assert_eq!(numbers.iter().map(|(n, _)| *n).collect::<Vec<_>>(), vec![1, 2, 3, 4], "one number per line of the file");
        // each number sits on the first row of its line (the empty line too)
        let starts = [0, "# Title\n".len(), "# Title\n".len() + long.len() + 1, text.chars().count() - 4];
        for ((n, at), start) in numbers.iter().zip(starts) {
            let row = galley.pos_from_cursor(CCursor::new(start));
            let NumberAt::Baseline(y) = at else { panic!("line {n} has text") };
            assert!(*y > row.min.y && *y <= row.max.y + 0.5, "line {n}: baseline {y} in row {row:?}");
        }
        for n in ["1", "2", "3", "4"] {
            assert!(h.texts.iter().any(|t| t == n), "number {n} is painted: {:?}", h.texts);
        }
        assert!(!h.texts.iter().any(|t| t == "5"), "wrapped rows get no number");
    }

    // spec: PERF-071
    #[test]
    fn perf_071_the_numbers_of_a_band_are_those_of_all_the_numbers_that_are_in_it_and_the_rest_is_not_looked_at() {
        let (v, _d) = vault_for_tests("gutter-band");
        let rel = Path::new("Start here.md");
        let mut text: String = (1..=400).map(|n| format!("line {n} {}\n", if n % 7 == 0 { "that wraps ".repeat(40) } else { String::new() })).collect();
        let mut ed = NoteEditor::new(egui::Id::unique("gutter-band"));
        ed.line_numbers = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        let (galley, _) = ed.last_layout().unwrap();
        let all = gutter_numbers(&galley, &(f32::MIN..f32::MAX));
        assert_eq!(all.len(), 401, "a number for each line, the empty last one too");
        let height = galley.size().y;
        for (lo, hi) in [(0.0, 300.0), (2000.0, 2400.0), (-100.0, 40.0), (height - 100.0, height + 500.0), (500.0, 500.0), (height + 1000.0, 1.0e9)] {
            let part = gutter_numbers(&galley, &(lo..hi));
            let want: Vec<_> = all
                .iter()
                .copied()
                .filter(|(_, at)| {
                    let (NumberAt::Baseline(y) | NumberAt::Top(y)) = at;
                    (lo..=hi).contains(y)
                })
                .collect();
            assert_eq!(part, want, "band {lo}..{hi}");
            assert!(part.len() < 40, "a band of 400 points holds few numbers: {}", part.len());
        }
    }

    // spec: EDIT-018
    #[test]
    fn edit_018_the_gutter_moves_the_text_and_numbers_go_away_when_off() {
        let (v, _d) = vault_for_tests("gutter-off");
        let rel = Path::new("Start here.md");
        let mut text = String::from("one\ntwo\nthree");
        let mut ed = NoteEditor::new(egui::Id::unique("gutter-off"));
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        ed.line_numbers = true;
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        let on_x = ed.last_layout().as_ref().unwrap().1.x;
        assert!(h.texts.iter().any(|t| t == "3"));
        ed.line_numbers = false;
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        let off_x = ed.last_layout().as_ref().unwrap().1.x;
        assert!(on_x > off_x + 10.0, "the gutter is left of the text: {on_x} vs {off_x}");
        assert!(!h.texts.iter().any(|t| ["1", "2", "3"].contains(&t.as_str())), "no numbers when off: {:?}", h.texts);
        // typing still goes into the text with the gutter shown
        ed.line_numbers = true;
        ed.pending_cursor = Some(text.chars().count());
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("!".into())]);
        assert_eq!(text, "one\ntwo\nthree!");
    }

    // spec: EDIT-334, EDIT-018
    #[test]
    fn edit_334_the_gutter_starts_at_one_after_the_front_matter() {
        let (v, _d) = vault_for_tests("gutter-front");
        let rel = Path::new("Start here.md");
        // where the text starts and which numbers are painted
        let shown = |mut text: String, id: &str| {
            let mut ed = NoteEditor::new(egui::Id::unique(id));
            ed.line_numbers = true;
            let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
            let numbers: Vec<usize> = h.texts.iter().filter_map(|t| t.parse().ok()).collect();
            (ed.last_layout().unwrap().1.x, numbers)
        };
        let (_, numbers) = shown("---\na: x\n---\n\nbody\nlast".to_string(), "front");
        assert_eq!(numbers, vec![1, 2, 3], "no number for the front matter, and the first line after it (a blank one) is 1");
        let (_, numbers) = shown("---\na: x\nbody\nlast".to_string(), "open");
        assert_eq!(numbers, vec![1, 2, 3, 4], "a front matter that is not closed is text");
        // the gutter is as wide as the last number that is shown, not as the file's line count
        let body = vec!["b"; 98].join("\n");
        let (plain, _) = shown(body.clone(), "plain");
        let (with, _) = shown(format!("---\na: x\nb: x\nc: x\n---\n{body}"), "wide");
        assert_eq!(plain, with, "103 lines in the file, 98 numbered: the gutter has room for two digits");
    }

    // spec: EDIT-007
    #[test]
    fn clicking_a_checkbox_in_the_editor_ticks_it() {
        let (v, _d) = vault_for_tests("check");
        let rel = Path::new("Start here.md");
        let mut text = String::from("- [ ] buy milk");
        let mut ed = NoteEditor::new(egui::Id::unique("t2"));
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        let (galley, pos) = ed.last_layout().unwrap();
        let p = pos + galley.pos_from_cursor(CCursor::new(3)).center().to_vec2() + Vec2::new(2.0, 0.0);
        h.frame(&mut ed, &mut text, &v, rel, click_events(p, true));
        h.frame(&mut ed, &mut text, &v, rel, click_events(p, false));
        assert_eq!(text, "- [x] buy milk");
    }

    /// The cursor icon of a frame in which the pointer is at `p`.
    fn cursor_icon_at(h: &mut Harness, ed: &mut NoteEditor, text: &mut String, v: &Vault, rel: &Path, p: Pos2) -> egui::CursorIcon {
        h.time += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))), time: Some(h.time), events: vec![Event::PointerMoved(p)], ..Default::default() };
        let out = h.ctx.run_ui(raw, |ui| {
            crate::overlay::begin_frame(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                // the same layout as `Harness::frame`, so that the boxes are where they were
                let mut other = String::from("title");
                ui.add(egui::TextEdit::singleline(&mut other).id(egui::Id::unique("other-widget")));
                ed.show(ui, text, v, Note { rel, undo: &mut crate::undo::Histories::default() }, &EditorFonts::uniform(15.0), false);
            });
        });
        out.platform_output.cursor_icon
    }

    // spec: EDIT-007, LAY-038
    #[test]
    fn the_pointer_over_a_painted_box_is_a_hand_and_over_the_text_beside_it_a_text_cursor() {
        let (v, _d) = vault_for_tests("task-box-cursor");
        let rel = Path::new("Start here.md");
        let mut text = String::from("first\n- [ ] buy milk");
        let mut ed = NoteEditor::new(egui::Id::unique("task-box-cursor"));
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        let boxes = preview_boxes(&mut ed, &mut h, &mut text, &v, 0);
        assert_eq!(boxes.len(), 1);
        let on_box = boxes[0].0.center();
        let beside = Pos2::new(boxes[0].0.max.x + 40.0, on_box.y);
        assert_eq!(cursor_icon_at(&mut h, &mut ed, &mut text, &v, rel, on_box), egui::CursorIcon::PointingHand);
        assert_eq!(cursor_icon_at(&mut h, &mut ed, &mut text, &v, rel, beside), egui::CursorIcon::Text, "the text next to the box keeps the I-beam");
    }

    /// The editor in the preview with the cursor at char `cursor`, drawn for a few frames; the boxes and dots of the last one.
    fn preview_painted(ed: &mut NoteEditor, h: &mut Harness, text: &mut String, v: &Vault, cursor: usize) -> Vec<(Rect, crate::task_box::Kind)> {
        let rel = Path::new("Start here.md");
        ed.live_preview = true;
        ed.pending_cursor = Some(cursor);
        for _ in 0..3 {
            h.frame(ed, text, v, rel, vec![]);
        }
        crate::task_box::take_painted();
        h.frame(ed, text, v, rel, vec![]);
        crate::task_box::take_painted()
    }

    /// The boxes of [`preview_painted`], with whether each is ticked.
    fn preview_boxes(ed: &mut NoteEditor, h: &mut Harness, text: &mut String, v: &Vault, cursor: usize) -> Vec<(Rect, bool)> {
        let done = |k| matches!(k, crate::task_box::Kind::Box { done: true });
        preview_painted(ed, h, text, v, cursor).into_iter().filter(|(_, k)| matches!(k, crate::task_box::Kind::Box { .. })).map(|(r, k)| (r, done(k))).collect()
    }

    // spec: EDIT-016
    #[test]
    fn a_task_away_from_the_cursor_is_a_painted_box_and_raw_text_on_the_cursor_line() {
        let (v, _d) = vault_for_tests("task-box");
        let mut text = String::from("first\n- [ ] buy milk\n1. [x] done\n  * [ ] child\n- plain");
        let before = text.clone();
        let mut ed = NoteEditor::new(egui::Id::unique("task-box"));
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        // the cursor in the first line: the three tasks are boxes, ticked for the `x`
        let boxes = preview_boxes(&mut ed, &mut h, &mut text, &v, 0);
        assert_eq!(boxes.iter().map(|b| b.1).collect::<Vec<_>>(), [false, true, false], "bullet, numbered and indented tasks");
        // each box stands left of its text, on its row, and the text keeps its place right of it
        let (galley, pos) = ed.last_layout().unwrap();
        for ((rect, _), word) in boxes.iter().zip(["buy", "done", "child"]) {
            let at = galley.pos_from_cursor(CCursor::new(markdown::byte_to_char(&text, text.find(word).unwrap())));
            let (x, row) = (pos.x + at.min.x, (pos.y + at.min.y, pos.y + at.max.y));
            assert!(rect.max.x < x && x - rect.max.x < 12.0, "the box is just before {word}: {rect:?} vs {x}");
            assert!(rect.min.x >= pos.x, "the box is in the room the text has for it, not left of the text: {rect:?}");
            assert!(rect.min.y >= row.0 - 1.0 && rect.max.y <= row.1 + 1.0, "the box is on the row of {word}");
        }
        assert_eq!(text, before, "the markup stays in the text");
        // a plain list item has no box; the cursor line is raw: its box is gone
        let boxes = preview_boxes(&mut ed, &mut h, &mut text, &v, 8);
        assert_eq!(boxes.iter().map(|b| b.1).collect::<Vec<_>>(), [true, false], "the task under the cursor is raw");
    }

    // spec: EDIT-016
    #[test]
    fn a_bullet_away_from_the_cursor_is_a_painted_dot_filled_and_hollow_by_level() {
        use crate::task_box::Kind;
        let (v, _d) = vault_for_tests("bullet-dot");
        let mut text = String::from("first\n- one\n    * two\n        + three\n1. numbered\n---\n**bold** start\n*italic* start\n- [ ] task\n```\n- in code\n```\n-no space");
        let before = text.clone();
        let mut ed = NoteEditor::new(egui::Id::unique("bullet-dot"));
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        let painted = preview_painted(&mut ed, &mut h, &mut text, &v, 0);
        let kinds: Vec<_> = painted.iter().map(|p| p.1).collect();
        assert_eq!(
            kinds,
            [Kind::Bullet { level: 0 }, Kind::Bullet { level: 1 }, Kind::Bullet { level: 2 }, Kind::Box { done: false }],
            "three nested bullets alternate, then the task keeps its box; rules, bold, italic, numbers, code are none"
        );
        assert_eq!(text, before, "the markup stays in the text");
        // each dot stands left of its text, on its row
        let (galley, pos) = ed.last_layout().unwrap();
        for ((rect, _), word) in painted.iter().zip(["one", "two", "three"]) {
            let at = galley.pos_from_cursor(CCursor::new(markdown::byte_to_char(&text, text.find(word).unwrap())));
            let (x, row) = (pos.x + at.min.x, (pos.y + at.min.y, pos.y + at.max.y));
            assert!(rect.max.x < x && x - rect.max.x < 12.0, "the dot is just before {word}: {rect:?} vs {x}");
            assert!(rect.min.y >= row.0 - 1.0 && rect.max.y <= row.1 + 1.0, "the dot is on the row of {word}");
        }
        // the cursor in the first bullet: its line is raw, the other dot stays
        let kinds: Vec<_> = preview_painted(&mut ed, &mut h, &mut text, &v, 8).iter().map(|p| p.1).collect();
        assert_eq!(kinds, [Kind::Bullet { level: 1 }, Kind::Bullet { level: 2 }, Kind::Box { done: false }]);
    }

    // spec: EDIT-016
    #[test]
    fn the_bullets_of_front_matter_are_not_dots() {
        let (v, _d) = vault_for_tests("bullet-front");
        let mut text = String::from("---\ntags:\n  - a\n---\nbody\n- item");
        let mut ed = NoteEditor::new(egui::Id::unique("bullet-front"));
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        assert_eq!(preview_painted(&mut ed, &mut h, &mut text, &v, 4).len(), 1, "the item below the front matter only");
    }

    // spec: EDIT-007
    #[test]
    fn clicking_the_painted_box_in_the_preview_ticks_the_task() {
        let (v, _d) = vault_for_tests("task-box-click");
        let rel = Path::new("Start here.md");
        let mut text = String::from("first\n- [ ] buy milk\n2. [x] done");
        let mut ed = NoteEditor::new(egui::Id::unique("task-box-click"));
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        let boxes = preview_boxes(&mut ed, &mut h, &mut text, &v, 0);
        assert_eq!(boxes.len(), 2);
        let p = boxes[0].0.center();
        h.frame(&mut ed, &mut text, &v, rel, click_events(p, true));
        let (changed, _) = h.frame(&mut ed, &mut text, &v, rel, click_events(p, false));
        assert!(changed);
        assert_eq!(text, "first\n- [x] buy milk\n2. [x] done");
        // the cursor stays in the first line and the ticked task is still a box
        let range = || egui::text_edit::TextEditState::load(&h.ctx, ed.id).and_then(|st| st.cursor.char_range()).map(|r| (r.primary.index.0, r.secondary.index.0));
        assert_eq!(range(), Some((0, 0)), "the cursor did not move to the clicked line");
        crate::task_box::take_painted();
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(crate::task_box::take_painted().iter().map(|b| b.1).collect::<Vec<_>>(), [crate::task_box::Kind::Box { done: true }; 2], "the line is not raw");
        assert_eq!(ed.selection_chars(&h.ctx), Some((0, 0)));
        // a ticked box unticks (the first line is raw while it has the cursor: back to the top first)
        let boxes = preview_boxes(&mut ed, &mut h, &mut text, &v, 0);
        let p = boxes[1].0.center();
        assert!(boxes[1].1, "the box of the second task is ticked");
        h.frame(&mut ed, &mut text, &v, rel, click_events(p, true));
        h.frame(&mut ed, &mut text, &v, rel, click_events(p, false));
        assert_eq!(text, "first\n- [x] buy milk\n2. [ ] done");
    }

    // spec: EDIT-005
    #[test]
    fn enter_and_tab_keep_lists_going() {
        let (v, _d) = vault_for_tests("lists");
        let rel = Path::new("Start here.md");
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("t4"));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        let key = |key: Key, modifiers: Modifiers| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("1. [ ] buy milk".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(text, "1. [ ] buy milk\n2. [ ] ");
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Tab, Modifiers::NONE)]);
        assert_eq!(text, "1. [ ] buy milk\n    1. [ ] ");
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("oat".into())]);
        assert_eq!(text, "1. [ ] buy milk\n    1. [ ] oat");
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Tab, Modifiers::SHIFT)]);
        assert_eq!(text, "1. [ ] buy milk\n2. [ ] oat");
        // empty item + Enter ends the list
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Enter, Modifiers::NONE)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(text, "1. [ ] buy milk\n2. [ ] oat\n");
        // headings: Tab adds a level, Shift+Tab removes one
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("# Title".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Tab, Modifiers::NONE)]);
        assert!(text.ends_with("\n## Title"));
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Tab, Modifiers::SHIFT)]);
        assert!(text.ends_with("\n# Title"));
    }

    // spec: EDIT-005
    #[test]
    fn alt_arrows_move_lines() {
        let (v, _d) = vault_for_tests("move");
        let rel = Path::new("Start here.md");
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("t6"));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        let key = |key: Key, modifiers: Modifiers| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("- a\n    - b".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::ArrowUp, Modifiers::ALT)]);
        assert_eq!(text, "- b\n- a");
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::ArrowDown, Modifiers::ALT)]);
        assert_eq!(text, "- a\n- b");
    }

    // spec: EDIT-002
    #[test]
    fn file_picker_completes_paths_and_links_the_file() {
        let (v, _d) = vault_for_tests("picker");
        let rel = Path::new("Start here.md");
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("t7"));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        let key = |key: Key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("pic: [!/Peo".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Tab)]);
        assert_eq!(text, "pic: [!/People/");
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("A".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Tab)]);
        assert_eq!(text, "pic: [!/People/Ada Example.md");
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        let (_, a) = h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Enter)]);
        assert_eq!(text, "pic: [[People/Ada Example.md]]");
        assert!(matches!(a, Some(EditorAction::FilesChanged)));
    }

    // spec: EDIT-002
    #[test]
    fn file_picker_arrows_and_tab_keep_working() {
        let (v, _d) = vault_for_tests("picker2");
        let rel = Path::new("Start here.md");
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("t8"));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        let key = |key: Key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("[!/".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(ed.assist.media.items.len() > 2, "items: {:?}", ed.assist.media.items);
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::ArrowDown)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(ed.assist.media.sel, 1, "arrow down should move the selection");
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::ArrowUp)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(ed.assist.media.sel, 0);
        // Tab with several matches and nothing in common: the highlighted entry goes into the path,
        // the picker stays open and the editor keeps focus
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Tab)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(text, "[!/People/");
        assert!(ed.assist.media.active, "picker should stay open after Tab");
        assert!(h.ctx.memory(|m| m.has_focus(ed.id)), "editor should keep focus after Tab");
    }

    // spec: EDIT-002
    #[test]
    fn file_picker_ctrl_j_k_and_click() {
        let (v, _d) = vault_for_tests("picker-ctrl");
        let rel = Path::new("Start here.md");
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("picker-ctrl"));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        let ctrl = |key: Key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::CTRL };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("[!/".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(ed.assist.media.items.len() > 2, "items: {:?}", ed.assist.media.items);
        h.frame(&mut ed, &mut text, &v, rel, vec![ctrl(Key::J)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![ctrl(Key::J)]);
        assert_eq!(ed.assist.media.sel, 2, "Ctrl+J moves down");
        h.frame(&mut ed, &mut text, &v, rel, vec![ctrl(Key::K)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(ed.assist.media.sel, 1, "Ctrl+K moves up");
        assert_eq!(text, "[!/");
        // a click on a folder opens it in the path, like Enter
        let folder = ed.assist.media.items.iter().find(|e| e.is_dir).expect("a folder in the vault").name.clone();
        h.click_text(&mut ed, &mut text, &v, rel, &format!("▸ {folder}/"));
        assert_eq!(text, format!("[!/{folder}/"));
        assert!(h.ctx.memory(|m| m.has_focus(ed.id)), "the editor keeps the keyboard");
    }

    /// A folder next to the vault with a few media files in it: `a b.mp4`, `Lib/song.mp3` and `doc.pdf`.
    fn outside_files(vault_dir: &Path) -> test_dir::TestDir {
        let out = test_dir::TestDir::new_in(vault_dir.parent().unwrap(), "ed-out");
        std::fs::create_dir_all(out.join("Lib")).unwrap();
        for f in ["a b.mp4", "Lib/song.mp3", "doc.pdf", "notes.txt"] {
            std::fs::write(out.join(f), f).unwrap();
        }
        out
    }

    /// The `[!` picker of an editor in a vault with the outside files of [`outside_files`], typed up to `file`.
    fn picker_on(file: &str, tag: &str) -> (Harness, NoteEditor, String, Vault, test_dir::TestDir, test_dir::TestDir) {
        let (mut v, d) = vault_for_tests(tag);
        let out = outside_files(&d);
        v.set_libraries(&[crate::media::outside::Library { name: "Lib".into(), path: out.join("Lib") }]);
        let mut ed = NoteEditor::new(egui::Id::unique(tag.to_string()));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        let mut text = String::new();
        let rel = Path::new("Start here.md");
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        let typed = format!("see [!/../{}/{file}", out.file_name().unwrap().to_string_lossy());
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text(typed)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        (h, ed, text, v, d, out)
    }

    fn key_event(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    fn painted(h: &Harness, part: &str) -> bool {
        h.texts.iter().any(|t| t.contains(part))
    }

    // spec: MEDIA-019, MEDIA-020, EDIT-003, EDIT-002
    #[test]
    fn the_file_picker_copies_or_links_a_file_from_outside_as_the_setting_says() {
        use crate::media::intake::OutsideFiles;
        let rel = Path::new("Start here.md");
        let (y, m, day) = crate::media::local_date();
        let stamp = format!("z_media/{y:04}/{m:02}/{:02}{m:02}{day:02}_", y.rem_euclid(100));
        // Copy: as before
        let (mut h, mut ed, mut text, v, d, out) = picker_on("doc.pdf", "picker-copy");
        ed.assist.outside = OutsideFiles::Copy;
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(painted(&h, "Files from outside the vault are copied to the media folder · Alt+Shift+L: link them instead"), "the footer says what a pick does: {:?}", h.texts);
        let (_, a) = h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::Enter, Modifiers::NONE)]);
        assert_eq!(text, format!("see [[{stamp}doc.pdf]]"));
        assert!(matches!(a, Some(EditorAction::FilesChanged)) && d.join(format!("{stamp}doc.pdf")).is_file());
        // Link: the file stays where it is; a PDF is a plain link, no file list to refresh
        let (mut h, mut ed, mut text, v, d, out2) = picker_on("doc.pdf", "picker-link");
        ed.assist.outside = OutsideFiles::Link;
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(painted(&h, "linked where they are, other files are copied · Alt+Shift+L: copy them instead"), "{:?}", h.texts);
        let (_, a) = h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::Enter, Modifiers::NONE)]);
        assert_eq!(text, format!("see [doc.pdf](<{}>)", crate::media::intake::file_uri(&crate::fsutil::plain_path(out2.canonicalize().unwrap()).join("doc.pdf"))));
        assert!(a.is_none() && !d.join(format!("{stamp}doc.pdf")).exists(), "nothing copied");
        // a file under a library folder is a library link, a video is embedded
        let (mut h, mut ed, mut text, v, d3, out3) = picker_on("Lib/song.mp3", "picker-lib");
        ed.assist.outside = OutsideFiles::Link;
        h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::Enter, Modifiers::NONE)]);
        assert_eq!(text, "see ![[@Lib/song.mp3]]");
        // a file that is not a picture, PDF, sound or video is copied even with Link
        let (mut h, mut ed, mut text, v, d4, out4) = picker_on("notes.txt", "picker-txt");
        ed.assist.outside = OutsideFiles::Link;
        h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::Enter, Modifiers::NONE)]);
        assert_eq!(text, format!("see [[{stamp}notes.txt]]"));
        for _p in [out, out2, out3, out4, d, d3, d4] {}
    }

    // spec: MEDIA-019, EDIT-002
    #[test]
    fn alt_shift_l_in_the_file_picker_changes_copy_and_link_for_this_pick_only() {
        use crate::media::intake::{Choice, OutsideFiles};
        let rel = Path::new("Start here.md");
        let (mut h, mut ed, mut text, v, _d, out) = picker_on("a b.mp4", "picker-alt-l");
        ed.assist.outside = OutsideFiles::Copy;
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::L, Modifiers::ALT | Modifiers::SHIFT)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(ed.assist.media.how, Some(Choice::Link));
        assert!(painted(&h, "Alt+Shift+L: copy them instead"), "the footer follows the key: {:?}", h.texts);
        assert_eq!(text, format!("see [!/../{}/a b.mp4", out.file_name().unwrap().to_string_lossy()), "the key is not typed");
        // and back
        h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::L, Modifiers::ALT | Modifiers::SHIFT)]);
        assert_eq!(ed.assist.media.how, Some(Choice::Copy));
        h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::L, Modifiers::ALT | Modifiers::SHIFT)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::Enter, Modifiers::NONE)]);
        assert!(text.starts_with("see ![](<file://"), "linked for this pick: {text}");
        assert_eq!(ed.assist.outside, OutsideFiles::Copy, "the setting is not changed");
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(ed.assist.media.how, None, "the next pick starts from the setting again");
        // with Ask the first press chooses Link, so nothing is asked
        ed.assist.outside = OutsideFiles::Ask;
        let mut text = String::new();
        let typed = format!("[!/../{}/a b.mp4", out.file_name().unwrap().to_string_lossy());
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text(typed)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(painted(&h, "you are asked to copy or link them · Alt+Shift+L: link them"), "{:?}", h.texts);
        h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::L, Modifiers::ALT | Modifiers::SHIFT)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::Enter, Modifiers::NONE)]);
        assert!(text.starts_with("![](<file://") && ed.assist.media.asking.is_none(), "{text}");
    }

    // spec: MEDIA-019, EDIT-002
    #[test]
    fn with_ask_the_file_picker_asks_before_it_writes_and_c_l_esc_and_the_buttons_answer() {
        let rel = Path::new("Start here.md");
        let (y, m, day) = crate::media::local_date();
        let stamp = format!("z_media/{y:04}/{m:02}/{:02}{m:02}{day:02}_", y.rem_euclid(100));
        let (mut h, mut ed, mut text, v, d, out) = picker_on("a b.mp4", "picker-ask");
        assert_eq!(ed.assist.outside, crate::media::intake::OutsideFiles::Ask, "the default");
        let typed = text.clone();
        let before = walk_files(&d);
        // Enter: the question, nothing written, the path stays in the text
        h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::Enter, Modifiers::NONE)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(ed.assist.media.asking.is_some() && text == typed && walk_files(&d) == before);
        for part in ["“a b.mp4” is outside the vault.", "Copy into the vault", "Link where it is", "Cancel", "C copy · L link · Esc cancel"] {
            assert!(painted(&h, part), "{part:?} on screen: {:?}", h.texts);
        }
        // what is typed meanwhile does not reach the text; Esc goes back to the picker
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("zz".into()), key_event(Key::Backspace, Modifiers::NONE)]);
        assert_eq!(text, typed, "typing is held");
        h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::Escape, Modifiers::NONE)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(ed.assist.media.asking.is_none() && ed.assist.media.active && text == typed, "Esc cancels the pick, the picker stays");
        assert!(painted(&h, "Insert file from"), "the list is back");
        // L: linked where it is
        h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::Enter, Modifiers::NONE)]);
        let (_, a) = h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::L, Modifiers::NONE)]);
        assert!(text.starts_with("see ![](<file://") && text.ends_with("/a b.mp4>)") && a.is_none(), "{text}");
        assert!(!d.join(format!("{stamp}a b.mp4")).exists());
        // C: copied (and Enter on the question too)
        for answer in [Key::C, Key::Enter] {
            let mut text = String::new();
            let typed = format!("[!/../{}/a b.mp4", out.file_name().unwrap().to_string_lossy());
            h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text(typed)]);
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
            h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::Enter, Modifiers::NONE)]);
            assert!(ed.assist.media.asking.is_some());
            let (_, a) = h.frame(&mut ed, &mut text, &v, rel, vec![key_event(answer, Modifiers::NONE)]);
            assert!(text.starts_with(&format!("![[{stamp}a b")) && matches!(a, Some(EditorAction::FilesChanged)), "{answer:?}: {text}");
        }
        // the buttons
        for (button, linked) in [("Link where it is", true), ("Copy into the vault", false)] {
            let mut text = String::new();
            let typed = format!("[!/../{}/a b.mp4", out.file_name().unwrap().to_string_lossy());
            h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text(typed)]);
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
            h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::Enter, Modifiers::NONE)]);
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
            h.click_text(&mut ed, &mut text, &v, rel, button);
            assert_eq!(text.starts_with("![](<file://"), linked, "{button}: {text}");
            assert!(ed.assist.media.asking.is_none());
        }
        let mut text = String::new();
        let typed = format!("[!/../{}/a b.mp4", out.file_name().unwrap().to_string_lossy());
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text(typed.clone())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::Enter, Modifiers::NONE)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.click_text(&mut ed, &mut text, &v, rel, "Cancel");
        assert!(ed.assist.media.asking.is_none() && text == typed, "Cancel: {text}");
        // nothing to ask: a file of the vault, a file that is always copied
        std::fs::write(d.join("in.mp4"), b"v").unwrap();
        let mut v = v;
        v.rescan();
        for (typed, want) in [("[!/in.mp4", "![[in.mp4]]".to_string()), (&format!("[!/../{}/notes.txt", out.file_name().unwrap().to_string_lossy()), format!("[[{stamp}notes.txt]]"))] {
            let mut text = String::new();
            h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text(typed.to_string())]);
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
            h.frame(&mut ed, &mut text, &v, rel, vec![key_event(Key::Enter, Modifiers::NONE)]);
            assert_eq!(text, want);
            assert!(ed.assist.media.asking.is_none());
        }
    }

    /// Where the first embed of "intro\n![[…]]" is drawn.
    fn embed_rect(ed: &NoteEditor, size: Vec2) -> Rect {
        let (galley, pos) = ed.last_layout().unwrap();
        let c = galley.pos_from_cursor(CCursor::new(6));
        Rect::from_min_size(pos + Vec2::new(c.min.x, c.min.y + 3.0), size)
    }

    fn press(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }
    }

    // spec: EDIT-053
    #[test]
    fn a_shown_embed_has_its_link_as_a_caption_below_it_and_a_click_on_it_follows_the_link() {
        let (v, d) = vault_for_tests("caption");
        image::RgbaImage::from_pixel(200, 120, image::Rgba([200, 30, 30, 255])).save(d.join("pic.png")).unwrap();
        image::RgbaImage::from_pixel(200, 120, image::Rgba([30, 30, 200, 255])).save(d.join("other.png")).unwrap();
        let mut v = v;
        v.rescan();
        let rel = Path::new("Start here.md");
        let mut text = String::from("intro\n![[pic.png]]\n![[other.png|Sea at dusk|200]]\nafter");
        let mut ed = NoteEditor::new(egui::Id::unique("caption"));
        ed.inline_images = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.settle(&mut ed, &mut text, &v, rel);
        let find = |h: &Harness, t: &str| h.rects.iter().find(|(s, _)| s == t).map(|(_, r)| *r);
        let pic = find(&h, "pic.png").expect("the link target is the caption");
        let other = find(&h, "Sea at dusk").expect("the alias words are the caption");
        assert!(other.top() > pic.bottom() + 100.0, "the second picture comes below the first one and its caption");
        // the caption is below its picture, which is 3 points under the row's top
        let (galley, pos) = ed.last_layout().unwrap();
        let top = pos.y + galley.pos_from_cursor(CCursor::new(6)).min.y + 3.0;
        assert!(pic.top() >= top + 120.0, "below the picture: {} vs {}", pic.top(), top);
        // a click on the caption opens the file instead of showing the link text
        let at = pic.center();
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(at)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![press(at, true)]);
        let (_, action) = h.frame(&mut ed, &mut text, &v, rel, vec![press(at, false)]);
        assert!(matches!(action, Some(EditorAction::OpenLink { ref target, .. }) if target == "pic.png"), "the caption opens the target");
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(find(&h, "pic.png").is_some(), "the click did not put the cursor into the link");
        // with the cursor in the link there is no picture and no caption: the link text is shown
        ed.pending_cursor = Some(9);
        h.settle(&mut ed, &mut text, &v, rel);
        assert!(find(&h, "pic.png").is_none(), "no caption while the link is edited");
        // a picture that cannot be shown keeps its link text, without a caption
        let mut broken = String::from("![[missing.png]]");
        let mut ed2 = NoteEditor::new(egui::Id::unique("caption2"));
        ed2.inline_images = true;
        for _ in 0..3 {
            h.frame(&mut ed2, &mut broken, &v, rel, vec![]);
        }
        assert!(find(&h, "missing.png").is_none() && h.texts.iter().any(|t| t.contains("![[missing.png]]")));
    }

    // spec: EDIT-052, UX-002
    #[test]
    fn edit_052_the_width_of_the_picture_at_the_cursor_is_changed_without_the_mouse() {
        let (v, d) = vault_for_tests("resize-keys");
        image::RgbaImage::from_pixel(200, 120, image::Rgba([200, 30, 30, 255])).save(d.join("pic.png")).unwrap();
        let mut v = v;
        v.rescan();
        let rel = Path::new("Start here.md");
        let mut text = String::from("intro\n![[pic.png]]\nafter");
        let mut ed = NoteEditor::new(egui::Id::unique("resize-keys"));
        ed.inline_images = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.settle(&mut ed, &mut text, &v, rel);
        ed.set_selection(&h.ctx, CCursorRange::one(CCursor::new(7)));
        // asked long ago, while the editor was not drawn: dropped, though the cursor is in the link
        ed.width_step = Some((50.0, 0));
        assert!(h.ctx.cumulative_frame_nr() > 2);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(text, "intro\n![[pic.png]]\nafter", "an old request");
        ed.width_step = Some((50.0, h.ctx.cumulative_frame_nr()));
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(text, "intro\n![[pic.png|250]]\nafter");
        h.settle(&mut ed, &mut text, &v, rel);
        ed.set_selection(&h.ctx, CCursorRange::one(CCursor::new(0)));
        ed.width_step = Some((-50.0, h.ctx.cumulative_frame_nr()));
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(text, "intro\n![[pic.png|250]]\nafter", "no picture on this line");
        assert_eq!(ed.width_step, None);
    }

    // spec: EDIT-052
    #[test]
    fn dragging_a_corner_sets_the_width_in_the_link_and_the_buttons_do_their_work() {
        let (v, d) = vault_for_tests("resize");
        image::RgbaImage::from_pixel(200, 120, image::Rgba([200, 30, 30, 255])).save(d.join("pic.png")).unwrap();
        let mut v = v;
        v.rescan();
        let rel = Path::new("Start here.md");
        let mut text = String::from("intro\n![[pic.png]]\nafter");
        let mut ed = NoteEditor::new(egui::Id::unique("resize"));
        ed.inline_images = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.settle(&mut ed, &mut text, &v, rel);
        let r = embed_rect(&ed, Vec2::new(200.0, 120.0));
        // the bottom right corner, dragged 100 points to the right
        let corner = r.max - Vec2::splat(3.0);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(corner)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![press(corner, true)]);
        for i in 1..=5 {
            h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(corner + Vec2::new(20.0 * i as f32, 0.0))]);
        }
        assert_eq!(text, "intro\n![[pic.png]]\nafter", "the link is written when the mouse is let go");
        let (changed, _) = h.frame(&mut ed, &mut text, &v, rel, vec![press(corner + Vec2::new(100.0, 0.0), false)]);
        assert!(changed, "the editor reports the edit");
        let width: u32 = text.strip_prefix("intro\n![[pic.png|").and_then(|t| t.split_once("]]")).map(|(w, _)| w.parse().unwrap()).expect(&text);
        assert!((280..=310).contains(&width), "dragged to about 300: {width}");
        assert!(text.ends_with("]]\nafter"));
        // a width in the link is the size shown
        for _ in 0..2 {
            h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(Pos2::new(800.0, 650.0))]);
        }
        let shown = ed.last_layout().as_ref().unwrap().0.size().y;
        assert!(shown > 120.0 * 1.4, "the row is taller for the bigger picture: {shown}");
        // the 100 % button: natural size
        let r = embed_rect(&ed, Vec2::new(width as f32, width as f32 * 0.6));
        let fullscreen = Pos2::new(r.right() - 27.0, r.top() + 27.0);
        let hundred = fullscreen - Vec2::new(42.0, 0.0);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(hundred)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![press(hundred, true)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![press(hundred, false)]);
        assert_eq!(text, "intro\n![[pic.png|200]]\nafter");
        // fullscreen: opens, and Escape closes it
        for _ in 0..2 {
            h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(Pos2::new(800.0, 650.0))]);
        }
        let r = embed_rect(&ed, Vec2::new(200.0, 120.0));
        let fullscreen = Pos2::new(r.right() - 27.0, r.top() + 27.0);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(fullscreen)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![press(fullscreen, true)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![press(fullscreen, false)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(ed.embeds.full.is_some(), "the fullscreen button opened the view");
        let esc = Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        h.frame(&mut ed, &mut text, &v, rel, vec![esc]);
        assert!(ed.embeds.full.is_none(), "Escape closes it");
        assert_eq!(text, "intro\n![[pic.png|200]]\nafter");
    }

    /// The editor's cursor as `(moving end, other end)` in chars.
    fn cursor_of(h: &Harness, ed: &NoteEditor) -> (usize, usize) {
        let r = egui::text_edit::TextEditState::load(&h.ctx, ed.id).and_then(|st| st.cursor.char_range()).unwrap();
        (r.primary.index.0, r.secondary.index.0)
    }

    /// A picture 200 points wide, `![[pic.png|80]]` in `intro\n…\nafter`, with the selection `sel`
    /// (moving end, other end) set and the 100 % button clicked: the text and the selection after it.
    fn click_100_percent_with(sel: (usize, usize)) -> (String, (usize, usize)) {
        let (v, d) = vault_for_tests("resize-cursor");
        image::RgbaImage::from_pixel(200, 120, image::Rgba([200, 30, 30, 255])).save(d.join("pic.png")).unwrap();
        let mut v = v;
        v.rescan();
        let rel = Path::new("Start here.md");
        let mut text = String::from("intro\n![[pic.png|80]]\nafter");
        let mut ed = NoteEditor::new(egui::Id::unique("resize-cursor"));
        ed.inline_images = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.settle(&mut ed, &mut text, &v, rel);
        h.ctx.memory_mut(|m| m.request_focus(ed.id));
        let mut st = egui::text_edit::TextEditState::load(&h.ctx, ed.id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange { primary: CCursor::new(sel.0), secondary: CCursor::new(sel.1), h_pos: None }));
        st.store(&h.ctx, ed.id);
        for _ in 0..2 {
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
        }
        let r = embed_rect(&ed, Vec2::new(80.0, 48.0));
        let hundred = Pos2::new(r.right() - 27.0, r.top() + 27.0) - Vec2::new(42.0, 0.0);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(hundred)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![press(hundred, true)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![press(hundred, false)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        // the text box drops a selection while the button has the mouse; `last_selection` is what it shows again (EDIT-042)
        let got = if sel.0 == sel.1 { cursor_of(&h, &ed) } else { ed.last_selection.unwrap() };
        (text, got)
    }

    // spec: EDIT-052
    #[test]
    fn a_width_written_into_a_link_moves_the_cursor_and_the_selection_like_any_edit_before_them() {
        // the link is chars 6..21 (`![[pic.png|80]]`) and becomes 22 long: one char more
        let (text, cur) = click_100_percent_with((22, 22));
        assert_eq!(text, "intro\n![[pic.png|200]]\nafter");
        assert_eq!(cur, (23, 23), "the cursor after the link stays after it");
        assert_eq!(click_100_percent_with((2, 2)).1, (2, 2), "the cursor before the link stays");
        assert_eq!(click_100_percent_with((4, 1)).1, (4, 1), "a selection before the link stays");
        assert_eq!(click_100_percent_with((26, 23)).1, (27, 24), "a selection behind the link moves as a whole");
    }

    // spec: LINK-085
    #[test]
    fn link_085_links_dropped_into_a_table_row_get_an_escaped_bar() {
        let (v, _d) = vault_for_tests("drop-row");
        let rel = Path::new("Start here.md");
        let mut text = String::from("| a |\n|---|\n| x |\n\nplain");
        let mut ed = NoteEditor::new(egui::Id::unique("drop-row"));
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        let at = text.find("x |").unwrap() + 1;
        ed.insert_links(rel, Some(at), "[[Plan|words]]".into());
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(text.contains("[[Plan\\|words]]"), "{text:?}");
        let end = text.chars().count();
        ed.insert_links(rel, Some(end), "[[Plan|words]]".into());
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(text.ends_with("[[Plan|words]]"), "outside a table the bar stays as it is: {text:?}");
    }

    // spec: EDIT-052
    #[test]
    fn a_cursor_end_moves_by_the_change_in_the_links_length_and_one_inside_goes_to_its_end() {
        let link = 6..21; // `![[pic.png|80]]`
        for (at, longer, shorter, removed) in [(2, 2, 2, 2), (6, 6, 6, 6), (22, 23, 21, 19), (21, 22, 20, 18), (10, 22, 20, 18), (20, 22, 20, 18)] {
            assert_eq!(after_relink(at, &link, 16), longer, "{at}: a longer link (`|1200`)");
            assert_eq!(after_relink(at, &link, 14), shorter, "{at}: a shorter link (`|8`)");
            assert_eq!(after_relink(at, &link, 12), removed, "{at}: a link without width");
        }
    }

    // spec: EDIT-052
    #[test]
    fn a_width_dragged_into_a_link_keeps_the_cursor_after_the_link() {
        let (v, d) = vault_for_tests("resize-cursor-drag");
        image::RgbaImage::from_pixel(200, 120, image::Rgba([200, 30, 30, 255])).save(d.join("pic.png")).unwrap();
        let mut v = v;
        v.rescan();
        let rel = Path::new("Start here.md");
        let mut text = String::from("intro\n![[pic.png]]\nafter");
        let mut ed = NoteEditor::new(egui::Id::unique("resize-cursor-drag"));
        ed.inline_images = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.settle(&mut ed, &mut text, &v, rel);
        // the cursor at the start of "after"
        let mut st = egui::text_edit::TextEditState::load(&h.ctx, ed.id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(19))));
        st.store(&h.ctx, ed.id);
        for _ in 0..2 {
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
        }
        let corner = embed_rect(&ed, Vec2::new(200.0, 120.0)).max - Vec2::splat(3.0);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(corner)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![press(corner, true)]);
        for i in 1..=5 {
            h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(corner + Vec2::new(20.0 * i as f32, 0.0))]);
        }
        h.frame(&mut ed, &mut text, &v, rel, vec![press(corner + Vec2::new(100.0, 0.0), false)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(text.contains("|") && text.ends_with("]]\nafter"), "{text}");
        let start = text.chars().count() - "after".chars().count();
        assert_eq!(cursor_of(&h, &ed), (start, start), "{text:?}");
    }

    // spec: MEDIA-012
    #[test]
    fn a_video_is_resized_by_its_corner_and_has_the_buttons_too() {
        let (v, d) = vault_for_tests("resize-video");
        std::fs::write(d.join("clip.mp4"), b"not really a video").unwrap();
        let mut v = v;
        v.rescan();
        let rel = Path::new("Start here.md");
        let mut text = String::from("intro\n![[clip.mp4]]\nafter");
        let mut ed = NoteEditor::new(egui::Id::unique("resize-video"));
        ed.inline_images = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.settle(&mut ed, &mut text, &v, rel);
        let card = crate::media::widget::card_size(&d.join("clip.mp4"), 880.0, None);
        let r = embed_rect(&ed, card);
        let corner = r.max - Vec2::splat(3.0);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(corner)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![press(corner, true)]);
        for i in 1..=5 {
            h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(corner - Vec2::new(20.0 * i as f32, 0.0))]);
        }
        h.frame(&mut ed, &mut text, &v, rel, vec![press(corner - Vec2::new(100.0, 0.0), false)]);
        let width: u32 = text.strip_prefix("intro\n![[clip.mp4|").and_then(|t| t.split_once("]]")).map(|(w, _)| w.parse().unwrap()).expect(&text);
        assert!((520..=560).contains(&width), "narrowed from 640 by about 100: {width}");
        // fullscreen: the view opens over the whole window
        for _ in 0..2 {
            h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(Pos2::new(800.0, 650.0))]);
        }
        let r = embed_rect(&ed, crate::media::widget::card_size(&d.join("clip.mp4"), 880.0, Some(width as f32)));
        let art = crate::media::widget::video_art_rect(r);
        let fullscreen = Pos2::new(art.right() - 27.0, art.top() + 27.0);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(fullscreen)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![press(fullscreen, true)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![press(fullscreen, false)]);
        assert!(matches!(ed.embeds.full, Some(crate::media::embed::Full::Video(_))));
    }

    // spec: EDIT-006
    #[test]
    fn inline_images_show_until_the_cursor_enters_the_link() {
        let (v, d) = vault_for_tests("inline");
        image::RgbaImage::from_pixel(200, 120, image::Rgba([200, 30, 30, 255])).save(d.join("pic.png")).unwrap();
        let mut v = v;
        v.rescan();
        let rel = Path::new("Start here.md");
        let mut text = String::from("intro\n![[pic.png]]\nafter");
        let mut ed = NoteEditor::new(egui::Id::unique("t9"));
        ed.inline_images = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.settle(&mut ed, &mut text, &v, rel);
        let tall = ed.last_layout().as_ref().unwrap().0.size().y;
        assert!(tall > 120.0, "image row should make room for the picture, height {tall}");
        // put the cursor inside the link: the text comes back, the row is normal again
        ed.pending_cursor = Some(9);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        let short = ed.last_layout().as_ref().unwrap().0.size().y;
        assert!(short < 100.0, "with the cursor in the link it should be plain text, height {short}");
        assert_eq!(text, "intro\n![[pic.png]]\nafter");
        // setting off: never a picture
        let mut ed2 = NoteEditor::new(egui::Id::unique("t10"));
        h.frame(&mut ed2, &mut text, &v, rel, vec![]);
        assert!(ed2.last_layout().as_ref().unwrap().0.size().y < 100.0);
    }

    // spec: EDIT-473
    #[test]
    fn edit_473_a_picture_stays_text_while_its_label_is_written() {
        let (v, d) = vault_for_tests("label-typing");
        image::RgbaImage::from_pixel(200, 120, image::Rgba([200, 30, 30, 255])).save(d.join("pic.png")).unwrap();
        let mut v = v;
        v.rescan();
        let rel = Path::new("Start here.md");
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        for (n, typed) in ["{", "{#fi", "{#fig:pla", "{#fig:plane}"].into_iter().enumerate() {
            let mut text = format!("intro\n![[pic.png]]{typed}");
            let mut ed = NoteEditor::new(egui::Id::unique(("label-typing", n)));
            ed.inline_images = true;
            h.settle(&mut ed, &mut text, &v, rel);
            let pictured = ed.last_layout().as_ref().unwrap().0.size().y;
            assert!(pictured > 120.0, "{typed}: a picture while the cursor is elsewhere, height {pictured}");
            ed.pending_cursor = Some(text.chars().count());
            for _ in 0..3 {
                h.frame(&mut ed, &mut text, &v, rel, vec![]);
            }
            let typing = ed.last_layout().as_ref().unwrap().0.size().y;
            assert!(typing < 100.0, "{typed}: plain text with the cursor behind the label, height {typing}");
        }
    }

    /// The editor on `text` (the markdown preview) with `icon.png` (64 x 64) and `pic.png` (200 x 120)
    /// in its vault, run until the pictures are there: the editor, the height of its layout and the
    /// rectangles of the pictures that were painted in the last frame.
    fn edit_191_run(text: &str, tag: &str) -> (NoteEditor, f32, Vec<Rect>) {
        let (v, d) = vault_for_tests(tag);
        image::RgbaImage::from_pixel(64, 64, image::Rgba([30, 30, 200, 255])).save(d.join("icon.png")).unwrap();
        image::RgbaImage::from_pixel(200, 120, image::Rgba([200, 30, 30, 255])).save(d.join("pic.png")).unwrap();
        let mut v = v;
        v.rescan();
        let rel = Path::new("Start here.md");
        let mut text = text.to_string();
        let mut ed = NoteEditor::new(egui::Id::unique(tag));
        ed.inline_images = true;
        ed.live_preview = true;
        let ctx = egui::Context::default();
        let looks = crate::media::look::Looks::of(&ctx);
        let (mut time, mut idle, mut pictures) = (0.0, 0, Vec::new());
        for _ in 0..500 {
            time += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))), time: Some(time), ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                crate::overlay::begin_frame(ui.ctx());
                egui::CentralPanel::default().show(ui, |ui| {
                    ed.show(ui, &mut text, &v, Note { rel, undo: &mut crate::undo::Histories::default() }, &EditorFonts::uniform(15.0), false);
                });
            });
            out.textures_delta.clear();
            fn walk(s: &Shape, out: &mut Vec<Rect>) {
                match s {
                    Shape::Mesh(m) if m.texture_id != egui::TextureId::default() => out.push(m.calc_bounds()),
                    Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            pictures.clear();
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut pictures));
            idle = if looks.busy() { 0 } else { idle + 1 };
            if idle >= 4 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let height = ed.last_layout().as_ref().unwrap().0.size().y;
        (ed, height, pictures)
    }

    // spec: EDIT-191
    #[test]
    fn edit_191_a_small_picture_in_a_line_is_drawn_in_it_and_the_row_stays_as_high_as_the_text() {
        // 15 points of text: the line is 22.5 high
        let (_, plain, _) = edit_191_run("an icon here and more", "edit191-plain");
        for link in ["![[icon.png|18]]", "![[icon.png|Spell|18]]", "![[icon.png|18x18]]"] {
            let (ed, height, pictures) = edit_191_run(&format!("an icon {link} here and more"), "edit191-small");
            assert_eq!(pictures.len(), 1, "{link}: {pictures:?}");
            let pic = pictures[0];
            assert!((pic.width() - 18.0).abs() < 0.6 && (pic.height() - 18.0).abs() < 0.6, "{link}: the size of the link: {:?}", pic.size());
            assert_eq!(height, plain, "{link}: the row is as high as a row of text");
            let (galley, pos) = ed.last_layout().unwrap();
            assert_eq!(galley.rows.len(), 1, "{link}: one row");
            assert!(crate::task_box::gaps(&galley.job).is_empty(), "{link}: its room is no task box or bullet");
            // in the room of the link text, the words go on after it, on the same row
            let x = |i: usize| pos.x + galley.pos_from_cursor(egui::text::CCursor::new(i)).min.x;
            let end = "an icon ".len() + link.len();
            assert!((pic.min.x - x("an icon ".len())).abs() < 5.0, "{link}: starts at the link: {} {}", pic.min.x, x(8));
            assert!(x(end) >= pic.max.x - 1.0 && x(end) - pic.max.x < 5.0, "{link}: the text goes on right after it: {} {}", pic.max.x, x(end));
            // it sits on the line of the text, not above or below the row
            let row = Rect::from_min_size(pos, galley.size());
            assert!(pic.min.y >= row.min.y - 2.0 && pic.max.y <= row.max.y + 6.0, "{link}: in the row {row:?}: {pic:?}");
        }
        // two icons in one line, a picture of the size 0 does not exist
        let (_, height, pictures) = edit_191_run("a ![[icon.png|18]] b ![[icon.png|18]] c", "edit191-two");
        assert_eq!((pictures.len(), height), (2, plain));
        assert!((pictures[0].center().y - pictures[1].center().y).abs() < 0.5 && pictures[0].max.x < pictures[1].min.x);
    }

    // spec: EDIT-191
    #[test]
    fn edit_191_an_icon_up_to_one_and_a_half_lines_makes_its_row_as_tall_as_itself_and_no_more() {
        // 15 points of text: the line is 22.5, the limit 33.75; the text after the icon is on a line of its own
        let (_, plain, _) = edit_191_run("an icon here\nnext", "edit191-plain3");
        let (_, level, pictures) = edit_191_run("an icon ![[icon.png|18]] here\nnext", "edit191-18");
        assert_eq!((pictures.len(), level), (1, plain), "18 points: the rows are as before");
        let (ed, tall, pictures) = edit_191_run("an icon ![[icon.png|32]] here\nnext", "edit191-32");
        assert_eq!(pictures.len(), 1, "32 points is small: {pictures:?}");
        let pic = pictures[0];
        assert!((pic.height() - 32.0).abs() < 0.6);
        assert!(tall > plain + 8.0 && tall < plain + 11.0, "the row grew by what the icon is taller than the line (9.5): {plain} {tall}");
        let (galley, pos) = ed.last_layout().unwrap();
        assert_eq!(galley.rows.len(), 2, "one row for the icon's line and one for the next");
        let first = galley.rows[0].rect().translate(pos.to_vec2());
        let second = pos.y + galley.rows[1].pos.y;
        assert!(pic.min.y >= first.min.y - 1.0 && pic.max.y <= first.max.y + 3.0, "the icon is in its row {first:?}: {pic:?}");
        assert!(pic.max.y <= second + 3.0, "it does not run into the next line: {} {second}", pic.max.y);
        // 33 points is small, 34 is more than 1.5 lines (33.75): a block with a row of its own
        let (_, _, p33) = edit_191_run("an icon ![[icon.png|33]] here", "edit191-33");
        assert_eq!(p33.len(), 1);
        let (_, h34, _) = edit_191_run("an icon ![[icon.png|34]] here", "edit191-34");
        assert!(h34 > 50.0, "a block row of its own: {h34}");
    }

    // spec: EDIT-191
    #[test]
    fn edit_191_on_a_heading_line_the_small_size_is_taken_against_the_headings_line() {
        assert_eq!(line_height_at("a\n# h ![[i.png|40]]", 6, 15.0), 15.0 * 1.75 * 1.5, "a heading's line is its own size");
        assert_eq!(line_height_at("a\n# h ![[i.png|40]]", 0, 15.0), 22.5, "the line above it is not");
        assert_eq!(line_height_at("#nospace ![[i.png|40]]", 10, 15.0), 22.5, "a hash without a space is no heading");
        // 40 points is 1.78 lines of 15-point text, more than the 1.5 of a body line, but less than 1.5 lines of a first-level heading
        let (_, plain, _) = edit_191_run("# an icon here\nnext", "edit191-head-plain");
        let (_, head, pictures) = edit_191_run("# an icon ![[icon.png|40]] here\nnext", "edit191-head-40");
        assert_eq!(pictures.len(), 1);
        assert!((pictures[0].width() - 40.0).abs() < 0.6, "at the size of its link: {:?}", pictures[0].size());
        assert!(head < plain + 30.0, "in the line, not a block of its own: {plain} {head}");
        let (_, body, _) = edit_191_run("an icon ![[icon.png|40]] here\nnext", "edit191-body-40");
        let (_, body_plain, _) = edit_191_run("an icon here\nnext", "edit191-body-plain");
        assert!(body > body_plain + 30.0, "the same size in a body line is a block: {body_plain} {body}");
    }

    // spec: EDIT-191
    #[test]
    fn edit_191_a_big_size_or_a_picture_alone_on_its_line_is_a_block_in_the_editor() {
        let (_, plain, _) = edit_191_run("an icon here and more", "edit191-plain2");
        // 100 wide and 60 high is more than a line: the row has the room of the picture as before
        let (_, height, pictures) = edit_191_run("an icon ![[pic.png|100]] here", "edit191-big");
        assert_eq!(pictures.len(), 1);
        assert!(height > plain + 50.0 && (pictures[0].width() - 100.0).abs() < 0.6, "{height} {:?}", pictures[0].size());
        // no size at all
        let (_, height, _) = edit_191_run("an icon ![[icon.png]] here", "edit191-none");
        assert!(height > plain + 40.0, "{height}");
        // alone on its line a small size is a block of that size, with the row of the picture
        let (_, height, pictures) = edit_191_run("an icon\n![[icon.png|18]]\nhere", "edit191-alone");
        assert!(pictures.len() == 1 && (pictures[0].width() - 18.0).abs() < 0.6, "{pictures:?}");
        assert!(height > plain + 18.0, "a row of its own: {height}");
    }

    // spec: EDIT-017
    #[test]
    fn edit_017_embeds_on_the_raw_lines_around_the_cursor_show_their_link_text() {
        let (v, d) = vault_for_tests("preview-embed");
        image::RgbaImage::from_pixel(200, 120, image::Rgba([200, 30, 30, 255])).save(d.join("pic.png")).unwrap();
        let mut v = v;
        v.rescan();
        let rel = Path::new("Start here.md");
        let mut text = String::from("intro\n\n![[pic.png]]\nafter");
        let mut ed = NoteEditor::new(egui::Id::unique("preview-embed"));
        ed.inline_images = true;
        ed.live_preview = true;
        ed.preview_raw_lines = 1;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        let height = |ed: &NoteEditor| ed.last_layout().as_ref().unwrap().0.size().y;
        let mut settle = |ed: &mut NoteEditor, text: &mut String, cursor: usize| {
            ed.pending_cursor = Some(cursor);
            for _ in 0..3 {
                h.frame(ed, text, &v, rel, vec![]);
            }
        };
        // cursor on line 0: the embed (line 2) is two lines away, it stays a picture
        settle(&mut ed, &mut text, 0);
        assert!(height(&ed) > 120.0, "a picture two lines away, height {}", height(&ed));
        // cursor on the empty line 1, next to the embed: with one raw line around it, link text
        settle(&mut ed, &mut text, 6);
        assert!(height(&ed) < 100.0, "the embed next to the cursor is raw, height {}", height(&ed));
        // the same from the line after it
        let end = text.len() - 1;
        settle(&mut ed, &mut text, end);
        assert!(height(&ed) < 100.0, "the embed before the cursor line is raw, height {}", height(&ed));
        // no raw lines around the cursor: only the cursor's own line counts
        ed.preview_raw_lines = 0;
        settle(&mut ed, &mut text, 6);
        assert!(height(&ed) > 120.0, "with 0 the neighbouring embed is a picture, height {}", height(&ed));
        assert_eq!(text, "intro\n\n![[pic.png]]\nafter");
    }

    // spec: EDIT-002
    #[test]
    fn escape_closes_the_file_picker() {
        let (v, _d) = vault_for_tests("esc");
        let rel = Path::new("Start here.md");
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("t11"));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        let key = |key: Key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("[!/".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(ed.assist.media.active);
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Escape)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(!ed.assist.media.active, "Esc should close the picker");
        assert!(!ed.picker_visible(), "the popup should not be drawn");
        assert_eq!(text, "[!/");
        // losing focus for a moment (e.g. clicking elsewhere) doesn't bring it back
        h.ctx.memory_mut(|m| m.surrender_focus(ed.id));
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.ctx.memory_mut(|m| m.request_focus(ed.id));
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(!ed.picker_visible(), "a closed picker should stay closed");
        // typing on keeps it closed for this [! ...
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("P".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(!ed.picker_visible());
        // ... but a new [! opens it again
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text(" [!/".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(ed.picker_visible());
    }

    // spec: EDIT-002
    #[test]
    fn picker_safety_net_when_keys_reach_the_text_box() {
        // On some desktops the keys arrive as plain typed text instead of key presses.
        // Then a tab or newline lands in the text: the picker must take it back and do its job.
        let (v, _d) = vault_for_tests("net");
        let rel = Path::new("Start here.md");
        let mut text = String::from("start\n");
        let mut ed = NoteEditor::new(egui::Id::unique("t12"));
        ed.pending_cursor = Some(6);
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("[!/Peo".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(ed.picker_visible());
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("\t".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(text, "start\n[!/People/", "a typed tab should complete, not stay in the text");
        assert!(ed.picker_visible());
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("\t".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(text, "start\n[!/People/Ada Example.md", "the only entry gets completed");
        // a second tab with nothing left to complete changes nothing and doesn't finish the link
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("\t".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(text, "start\n[!/People/Ada Example.md");
        assert!(ed.picker_visible());
        // Enter picks the file
        let enter = Event::Key { key: Key::Enter, physical_key: Some(Key::Enter), pressed: true, repeat: false, modifiers: Modifiers::NONE };
        h.frame(&mut ed, &mut text, &v, rel, vec![enter]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(text, "start\n[[People/Ada Example.md]]");
    }

    // spec: EDIT-002
    #[test]
    fn double_bracket_bang_opens_only_the_file_picker() {
        // `[[!` must not also open the note suggestions (they took the keys away from the picker)
        assert_eq!(link_query("[[!../x", 7), None);
        assert_eq!(link_query("[[!", 3), None);
        let (v, _d) = vault_for_tests("bb");
        let rel = Path::new("Start here.md");
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("t13"));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        let key = |key: Key| Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("[[!/".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(ed.picker_visible());
        assert!(!ed.assist.ac_active, "note suggestions must stay closed for [[!");
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::ArrowDown)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(ed.assist.media.sel, 1);
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::ArrowUp)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("Peo".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Tab)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(text, "[[!/People/");
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Tab)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(text, "[[!/People/Ada Example.md");
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Enter)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(text, "[[People/Ada Example.md]]");
        // Esc closes it
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text(" [[!/".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(ed.picker_visible());
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Escape)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(!ed.picker_visible());
        assert!(!ed.assist.ac_active);
    }

    // spec: EDIT-006
    #[test]
    fn drawings_and_pdfs_show_inline_like_pictures() {
        let (v, d) = vault_for_tests("inline-art");
        std::fs::write(d.join("doc.pdf"), crate::pdf::view::sample_pdf()).unwrap();
        let mut v = v;
        v.rescan();
        let rel = Path::new("Start here.md");
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        crate::theme::install_fonts(&h.ctx);
        for (text, what) in [("intro\n![[How notes connect.excalidraw]]\nafter", "drawing"), ("intro\n![[doc.pdf]]\nafter", "pdf")] {
            let mut text = text.to_string();
            let mut ed = NoteEditor::new(egui::Id::unique(("inline-art", what)));
            ed.inline_images = true;
            let mut tall = 0.0;
            let end = std::time::Instant::now() + test_dir::HANG_GUARD;
            while std::time::Instant::now() < end {
                h.frame(&mut ed, &mut text, &v, rel, vec![]);
                tall = ed.last_layout().as_ref().unwrap().0.size().y;
                if tall > 120.0 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10)); // PDFs render in the background
            }
            assert!(tall > 120.0, "{what} is shown inline, height {tall}");
            // with the cursor in the link, the link text is back
            ed.pending_cursor = Some(9);
            h.settle(&mut ed, &mut text, &v, rel);
            assert!(ed.last_layout().as_ref().unwrap().0.size().y < 100.0, "{what}: link text while editing it");
        }
    }

    // spec: EDIT-006
    #[test]
    fn typing_keeps_pictures_in_place() {
        // regression: on every keypress the picture became link text for one frame, so it
        // flickered and the view jumped
        let (v, d) = vault_for_tests("noflicker");
        image::RgbaImage::from_pixel(200, 120, image::Rgba([200, 30, 30, 255])).save(d.join("pic.png")).unwrap();
        let mut v = v;
        v.rescan();
        let rel = Path::new("Start here.md");
        let mut text = String::from("intro\n![[pic.png]]\nafter");
        let mut ed = NoteEditor::new(egui::Id::unique("t-noflicker"));
        ed.inline_images = true;
        ed.pending_cursor = Some(text.chars().count()); // cursor at the end, outside the link
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.settle(&mut ed, &mut text, &v, rel);
        let tall = ed.last_layout().as_ref().unwrap().0.size().y;
        assert!(tall > 120.0);
        for (i, ch) in ["x", "y", "z"].iter().enumerate() {
            h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text(ch.to_string())]);
            let now = ed.last_layout().as_ref().unwrap().0.size().y;
            assert!(now > 120.0, "keypress {i}: the picture must stay a picture in the frame of the keypress (height {now})");
        }
        assert_eq!(text, "intro\n![[pic.png]]\nafterxyz");
        // typing in front of the picture moves it, it still stays a picture
        ed.pending_cursor = Some(0);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("Q".into())]);
        assert!(ed.last_layout().as_ref().unwrap().0.size().y > 120.0);
        assert!(text.starts_with("Qintro"));
    }

    // spec: EDIT-006
    #[test]
    fn remapping_follows_edits() {
        let keys = vec![("![[a.png]]".to_string(), 50.0), ("![[b.png]]".to_string(), 60.0)];
        let t = "x ![[a.png]] y ![[b.png]]";
        let r = remap_images(t, &keys);
        assert_eq!(r.len(), 2);
        assert_eq!(&t[r[1].0.clone()], "![[b.png]]");
        let t2 = "NEW TEXT x ![[a.png]] y ![[b.png]]";
        let r2 = remap_images(t2, &keys);
        assert_eq!(r2[0].0.start, 11);
        assert_eq!(r2[1].2, 1);
        // an embed removed by the edit is skipped, the rest still match
        let r3 = remap_images("only ![[b.png]]", &keys);
        assert_eq!(r3.len(), 1);
        assert_eq!(r3[0].2, 1);
        // a link that was shown as text (cursor inside) is not a key and stays text
        assert!(remap_images("![[c.png]]", &keys).is_empty());
    }

    // spec: EDIT-001
    #[test]
    fn escape_closes_the_note_suggestions() {
        let (v, _d) = vault_for_tests("acesc");
        let rel = Path::new("Start here.md");
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("t-acesc"));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        let key = |key: Key| Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("see [[Ide".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(ed.assist.ac_active, "suggestions open");
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Escape)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(!ed.assist.ac_active, "Esc closes the note suggestions");
        assert_eq!(text, "see [[Ide", "text unchanged");
        // typing on keeps them closed for this [[
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("a".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(!ed.assist.ac_active);
        // Enter after Esc is a normal new line, not a pick
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Enter)]);
        assert!(!text.contains("]]"), "nothing was picked: {text:?}");
        // a new [[ opens them again
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text(" [[We".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(ed.assist.ac_active, "a new [[ opens the suggestions");
    }

    /// A vault with tags `projects/shale`, `prj-x`, `alpha` and `my-projects`, and an editor with focus.
    fn tag_vault(tag: &str) -> (Vault, test_dir::TestDir) {
        let (_, d) = vault_for_tests(tag);
        std::fs::write(d.join("Tagged.md"), "#projects/shale #prj-x\n#alpha\n---\ntags: [my-projects]\n---\n").unwrap();
        std::fs::write(d.join("Tagged2.md"), "---\ntags: [my-projects]\n---\nbody\n").unwrap();
        (Vault::open(&d).unwrap(), d)
    }

    // spec: EDIT-120
    #[test]
    fn edit_120_typing_a_tag_lists_the_matches_best_first_and_the_keys_choose_and_pick() {
        let (v, _d) = tag_vault("tagac");
        let rel = Path::new("Start here.md");
        let key = |key: Key| Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE };
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("t-tagac"));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("see #prj".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(ed.assist.tags.active && ed.assist.is_open());
        assert_eq!(ed.assist.tags.items[0].insert, "prj-x", "the prefix first");
        assert!(["projects/shale", "my-projects"].iter().all(|t| ed.assist.tags.items.iter().any(|i| i.insert == *t)), "then those with the letters in order: {:?}", ed.assist.tags.items);
        // typing on filters
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("e".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        let (a, b) = (ed.assist.tags.items.iter().position(|t| t.insert == "my-projects"), ed.assist.tags.items.iter().position(|t| t.insert == "projects/shale"));
        assert!(a < b && b.is_some(), "equal matches go alphabetically: {:?}", ed.assist.tags.items);
        let sel = b.unwrap();
        // ↓ and ↑ move, Ctrl+J as well, and nothing is typed
        let n = ed.assist.tags.items.len();
        for _ in 0..sel {
            h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::ArrowDown)]);
        }
        assert_eq!(ed.assist.tags.sel, sel);
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::ArrowUp)]);
        assert_eq!(ed.assist.tags.sel, sel - 1);
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::ArrowDown)]);
        assert_eq!(ed.assist.tags.sel, sel);
        for _ in 0..n - sel {
            h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::ArrowDown)]);
        }
        assert_eq!(ed.assist.tags.sel, 0, "wraps round");
        for _ in 0..n - sel {
            h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::ArrowUp)]);
        }
        assert_eq!(ed.assist.tags.sel, sel);
        assert_eq!(text, "see #prje");
        // Enter picks the chosen tag instead of a new line
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Enter)]);
        assert_eq!(text, "see #projects/shale");
        assert!(!ed.assist.tags.active, "the list closes after the pick");
        // Tab picks as well
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text(" #alp".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Tab)]);
        assert_eq!(text, "see #projects/shale #alpha");
    }

    // spec: EDIT-120
    #[test]
    fn edit_120_escape_closes_the_tag_list_for_that_tag_and_enter_is_a_new_line_again() {
        let (v, _d) = tag_vault("tagesc");
        let rel = Path::new("Start here.md");
        let key = |key: Key| Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE };
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("t-tagesc"));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("#al".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(ed.assist.tags.active);
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Escape)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(!ed.assist.tags.active, "Esc closes the list");
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Enter)]);
        assert_eq!(text, "#al\n", "no pick: a new line");
    }

    // spec: EDIT-120
    #[test]
    fn edit_120_no_tag_list_in_code_in_a_url_on_a_heading_or_for_a_tag_nobody_has() {
        let (v, _d) = tag_vault("tagno");
        let rel = Path::new("Start here.md");
        for typed in ["```\n#al", "use `x #al", "https://example.com/#al", "# al", "## al", "#zzzz"] {
            let mut text = String::new();
            let mut ed = NoteEditor::new(egui::Id::unique(("t-tagno", typed)));
            ed.request_focus = true;
            let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
            h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text(typed.into())]);
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
            assert!(!ed.assist.tags.active, "no list for {typed:?}");
        }
    }

    // spec: EDIT-120
    #[test]
    fn edit_120_a_tags_property_in_the_front_matter_lists_tags_and_a_pick_completes_the_word() {
        let (v, _d) = tag_vault("tagfm");
        let rel = Path::new("Start here.md");
        let key = |key: Key| Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE };
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("t-tagfm"));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("---\ntags: [a, shale".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(ed.assist.tags.active, "open in the tags property");
        assert_eq!(ed.assist.tags.items.iter().map(|c| c.insert.as_str()).collect::<Vec<_>>(), ["projects/shale"]);
        h.frame(&mut ed, &mut text, &v, rel, vec![key(Key::Enter)]);
        assert_eq!(text, "---\ntags: [a, projects/shale");
        // another property has none
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("]\ntitle: alp".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(!ed.assist.tags.active, "no list in another property");
    }

    // spec: EDIT-009
    #[test]
    fn clicking_a_web_link_opens_the_browser_action() {
        let (v, _d) = vault_for_tests("web");
        let rel = Path::new("Start here.md");
        let mut text = String::from("see [this is google](https://google.com) ok");
        let mut ed = NoteEditor::new(egui::Id::unique("t5"));
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        match click_word(&mut h, &mut ed, &mut text, &v, rel, "google]") {
            Some(EditorAction::OpenUrl(u)) => assert_eq!(u, "https://google.com"),
            _ => panic!("clicking a web link should open it"),
        }
    }

    // spec: EDIT-218, EDIT-009
    #[test]
    fn edit_218_a_wiki_link_in_the_raw_front_matter_is_followed_like_one_in_the_body() {
        let (v, _d) = vault_for_tests("front-link");
        let rel = Path::new("Start here.md");
        let mut text = String::from("---\ncustomer: \"[[Notes and links|The customer]]\"\nsite: https://example.org/t\n---\n\nbody [[Notes and links]]\n");
        let mut ed = NoteEditor::new(egui::Id::unique("front-link"));
        ed.properties_view = crate::config::PropertiesView::Raw;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        match click_word(&mut h, &mut ed, &mut text, &v, rel, "The customer") {
            Some(EditorAction::OpenLink { target, new_tab, .. }) => assert_eq!((target.as_str(), new_tab), ("Notes and links", false)),
            _ => panic!("a link in the front matter should open the note"),
        }
        match click_word(&mut h, &mut ed, &mut text, &v, rel, "example.org") {
            Some(EditorAction::OpenUrl(u)) => assert_eq!(u, "https://example.org/t"),
            _ => panic!("an address in the front matter should open the browser"),
        }
    }

    // spec: LINK-044
    #[test]
    fn link_044_a_click_on_a_link_in_a_callout_carries_its_place_in_the_note() {
        let (v, _d) = vault_for_tests("callout-link-place");
        let rel = Path::new("Start here.md");
        let mut text = String::from("See [[Zed Missing|Body]] today.\n\n> [!info] Attendees\n> - [[Zed Missing|Listed]]\n> > - [[Zed Missing|Deep]]\n");
        let mut ed = NoteEditor::new(egui::Id::unique("callout-link-place"));
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        for word in ["Body", "Listed", "Deep"] {
            let link = text.find(&format!("[[Zed Missing|{word}]]")).unwrap();
            match click_word(&mut h, &mut ed, &mut text, &v, rel, word) {
                Some(EditorAction::OpenLink { at: Some(at), .. }) => assert!((link..link + "[[Zed Missing|]]".len() + word.len()).contains(&at), "{word}: {at} is inside the link at {link}"),
                _ => panic!("a click on {word} should open its link with its place"),
            }
        }
    }

    // spec: EDIT-001
    #[test]
    fn typing_double_brackets_suggests_and_completes() {
        let (v, _d) = vault_for_tests("ac");
        let rel = Path::new("Start here.md");
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("t3"));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("See [[Notes and l".into())]);
        assert_eq!(text, "See [[Notes and l");
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        let enter = Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        h.frame(&mut ed, &mut text, &v, rel, vec![enter]);
        assert_eq!(text, "See [[Notes and links]]");
    }

    // spec: EDIT-001
    #[test]
    fn edit_001_the_last_entry_of_the_list_writes_the_link_and_asks_for_the_note() {
        let (v, _d) = vault_for_tests("ac-create");
        let rel = Path::new("Start here.md");
        let enter = Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("ac-create"));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("See [[Zebra crossing".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(ed.assist.ac_labels, ["＋ Create “Zebra crossing”"], "a name that is no note offers to create it");
        let (_, act) = h.frame(&mut ed, &mut text, &v, rel, vec![enter.clone()]);
        assert_eq!(text, "See [[Zebra crossing]]");
        assert!(matches!(act, Some(EditorAction::CreateLinkedNote { name, cursor }) if name == "Zebra crossing" && cursor == "See [[Zebra crossing]]".chars().count()));
        // a note that exists is only linked
        let mut text = String::new();
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("[[Notes and l".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        let (_, act) = h.frame(&mut ed, &mut text, &v, rel, vec![enter]);
        assert_eq!(text, "[[Notes and links]]");
        assert!(act.is_none());
    }

    // spec: EDIT-001
    #[test]
    fn clicking_or_ctrl_j_k_in_the_note_suggestions() {
        let (v, _d) = vault_for_tests("ac-click");
        let rel = Path::new("Start here.md");
        let ctrl = |key: Key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::CTRL };
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("ac-click"));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("See [[".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        let n = ed.assist.ac_labels.len();
        assert!(n > 2, "several entries: {:?}", ed.assist.ac_labels);
        // Ctrl+J / Ctrl+K move the highlight like ↓ / ↑ and type nothing
        h.frame(&mut ed, &mut text, &v, rel, vec![ctrl(Key::J)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![ctrl(Key::J)]);
        assert_eq!(ed.assist.ac_sel, 2);
        h.frame(&mut ed, &mut text, &v, rel, vec![ctrl(Key::K)]);
        assert_eq!(ed.assist.ac_sel, 1);
        h.frame(&mut ed, &mut text, &v, rel, vec![ctrl(Key::K)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![ctrl(Key::K)]);
        assert_eq!(ed.assist.ac_sel, n - 1, "Ctrl+K wraps round like ↑");
        assert_eq!(text, "See [[");
        // a click on an entry picks it like Enter, and the editor keeps the keyboard
        let label = ed.assist.ac_labels[1].clone();
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.click_text(&mut ed, &mut text, &v, rel, &label);
        assert_eq!(text, format!("See [[{label}]]"));
        assert!(!ed.assist.ac_active, "the list closes after the pick");
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(h.ctx.memory(|m| m.has_focus(ed.id)), "the editor keeps the keyboard");
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("!".into())]);
        assert_eq!(text, format!("See [[{label}]]!"), "typing goes on after the link");
    }

    // spec: PPL-001
    #[test]
    fn ppl_001_the_people_folder_is_the_setting_not_always_adressbuch() {
        let (mut v, d) = vault_for_tests("people-setting");
        std::fs::create_dir_all(d.join("Kontakte/Team")).unwrap();
        std::fs::create_dir_all(d.join("Adressbuch")).unwrap();
        std::fs::write(d.join("Kontakte/Hans Müller.md"), "# Hans\n").unwrap();
        std::fs::write(d.join("Kontakte/Team/Mücke Meier.md"), "# Mücke\n").unwrap();
        std::fs::write(d.join("Adressbuch/Müller Alt.md"), "# Alt\n").unwrap();
        v.rescan();
        let rel = Path::new("Start here.md");
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("tps"));
        ed.assist.people_dir = " Kontakte/ ".into();
        ed.assist.books = vec![" Kontakte/ ".into()];
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("Met [[p Mü".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        let mut labels = ed.assist.ac_labels.clone();
        let new_contact = labels.pop().unwrap();
        labels.sort();
        assert_eq!(labels, vec!["Hans Müller".to_string(), "Mücke Meier".into()], "the folder of the setting and below it, not Adressbuch");
        assert_eq!(new_contact, "＋ New contact “Mü” in Kontakte");
    }

    // spec: PPL-001, ZAM-060
    #[test]
    fn ppl_001_the_person_picker_lists_the_people_of_every_address_book() {
        let (mut v, d) = vault_for_tests("people-books");
        std::fs::create_dir_all(d.join("Kontakte")).unwrap();
        std::fs::create_dir_all(d.join("Zammad-Kontakte")).unwrap();
        std::fs::create_dir_all(d.join("Elsewhere")).unwrap();
        std::fs::write(d.join("Kontakte/Hans Müller.md"), "# Hans\n").unwrap();
        std::fs::write(d.join("Zammad-Kontakte/Mücke Meier.md"), "# Mücke\n").unwrap();
        std::fs::write(d.join("Elsewhere/Müller Fremd.md"), "# Fremd\n").unwrap();
        v.rescan();
        let rel = Path::new("Start here.md");
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("tpb"));
        let settings = crate::vault_state::VaultSettings {
            address_books: vec![
                crate::vault_state::AddressBook { name: "Mine".into(), folder: "Kontakte".into(), kind: crate::vault_state::BookKind::Own, ..Default::default() },
                crate::vault_state::AddressBook { name: "Zammad contacts".into(), folder: "Zammad-Kontakte/".into(), kind: crate::vault_state::BookKind::Zammad, ..Default::default() },
            ],
            ..Default::default()
        };
        ed.apply_settings(&crate::config::Config::default(), &settings, &crate::media::MediaPlayer::default());
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("Met [[p Mü".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        let mut labels = ed.assist.ac_labels.clone();
        let new_contact = labels.pop().unwrap();
        labels.sort();
        assert_eq!(labels, vec!["Hans Müller".to_string(), "Mücke Meier".into()], "both books, not the folder beside them");
        assert_eq!(new_contact, "＋ New contact “Mü” in Kontakte", "a new contact goes to the first own book");
    }

    // spec: ZAM-066
    #[test]
    fn zam_066_the_person_picker_says_that_the_other_record_of_a_contact_exists() {
        let (mut v, d) = vault_for_tests("people-zammad");
        std::fs::create_dir_all(d.join("Kontakte")).unwrap();
        std::fs::create_dir_all(d.join("Zammad-Kontakte")).unwrap();
        std::fs::create_dir_all(d.join("Tickets")).unwrap();
        std::fs::write(d.join("Kontakte/Hans Müller.md"), "---\ntype: person\n---\n\n# Hans\n").unwrap();
        std::fs::write(d.join("Kontakte/Mümmel Frei.md"), "---\ntype: person\n---\n\n# Mümmel\n").unwrap();
        std::fs::write(d.join("Zammad-Kontakte/Mücke Meier.md"), "---\ntype: person\nsource: zammad\nname: Mücke Meier\nown-contact: \"[[Kontakte/Hans Müller|Hans Müller]]\"\nown-contact-match: name\n---\n\n# Mücke\n").unwrap();
        std::fs::write(d.join("Tickets/1 a.md"), "---\ntype: zammad-ticket\ncustomer: \"[[Zammad-Kontakte/Mücke Meier|Mücke Meier]]\"\n---\n\n# T\n").unwrap();
        v.rescan();
        let rel = Path::new("Start here.md");
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("tpz"));
        let settings = crate::vault_state::VaultSettings {
            address_books: vec![
                crate::vault_state::AddressBook { name: "Mine".into(), folder: "Kontakte".into(), kind: crate::vault_state::BookKind::Own, ..Default::default() },
                crate::vault_state::AddressBook { name: "Zammad contacts".into(), folder: "Zammad-Kontakte".into(), kind: crate::vault_state::BookKind::Zammad, ..Default::default() },
            ],
            ..Default::default()
        };
        ed.apply_settings(&crate::config::Config::default(), &settings, &crate::media::MediaPlayer::default());
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("Met [[p Mü".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        let mut labels = ed.assist.ac_labels.clone();
        labels.pop();
        labels.sort();
        assert_eq!(labels, vec!["Hans Müller · also in Zammad (1 ticket)".to_string(), "Mücke Meier · own contact: Hans Müller".into(), "Mümmel Frei".into()], "both records say that the other exists; one with no link says nothing");
        assert!(ed.assist.ac_items.iter().all(|(item, _)| !item.contains('·')), "only the list shows it, the link made is the plain one");
    }

    // spec: PPL-001, EDIT-004
    #[test]
    fn double_brackets_p_lists_people() {
        let (mut v, d) = vault_for_tests("people");
        std::fs::create_dir_all(d.join("Adressbuch")).unwrap();
        std::fs::write(d.join("Adressbuch/Hans Müller.md"), "# Hans Müller\n").unwrap();
        std::fs::write(d.join("Adressbuch/Anna Schmidt.md"), "# Anna\n").unwrap();
        std::fs::write(d.join("Müllabfuhr.md"), "not a person\n").unwrap();
        v.rescan();
        let rel = Path::new("Start here.md");
        let enter = Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("tp"));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("Met [[p Mü".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(ed.assist.ac_labels, vec!["Hans Müller".to_string(), "＋ New contact “Mü” in Adressbuch".into()], "only the people folder");
        h.frame(&mut ed, &mut text, &v, rel, vec![enter.clone()]);
        assert_eq!(text, "Met [[Hans Müller]]", "a normal link (the p is only for the list)");
        // a new person: the link plus a request to make the contact note
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("tp2"));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("[[p Jörg Weiß".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        let (_, act) = h.frame(&mut ed, &mut text, &v, rel, vec![enter]);
        assert_eq!(text, "[[Jörg Weiß]]");
        assert!(matches!(act, Some(EditorAction::CreatePerson(n)) if n == "Jörg Weiß"));
    }

    // spec: LINK-016
    #[test]
    fn typing_a_hash_in_a_link_lists_the_headings_of_that_note_numbered_and_filtered_and_picks_the_plain_text() {
        let (mut v, d) = vault_for_tests("heading-completion");
        std::fs::write(d.join("Roadmap.md"), "# Roadmap\n## **Plan** one\n### Step a\n### Step b\n## Review\n```\n## Not a heading\n```\n").unwrap();
        v.rescan();
        let rel = Path::new("Start here.md");
        let enter = Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        let list = |typed: &str, text: &mut String| {
            let mut ed = NoteEditor::new(egui::Id::unique("hc"));
            ed.request_focus = true;
            let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
            h.frame(&mut ed, text, &v, rel, vec![]);
            h.frame(&mut ed, text, &v, rel, vec![Event::Text(typed.into())]);
            h.frame(&mut ed, text, &v, rel, vec![]);
            (ed, h)
        };
        let mut text = String::new();
        let (ed, _) = list("[[Roadmap#", &mut text);
        let em = "\u{2003}";
        assert_eq!(ed.assist.ac_labels, vec!["1 Roadmap".to_string(), format!("{em}1.1 Plan one"), format!("{em}{em}1.1.1 Step a"), format!("{em}{em}1.1.2 Step b"), format!("{em}1.2 Review")], "in order, by level, numbered");
        let (ed, _) = list("[[Roadmap#ste", &mut text);
        assert_eq!(ed.assist.ac_labels.len(), 2, "filtered by what is typed after the #: {:?}", ed.assist.ac_labels);
        // picking inserts the plain text of the heading, no number and no markup
        let mut text = String::new();
        let (mut ed, mut h) = list("[[Roadmap#Pl", &mut text);
        h.frame(&mut ed, &mut text, &v, rel, vec![enter.clone()]);
        assert_eq!(text, "[[Roadmap#Plan one]]");
        // [[# lists the headings of the open note (the text being edited)
        let mut text = String::from("## First\n## Second\n");
        let end = text.chars().count();
        let mut ed = NoteEditor::new(egui::Id::unique("hc-own"));
        ed.request_focus = true;
        ed.pending_cursor = Some(end);
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("[[#Sec".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(ed.assist.ac_labels, vec![format!("{em}2 Second")]);
        h.frame(&mut ed, &mut text, &v, rel, vec![enter]);
        assert!(text.ends_with("[[#Second]]"), "{text:?}");
        // numbering off: no numbers in the list; a note that does not exist lists nothing
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("hc-off"));
        ed.assist.numbered_headings = false;
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("[[Roadmap#Rev".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(ed.assist.ac_labels, vec![format!("{em}Review")]);
        let mut text = String::new();
        let (ed, _) = list("[[Nowhere#", &mut text);
        assert!(ed.assist.ac_labels.is_empty());
    }

    // spec: EDIT-001
    #[test]
    fn link_query_detects_open_brackets() {
        let t = "hello [[Wor";
        assert_eq!(link_query(t, t.chars().count()), Some((8, "Wor".to_string())));
        let t2 = "hello [[World]] x";
        assert_eq!(link_query(t2, t2.chars().count()), None);
        let t3 = "a [[b|alias";
        assert_eq!(link_query(t3, t3.chars().count()), None);
        let t4 = "[[";
        assert_eq!(link_query(t4, 2), Some((2, String::new())));
    }

    // spec: LINK-004
    #[test]
    fn highlight_colours_links() {
        let text = "See [[Yes]] and [[No]]";
        let links: Vec<(LinkSpan, bool)> = markdown::find_links(text)
            .into_iter()
            .map(|l| {
                let ok = l.target == "Yes";
                (l, ok)
            })
            .collect();
        let job = highlight(text, &links, 15.0);
        let color_at = |byte: usize| job.sections.iter().find(|s| s.byte_range.start.0 <= byte && byte < s.byte_range.end.0).unwrap().format.color;
        assert_eq!(color_at(text.find("Yes").unwrap()), theme::palette().link);
        assert_eq!(color_at(text.find("No").unwrap()), theme::palette().link_missing);
        assert_eq!(color_at(0), theme::palette().text);
        // sections cover the whole text without gaps
        let mut pos = 0;
        for s in &job.sections {
            assert_eq!(s.byte_range.start.0, pos);
            pos = s.byte_range.end.0;
        }
        assert_eq!(pos, text.len());
    }

    // spec: EDIT-194
    #[test]
    fn edit_194_the_links_after_a_key_in_prose_are_the_old_ones_moved_and_a_link_typed_is_found() {
        let old = "intro\nSee [[A]] here\nsome prose\nand [b](B.md) and ![[pic.png|20]]\nend";
        let links: Vec<(LinkSpan, bool)> = markdown::find_links(old).into_iter().enumerate().map(|(i, l)| (l, i % 2 == 0)).collect();
        for new in [old.replace("some prose", "some prosex"), old.replace("some prose", "some\nprose"), old.replace("end", "end\nmore")] {
            let moved = shifted_links(old, &links, &new);
            let moved = moved.unwrap_or_else(|| panic!("a plain key: {new:?}"));
            let fresh = markdown::find_links(&new);
            assert_eq!(moved.iter().map(|(l, _)| l.clone()).collect::<Vec<_>>(), fresh, "{new:?}");
            assert_eq!(moved.iter().map(|(_, ok)| *ok).collect::<Vec<_>>(), [true, false, true], "what exists stays with its link");
        }
        for new in [old.replace("some prose", "some [[C]]"), old.replace("See [[A]]", "See [[A]]x"), old.replace("intro", "introx")] {
            assert!(shifted_links(old, &links, &new).is_none(), "the links are found again: {new:?}");
        }
    }

    // spec: LINK-004
    #[test]
    fn highlight_handles_unicode_and_headings() {
        let text = "# Überschrift\n- [x] erledigt **fett** `code`\n```\n[[nolink]]\n```";
        let links: Vec<(LinkSpan, bool)> = markdown::find_links(text).into_iter().map(|l| (l, true)).collect();
        assert!(links.is_empty());
        let job = highlight(text, &links, 15.0);
        assert!(job.sections[0].format.font_id.size > 20.0);
        let mut pos = 0;
        for s in &job.sections {
            assert_eq!(s.byte_range.start.0, pos);
            assert!(text.is_char_boundary(s.byte_range.end.0));
            pos = s.byte_range.end.0;
        }
    }

    /// The bytes of `text` that the layout makes invisible, as a string of the same length
    /// (`_` hidden, `.` shown).
    fn hidden_map(text: &str, raw: Option<Range<usize>>) -> String {
        let links: Vec<(LinkSpan, bool)> = markdown::find_links(text).into_iter().map(|l| (l, true)).collect();
        let job = highlight_preview(text, &links, &EditorFonts::uniform(15.0), &[], raw);
        assert_eq!(job.text, text, "the galley text is the buffer");
        text.char_indices()
            .map(|(i, c)| {
                let f = &job.sections.iter().find(|s| s.byte_range.start.0 <= i && i < s.byte_range.end.0).unwrap().format;
                let hidden = f.color == Color32::TRANSPARENT;
                if c == '\n' {
                    return "\n".to_string();
                }
                std::iter::repeat_n(if hidden { '_' } else { '.' }, c.len_utf8()).collect::<String>()
            })
            .collect()
    }

    // spec: EDIT-016
    #[test]
    fn preview_hides_the_markup_of_lines_away_from_the_cursor() {
        let text = "# Title\n**bold** and *it* and ~~gone~~ and `code`\nsee [[Notes and links|my idea]] or [[Plain]] or [web](http://x.org)\nplain";
        // the cursor is in the last line: the rest is rendered
        let m = hidden_map(text, Some(3..4));
        let lines: Vec<&str> = m.split('\n').collect();
        assert_eq!(lines[0], "__.....", "heading without its # and the space");
        let (it, rest) = ("_.._", ".....");
        assert_eq!(lines[1], format!("__....__{rest}{it}{rest}__....__{rest}_...._"), "bold, italic, strike and code without their markers");
        let (h, v) = (|n: usize| "_".repeat(n), |n: usize| ".".repeat(n));
        let expected = [v(4), h(18), v(7), h(2), v(4), h(2), v(5), h(2), v(4), h(1), v(3), h(15)].concat();
        assert_eq!(lines[2], expected, "links show only their text");
        assert_eq!(lines[3], ".....", "an ordinary line has nothing to hide");
        // no preview: nothing is hidden; the raw lines look exactly like the raw layout
        assert!(!hidden_map(text, None).contains('_'));
        let raw_all = hidden_map(text, Some(0..4));
        assert!(!raw_all.contains('_'));
        let links: Vec<(LinkSpan, bool)> = markdown::find_links(text).into_iter().map(|l| (l, true)).collect();
        let a = highlight_preview(text, &links, &EditorFonts::uniform(15.0), &[], None);
        let b = highlight_preview(text, &links, &EditorFonts::uniform(15.0), &[], Some(0..4));
        assert_eq!(a.sections.len(), b.sections.len());
        assert!(a.sections.iter().zip(&b.sections).all(|(x, y)| x.byte_range == y.byte_range && x.format == y.format));
    }

    // spec: EDIT-016, EDIT-017
    #[test]
    fn preview_keeps_the_cursor_lines_and_the_ones_around_them_raw() {
        let text = "# a\n# b\n# c\n# d\n# e";
        let shown = |raw: Range<usize>| -> Vec<bool> { hidden_map(text, Some(raw)).split('\n').map(|l| !l.contains('_')).collect() };
        assert_eq!(shown(crate::editor_preview::raw_lines(text, Some(8..8), 0)), [false, false, true, false, false]);
        assert_eq!(shown(crate::editor_preview::raw_lines(text, Some(8..8), 1)), [false, true, true, true, false]);
        // a selection from the second to the fourth line
        assert_eq!(shown(crate::editor_preview::raw_lines(text, Some(4..14), 0)), [false, true, true, true, false]);
        // no keyboard: everything rendered
        assert_eq!(shown(crate::editor_preview::raw_lines(text, None, 2)), [false; 5]);
    }

    // spec: EDIT-016
    #[test]
    fn preview_leaves_code_blocks_and_front_matter_alone() {
        let text = "---\ntitle: x\n---\n```\n**not bold** [[x]]\n```\n---";
        let m = hidden_map(text, Some(100..100));
        let lines: Vec<&str> = m.split('\n').collect();
        // the front matter and the code are drawn as they are; only the fences of the code box are hidden (EDIT-080)
        assert!(!lines[..3].concat().contains('_') && !lines[4].contains('_') && !lines[6].contains('_'), "{m}");
        assert!(lines[3].chars().all(|c| c == '_'), "the opening fence is hidden: {m}");
        // with the cursor in the block the fence is raw again
        assert!(!hidden_map(text, Some(4..5)).contains('_'));
    }

    // spec: EDIT-016
    #[test]
    fn preview_links_still_work_and_typing_edits_the_text() {
        let (v, _d) = vault_for_tests("preview");
        let rel = Path::new("Start here.md");
        let mut text = String::from("first line\nGo to [[Notes and links|my idea]] now\nlast");
        let mut ed = NoteEditor::new(egui::Id::unique("preview-ed"));
        ed.live_preview = true;
        ed.pending_cursor = Some(0);
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        // line 2 is rendered: "[[Notes and links|" has no width, the alias is where the link starts
        let (galley, _) = ed.last_layout().unwrap();
        let start = markdown::byte_to_char(&text, text.find("my idea").unwrap());
        let (a, b) = (galley.pos_from_cursor(CCursor::new(start - 8)), galley.pos_from_cursor(CCursor::new(start)));
        assert!(b.min.x - a.min.x < 12.0, "the hidden markup is narrow: {}", b.min.x - a.min.x);
        match click_word(&mut h, &mut ed, &mut text, &v, rel, "my idea") {
            Some(EditorAction::OpenLink { target, .. }) => assert_eq!(target, "Notes and links"),
            _ => panic!("clicking the rendered link did nothing"),
        }
        // typing goes into the buffer, markup and all
        ed.pending_cursor = Some(markdown::byte_to_char(&text, text.len()));
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text(" **x**".into())]);
        assert_eq!(text, "first line\nGo to [[Notes and links|my idea]] now\nlast **x**");
    }

    // spec: EDIT-024
    #[test]
    fn a_table_away_from_the_cursor_is_a_grid_and_raw_text_when_the_cursor_is_in_it() {
        let (v, _d) = vault_for_tests("preview-table");
        let rel = Path::new("Start here.md");
        let long = "many words in one cell ".repeat(30);
        let mut text = format!("before\n\n| Where | What |\n|:--|--:|\n| `a.json` | {long}|\n| [[Notes and links]] | **b** |\n\nafter");
        let mut ed = NoteEditor::new(egui::Id::unique("preview-table"));
        ed.live_preview = true;
        // the raw mode of EDIT-030: a click shows the markdown
        ed.table_cell_edit = false;
        ed.pending_cursor = Some(0);
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        for _ in 0..4 {
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
        }
        // the cursor is in the first line: the table is a grid; its cells are painted on their own
        for cell in ["Where", "What", "a.json", "Notes and links", "b"] {
            assert!(h.texts.iter().any(|t| t == cell), "cell {cell} is painted: {:?}", h.texts);
        }
        let hidden = |ed: &NoteEditor, text: &str| {
            let (g, _) = ed.last_layout().unwrap();
            let at = text.find("|:--").unwrap();
            g.job.sections.iter().find(|s| s.byte_range.start.0 <= at && at < s.byte_range.end.0).unwrap().format.color == Color32::TRANSPARENT
        };
        assert!(hidden(&ed, &text), "the table's own text is invisible");
        let (galley, _) = ed.last_layout().unwrap();
        let start = markdown::byte_to_char(&text, text.find("| Where").unwrap());
        let after = markdown::byte_to_char(&text, text.find("after").unwrap());
        let table_h = galley.pos_from_cursor(CCursor::new(after)).min.y - galley.pos_from_cursor(CCursor::new(start)).min.y;
        assert!(table_h > 100.0, "the long cell wraps, the text box reserves room for the grid: {table_h}");
        assert_eq!(text.matches('\n').count(), 7, "the text is untouched");
        // a click on the grid puts the cursor into the table, which turns into raw text
        h.click_text(&mut ed, &mut text, &v, rel, "What");
        h.settle(&mut ed, &mut text, &v, rel);
        let (galley, _) = ed.last_layout().unwrap();
        let cursor = egui::text_edit::TextEditState::load(&h.ctx, ed.id).and_then(|st| st.cursor.char_range()).unwrap().primary.index.0;
        let lo = markdown::byte_to_char(&text, text.find("| Where").unwrap());
        let hi = markdown::byte_to_char(&text, text.find("\n\nafter").unwrap());
        assert!((lo..=hi).contains(&cursor), "the click landed in the table: {cursor} not in {lo}..{hi}");
        assert!(!h.texts.iter().any(|t| t == "Where"), "no grid cell any more: {:?}", h.texts);
        assert!(!hidden(&ed, &text), "the raw source is shown");
        let raw_h = galley.pos_from_cursor(CCursor::new(after)).min.y - galley.pos_from_cursor(CCursor::new(start)).min.y;
        assert!(raw_h < table_h, "raw lines take their own room");
        // the cursor leaves: the grid is back
        ed.pending_cursor = Some(after);
        h.settle(&mut ed, &mut text, &v, rel);
        assert!(h.texts.iter().any(|t| t == "Where") && hidden(&ed, &text), "the grid is back: {:?}", h.texts);
        // the preview off: raw, always
        ed.live_preview = false;
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert!(!h.texts.iter().any(|t| t == "Where") && !hidden(&ed, &text), "the preview off: raw");
    }

    // spec: EDIT-018, EDIT-024
    #[test]
    fn the_hidden_lines_of_a_grid_get_no_line_number() {
        let (v, _d) = vault_for_tests("table-gutter");
        let rel = Path::new("Start here.md");
        let mut text = String::from("before\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\nafter");
        let mut ed = NoteEditor::new(egui::Id::unique("table-gutter"));
        ed.live_preview = true;
        ed.line_numbers = true;
        ed.pending_cursor = Some(0);
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        for _ in 0..4 {
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
        }
        let (galley, _) = ed.last_layout().unwrap();
        let numbers: Vec<usize> = gutter_numbers(&galley, &(f32::MIN..f32::MAX)).iter().map(|(n, _)| *n).collect();
        assert_eq!(numbers, [1, 2, 3, 6, 7], "the delimiter row and the data row are one point tall: no number");
    }

    /// An editor with a note, driven through input events, for the buttons of table grids.
    struct Grid {
        ed: NoteEditor,
        text: String,
        undo: crate::undo::Histories,
        ctx: egui::Context,
        v: Vault,
        _dir: test_dir::TestDir,
        t: f64,
        /// where each text was painted in the last frame
        painted: Vec<(String, Rect)>,
        /// the buttons shown in the last frame
        buttons: Vec<(String, Rect)>,
        /// whether the text box reported a change in the last frame
        changed: bool,
    }

    const REL: &str = "Start here.md";

    impl Grid {
        fn new(tag: &str, text: &str, vim: bool) -> Grid {
            let (v, dir) = vault_for_tests(tag);
            let mut ed = NoteEditor::new(egui::Id::unique(("grid", tag)));
            ed.live_preview = true;
            ed.vim_enabled = vim;
            ed.pending_cursor = Some(0);
            let mut g = Grid { ed, text: text.to_string(), undo: Default::default(), ctx: egui::Context::default(), v, _dir: dir, t: 0.0, painted: vec![], buttons: vec![], changed: false };
            for _ in 0..4 {
                g.frame(vec![]);
            }
            g
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.t += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))), time: Some(self.t), events, ..Default::default() };
            let (ed, text, undo, v) = (&mut self.ed, &mut self.text, &mut self.undo, &self.v);
            let mut changed = false;
            let mut out = self.ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    changed = ed.show(ui, text, v, Note { rel: Path::new(REL), undo }, &EditorFonts::uniform(15.0), false).0;
                });
            });
            out.textures_delta.clear();
            self.changed = changed;
            self.painted = painted_rects(&out.shapes);
            self.buttons = self.ctx.data(|d| d.get_temp::<Vec<(String, Rect)>>(self.ed.id.with("table-buttons"))).unwrap_or_default();
        }

        fn frames(&mut self, n: usize) {
            for _ in 0..n {
                self.frame(vec![]);
            }
        }

        fn centre_of(&self, label: &str) -> Pos2 {
            self.painted.iter().find(|(t, _)| t == label).unwrap_or_else(|| panic!("{label} is not painted")).1.center()
        }

        fn button(&self, name: &str) -> Rect {
            self.buttons.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no button {name}: {:?}", self.buttons.iter().map(|b| &b.0).collect::<Vec<_>>())).1
        }

        /// Move the pointer to `p` and let the buttons register (they are hit-tested a frame late).
        fn hover(&mut self, p: Pos2) {
            self.frame(vec![Event::PointerMoved(p)]);
            self.frames(2);
        }

        /// Hover the cell with this text and click a button of the grid, then let the edit happen.
        fn press_at(&mut self, cell: Pos2, name: &str) {
            self.hover(cell);
            let at = self.button(name).center();
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(click_events(at, true));
            self.frame(click_events(at, false));
            self.frames(2);
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) {
            self.frame(vec![Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }]);
            self.frames(2);
        }

        fn type_text(&mut self, s: &str) {
            self.frame(vec![Event::Text(s.into())]);
            self.frames(1);
        }

        /// Undo every step of the note's history (the one vim-lite uses) and say how many there were.
        fn history_steps(&mut self) -> usize {
            let h = self.undo.of(Path::new(REL));
            let mut n = 0;
            while h.undo(&mut self.text).is_some() {
                n += 1;
            }
            n
        }

        /// Whether the grid of the first table is drawn (its text is invisible), not raw.
        fn is_grid(&self) -> bool {
            let (g, _) = self.ed.last_layout().unwrap();
            let at = self.text.find("\n|").or_else(|| self.text.find("| A")).unwrap() + 1;
            g.job.sections.iter().find(|s| s.byte_range.start.0 <= at && at < s.byte_range.end.0).unwrap().format.color == Color32::TRANSPARENT
        }

        fn cursor_char(&self) -> usize {
            egui::text_edit::TextEditState::load(&self.ctx, self.ed.id).and_then(|st| st.cursor.char_range()).unwrap().primary.index.0
        }
    }

    const TABLE: &str = "| A | B |\n|:--|--:|\n| 1 | 2 |\n| 3 | 4 |\n";

    fn note_with(table: &str) -> String {
        format!("before\n\n{table}\nafter")
    }

    // spec: EDIT-025
    #[test]
    fn the_buttons_of_a_grid_edit_the_table_as_one_undoable_step_and_keep_the_grid() {
        let original = note_with(TABLE);
        let mut g = Grid::new("table-buttons", &original, false);
        assert!(g.buttons.is_empty(), "no buttons while the pointer is elsewhere");
        let cell = g.centre_of("3");
        g.hover(cell);
        let names: Vec<&str> = g.buttons.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["add-column", "add-row", "insert-row", "delete-row", "insert-column", "delete-column", "mode"]);
        // the pointer is on the second data row ("3"), in the first column
        g.press_at(cell, "add-column");
        assert_eq!(g.text, original.replace(TABLE, "| A | B |  |\n|:--|--:| --- |\n| 1 | 2 |  |\n| 3 | 4 |  |\n"));
        assert!(g.is_grid(), "the grid stays a grid: the cursor did not enter the table");
        g.press_at(cell, "delete-column");
        assert_eq!(g.text, "before\n\n| B |  |\n|--:| --- |\n| 2 |  |\n| 4 |  |\n\nafter", "the hovered column (the first one) is gone, the rest as written");
        g.press_at(cell, "insert-row");
        assert!(g.text.contains("| 4 |  |\n|   |   |\n"), "a row below the hovered one: {}", g.text);
        g.press_at(cell, "add-row");
        assert!(g.text.contains("|   |   |\n|   |   |\n"), "and one at the end: {}", g.text);
        g.press_at(cell, "delete-row");
        assert!(!g.text.contains("| 4 |  |"), "the hovered row is gone: {}", g.text);
        assert!(g.is_grid() && g.text.starts_with("before\n\n| B |") && g.text.ends_with("\nafter"), "text outside the table is untouched");
        assert_eq!(g.history_steps(), 5, "one step in the note's history for each click");
        assert_eq!(g.text, original);
    }

    const BUTTONS: [&str; 5] = ["add-column", "delete-column", "insert-row", "add-row", "delete-row"];

    // spec: EDIT-025, EDIT-021, EDIT-196
    #[test]
    fn ctrl_z_without_vim_undoes_one_button_click_per_press_and_ctrl_y_and_ctrl_shift_z_redo() {
        let original = note_with(TABLE);
        for redo_with in [(Key::Y, Modifiers::COMMAND), (Key::Z, Modifiers::COMMAND | Modifiers::SHIFT)] {
            let mut g = Grid::new("ctrl-z", &original, false);
            let cell = g.centre_of("3");
            let mut texts = vec![g.text.clone()];
            for b in BUTTONS {
                g.press_at(cell, b);
                assert_ne!(&g.text, texts.last().unwrap(), "{b} changed the text");
                texts.push(g.text.clone());
            }
            for i in (0..BUTTONS.len()).rev() {
                g.key(Key::Z, Modifiers::COMMAND);
                assert_eq!(g.text, texts[i], "one Ctrl+Z goes back over {}", BUTTONS[i]);
            }
            g.key(Key::Z, Modifiers::COMMAND);
            assert_eq!(g.text, original, "nothing before the first click to undo");
            for (i, b) in BUTTONS.iter().enumerate() {
                g.key(redo_with.0, redo_with.1);
                assert_eq!(g.text, texts[i + 1], "one redo does {b} again ({:?})", redo_with.0);
            }
            assert!(g.is_grid(), "the grid is still a grid");
        }
    }

    // spec: EDIT-025, EDIT-021, EDIT-196
    #[test]
    fn a_button_click_is_its_own_undo_step_between_typing_in_both_modes() {
        let original = note_with(TABLE);
        // without vim: typing, a click and typing again are three steps, all within one second
        let mut g = Grid::new("click-typing", &original, false);
        let cell = g.centre_of("3");
        g.type_text("X");
        assert!(g.text.starts_with("Xbefore"));
        g.press_at(cell, "add-column");
        let with_column = g.text.clone();
        assert!(with_column.contains("| A | B |  |"));
        g.type_text("Y");
        assert!(g.text.starts_with("XYbefore"), "typing goes on at the cursor: {}", g.text);
        g.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(g.text, with_column, "the first Ctrl+Z takes back the typing after the click only");
        g.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(g.text, format!("X{original}"), "the second takes back the click only");
        g.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(g.text, original, "the third takes back the typing before it");

        // with vim: the same with insert sessions and `u`
        let mut g = Grid::new("click-typing-vim", &original, true);
        let cell = g.centre_of("3");
        for k in ["i", "X"] {
            g.type_text(k);
        }
        g.key(Key::Escape, Modifiers::NONE);
        g.press_at(cell, "add-column");
        assert!(g.text.contains("| A | B |  |") && g.text.starts_with("Xbefore"), "{}", g.text);
        for k in ["i", "Y"] {
            g.type_text(k);
        }
        g.key(Key::Escape, Modifiers::NONE);
        assert!(g.text.contains('Y'));
        g.type_text("u");
        assert!(g.text.contains("| A | B |  |") && !g.text.contains('Y'), "u takes back the typing after the click only: {}", g.text);
        g.type_text("u");
        assert_eq!(g.text, format!("X{original}"), "u takes back the click only");
        g.type_text("u");
        assert_eq!(g.text, original, "u takes back the typing before it");
    }

    // spec: EDIT-025, EDIT-021, EDIT-196
    #[test]
    fn line_moves_enter_in_a_list_and_tab_are_their_own_ctrl_z_steps_without_vim() {
        let mut g = Grid::new("program-edits", "one\ntwo\nthree", false);
        g.ed.pending_cursor = Some(1);
        g.frames(2);
        g.key(Key::ArrowDown, Modifiers::ALT);
        assert_eq!(g.text, "two\none\nthree");
        g.key(Key::ArrowDown, Modifiers::ALT);
        assert_eq!(g.text, "two\nthree\none");
        g.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(g.text, "two\none\nthree", "one Ctrl+Z takes back one line move");
        g.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(g.text, "one\ntwo\nthree");
        g.key(Key::Y, Modifiers::COMMAND);
        assert_eq!(g.text, "two\none\nthree");

        let mut g = Grid::new("program-edits-list", "- item", false);
        g.ed.pending_cursor = Some(6);
        g.frames(2);
        g.type_text("s");
        g.key(Key::Enter, Modifiers::NONE);
        assert_eq!(g.text, "- items\n- ", "Enter goes on with the list");
        g.key(Key::Tab, Modifiers::NONE);
        assert_eq!(g.text, "- items\n    - ", "Tab indents it");
        g.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(g.text, "- items\n- ", "Ctrl+Z takes back the indent only");
        g.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(g.text, "- items", "then the new list item only");
        g.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(g.text, "- item", "then the typing");
    }

    // spec: EDIT-196, EDIT-021
    #[test]
    fn edit_196_typing_is_a_step_of_the_notes_history_for_each_rest_and_ctrl_z_ctrl_y_and_ctrl_shift_z_walk_it() {
        let mut g = Grid::new("typing-undo", "one", false);
        g.ed.pending_cursor = Some(3);
        g.frames(2);
        // two keys within the rest are one step, a key after the rest another
        g.type_text("a");
        g.type_text("b");
        g.t += 2.0;
        g.frames(1);
        g.type_text("c");
        assert_eq!(g.text, "oneabc");
        g.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(g.text, "oneab", "the typing since the rest, which is a step of its own first");
        g.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(g.text, "one");
        g.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(g.text, "one", "nothing before the first step");
        g.key(Key::Y, Modifiers::COMMAND);
        assert_eq!(g.text, "oneab");
        g.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
        assert_eq!(g.text, "oneabc");
        // the cursor is where the step was made
        let cursor = egui::text_edit::TextEditState::load(&g.ctx, g.ed.id).and_then(|st| st.cursor.char_range()).map(|r| r.primary.index.0);
        assert_eq!(cursor, Some(6));
        assert_eq!(g.history_steps(), 2, "the note's history holds the two steps of the typing");
    }

    // spec: EDIT-025
    #[test]
    fn buttons_that_cannot_work_do_nothing_and_leave_text_history_and_grid_alone() {
        // (table, a cell to hover, the greyed button)
        let cases = [(TABLE, "A", "delete-row"), ("| A | B |\n|---|---|\n| 1 | 2 |\n", "1", "delete-row"), ("| A |\n|---|\n| 1 |\n| 2 |\n", "1", "delete-column")];
        for (i, (table, cell, button)) in cases.into_iter().enumerate() {
            let original = note_with(table);
            let mut g = Grid::new(&format!("greyed-{i}"), &original, false);
            let at = g.centre_of(cell);
            g.press_at(at, button);
            assert_eq!(g.text, original, "{button} on {cell} changed nothing");
            assert!(g.ed.table_edit.is_none() && !g.changed);
            assert!(g.is_grid(), "and the click did not put the cursor into the table");
            assert_eq!(g.history_steps(), 0, "and made no step");
            // the buttons that work still work afterwards
            g.press_at(at, "add-row");
            assert_ne!(g.text, original);
        }
    }

    impl Grid {
        /// Click at `p` (the pointer moves there first, so the grid's strips are hit-tested).
        fn click(&mut self, p: Pos2) {
            self.hover(p);
            self.frame(click_events(p, true));
            self.frame(click_events(p, false));
            self.frames(2);
        }

        /// The resize strips of the first grid (EDIT-031).
        fn border(&self, name: &str) -> Rect {
            let all = self.ctx.data(|d| d.get_temp::<Vec<(String, Rect)>>(self.ed.id.with(("table-borders", 0usize)))).unwrap_or_default();
            all.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no border {name}: {all:?}")).1
        }

        /// Drag from `from` by `by`, in a few steps.
        fn drag(&mut self, from: Pos2, by: Vec2) {
            self.hover(from);
            self.frame(click_events(from, true));
            for k in 1..=4 {
                self.frame(vec![Event::PointerMoved(from + by * (k as f32 / 4.0))]);
            }
            self.frame(click_events(from + by, false));
            self.frames(2);
        }

        fn meta(&self) -> crate::table::Meta {
            crate::table::find_tables(&self.text)[0].meta.clone()
        }

        fn editing(&self) -> Option<(usize, usize)> {
            self.ed.grid.cell.as_ref().map(|c| (c.row, c.col))
        }
    }

    // spec: EDIT-031
    #[test]
    fn edit_031_the_menu_key_on_a_cell_changes_its_column_in_the_box_and_in_the_raw_table() {
        let original = note_with(TABLE);
        let mut g = Grid::new("cell-menu", &original, false);
        let three = g.centre_of("3");
        g.click(three);
        let menu_and_enter = |g: &mut Grid| {
            crate::clickable::menu_key::frame(&g.ctx, true);
            g.frames(3);
            g.key(Key::Enter, Modifiers::NONE);
            g.frames(3);
        };
        // the box of the cell: the first entry, Column wider, has the keyboard
        menu_and_enter(&mut g);
        let first = g.meta().sizes.cols.clone();
        assert_eq!(first.len(), 2, "{}", g.text);
        assert_eq!(g.editing(), Some((2, 0)), "the cell is still edited");
        assert!(g.ctx.memory(|m| m.has_focus(crate::table_grid::TableGrid::cell_id(g.ed.id))), "and has the keyboard again");
        menu_and_enter(&mut g);
        assert_eq!(g.meta().sizes.cols, vec![first[0] + 20.0, first[1]]);
        // Escape closes the menu and changes nothing
        let before = g.text.clone();
        crate::clickable::menu_key::frame(&g.ctx, true);
        g.frames(3);
        g.key(Key::Escape, Modifiers::NONE);
        g.frames(3);
        assert_eq!((g.text.as_str(), g.editing()), (before.as_str(), Some((2, 0))));
        // the raw table with the cursor on a cell of the second column
        g.key(Key::Escape, Modifiers::NONE);
        g.frames(2);
        let at = g.text[..g.text.find("4 |").unwrap()].chars().count();
        g.ed.set_selection(&g.ctx, egui::text::CCursorRange::one(egui::text::CCursor::new(at)));
        g.ctx.memory_mut(|m| m.request_focus(g.ed.id));
        g.frames(3);
        menu_and_enter(&mut g);
        assert!(g.meta().sizes.cols[1] > first[1] + 10.0, "{}", g.text);
        assert_eq!(g.editing(), None);
    }

    // spec: EDIT-030
    #[test]
    fn a_click_on_a_cell_edits_it_in_the_grid_and_the_keys_move_between_cells() {
        let original = note_with(TABLE);
        let mut g = Grid::new("cell-edit", &original, false);
        let three = g.centre_of("3");
        g.click(three);
        assert_eq!(g.editing(), Some((2, 0)), "the cell of 3 is being edited");
        assert!(g.is_grid(), "the table stays a grid");
        g.type_text("x|");
        g.frames(1);
        assert!(g.text.contains("| 3x\\| |"), "what is typed is in the note at once, the pipe escaped: {}", g.text);
        assert!(g.is_grid());
        g.key(Key::Tab, Modifiers::NONE);
        assert_eq!(g.editing(), Some((2, 1)));
        g.type_text("y");
        g.key(Key::Enter, Modifiers::SHIFT);
        assert_eq!(g.editing(), Some((1, 1)), "Shift+Enter: the cell above");
        g.key(Key::Tab, Modifiers::SHIFT);
        assert_eq!(g.editing(), Some((1, 0)));
        g.key(Key::Enter, Modifiers::NONE);
        assert_eq!(g.editing(), Some((2, 0)), "Enter: the cell below");
        g.key(Key::Escape, Modifiers::NONE);
        g.frames(2);
        assert_eq!(g.editing(), None, "Esc leaves");
        assert!(g.ctx.memory(|m| m.has_focus(g.ed.id)), "and the note has the keyboard again");
        assert!(g.is_grid(), "still a grid: the cursor did not enter the table");
        assert_eq!(g.text, note_with("| A | B |\n|:--|--:|\n| 1 | 2 |\n| 3x\\| | 4y |\n"));
        assert_eq!(g.history_steps(), 1, "the whole editing is one step");
        assert_eq!(g.text, original);
    }

    impl Grid {
        /// The cursor in the box of the cell being edited (chars), and whether it selects.
        fn cell_caret(&self) -> (usize, bool) {
            let r = egui::text_edit::TextEditState::load(&self.ctx, crate::table_grid::TableGrid::cell_id(self.ed.id)).and_then(|st| st.cursor.char_range()).unwrap();
            (r.primary.index.0, r.primary != r.secondary)
        }
    }

    // spec: EDIT-030
    #[test]
    fn the_arrow_keys_move_inside_a_cell_and_leave_it_at_the_edge_of_its_text() {
        let table = "| A | B |\n|:--|--:|\n| 1 | 22 |\n| 3 | 4 |\n";
        let mut g = Grid::new("cell-arrows", &note_with(table), false);
        let one = g.centre_of("1");
        g.click(one);
        assert_eq!((g.editing(), g.cell_caret()), (Some((1, 0)), (1, false)), "the cursor is behind the text");
        g.key(Key::ArrowRight, Modifiers::NONE);
        assert_eq!((g.editing(), g.cell_caret().0), (Some((1, 1)), 0), "Right at the end: the start of the next cell");
        g.key(Key::ArrowRight, Modifiers::NONE);
        assert_eq!((g.editing(), g.cell_caret().0), (Some((1, 1)), 1), "inside the text Right moves the cursor");
        g.key(Key::ArrowRight, Modifiers::NONE);
        g.key(Key::ArrowRight, Modifiers::NONE);
        assert_eq!((g.editing(), g.cell_caret().0), (Some((2, 0)), 0), "from the last column to the next row");
        g.key(Key::ArrowLeft, Modifiers::NONE);
        assert_eq!((g.editing(), g.cell_caret().0), (Some((1, 1)), 2), "Left at the start: the end of the previous cell, a row back");
        g.key(Key::ArrowDown, Modifiers::NONE);
        assert_eq!(g.editing(), Some((2, 1)), "Down");
        g.key(Key::ArrowDown, Modifiers::NONE);
        assert_eq!(g.editing(), Some((2, 1)), "the last row: Down stays");
        g.key(Key::ArrowRight, Modifiers::NONE);
        assert_eq!(g.editing(), Some((2, 1)), "the last cell: Right stays");
        g.key(Key::ArrowUp, Modifiers::NONE);
        g.key(Key::ArrowUp, Modifiers::NONE);
        assert_eq!((g.editing(), g.cell_caret().0), (Some((0, 1)), 1), "Up to the header, the cursor at the end");
        g.key(Key::ArrowUp, Modifiers::NONE);
        assert_eq!((g.editing(), g.cell_caret().0), (Some((0, 1)), 0), "the header: Up stays, the cursor goes to the start of the text");
        g.key(Key::ArrowLeft, Modifiers::NONE);
        assert_eq!((g.editing(), g.cell_caret().0), (Some((0, 0)), 1), "the end of the first cell");
        g.key(Key::ArrowLeft, Modifiers::NONE);
        g.key(Key::ArrowLeft, Modifiers::NONE);
        assert_eq!((g.editing(), g.cell_caret().0), (Some((0, 0)), 0), "the first cell: Left stays");
        // Shift+arrow selects text inside the cell, and the cells at the edge of the text (raba/shale#243)
        g.key(Key::ArrowRight, Modifiers::SHIFT);
        assert_eq!((g.editing(), g.cell_caret(), g.ed.selected_cells()), (Some((0, 0)), (1, true), vec![]));
        g.key(Key::ArrowRight, Modifiers::SHIFT);
        assert_eq!((g.editing(), g.ed.selected_cells()), (Some((0, 0)), vec![(0, 0), (0, 1)]));
        // a plain arrow ends that and moves on from the cell
        g.key(Key::ArrowRight, Modifiers::NONE);
        assert_eq!((g.editing(), g.ed.selected_cells()), (Some((0, 1)), vec![]));
        // typing after a move goes where the cursor is
        g.type_text("x");
        g.frames(1);
        assert_eq!(g.editing(), Some((0, 1)));
        assert!(g.text.contains("| A | xB |"), "{}", g.text);
    }

    // spec: EDIT-030
    #[test]
    fn up_and_down_move_between_the_lines_of_a_wrapped_cell_first() {
        let long = "word ".repeat(80);
        let table = format!("| A | B |\n|---|---|\n| x | {long}|\n| y | z |\n");
        let mut g = Grid::new("cell-arrows-wrap", &note_with(&table), false);
        let z = g.centre_of("z");
        g.click(z);
        g.key(Key::ArrowUp, Modifiers::NONE);
        assert_eq!(g.editing(), Some((1, 1)), "into the long cell, at the end of its text: its last line");
        g.key(Key::ArrowUp, Modifiers::NONE);
        assert_eq!(g.editing(), Some((1, 1)), "Up goes a line up inside the wrapped text first");
        g.key(Key::ArrowDown, Modifiers::NONE);
        g.key(Key::ArrowDown, Modifiers::NONE);
        assert_eq!(g.editing(), Some((2, 1)), "and on the last line Down leaves");
    }

    // spec: EDIT-030
    #[test]
    fn the_editing_ends_past_the_last_cell_and_with_a_click_elsewhere_and_ctrl_z_takes_it_back() {
        let original = note_with(TABLE);
        let mut g = Grid::new("cell-edit-end", &original, false);
        let four = g.centre_of("4");
        g.click(four);
        assert_eq!(g.editing(), Some((2, 1)));
        g.type_text("!\n?");
        g.key(Key::Tab, Modifiers::NONE);
        assert_eq!(g.editing(), None, "Tab in the last cell ends the editing");
        assert!(g.text.contains("| 4! ? |"), "a pasted line break is a blank: {}", g.text);
        // the text box's own Ctrl+Z takes the whole editing back (EDIT-025's undo)
        g.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(g.text, original);
        // a click into the text outside the table ends an editing as well
        let one = g.centre_of("1");
        g.click(one);
        assert_eq!(g.editing(), Some((1, 0)));
        let (_, pos) = g.ed.last_layout().unwrap();
        g.click(pos + Vec2::new(10.0, 6.0));
        assert_eq!(g.editing(), None);
        assert!(g.ctx.memory(|m| m.has_focus(g.ed.id)));
    }

    // spec: EDIT-030
    #[test]
    fn the_setting_and_the_button_of_a_table_choose_between_cells_and_raw() {
        let original = note_with(TABLE);
        let mut g = Grid::new("cell-mode", &original, false);
        let three = g.centre_of("3");
        g.press_at(three, "mode");
        assert_eq!(g.meta().cells, Some(false), "the button stores raw for this table");
        assert!(g.text.starts_with("before\n\n<!-- shale-table edit=raw -->\n| A |"), "{}", g.text);
        assert!(g.is_grid(), "the comment line is hidden with the table, which stays a grid");
        assert_eq!(g.history_steps(), 1, "one step");
        assert_eq!(g.text, original);
        // the setting off: a click shows the raw markdown, as before EDIT-030
        g.ed.table_cell_edit = false;
        g.frames(2);
        g.click(three);
        assert_eq!(g.editing(), None);
        assert!(!g.is_grid(), "the click put the cursor into the table");
        // a table that says cells is edited in the grid whatever the setting
        g.text = note_with(&format!("<!-- shale-table edit=cells -->\n{TABLE}"));
        g.ed.pending_cursor = Some(0);
        g.frames(3);
        let three = g.centre_of("3");
        g.click(three);
        assert_eq!(g.editing(), Some((2, 0)));
        // and its button turns it back to raw (the comment line stays in sync)
        g.key(Key::Escape, Modifiers::NONE);
        g.press_at(three, "mode");
        assert_eq!(g.meta().cells, Some(false));
    }

    // spec: EDIT-031
    #[test]
    fn dragging_a_border_resizes_and_a_double_click_shares_the_room_equally() {
        let original = note_with(TABLE);
        let mut g = Grid::new("table-resize", &original, false);
        let border = g.border("Col(0)");
        g.drag(border.center(), Vec2::new(60.0, 0.0));
        let m = g.meta();
        assert_eq!(m.sizes.cols.len(), 2, "{}", g.text);
        assert!(m.sizes.rows.len() == 3 && m.cells.is_none());
        let (a, b) = (m.sizes.cols[0], m.sizes.cols[1]);
        assert!(a > b + 40.0, "the first column got wider: {:?}", m.sizes.cols);
        assert!(g.is_grid() && g.editing().is_none(), "a drag does not edit a cell");
        assert_eq!(g.history_steps(), 1, "one step for the drag");
        assert_eq!(g.text, original);
        // the right edge: the whole table, in proportion
        g.frames(2);
        let right = g.border("Right");
        g.drag(right.center(), Vec2::new(100.0, 0.0));
        let wide = g.meta().sizes.cols;
        g.frames(2);
        let col = g.border("Col(0)");
        g.hover(col.center());
        for down in [true, false, true, false] {
            g.frame(click_events(col.center(), down));
        }
        g.frames(2);
        let even = g.meta().sizes.cols;
        assert!((even[0] - even[1]).abs() < 1.0, "a double click shares the width equally: {even:?}");
        assert!((even.iter().sum::<f32>() - wide.iter().sum::<f32>()).abs() < 2.0, "of the whole width: {wide:?} {even:?}");
        // a row: the bottom edge makes the rows taller, a double click on a row border evens them
        let bottom = g.border("Bottom");
        g.drag(bottom.center(), Vec2::new(0.0, 60.0));
        let rows = g.meta().sizes.rows;
        let row = g.border("Row(0)");
        g.hover(row.center());
        for down in [true, false, true, false] {
            g.frame(click_events(row.center(), down));
        }
        g.frames(2);
        let even_rows = g.meta().sizes.rows;
        assert!(even_rows.windows(2).all(|w| (w[0] - w[1]).abs() < 1.0), "{rows:?} -> {even_rows:?}");
        assert!((even_rows.iter().sum::<f32>() - rows.iter().sum::<f32>()).abs() < 2.0);
    }

    // spec: EDIT-031
    #[test]
    fn the_buttons_keep_the_sizes_with_their_columns_and_rows() {
        let mut g = Grid::new("table-resize-buttons", &note_with(&format!("<!-- shale-table cols=100,50 rows=30,30,30 -->\n{TABLE}")), false);
        let three = g.centre_of("3");
        g.press_at(three, "insert-column");
        assert_eq!(g.meta().sizes.cols, [100.0, 100.0, 50.0]);
        let three = g.centre_of("3");
        g.press_at(three, "delete-row");
        assert_eq!(g.meta().sizes.rows, [30.0, 30.0]);
    }

    // spec: EDIT-025
    #[test]
    fn a_change_that_no_longer_fits_the_note_is_dropped_without_a_step() {
        let original = note_with(TABLE);
        let mut g = Grid::new("stale-edit", &original, false);
        use crate::table::Edit;
        for stale in [(5, Edit::InsertColumn(0)), (0, Edit::DeleteRow(9)), (0, Edit::InsertColumn(7)), (0, Edit::DeleteColumn(7))] {
            g.ed.table_edit = Some((stale.0, crate::table::Change::Edit(stale.1)));
            g.frame(vec![]);
            assert_eq!(g.text, original, "{stale:?} is dropped");
            assert!(!g.changed && g.ed.table_edit.is_none());
        }
        assert_eq!(g.history_steps(), 0, "none of them is a step of the history");
    }

    // spec: EDIT-025
    #[test]
    fn the_cursor_stays_on_its_text_when_a_table_before_it_grows_or_shrinks() {
        let original = note_with(TABLE);
        let at = |g: &Grid| markdown::char_to_byte(&g.text, g.cursor_char());
        // behind the table: "af|ter"
        let mut g = Grid::new("cursor-after", &original, false);
        g.ed.pending_cursor = Some(original.chars().count() - 3);
        g.frames(3);
        let cell = g.centre_of("3");
        g.press_at(cell, "add-column");
        assert!(g.text.len() > original.len() && g.text[at(&g)..] == *"ter", "the cursor moved with the text: {:?}", &g.text[at(&g)..]);
        g.press_at(cell, "delete-column");
        g.press_at(cell, "delete-row");
        assert_eq!(&g.text[at(&g)..], "ter", "and again when the table shrinks");
        // before the table the cursor does not move
        let mut g = Grid::new("cursor-before", &original, false);
        g.ed.pending_cursor = Some(3);
        g.frames(3);
        let cell = g.centre_of("3");
        g.press_at(cell, "add-column");
        assert_eq!(g.cursor_char(), 3);
        assert!(g.is_grid());
    }

    // spec: EDIT-025
    #[test]
    fn the_buttons_follow_the_pointer_and_go_away_when_it_leaves() {
        let mut g = Grid::new("zones", &note_with(TABLE), false);
        let (one, four) = (g.centre_of("1"), g.centre_of("4"));
        // over a cell: the buttons of its row (at the right) and its column (above)
        g.hover(four);
        let (row, col) = (g.button("insert-row"), g.button("insert-column"));
        assert!((row.center().y - four.y).abs() < 20.0 && col.center().x > four.x - 25.0 && col.center().x < four.x + 25.0, "{row:?} {col:?} for {four:?}");
        // another cell: other buttons
        g.hover(one);
        assert!(g.button("insert-row").center().y < row.center().y, "the row buttons moved up with the pointer");
        assert!(g.button("insert-column").center().x < col.center().x, "the column buttons moved left");
        // in the strip right of the grid only the row counts (the last column stays the column)
        let right = g.button("add-column");
        g.hover(Pos2::new(right.center().x, four.y));
        assert!((g.button("insert-row").center().y - four.y).abs() < 20.0);
        assert!((g.button("insert-column").center().x - four.x).abs() < 25.0, "the column is the last one");
        // above the grid only the column counts (the header row stays the row)
        let above = g.button("insert-column").center();
        g.hover(above);
        assert!(g.button("insert-row").center().y < one.y - 20.0, "the row is the header");
        // away from the grid: no buttons
        g.hover(Pos2::new(600.0, 600.0));
        assert!(g.buttons.is_empty());
        g.hover(four);
        assert!(!g.buttons.is_empty());
        g.hover(Pos2::new(right.max.x + TABLE_SIDE, four.y));
        assert!(g.buttons.is_empty(), "just outside the buttons' margin");
    }

    // spec: EDIT-025
    #[test]
    fn tables_without_outer_pipes_and_header_only_tables_are_edited_through_the_buttons() {
        let table = "A | B\n:-|-:\n1 | 2\n";
        let mut g = Grid::new("bare-table", &note_with(table), false);
        let cell = g.centre_of("1");
        g.press_at(cell, "add-column");
        assert_eq!(g.text, note_with("A | B |  |\n:-|-: | --- |\n1 | 2 |  |\n"), "a pipe, the cell and a closing pipe; the colons stay");
        g.press_at(cell, "insert-row");
        assert_eq!(g.text, note_with("A | B |  |\n:-|-: | --- |\n1 | 2 |  |\n|   |   |   |\n"));
        assert!(g.is_grid());
        g.press_at(cell, "delete-column");
        assert_eq!(g.text, note_with(" B |  |\n-: | --- |\n 2 |  |\n|   |   |\n"), "the first column is gone, B keeps its alignment");
        assert_eq!(crate::table::find_tables(&g.text)[0].table.aligns, [crate::table::Col::Right, crate::table::Col::Left]);

        // a table with only a header: add-row and insert-row (below the header) work
        let mut g = Grid::new("header-only", &note_with("| A | B |\n|---|---|\n"), false);
        let cell = g.centre_of("A");
        g.press_at(cell, "add-row");
        assert_eq!(g.text, note_with("| A | B |\n|---|---|\n|   |   |\n"));
        g.press_at(cell, "insert-row");
        assert_eq!(g.text, note_with("| A | B |\n|---|---|\n|   |   |\n|   |   |\n"), "below the header, above the first row");
        g.press_at(cell, "insert-column");
        assert!(g.text.contains("| A |  | B |"), "after the hovered column: {}", g.text);
    }

    /// One frame of the editor alone with these events; returns the editor's action.
    fn paste_frame(ctx: &egui::Context, t: &mut f64, ed: &mut NoteEditor, text: &mut String, v: &Vault, events: Vec<Event>) -> Option<EditorAction> {
        *t += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))), time: Some(*t), events, ..Default::default() };
        let mut action = None;
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                action = ed.show(ui, text, v, Note { rel: Path::new("Start here.md"), undo: &mut crate::undo::Histories::default() }, &EditorFonts::uniform(15.0), false).1;
            });
        });
        out.textures_delta.clear();
        action
    }

    /// The `file://` address of a file, as a file manager writes it (spaces as `%20`).
    fn file_uri(path: &Path) -> String {
        let p = path.to_string_lossy().replace('\\', "/").replace(' ', "%20");
        if p.starts_with('/') {
            format!("file://{p}")
        } else {
            format!("file:///{p}")
        }
    }

    /// The files that the editor handed to the window to be copied, and whether they go on a line of their own.
    fn asked_question(ctx: &egui::Context) -> crate::media::paste_in::Question {
        assert!(crate::media::clipboard::take_requests(ctx).is_empty(), "nothing is copied before the answer");
        crate::media::clipboard::take_question(ctx).expect("asked")
    }

    /// The answer "Paste as text" of a question, done on the text the question was made of.
    fn pasted_as_text(question: &crate::media::paste_in::Question) -> String {
        let mut text = question.text.before.clone();
        let placed = question.text.place(&text, 0);
        text.replace_range(placed.at, &placed.text);
        text
    }

    // spec: EDIT-019
    #[test]
    fn edit_019_a_text_naming_files_is_held_for_the_question() {
        let (v, d) = vault_for_tests("paste-ask");
        let src = test_dir::TestDir::new("paste-ask-out");
        for n in ["a b.pdf", "notes.txt"] {
            std::fs::write(src.join(n), n).unwrap();
        }
        let (pdf, txt) = (src.join("a b.pdf"), src.join("notes.txt"));
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut ed = NoteEditor::new(egui::Id::unique("paste-ask-ed"));
        // the setting does not matter: a path always asks
        for setting in crate::media::intake::OutsideFiles::ALL {
            ed.assist.outside = setting;
            let mut text = String::from("ab cd");
            ed.pending_cursor = Some(3);
            paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
            paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
            let pasted = format!("{}\n{}\n", txt.display(), file_uri(&pdf));
            let before = paste_tree_of(&d);
            let a = paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Paste(pasted.clone())]);
            assert!(a.is_none() && text == "ab cd", "{text}");
            assert_eq!(paste_tree_of(&d), before, "nothing is written before the answer");
            let question = asked_question(&ctx);
            assert_eq!(question.files, [txt.clone(), pdf.clone()]);
            assert!(matches!(&question.to, crate::media::paste_in::To::Note { at, line: false, .. } if *at == (3..3)));
            assert_eq!(pasted_as_text(&question), format!("ab {pasted}cd"));
        }
        // a missing file, a folder, a path of another computer and other text paste at once
        for other in [format!("{}\n{}", pdf.display(), src.join("gone.pdf").display()), src.display().to_string(), "//host/share/x.pdf".to_string(), r"\\host\share\x.pdf".to_string(), "see /etc".to_string()] {
            let mut text = String::new();
            ed.pending_cursor = Some(0);
            paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
            paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Paste(other.clone())]);
            assert_eq!(text, other);
            assert!(crate::media::clipboard::take_question(&ctx).is_none(), "{other}");
        }
    }

    // spec: EDIT-019
    #[test]
    fn edit_019_vim_p_on_a_text_naming_files_asks_with_the_place_of_p() {
        let (v, _d) = vault_for_tests("paste-ask-vim");
        let src = test_dir::TestDir::new("paste-ask-vim-out");
        std::fs::write(src.join("x.pdf"), b"%PDF").unwrap();
        let path = src.join("x.pdf").display().to_string();
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut ed = NoteEditor::new(egui::Id::unique("paste-ask-vim-ed"));
        ed.vim_enabled = true;
        // characters: after the cursor's character; whole lines: below the cursor's line; `3p`: three times
        for (keys, pasted, want) in [("p", path.clone(), format!("a{path}lpha\nbeta")), ("p", format!("{path}\n"), format!("alpha\n{path}\nbeta")), ("2p", path.clone(), format!("a{path}{path}lpha\nbeta"))] {
            let mut text = String::from("alpha\nbeta");
            ed.pending_cursor = Some(0);
            paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
            paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
            paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Text(keys.into())]);
            crate::media::clipboard::take_requests(&ctx);
            paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Paste(pasted)]);
            assert_eq!(text, "alpha\nbeta");
            let question = asked_question(&ctx);
            assert!(matches!(question.to, crate::media::paste_in::To::Note { line: true, .. }));
            assert_eq!(pasted_as_text(&question), want, "{keys}");
            assert!(!ed.vim.paste_pending);
        }
    }

    /// What egui and the window do for a paste of this text with an empty file list: the raw input step, then the frame.
    fn arrived(ctx: &egui::Context, events: Vec<Event>) -> Vec<Event> {
        let mut raw = RawInput { events, ..Default::default() };
        assert_eq!(crate::media::clipboard::Watch::default().arrive(ctx, &mut raw, &crate::media::clipboard::Reader::none()), None);
        raw.events
    }

    // spec: MEDIA-033, EDIT-019
    #[test]
    fn media_033_text_naming_a_file_stays_text_in_a_note() {
        let (v, _d) = vault_for_tests("paste-text");
        let out = test_dir::TestDir::new("paste-text-out");
        let f = out.join("x.png");
        std::fs::write(&f, b"x").unwrap();
        let pasted = format!("x-special/nautilus-clipboard\ncopy\n{}\n", file_uri(&f));
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut ed = NoteEditor::new(egui::Id::unique("paste-text-ed"));
        let mut text = String::new();
        ed.pending_cursor = Some(0);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        let events = arrived(&ctx, vec![Event::Paste(pasted.clone())]);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, events);
        assert_eq!(text, pasted);
        assert!(crate::media::clipboard::take_requests(&ctx).is_empty());
    }

    /// What one paste of this kind does after these vim keys (`None`: vim is off), on "alpha beta".
    fn vim_paste(tag: &str, keys: Option<&[&str]>, what: &str) -> (String, Vec<std::ops::Range<usize>>, usize) {
        let (v, d) = vault_for_tests(tag);
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut ed = NoteEditor::new(egui::Id::unique("vimctrlv-ed").with(what));
        ed.assist.outside = crate::media::intake::OutsideFiles::Copy;
        ed.vim_enabled = keys.is_some();
        let mut text = String::from("alpha beta");
        ed.pending_cursor = Some(0);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        for k in keys.unwrap_or_default() {
            paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Text((*k).into())]);
        }
        crate::media::clipboard::take_requests(&ctx);
        let events = match what {
            "text" => vec![Event::Paste("ZZ".into())],
            "picture" => vec![Event::PasteImage(Arc::new(egui::ColorImage::from_rgba_unmultiplied([1, 1], &[1, 2, 3, 255])))],
            _ => {
                crate::media::clipboard::offer(&ctx, vec![d.join("x.pdf")], false);
                vec![]
            }
        };
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, events);
        let asked = crate::media::clipboard::take_requests(&ctx)
            .into_iter()
            .map(|r| match r.to {
                crate::media::paste_in::To::Note { at, .. } => at,
                other => panic!("not for a note: {other:?}"),
            })
            .collect();
        let pictures = walk_files(&d).iter().filter(|p| p.to_string_lossy().ends_with("Pasted image.png")).count();
        (text, asked, pictures)
    }

    /// Text, a picture and files are pasted at the same place: what `replaced` is where the text went.
    fn pastes_alike(tag: &str, keys: Option<&[&str]>, replaced: std::ops::Range<usize>) {
        let base = "alpha beta";
        let (text, asked, _) = vim_paste(&format!("{tag}-text"), keys, "text");
        assert_eq!(text, format!("{}ZZ{}", &base[..replaced.start], &base[replaced.end..]));
        assert!(asked.is_empty());
        let (text, asked, pictures) = vim_paste(&format!("{tag}-files"), keys, "files");
        assert_eq!((text.as_str(), asked), (base, vec![replaced]));
        assert_eq!(pictures, 0);
        let (text, _, pictures) = vim_paste(&format!("{tag}-picture"), keys, "picture");
        assert!(text.contains("Pasted image.png]]") && pictures == 1, "{text}");
    }

    // Shale's vim mode has no block selection: Ctrl+V is Paste in every mode, for files and pictures as for text.
    // spec: MEDIA-033
    #[test]
    fn media_033_vim_normal_mode_ctrl_v_pastes_files_and_pictures_as_it_pastes_text() {
        pastes_alike("vimv-normal", Some(&[]), 0..0);
    }

    // spec: MEDIA-033
    #[test]
    fn media_033_vim_visual_mode_ctrl_v_replaces_the_selection_as_it_does_with_text() {
        pastes_alike("vimv-visual", Some(&["v", "l", "l"]), 0..3);
    }

    // spec: MEDIA-033
    #[test]
    fn media_033_vim_insert_mode_ctrl_v_pastes_files_and_pictures() {
        pastes_alike("vimv-insert", Some(&["i"]), 0..0);
    }

    // spec: MEDIA-033
    #[test]
    fn media_033_vim_off_ctrl_v_pastes_files_and_pictures() {
        pastes_alike("vimv-off", None, 0..0);
    }

    // spec: MEDIA-033
    #[test]
    fn media_033_vim_p_takes_text_files_and_pictures() {
        // p: after the cursor's line for files (a line of its own is asked for), after the cursor for text
        let (text, asked, _) = vim_paste("vimv-p-text", Some(&["p"]), "text");
        assert!(text.contains("ZZ") && asked.is_empty(), "{text}");
        let (text, asked, _) = vim_paste("vimv-p-files", Some(&["p"]), "files");
        assert_eq!((text.as_str(), asked.len()), ("alpha beta", 1));
        let (text, _, pictures) = vim_paste("vimv-p-picture", Some(&["p"]), "picture");
        assert!(text.starts_with("alpha beta\n![[") && pictures == 1, "{text}");
    }

    // spec: MEDIA-033
    // spec: MEDIA-033, EDIT-019
    #[test]
    fn media_033_pasted_files_are_handed_to_the_window_with_the_place_and_go_in_as_one_undo_step() {
        let (v, _d) = vault_for_tests("paste-insert");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut ed = NoteEditor::new(egui::Id::unique("paste-insert-ed"));
        let mut undo = crate::undo::Histories::default();
        let rel = Path::new("Start here.md");
        let mut text = String::from("ab cd");
        let mut frame = |ed: &mut NoteEditor, text: &mut String, undo: &mut crate::undo::Histories| {
            t += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))), time: Some(t), ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ed.show(ui, text, &v, Note { rel, undo }, &EditorFonts::uniform(15.0), false);
                });
            });
            out.textures_delta.clear();
        };
        ed.pending_cursor = Some(3);
        frame(&mut ed, &mut text, &mut undo);
        frame(&mut ed, &mut text, &mut undo);
        crate::media::clipboard::offer(&ctx, vec![PathBuf::from("x.png")], false);
        frame(&mut ed, &mut text, &mut undo);
        let requests = crate::media::clipboard::take_requests(&ctx);
        let crate::media::paste_in::To::Note { text: before, at, line, .. } = requests[0].to.clone() else { panic!("a note") };
        assert_eq!((before.as_str(), at.clone(), line), ("ab cd", 3..3, false));
        ed.pending_insert.push((rel.to_path_buf(), crate::media::paste_in::Insert { before, at, line, links: vec!["![[x.png]]".into(), "[[y]]".into()] }));
        frame(&mut ed, &mut text, &mut undo);
        assert_eq!(text, "ab ![[x.png]]\n[[y]]cd");
        assert!(undo.of(rel).undo(&mut text).is_some());
        assert_eq!(text, "ab cd", "one step takes both links back");
    }

    fn pasted_toast(a: Option<EditorAction>) -> String {
        match a {
            Some(EditorAction::Pasted(m)) => m,
            _ => panic!("no Pasted action"),
        }
    }

    // spec: EDIT-038, BOARD-002
    #[test]
    fn edit_038_board_002_a_paste_into_a_board_is_not_asked_about() {
        let (v, _d) = vault_for_tests("paste-lift-board");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut ed = NoteEditor::new(egui::Id::unique("paste-lift-board-ed"));
        let mut text = String::from("---\ntype: board\n---\n");
        ed.pending_cursor = Some(text.len());
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        let a = paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Paste("## Doing\n".into())]);
        assert!(!matches!(a, Some(EditorAction::AskLiftHeadings(_))), "not asked");
        assert_eq!(text, "---\ntype: board\n---\n## Doing\n", "pasted as it is");
    }

    // spec: EDIT-038
    #[test]
    fn a_pasted_text_with_headings_none_of_them_h1_is_held_back_and_asked_about() {
        let (v, _d) = vault_for_tests("paste-lift");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut ed = NoteEditor::new(egui::Id::unique("paste-lift-ed"));
        let mut text = String::from("ab cd");
        ed.pending_cursor = Some(2);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        // headings, all ## or deeper: nothing is pasted yet, the app is asked with the text
        let deep = "## A\ntext\n### B\n";
        let a = paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Paste(deep.into())]);
        assert!(matches!(&a, Some(EditorAction::AskLiftHeadings(held)) if held == deep), "asked");
        assert_eq!(text, "ab cd", "held back");
        // the answer comes back as a paste at the cursor, one step of undo like any paste
        ed.pending_paste = Some("# A\ntext\n## B\n".into());
        let mut undo = crate::undo::Histories::default();
        undo.of(Path::new("Start here.md")).checkpoint(&text);
        let raw = |time| RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))), time: Some(time), ..Default::default() };
        t += 0.05;
        let mut out = ctx.run_ui(raw(t), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let (changed, action) = ed.show(ui, &mut text, &v, Note { rel: Path::new("Start here.md"), undo: &mut undo }, &EditorFonts::uniform(15.0), false);
                assert!(changed && action.is_none(), "pasted without asking again");
            });
        });
        out.textures_delta.clear();
        assert_eq!(text, "ab# A\ntext\n## B\n cd");
        assert!(ed.pending_paste.is_none());
        let mut undone = text.clone();
        assert!(undo.of(Path::new("Start here.md")).undo(&mut undone).is_some());
        assert_eq!(undone, "ab cd", "the paste is one step of undo");
        // text with a # heading, without headings, or with headings only in code: pasted at once
        for plain in ["# A\n## B\n", "just text", "```\n## not a heading\n```\n", "## A\n# B\n"] {
            let mut text = String::from("x");
            ed.pending_cursor = Some(1);
            paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
            let a = paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Paste(plain.into())]);
            assert!(a.is_none(), "{plain:?} is pasted without asking");
            assert_eq!(text, format!("x{plain}"));
        }
    }

    // spec: VAULT-045, EDIT-021
    #[test]
    fn properties_added_by_a_save_move_the_cursor_and_the_undo_points_and_are_no_step() {
        let (v, _d) = vault_for_tests("props-follow");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut ed = NoteEditor::new(egui::Id::unique("props-ed"));
        let mut text = String::from("one two");
        ed.pending_cursor = Some(4);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        // one typed step: " three" at the end
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Text(" three".into())]);
        let cursor = |ctx: &egui::Context, id| egui::text_edit::TextEditState::load(ctx, id).and_then(|st| st.cursor.char_range()).map(|r| r.primary.index.0);
        let before = cursor(&ctx, ed.id).unwrap();
        // a save puts the properties above the text
        let props = "---\ncreated: 2026-11-23T10:00:00+01:00\n---\n";
        text.insert_str(0, props);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        assert_eq!(cursor(&ctx, ed.id), Some(before + props.chars().count()), "the cursor stays in its words");
        // the undo points carry the properties too, and the change is no point of its own
        let state = egui::text_edit::TextEditState::load(&ctx, ed.id).unwrap();
        let mut undoer = state.undoer();
        let now = (state.cursor.char_range().unwrap(), text.clone());
        let back = undoer.undo(&now).expect("one step back").1.clone();
        assert!(back.starts_with(props), "{back:?}");
        assert!(back.len() < text.len(), "the typed words are what the step takes away: {back:?}");
    }

    // spec: VAULT-045, EDIT-021
    #[test]
    fn a_save_between_the_preedit_and_the_commit_of_an_input_method_leaves_the_composed_text_and_the_cursor_right() {
        let (v, _d) = vault_for_tests("props-ime");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut ed = NoteEditor::new(egui::Id::unique("props-ime-ed"));
        let mut text = String::from("one two");
        ed.pending_cursor = Some(7);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        let preedit = |s: &str| Event::Ime(egui::ImeEvent::Preedit { text: s.into(), active_range_chars: None });
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![preedit("k")]);
        assert_eq!(text, "one twok", "the preliminary text is in the note");
        // a save puts the properties in; the next preedit replaces the preliminary text, nothing before it
        let props = "---\ncreated: a\nmodified: b\n---\n";
        text.insert_str(0, props);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![preedit("ka")]);
        assert_eq!(text, format!("{props}one twoka"));
        // the next save makes a longer value of `modified:`; the commit puts the composed text where the preliminary text was
        text = text.replacen("modified: b", "modified: bbbb", 1);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Ime(egui::ImeEvent::Commit("か".into()))]);
        assert_eq!(text, "---\ncreated: a\nmodified: bbbb\n---\none twoか");
        let cursor = egui::text_edit::TextEditState::load(&ctx, ed.id).and_then(|st| st.cursor.char_range()).map(|r| (r.primary.index.0, r.secondary.index.0));
        assert_eq!(cursor, Some((text.chars().count(), text.chars().count())), "the cursor is behind the composed text, with no selection left");
    }

    // spec: VAULT-045, EDIT-021
    #[test]
    fn a_save_in_the_middle_of_a_vim_insert_session_moves_the_cursor_and_the_session_stays_one_step() {
        let (v, _d) = vault_for_tests("props-vim");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut undo = crate::undo::Histories::default();
        let mut ed = NoteEditor::new(egui::Id::unique("props-vim-ed"));
        ed.vim_enabled = true;
        let mut text = String::from("one two");
        let typed = |s: &str| vec![Event::Text(s.into())];
        ed.pending_cursor = Some(0);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![]);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![]);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("A"));
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("abc"));
        assert_eq!((text.as_str(), ed.vim_status().as_deref()), ("one twoabc", Some("INSERT")));
        // the save: the properties go into the note and the history follows (what `save_note` does)
        let props = "---\ncreated: a\nmodified: b\n---\n";
        let stamped = format!("{props}{text}");
        undo.of(Path::new("Start here.md")).rebase(&text, &stamped);
        text = stamped;
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![]);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("def"));
        assert_eq!(text, format!("{props}one twoabcdef"), "the typing goes on where it was");
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("u"));
        assert_eq!(text, format!("{props}one two"), "one undo takes the whole insert session back, from before and after the save, and leaves the properties");
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("u"));
        assert_eq!(text, format!("{props}one two"), "the save was no step of its own");
    }

    // spec: VAULT-045, EDIT-021
    #[test]
    fn a_save_in_visual_mode_moves_where_the_selection_began_and_keeps_the_mode() {
        let (v, _d) = vault_for_tests("props-visual");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut undo = crate::undo::Histories::default();
        let mut ed = NoteEditor::new(egui::Id::unique("props-visual-ed"));
        ed.vim_enabled = true;
        let mut text = String::from("one two");
        let typed = |s: &str| vec![Event::Text(s.into())];
        ed.pending_cursor = Some(0);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![]);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![]);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("vl"));
        assert_eq!(ed.vim_status().as_deref(), Some("VISUAL"));
        let props = "---\ncreated: a\n---\n";
        text.insert_str(0, props);
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, vec![]);
        assert_eq!(ed.vim_status().as_deref(), Some("VISUAL"), "a save does not end visual mode");
        vim_frame(&ctx, &mut t, &mut ed, &mut text, &v, &mut undo, typed("d"));
        assert_eq!(text, format!("{props}e two"), "the two selected characters go, and nothing else");
    }

    // spec: EDIT-019
    #[test]
    fn pasting_a_picture_or_media_files_saves_them_to_the_media_folder() {
        let (v, d) = vault_for_tests("paste");
        let (y, m, day) = crate::media::local_date();
        let stamp = format!("z_media/{y:04}/{m:02}/{:02}{m:02}{day:02}_", y.rem_euclid(100));
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut ed = NoteEditor::new(egui::Id::unique("paste-ed"));
        ed.assist.outside = crate::media::intake::OutsideFiles::Copy;
        let mut text = String::from("ab cd");
        ed.pending_cursor = Some(2);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        // a picture: PNG in the media folder, the link at the cursor
        let img = egui::ColorImage::from_rgba_unmultiplied([2, 1], &[255, 0, 0, 255, 0, 255, 0, 255]);
        let a = paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::PasteImage(Arc::new(img))]);
        assert_eq!(pasted_toast(a), "Saved the pasted picture to the media folder");
        assert_eq!(text, format!("ab![[{stamp}Pasted image.png]] cd"));
        let saved = image::open(d.join(format!("{stamp}Pasted image.png"))).unwrap().to_rgba8();
        assert_eq!((saved.width(), saved.height(), saved.get_pixel(1, 0).0), (2, 1, [0, 255, 0, 255]));
        // the paths of media files as text are pasted files: they are handed to the window, which copies them; the note waits
        let src = test_dir::TestDir::new("paste-src");
        for n in ["a b.pdf", "clip.mp4", "p.png"] {
            std::fs::write(src.join(n), n).unwrap();
        }
        let list: String = ["a b.pdf", "clip.mp4", "p.png"].iter().map(|n| format!("{}\r\n", file_uri(&src.join(n)))).collect();
        let mut text = String::new();
        ed.pending_cursor = Some(0);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        crate::media::clipboard::take_requests(&ctx);
        let before = paste_tree_of(&d);
        let a = paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Paste(list)]);
        assert!(a.is_none() && text.is_empty(), "{text}");
        assert_eq!(paste_tree_of(&d), before, "the window's thread copies nothing");
        let question = asked_question(&ctx);
        assert_eq!(question.files, ["a b.pdf", "clip.mp4", "p.png"].map(|n| src.join(n)));
        // any other text pastes as it is, a missing file too
        let mut text = String::new();
        ed.pending_cursor = Some(0);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        let a = paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Paste("just text\nfile:///no/such.png".into())]);
        assert!(a.is_none() && text == "just text\nfile:///no/such.png", "{text}");
    }

    // spec: EDIT-019
    #[test]
    fn a_pasted_img_tag_becomes_the_clipboards_picture() {
        let (v, d) = vault_for_tests("imgtag");
        let (y, m, day) = crate::media::local_date();
        let stamp = format!("z_media/{y:04}/{m:02}/{:02}{m:02}{day:02}_", y.rem_euclid(100));
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut ed = NoteEditor::new(egui::Id::unique("imgtag-ed"));
        let mut text = String::from("ab");
        ed.pending_cursor = Some(2);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        let mut paste = |ed: &mut NoteEditor, pic: bool| {
            t += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))), time: Some(t), events: vec![Event::Paste("<img src=\"image.png\">".into())], ..Default::default() };
            let mut action = None;
            let _ = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.memory_mut(|m| m.request_focus(ed.id));
                    action = ed.paste_media_with(ui, &v, "", Path::new("Start here.md"), &|| false, || pic.then(|| Ok(egui::ColorImage::from_rgba_unmultiplied([1, 1], &[1, 2, 3, 255]))));
                });
            });
            action
        };
        // no picture on the clipboard: the text stays a text paste
        assert!(paste(&mut ed, false).is_none());
        // a picture: saved, and the paste is the link
        assert_eq!(pasted_toast(paste(&mut ed, true)), "Saved the pasted picture to the media folder");
        assert!(d.join(format!("{stamp}Pasted image.png")).exists());
    }

    /// Every file below `dir` with its bytes, sorted: the folder tree a test compares byte for byte.
    fn paste_tree_of(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
            entries.sort();
            for p in entries {
                if p.is_dir() {
                    out.push((p.clone(), Vec::new()));
                    walk(&p, out);
                } else {
                    out.push((p.clone(), std::fs::read(&p).unwrap()));
                }
            }
        }
        let mut out = Vec::new();
        walk(dir, &mut out);
        out
    }

    // spec: SYNC-147, EDIT-019
    #[test]
    fn sync_147_a_paste_that_writes_a_file_does_nothing_while_the_files_are_busy_and_a_plain_text_is_pasted() {
        let (v, d) = vault_for_tests("paste-busy");
        let lock = crate::git::TreeLock::for_vault(&v.root);
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut ed = NoteEditor::new(egui::Id::unique("paste-busy-ed"));
        ed.assist.outside = crate::media::intake::OutsideFiles::Copy;
        let mut text = String::from("ab cd");
        ed.pending_cursor = Some(2);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        let img = egui::ColorImage::from_rgba_unmultiplied([2, 1], &[255, 0, 0, 255, 0, 255, 0, 255]);
        let held = lock.hold();
        let before = paste_tree_of(&d);
        // the break: take the `take_tree` check out of the `PasteImage` arm of `paste_media_with`
        let a = paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::PasteImage(Arc::new(img.clone()))]);
        assert_eq!(pasted_toast(a), crate::i18n::tr("paste-tree-busy"));
        assert_eq!(text, "ab cd", "no link in the note");
        assert_eq!(paste_tree_of(&d), before, "no file and no folder were made");
        // a plain text is pasted whatever the lock is doing
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Paste("xy".into())]);
        assert_eq!(text, "abxy cd");
        assert_eq!(lock.waits_here(), 0, "the window's thread did not wait for the lock");
        drop(held);
        // let go: the same paste saves the picture once and links it
        let a = paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::PasteImage(Arc::new(img))]);
        assert_eq!(pasted_toast(a), "Saved the pasted picture to the media folder");
        assert!(text.contains("Pasted image.png"));
        assert!(!lock.is_held(), "the lock is let go");
    }

    // spec: CLIP-056
    #[test]
    fn clip_056_paste_as_markdown_pastes_the_clipboards_web_page_as_markdown_at_the_cursor() {
        let (v, _d) = vault_for_tests("paste-md");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut ed = NoteEditor::new(egui::Id::unique("paste-md-ed"));
        let mut text = String::from("ab");
        ed.pending_cursor = Some(1);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        // what the clipboard holds, the editor's answer and the events the text box then sees
        let mut run = |ed: &mut NoteEditor, html: Option<&str>| {
            t += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))), time: Some(t), events: vec![], ..Default::default() };
            let mut out = (None, vec![]);
            let _ = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.memory_mut(|m| m.request_focus(ed.id));
                    let action = ed.paste_markdown_now(ui, &v, || html.map(str::to_string));
                    out = (action, ui.input(|i| i.events.clone()));
                });
            });
            out
        };
        let (action, events) = run(&mut ed, Some("<h2>Hi</h2><p>a <strong>b</strong></p><script>x</script>"));
        assert!(action.is_none());
        assert!(events.iter().any(|e| matches!(e, Event::Paste(p) if p == "## Hi\n\na **b**")), "{events:?}");
        // no web page on the clipboard, or no text in it: nothing is pasted and the person is told
        for html in [None, Some("  "), Some("<script>x</script>")] {
            let (action, events) = run(&mut ed, html);
            assert!(matches!(action, Some(EditorAction::Pasted(_))), "{html:?}");
            assert!(!events.iter().any(|e| matches!(e, Event::Paste(_))));
        }
        // the key sets the flag the next frame uses
        ed.key_paste_markdown();
        assert!(ed.paste_markdown);
    }

    // spec: EDIT-019
    #[test]
    fn vim_p_pastes_a_picture_or_media_files_like_ctrl_v() {
        let (v, d) = vault_for_tests("vimpaste");
        let (y, m, day) = crate::media::local_date();
        let stamp = format!("z_media/{y:04}/{m:02}/{:02}{m:02}{day:02}_", y.rem_euclid(100));
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut ed = NoteEditor::new(egui::Id::unique("vimpaste-ed"));
        ed.assist.outside = crate::media::intake::OutsideFiles::Copy;
        ed.vim_enabled = true;
        let mut text = String::from("alpha\nbeta");
        ed.pending_cursor = Some(0);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![]);
        assert_eq!(ed.vim_status().as_deref(), Some("NORMAL"));
        // p, then the window answers with a picture: a line of its own below the cursor line
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Text("p".into())]);
        assert!(ed.vim.paste_pending);
        let img = egui::ColorImage::from_rgba_unmultiplied([1, 1], &[1, 2, 3, 255]);
        let a = paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::PasteImage(Arc::new(img))]);
        assert_eq!(pasted_toast(a), "Saved the pasted picture to the media folder");
        assert_eq!(text, format!("alpha\n![[{stamp}Pasted image.png]]\nbeta"));
        assert!(!ed.vim.paste_pending && d.join(format!("{stamp}Pasted image.png")).exists());
        // p with copied files: handed to the window as a line of its own
        let fdir = test_dir::TestDir::new("vimpaste");
        let f = fdir.join("shale-vimpaste-x.pdf");
        std::fs::write(&f, b"%PDF").unwrap();
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Text("gg".into())]);
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Text("p".into())]);
        crate::media::clipboard::take_requests(&ctx);
        let a = paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Paste(file_uri(&f))]);
        assert!(a.is_none());
        let question = asked_question(&ctx);
        assert!(matches!(question.to, crate::media::paste_in::To::Note { line: true, .. }));
        assert_eq!(question.files, [f]);
        assert!(!ed.vim.paste_pending);
        // plain text with p stays as before
        paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Text("p".into())]);
        let a = paste_frame(&ctx, &mut t, &mut ed, &mut text, &v, vec![Event::Paste("ZZ".into())]);
        assert!(a.is_none() && text.contains("ZZ"), "{text}");
    }

    fn walk_files(dir: &Path) -> Vec<std::path::PathBuf> {
        let mut found = Vec::new();
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            found.push(e.path());
            if e.path().is_dir() {
                found.extend(walk_files(&e.path()));
            }
        }
        found.sort();
        found
    }

    /// The format of the section holding the first `needle` of `text`.
    fn format_of<'a>(job: &'a LayoutJob, text: &str, needle: &str) -> &'a TextFormat {
        let at = text.find(needle).unwrap_or_else(|| panic!("{needle} is not in the text"));
        &job.sections.iter().find(|s| s.byte_range.start.0 <= at && at < s.byte_range.end.0).unwrap().format
    }

    // spec: EDIT-156
    #[test]
    fn edit_156_a_comment_is_dimmed_in_the_editor_and_the_text_is_not_changed() {
        let text = "plain %%a [[Link]] #tag **bold**%% after\n%%\nover\n\nblank lines\n%%\n`%%code%%` and %% open\n";
        let links = markdown::find_links(text).into_iter().map(|l| (l, true)).collect::<Vec<_>>();
        assert!(links.is_empty(), "a link in a comment is no link");
        let job = highlight(text, &links, 15.0);
        assert_eq!(job.text, text, "the text is the note's text");
        let faint = theme::palette().faint;
        for inside in ["a [[Link]]", "#tag", "bold", "over", "blank lines"] {
            let f = format_of(&job, text, inside);
            assert_eq!(f.color, faint, "{inside} is dimmed");
            assert!(f.background == Color32::TRANSPARENT, "{inside} has no mark");
        }
        for outside in ["plain", "after", "`%%code%%`", "and", "open"] {
            assert_ne!(format_of(&job, text, outside).color, faint, "{outside} is not dimmed");
        }
    }

    // spec: LINK-009
    #[test]
    fn link_009_the_id_of_a_block_is_dimmed() {
        let text = "para ^abc1\n";
        let job = highlight(text, &[], 15.0);
        assert_eq!(job.text, text);
        assert_eq!(format_of(&job, text, "^abc1").color, theme::palette().faint);
        assert_ne!(format_of(&job, text, "para").color, theme::palette().faint);
    }

    // spec: LINK-009
    #[test]
    fn link_009_typing_hash_caret_lists_the_block_ids_of_that_note() {
        let (mut v, d) = vault_for_tests("block-completion");
        std::fs::write(d.join("Roadmap.md"), "# Roadmap\nFirst point ^p1\n\n- item ^it-2\n").unwrap();
        v.rescan();
        let rel = Path::new("Welcome.md");
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("bc"));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("[[Roadmap#^".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(ed.assist.ac_labels, ["^p1  First point", "^it-2  - item"]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("it".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(ed.assist.ac_labels.len(), 1, "filtered by what is typed after #^");
    }

    // spec: LINK-009
    #[test]
    fn link_009_picking_a_block_without_an_id_writes_one_in_the_note_being_edited_and_completes_the_link() {
        let (v, _d) = vault_for_tests("block-new-own");
        let rel = Path::new("Welcome.md");
        let enter = Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        let mut text = String::from("A claim to cite.\n\nSee ");
        let end = text.chars().count();
        let mut ed = NoteEditor::new(egui::Id::unique("bn"));
        ed.request_focus = true;
        ed.pending_cursor = Some(end);
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("[[#^".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(ed.assist.ac_labels.len(), 1, "{:?}", ed.assist.ac_labels);
        assert!(ed.assist.ac_labels[0].starts_with("＋ ^") && ed.assist.ac_labels[0].ends_with("A claim to cite."), "{:?}", ed.assist.ac_labels);
        h.frame(&mut ed, &mut text, &v, rel, vec![enter]);
        let id = crate::markdown::blocks::find(&text).remove(0).id;
        assert_eq!(text, format!("A claim to cite. ^{id}\n\nSee [[#^{id}]]"));
    }

    // spec: LINK-009
    #[test]
    fn link_009_picking_a_block_without_an_id_of_another_note_asks_the_app_to_write_it() {
        let (mut v, d) = vault_for_tests("block-new-other");
        std::fs::write(d.join("Roadmap.md"), "# Roadmap\nFirst point\n").unwrap();
        v.rescan();
        let rel = Path::new("Welcome.md");
        let enter = Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        let mut text = String::new();
        let mut ed = NoteEditor::new(egui::Id::unique("bo"));
        ed.request_focus = true;
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::Text("[[Roadmap#^".into())]);
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        let (_, act) = h.frame(&mut ed, &mut text, &v, rel, vec![enter]);
        let Some(EditorAction::AddBlockId { note, line, text: block, id }) = act else { panic!("no action") };
        assert_eq!((note.as_str(), line, block.as_str()), ("Roadmap", 1, "First point"));
        assert_eq!(text, format!("[[Roadmap#^{id}]]"));
        assert_eq!(std::fs::read_to_string(d.join("Roadmap.md")).unwrap(), "# Roadmap\nFirst point\n", "the editor writes no other note");
    }

    // spec: LINK-014, CFG-042
    #[test]
    fn headings_show_their_numbers_before_the_text_and_the_buffer_stays_as_it_is() {
        let (v, _d) = vault_for_tests("numbers");
        let rel = Path::new("Start here.md");
        let original = "# Title\n## Plan\n### Step\n## Next\n";
        for preview in [false, true] {
            let mut text = original.to_string();
            let mut ed = NoteEditor::new(egui::Id::unique("numbers"));
            let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
            ed.numbered_headings = true;
            ed.live_preview = preview;
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
            assert_eq!(text, original, "the numbers are drawn, never written");
            for n in ["1", "1.1", "1.1.1", "1.2"] {
                assert!(h.texts.iter().any(|t| t == n), "number {n} is painted (preview {preview}): {:?}", h.texts);
            }
            assert!(!h.texts.iter().any(|t| t == "0" || t == "2"), "# is numbered like the others: {:?}", h.texts);
            // the number sits left of its heading's text, on its row
            let (galley, pos) = ed.last_layout().unwrap();
            let step = galley.pos_from_cursor(CCursor::new(original.find("Step").unwrap()));
            let number = h.rects.iter().find(|(t, _)| t == "1.1.1").unwrap().1;
            assert!(number.max.x <= pos.x + step.min.x && number.max.x > pos.x + step.min.x - 20.0, "{number:?} before {step:?}");
            assert!(number.center().y > pos.y + step.min.y && number.center().y < pos.y + step.max.y, "{number:?} on the row {step:?}");
            // setting off: no numbers; the front matter overrides it both ways
            ed.numbered_headings = false;
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
            assert!(!h.texts.iter().any(|t| t == "1.1"), "no numbers when off: {:?}", h.texts);
            let mut text = "---\nnumbered-headings: true\n---\n## A\n".to_string();
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
            assert!(h.texts.iter().any(|t| t == "1"), "front matter turns them on: {:?}", h.texts);
            ed.numbered_headings = true;
            let mut text = "---\nnumbered-headings: no\n---\n## A\n".to_string();
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
            h.frame(&mut ed, &mut text, &v, rel, vec![]);
            assert!(!h.texts.iter().any(|t| t == "1"), "front matter turns them off: {:?}", h.texts);
        }
    }

    // spec: LINK-014, EDIT-195
    #[test]
    fn room_for_a_number_is_made_in_the_section_where_the_title_starts_and_adds_no_text() {
        let ctx = egui::Context::default();
        let fonts = EditorFonts::uniform(15.0);
        let text = "# T\n## **Bold** one\n\n##\n### Sub\n";
        let mut job = highlight_preview(text, &[], &fonts, &[], Some(0..0));
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            let marks = make_room_for_numbers(ui, &mut job, &fonts, true, Some(&(0..0)), None, (&mut Default::default(), 0));
            let numbers: Vec<&str> = marks.iter().map(|m| m.number.as_str()).collect();
            assert_eq!(numbers, vec!["1", "1.1", "1.1.1"], "an empty heading gets no number");
            assert!(make_room_for_numbers(ui, &mut job.clone(), &fonts, false, None, None, (&mut Default::default(), 0)).is_empty());
        });
        out.textures_delta.clear();
        assert_eq!(job.text, text);
        let room: Vec<usize> = job.sections.iter().filter(|s| s.leading_space > 0.0).map(|s| s.byte_range.start.0).collect();
        assert_eq!(room, vec![text.find("T").unwrap(), text.find("**Bold").unwrap(), text.find("Sub").unwrap()]);
        assert!(job.sections.windows(2).all(|w| w[0].byte_range.end == w[1].byte_range.start), "the sections still tile the text");
    }

    // spec: BOOK-025, EDIT-195
    #[test]
    fn book_025_the_editor_draws_the_numbers_of_the_book_instead_of_those_of_the_note() {
        let ctx = egui::Context::default();
        let fonts = EditorFonts::uniform(15.0);
        let text = "# Two\n\n## Setup\n";
        let book: HashMap<usize, String> = [(0, "2.1".to_string()), (2, "2.1.1".to_string())].into();
        let mut job = highlight_preview(text, &[], &fonts, &[], Some(0..0));
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            let numbers = |marks: Vec<NumberMark>| marks.into_iter().map(|m| m.number).collect::<Vec<_>>();
            assert_eq!(numbers(make_room_for_numbers(ui, &mut job.clone(), &fonts, true, Some(&(0..0)), Some(&book), (&mut Default::default(), 0))), ["2.1", "2.1.1"]);
            assert_eq!(numbers(make_room_for_numbers(ui, &mut job.clone(), &fonts, true, Some(&(0..0)), None, (&mut Default::default(), 0))), ["1", "1.1"], "a note outside a book counts from 1");
            assert!(make_room_for_numbers(ui, &mut job, &fonts, false, None, Some(&book), (&mut Default::default(), 0)).is_empty(), "off: none");
        });
        out.textures_delta.clear();
    }

    // spec: LINK-013
    #[test]
    fn the_outline_shows_heading_text_formatted_without_markup() {
        let plain = |t: &str, links: &[(LinkSpan, bool)]| outline_job(t, links, 14.0);
        let job = plain("<mark style=\"background: #FFFF00;\">Audio</mark>", &[]);
        assert_eq!(job.text, "Audio");
        assert_eq!(job.sections[0].format.background, Color32::from_rgb(255, 255, 0));
        assert_eq!(plain("**B** and *i* ~~s~~ `c` ==h==", &[]).text, "B and i s c h");
        let job = plain("**B** x", &[]);
        assert!(crate::fonts::is_shale_bold(&job.sections[0].format.font_id.family), "bold is the bold face");
        let job = plain("~~s~~", &[]);
        assert_eq!(job.sections[0].format.strikethrough.width, 1.0);
        let job = plain("`c`", &[]);
        assert_eq!(job.sections[0].format.font_id.family, FontFamily::Monospace);
        for t in ["See [[Note|Alias]] now", "See [Alias](Note.md) now"] {
            let links: Vec<(LinkSpan, bool)> = markdown::find_links(t).into_iter().map(|l| (l, true)).collect();
            let job = plain(t, &links);
            assert_eq!(job.text, "See Alias now", "{t}");
            let at = job.text.find("Alias").unwrap();
            let f = &job.sections.iter().find(|s| s.byte_range.start.0 <= at && at < s.byte_range.end.0).unwrap().format;
            assert_eq!(f.color, theme::palette().link);
        }
    }

    fn is_hidden(f: &TextFormat) -> bool {
        f.color == Color32::TRANSPARENT && f.font_id.size <= 1.0
    }

    // spec: EDIT-051
    #[test]
    fn underline_sub_and_sup_are_drawn_and_their_tags_are_hidden_in_the_preview() {
        let text = "a <u>b</u> H<sub>2</sub>O x<sup>2</sup> <U>c<SUP>d</SUP></U>\n";
        let fonts = EditorFonts::uniform(15.0);
        let job = highlight_preview(text, &[], &fonts, &[], Some(0..0));
        let f = |n: &str| format_of(&job, text, n).clone();
        assert_eq!(f("b").underline.width, 1.0);
        assert_eq!(f("a ").underline, Stroke::NONE);
        let (sub, sup) = (f("2</sub>"), f("2</sup>"));
        assert_eq!((sub.font_id.size, sub.valign, sub.line_height), (15.0 * SCRIPT_SCALE, egui::Align::BOTTOM, None));
        assert_eq!((sup.font_id.size, sup.valign, sup.line_height), (15.0 * SCRIPT_SCALE, egui::Align::TOP, None));
        assert_eq!(f("O").font_id.size, 15.0, "the text around stays as it was");
        // nested: underlined and raised
        let d = f("d");
        assert_eq!((d.underline.width, d.valign), (1.0, egui::Align::TOP));
        for tag in ["<u>", "</u>", "<sub>", "</sub>", "<sup>", "</sup>", "<U>", "</U>", "<SUP>", "</SUP>"] {
            assert!(is_hidden(format_of(&job, text, tag)), "{tag} is hidden");
        }
        // on a raw line the tags show, dimmed, and the text is still formatted
        let raw = highlight_preview(text, &[], &fonts, &[], Some(0..1));
        assert!(!is_hidden(format_of(&raw, text, "<u>")));
        assert_eq!(format_of(&raw, text, "<u>").color, theme::palette().faint);
        assert_eq!(format_of(&raw, text, "b").underline.width, 1.0);
        assert_eq!(format_of(&raw, text, "2</sup>").valign, egui::Align::TOP);
        // in code they are plain
        let code = "`<u>x</u>` <u>y";
        let job = highlight_preview(code, &[], &fonts, &[], Some(0..0));
        assert_eq!(format_of(&job, code, "x").underline, Stroke::NONE);
        assert_eq!(format_of(&job, code, "y").underline, Stroke::NONE);
    }

    // spec: EDIT-050
    #[test]
    fn footnote_marks_are_raised_in_the_preview_and_show_their_text_on_the_raw_line() {
        let text = "A[^1] b[^2] c\n\n[^1]: Body\n    more\nplain\n";
        let fonts = EditorFonts::uniform(15.0);
        let defined = markdown::find_footnotes(text).defined();
        assert_eq!(defined.len(), 1, "only [^1] has a definition");
        let job = highlight_preview(text, &[], &fonts, &[], Some(0..0));
        let at = |n: &str| text.find(n).unwrap();
        let fmt = |n: &str| format_of(&job, text, n).clone();
        // the reference: `[^` and `]` hidden, the label raised and smaller in the link colour
        assert!(is_hidden(format_of(&job, text, "[^1]")) && is_hidden(&job.sections.iter().find(|s| s.byte_range.start.0 <= at("]") && at("]") < s.byte_range.end.0).unwrap().format));
        let label = format_of(&job, text, "1] b");
        assert_eq!((label.valign, label.font_id.size, label.color, label.line_height), (egui::Align::TOP, 15.0 * SCRIPT_SCALE, theme::palette().link, None));
        // a reference without a definition is shown as written
        let two = fmt("[^2]");
        assert!(!is_hidden(&two) && two.valign != egui::Align::TOP && two.color == theme::palette().text);
        // the definition: its label raised, its text and its continuation lines a little smaller
        let def = format_of(&job, text, "1]: Body");
        assert_eq!((def.valign, def.color), (egui::Align::TOP, theme::palette().link));
        assert_eq!(fmt("Body").font_id.size, 15.0 * FOOTNOTE_TEXT);
        assert_eq!(fmt("    more").font_id.size, 15.0 * FOOTNOTE_TEXT);
        assert_eq!(fmt("plain").font_id.size, 15.0);
        assert!(is_hidden(format_of(&job, text, "]: Body")), "the markup of the definition is hidden");
        // with the cursor in the reference the text shows (EDIT-016): the brackets are dim and the label is not raised
        let raw = highlight_preview(text, &[], &fonts, &[], Some(0..1));
        assert!(!is_hidden(format_of(&raw, text, "[^1]")));
        assert_eq!(format_of(&raw, text, "[^1]").color, theme::palette().faint);
        let label = format_of(&raw, text, "1] b");
        assert_eq!((label.valign, label.font_id.size, label.color), (egui::Align::BOTTOM, 15.0, theme::palette().link));
        // nothing happens in code
        let code = "`a[^1]` x\n[^1]: d\n";
        let job = highlight_preview(code, &[], &fonts, &[], Some(0..0));
        let in_code = format_of(&job, code, "[^1]");
        assert!(!is_hidden(in_code) && in_code.valign == egui::Align::BOTTOM, "a reference in code is plain");
    }

    // spec: EDIT-173
    #[test]
    fn edit_173_kbd_is_code_in_the_preview_and_its_tags_are_hidden() {
        let text = "press <kbd>Ctrl</kbd> now\n";
        let job = highlight_preview(text, &[], &EditorFonts::uniform(15.0), &[], Some(0..0));
        assert!(is_hidden(format_of(&job, text, "<kbd>")) && is_hidden(format_of(&job, text, "</kbd>")));
        assert_eq!(format_of(&job, text, "Ctrl").font_id.family, FontFamily::Monospace);
        assert_ne!(format_of(&job, text, "now").font_id.family, FontFamily::Monospace);
    }

    // spec: EDIT-188
    #[test]
    fn edit_188_the_tags_of_a_details_block_are_hidden_and_its_title_is_bold() {
        let text = "<details open>\n<summary>The title</summary>\n\nbody text\n</details>\n";
        let fonts = EditorFonts::uniform(15.0);
        let at = text.find("body text").unwrap();
        let job = highlight_preview(text, &[], &fonts, &[], Some(at..at));
        for tag in ["<details open>", "<summary>", "</summary>", "</details>"] {
            assert!(is_hidden(format_of(&job, text, tag)), "{tag}");
        }
        assert!(crate::fonts::is_shale_bold(&format_of(&job, text, "The title").font_id.family), "the title is bold");
        assert!(format_of(&job, text, "body text").extra_letter_spacing == 0.0 && !is_hidden(format_of(&job, text, "body text")));
    }

    // spec: EDIT-171
    #[test]
    fn edit_171_an_escaped_marker_is_text_and_its_backslash_is_markup() {
        let text = "\\*plain\\* and *it* and \\\\*also*\n";
        let fonts = EditorFonts::uniform(15.0);
        let job = highlight_preview(text, &[], &fonts, &[], Some(0..0));
        // the backslash before `*` is hidden, the star after it is shown
        assert!(is_hidden(format_of(&job, text, "\\*plain")));
        assert!(!is_hidden(format_of(&job, text, "*plain")));
        // an unescaped pair has its stars hidden
        assert!(is_hidden(format_of(&job, text, "*it")));
        // an escaped backslash does not escape the star after it: that pair is markup again
        assert!(is_hidden(format_of(&job, text, "*also")));
    }

    // spec: EDIT-167
    #[test]
    fn edit_167_an_inline_footnote_is_markup_around_a_footnote_mark_in_the_preview() {
        let text = "A^[see [[x]]] b `^[code]` c[^9]^[in [^1] it]\n\n[^1]: d\n    more ^[plain]\n";
        let fonts = EditorFonts::uniform(15.0);
        let job = highlight_preview(text, &[], &fonts, &[], Some(0..0));
        // `^[` and the closing `]` are hidden, the text is a mark: raised, smaller, in the link colour
        assert!(is_hidden(format_of(&job, text, "^[see")) && is_hidden(format_of(&job, text, "] b")));
        let mark = format_of(&job, text, "see");
        assert_eq!((mark.valign, mark.font_id.size, mark.color), (egui::Align::TOP, 15.0 * SCRIPT_SCALE, theme::palette().link));
        // in code it is plain; in a definition and its continuation it is text; a reference inside it is no mark
        let code = format_of(&job, text, "^[code]");
        assert!(!is_hidden(code) && code.valign != egui::Align::TOP);
        assert!(!is_hidden(format_of(&job, text, "^[plain]")));
        assert!(!is_hidden(format_of(&job, text, "[^1] it")), "a reference inside an inline footnote is part of its text");
        // with the cursor in the line the raw text shows (EDIT-016)
        let raw = highlight_preview(text, &[], &fonts, &[], Some(0..1));
        assert!(!is_hidden(format_of(&raw, text, "^[see")));
    }

    // spec: EDIT-050, EDIT-051, LINK-013
    #[test]
    fn the_outline_shows_footnote_marks_and_script_without_their_markup() {
        let _defined = markdown::DefinedFootnotes::set(["1".to_string()].into());
        let job = outline_job("H<sub>2</sub>O<u>x</u>[^1][^2]", &[], 14.0);
        assert_eq!(job.text, "H2Ox1[^2]", "the tags and the brackets of a defined footnote are left out, an undefined one stays");
        let sec = |n: &str| job.sections.iter().find(|s| job.text[s.byte_range.start.0..s.byte_range.end.0].contains(n)).unwrap().format.clone();
        assert_eq!((sec("2").font_id.size, sec("2").valign), (14.0 * SCRIPT_SCALE, egui::Align::BOTTOM));
        assert_eq!(sec("x").underline.width, 1.0);
        let mark = job.sections.iter().find(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0] == "1").unwrap();
        assert_eq!((mark.format.valign, mark.format.color), (egui::Align::TOP, theme::palette().link));
    }

    // spec: EDIT-032
    #[test]
    fn fenced_code_is_coloured_by_the_language_of_its_fence_and_stays_plain_without_one() {
        let js = "```js\nconsole.log(\"foooo\")\n```";
        let job = highlight(js, &[], 15.0);
        let string = format_of(&job, js, "\"foooo\"");
        assert_eq!(string.color, theme::palette().syntax(syntax::Kind::String));
        assert_eq!((string.background, string.font_id.family.clone()), (theme::palette().code_bg, FontFamily::Monospace), "still a code block");
        assert_ne!(format_of(&job, js, "console").color, string.color, "more than one colour in the block");
        for plain in ["```\nlet a = \"x\"\n```", "```klingon\nlet a = \"x\"\n```"] {
            let job = highlight(plain, &[], 15.0);
            assert_eq!(format_of(&job, plain, "\"x\"").color, theme::palette().code, "{plain}");
        }
        // the markdown preview draws code blocks as they are
        let job = highlight_preview(js, &[], &crate::fonts::EditorFonts::uniform(15.0), &[], Some(5..5));
        assert_eq!(format_of(&job, js, "\"foooo\"").color, theme::palette().syntax(syntax::Kind::String));
    }

    // spec: EDIT-032
    #[test]
    fn inline_code_colours_its_strings_numbers_and_calls_and_keeps_the_backticks_dim_code() {
        let text = "call `console.log(\"fooo\", 7)` now and `plain` too";
        let job = highlight(text, &[], 15.0);
        assert_eq!(format_of(&job, text, "\"fooo\"").color, theme::palette().syntax(syntax::Kind::String));
        assert_eq!(format_of(&job, text, "7)").color, theme::palette().syntax(syntax::Kind::Number));
        assert_eq!(format_of(&job, text, "log").color, theme::palette().syntax(syntax::Kind::Function));
        assert_eq!(format_of(&job, text, "plain").color, theme::palette().code);
        assert_eq!(format_of(&job, text, "\"fooo\"").background, theme::palette().code_bg);
    }

    // spec: EDIT-110, PDF-028
    #[test]
    fn the_lines_of_an_alignment_wrapper_are_dimmed_markup_and_the_heading_inside_is_still_a_heading() {
        let text = "<div align=\"center\">\n\n## Middle\n\ntext\n\n</div>\n\n<div align=\"right\">\nlost\n";
        let job = highlight(text, &[], 15.0);
        assert_eq!(format_of(&job, text, "<div align=\"center\">").color, theme::palette().faint);
        assert_eq!(format_of(&job, text, "</div>").color, theme::palette().faint);
        assert_ne!(format_of(&job, text, "text").color, theme::palette().faint, "what is inside is text");
        assert!(format_of(&job, text, "Middle").font_id.size > 15.0, "a heading in a wrapper has its size");
        assert_ne!(format_of(&job, text, "<div align=\"right\">").color, theme::palette().faint, "an opening line without a closing one is text");
        assert_eq!(crate::markdown::find_headings(text).iter().map(|h| h.2.as_str()).collect::<Vec<_>>(), ["Middle"], "the outline lists it");
    }

    // spec: EDIT-029
    #[test]
    fn marks_and_spans_colour_the_text_between_their_dimmed_tags() {
        let text = "a <mark style=\"background: #FFFF00;\">hi <span style=\"color: #FF0000;\">there</span></mark> b";
        let job = highlight(text, &[], 15.0);
        let yellow = Color32::from_rgb(255, 255, 0);
        let hi = format_of(&job, text, "hi");
        assert_eq!((hi.background, hi.color), (yellow, Color32::BLACK), "the highlight, with dark text on a bright background");
        let there = format_of(&job, text, "there");
        assert_eq!((there.background, there.color), (yellow, Color32::from_rgb(255, 0, 0)), "a span inside a mark: both, the font colour wins");
        for tag in ["<mark", "</span>", "</mark>", "<span"] {
            assert_eq!(format_of(&job, text, tag).color, theme::palette().faint, "{tag} is dimmed markup");
        }
        assert_eq!(format_of(&job, text, "<mark").background, Color32::TRANSPARENT, "the tag is not highlighted itself");
        let a = format_of(&job, text, "a ");
        assert_eq!(a.background, Color32::TRANSPARENT, "text outside has no colour");
        // the colour in the tag is no #tag
        assert!(job.sections.iter().all(|s| s.format.background != theme::palette().tag_bg), "#FFFF00 is not a tag");
        // a dark highlight gets light text; a font colour with an alpha channel keeps it
        let text = "<mark style=\"background: #000080;\">Q</mark> <span style='color:#00FF0080'>G</span>";
        let job = highlight(text, &[], 15.0);
        assert_eq!(format_of(&job, text, "Q").color, Color32::WHITE);
        assert_eq!(format_of(&job, text, "G").color, Color32::from_rgba_unmultiplied(0, 255, 0, 128));
    }

    // spec: EDIT-029
    #[test]
    fn colours_nest_with_bold_and_italic_and_garbled_tags_are_plain_text() {
        let text = "<mark style=\"background: #39FF14;\">**bold** and *it*</mark>";
        let job = highlight(text, &[], 15.0);
        let bold = format_of(&job, text, "bold");
        assert_eq!(bold.background, Color32::from_rgb(0x39, 0xff, 0x14));
        assert!(crate::fonts::is_shale_bold(&bold.font_id.family), "still bold inside the mark");
        assert!(format_of(&job, text, "it").italics);
        for text in ["<mark style=\"background: #FFFF00;\">never closed", "</mark> alone", "<span style=\"color: red\">x</span>", "<mark style=\"background: #FFFF0\">y</mark>", "`<mark style=\"background: #FFFF00;\">`x</mark>"] {
            let job = highlight(text, &[], 15.0);
            assert!(job.sections.iter().all(|s| s.format.background != Color32::from_rgb(255, 255, 0) && s.format.color != Color32::from_rgb(255, 0, 0)), "{text} is drawn as text");
            assert_eq!(job.text, text, "and nothing is lost");
        }
    }

    // spec: EDIT-479
    #[test]
    fn edit_479_shales_marker_is_a_tint_under_readable_text_with_a_small_date() {
        let text = "- <mark style=\"background: #c6efce;\">[[Anna]] (added 2026-12-21)</mark>";
        let job = highlight(text, &[], 15.0);
        let (name, stamp) = (format_of(&job, text, "Anna").clone(), format_of(&job, text, "added").clone());
        assert_ne!(name.background, Color32::from_rgb(0xc6, 0xef, 0xce), "the file's colour is not drawn as it is");
        assert!(crate::themes::contrast(name.color, name.background) >= 4.5);
        assert!(stamp.font_id.size < name.font_id.size);
    }

    // spec: EDIT-029, EDIT-016
    #[test]
    fn the_preview_hides_the_colour_tags_away_from_the_cursor_and_shows_them_raw_at_it() {
        let text = "a <mark style=\"background: #FFFF00;\">hi</mark> <span style=\"color: #F00\">x</span>\nraw";
        let m = hidden_map(text, Some(1..2));
        let first = m.split('\n').next().unwrap();
        let hidden: usize = ["<mark style=\"background: #FFFF00;\">", "</mark>", "<span style=\"color: #F00\">", "</span>"].iter().map(|t| t.len()).sum();
        assert_eq!(first.matches('_').count(), hidden, "all four tags are hidden and nothing else: {first}");
        // the line of the cursor is raw
        assert!(!hidden_map(text, Some(0..1)).contains('_'));
        // hidden or not, the colour stays on the text
        let links = vec![];
        let job = highlight_preview(text, &links, &EditorFonts::uniform(15.0), &[], Some(1..2));
        assert_eq!(format_of(&job, text, "hi").background, Color32::from_rgb(255, 255, 0));
    }

    // spec: CFG-039
    #[test]
    fn cfg_039_bold_and_italic_use_the_font_s_own_faces_in_the_raw_and_rendered_editor() {
        use crate::fonts::{AreaFont, Faces};
        let fam = |n: &str| FontFamily::Name(n.into());
        let font = |faces| AreaFont { family: fam("system:X"), size: 15.0, faces };
        let text = "**bold** *it* **b *both* b** `**code**`\n> quoted";
        let all = Faces { bold: true, italic: true, bold_italic: true };
        for fonts in [EditorFonts { raw: font(all), rendered: font(Faces::default()) }, EditorFonts { raw: font(Faces::default()), rendered: font(all) }] {
            for preview in [false, true] {
                // the raw editor, or the preview with every line drawn rendered (no line raw)
                let job = highlight_preview(text, &[], &fonts, &[], preview.then_some(99..99));
                let real = if preview { fonts.rendered.faces == all } else { fonts.raw.faces == all };
                let f = |n: &str| format_of(&job, text, n).clone();
                if real {
                    assert_eq!((f("bold").font_id.family, f("bold").extra_letter_spacing), (fam("system:X:bold"), 0.0));
                    assert_eq!((f("it").font_id.family, f("it").italics), (fam("system:X:italic"), false));
                    assert_eq!((f("both").font_id.family, f("both").italics, f("both").extra_letter_spacing), (fam("system:X:bold-italic"), false, 0.0));
                    assert_eq!((f("quoted").font_id.family, f("quoted").italics), (fam("system:X:italic"), false), "a quote is italic too");
                } else {
                    assert_eq!(f("bold").font_id.family, fam("system:X"));
                    assert!(f("bold").extra_letter_spacing > 0.0 && f("it").italics && f("quoted").italics, "imitated without the faces");
                }
                assert_eq!(f("bold").color, theme::palette().text_strong, "bold keeps its stronger colour");
                assert_eq!(f("code").font_id.family, FontFamily::Monospace, "code stays monospace");
            }
        }
    }

    // spec: CFG-037
    #[test]
    fn cfg_037_raw_and_rendered_lines_of_the_preview_are_laid_out_at_their_own_sizes() {
        let (v, _d) = vault_for_tests("fonts-two");
        let rel = Path::new("Start here.md");
        let fonts = EditorFonts { raw: crate::fonts::AreaFont::shale(12.0), rendered: crate::fonts::AreaFont::shale(24.0) };
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut text = String::from("rendered line\nraw line\nrendered again");
        let mut ed = NoteEditor::new(egui::Id::unique("t-fonts-two"));
        ed.live_preview = true;
        ed.pending_cursor = Some(15); // in the second line
        let rows = |ed: &mut NoteEditor, text: &mut String| -> Vec<f32> {
            let mut t = 0.0;
            let mut heights = vec![];
            for _ in 0..4 {
                t += 0.05;
                let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))), time: Some(t), ..Default::default() };
                let mut out = ctx.run_ui(raw, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        ed.show(ui, text, &v, Note { rel, undo: &mut crate::undo::Histories::default() }, &fonts, false);
                    });
                });
                out.textures_delta.clear();
                heights = ed.last_layout().as_ref().unwrap().0.rows.iter().map(|r| r.height()).collect();
            }
            heights
        };
        let h = rows(&mut ed, &mut text);
        assert_eq!(h.len(), 3, "{h:?}");
        assert!(h[0] > 30.0 && h[2] > 30.0, "the rendered lines are drawn at 24 points: {h:?}");
        assert!(h[1] < 22.0, "the raw line is drawn at 12 points: {h:?}");
        // without the preview every line is raw
        ed.live_preview = false;
        let h = rows(&mut ed, &mut text);
        assert!(h.iter().all(|x| *x < 22.0), "{h:?}");
    }

    /// A vault of the sample notes, a library `Media` next to it with `a.png` (or not), for the outside embeds.
    fn vault_with_library(tag: &str, picture: bool) -> (Vault, test_dir::TestDir, test_dir::TestDir) {
        let (mut v, d) = vault_for_tests(tag);
        let lib = test_dir::TestDir::new(&format!("ed-{tag}-library"));
        if picture {
            image::RgbaImage::from_pixel(200, 120, image::Rgba([200, 30, 30, 255])).save(lib.join("a.png")).unwrap();
        }
        v.set_libraries(&[crate::media::outside::Library { name: "Media".into(), path: lib.to_path_buf() }]);
        (v, d, lib)
    }

    // spec: MEDIA-021, EDIT-112, MEDIA-023
    #[test]
    fn the_caption_of_an_outside_picture_that_is_there_offers_to_copy_it_and_a_click_leaves_the_cursor_alone() {
        let (v, _d, _lib) = vault_with_library("copy-button", true);
        let rel = Path::new("Start here.md");
        let mut text = String::from("intro\n![[@Media/a.png|300]]\nafter\n![[a.png]]\n![[@Media/gone.png]]");
        let before = text.clone();
        let mut ed = NoteEditor::new(egui::Id::unique("copy-button"));
        ed.inline_images = true;
        ed.pending_cursor = Some(text.find("after").unwrap() + 2);
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        h.settle(&mut ed, &mut text, &v, rel);
        let labels = h.rects.iter().filter(|(t, _)| t == crate::media::outside::COPY_LABEL).count();
        assert_eq!(labels, 1, "the picture that is there has the action; the one that is not and the one of the vault have none: {:?}", h.rects.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>());
        let (_, button) = h.rects.iter().find(|(t, _)| t == crate::media::outside::COPY_LABEL).unwrap();
        let caption = h.rects.iter().find(|(t, _)| t.starts_with("@Media/a.png")).map(|(_, r)| *r).expect("the caption");
        assert!(button.left() > caption.right() - 1.0 && (button.center().y - caption.center().y).abs() < 2.0, "right of the caption on its line");
        let cursor = cursor_of(&h, &ed);
        let at = button.center();
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(at)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![press(at, true)]);
        let (changed, action) = h.frame(&mut ed, &mut text, &v, rel, vec![press(at, false)]);
        assert!(matches!(action, Some(EditorAction::CopyOutside(ref t)) if t == "@Media/a.png"), "{}", action.is_some());
        assert!(!changed && text == before, "the editor only asks: the copy and the link change come with the window");
        h.frame(&mut ed, &mut text, &v, rel, vec![]);
        assert_eq!(cursor_of(&h, &ed), cursor, "the click on the button did not move the cursor");
        // a click on the caption's words still opens the file
        let words = h.rects.iter().find(|(t, _)| t.starts_with("@Media/a.png")).map(|(_, r)| r.center()).unwrap();
        h.frame(&mut ed, &mut text, &v, rel, vec![Event::PointerMoved(words)]);
        h.frame(&mut ed, &mut text, &v, rel, vec![press(words, true)]);
        let (_, action) = h.frame(&mut ed, &mut text, &v, rel, vec![press(words, false)]);
        assert!(matches!(action, Some(EditorAction::OpenLink { ref target, .. }) if target == "@Media/a.png"));
    }

    // spec: MEDIA-021
    #[test]
    fn a_copy_that_arrived_points_the_links_at_it_and_the_cursor_moves_with_the_text() {
        let (v, _d, _lib) = vault_with_library("relink", true);
        let rel = Path::new("Start here.md");
        let original = "intro\n![[@Media/a.png|300]]\nafter\n[[@Media/a.png]]\n![[z_media/b.png]]";
        let done = vec![("@Media/a.png".to_string(), PathBuf::from("z_media/2026/11/261122_a.png"))];
        // (cursor before, selection end, where each is after): before the first link, between the links, behind both
        for (from, to) in [(2usize, 2usize), (original.find("after").unwrap() + 2, original.find("after").unwrap() + 2), (original.len(), original.len() - 4)] {
            let mut text = original.to_string();
            let mut ed = NoteEditor::new(egui::Id::unique("relink"));
            ed.pending_cursor = Some(from);
            let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
            h.settle(&mut ed, &mut text, &v, rel);
            let mut st = egui::text_edit::TextEditState::load(&h.ctx, ed.id).unwrap_or_default();
            st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(from), CCursor::new(to))));
            st.store(&h.ctx, ed.id);
            ed.pending_cursor = None;
            ed.pending_relink = Some((rel.to_path_buf(), done.clone()));
            let (changed, _) = h.frame(&mut ed, &mut text, &v, rel, vec![]);
            assert!(changed);
            assert_eq!(text, "intro\n![[z_media/2026/11/261122_a.png|300]]\nafter\n[[z_media/2026/11/261122_a.png]]\n![[z_media/b.png]]");
            assert!(ed.pending_relink.is_none());
            let (a, b) = cursor_of(&h, &ed);
            // each end still stands in the same place of the text: the characters around it are the same
            for (new, old) in [(a, from), (b, to)] {
                let (n, o): (String, String) = (text.chars().skip(new).take(3).collect(), original.chars().skip(old).take(3).collect());
                assert_eq!(n, o, "the end that was at {old} is at {new}");
            }
        }
        // a copy for another note, or one without a matching link, changes nothing
        let mut text = original.to_string();
        let mut ed = NoteEditor::new(egui::Id::unique("relink2"));
        let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        ed.pending_relink = Some((PathBuf::from("Other.md"), done.clone()));
        assert!(!h.frame(&mut ed, &mut text, &v, rel, vec![]).0 && text == original && ed.pending_relink.is_none());
        ed.pending_relink = Some((rel.to_path_buf(), vec![("@Media/zzz.png".into(), PathBuf::from("z_media/z.png"))]));
        assert!(!h.frame(&mut ed, &mut text, &v, rel, vec![]).0 && text == original);
    }

    /// Knows the addresses of one host: what the decorator of an add-on does for the click and the card of the editor.
    struct KnowsHost;

    impl crate::link_chip::Decorator for KnowsHost {
        fn chip(&self, url: &str) -> Option<crate::link_chip::Chip> {
            url.contains("editorchip.example").then(|| crate::link_chip::Chip { icon: "●", bare: "known".into(), tone: crate::link_chip::Tone::Good })
        }

        fn card(&self, url: &str) -> Vec<String> {
            if url.contains("editorchip.example") {
                vec!["Known item".to_string()]
            } else {
                Vec::new()
            }
        }
    }

    // spec: EXT-316, FRG-206
    #[test]
    fn frg_206_a_click_on_an_address_an_add_on_knows_opens_it_there_and_shift_or_the_middle_button_or_an_unknown_address_opens_the_browser() {
        crate::link_chip::this_is_the_window();
        crate::link_chip::register("editor-chip-test", std::sync::Arc::new(KnowsHost));
        let web = |url: &str| crate::lists::WebLink { range: 0..url.len(), label_range: 0..url.len(), label: url.into(), url: url.into() };
        let (known, other) = (web("https://editorchip.example.test/ada/shale/issues/1"), web("https://elsewhere.example.test/x"));
        assert!(matches!(NoteEditor::follow_action(None, Some(&known), false), Some(EditorAction::OpenChip(u)) if u == known.url));
        assert!(matches!(NoteEditor::follow_action(None, Some(&known), true), Some(EditorAction::OpenUrl(u)) if u == known.url), "shift or the middle button: the browser");
        assert!(matches!(NoteEditor::follow_action(None, Some(&other), false), Some(EditorAction::OpenUrl(u)) if u == other.url), "an address nobody knows is the plain link of today");
        crate::link_chip::unregister("editor-chip-test");
        assert!(matches!(NoteEditor::follow_action(None, Some(&known), false), Some(EditorAction::OpenUrl(_))), "with the add-on off it is the plain link too");
    }
}
