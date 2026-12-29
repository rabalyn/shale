//! Chips in the rendered lines of the editor (FRG-217, #1490): an address that an add-on knows ([`crate::link_chip`]) is drawn as the chip of the reading view, the state's glyph
//! and the words of the index on a background, where the line is not raw (not under the cursor or the selection) and the preview is on.
//!
//! It is the room of EDIT-191, the one a picture inside a line has: the written text stays in the galley, hidden at 0.1 points, and the layout leaves room for the chip before the
//! rest of it ([`super::format::inline_mark`]). So the text of the note is never changed, and caret, selection, copying, find, vim, a click and the hover card work on the written
//! text. A bare address is hidden whole and its room is as wide as the chip; of `[own words](address)` only the `[` gets room, as wide as the glyph of the state, and the words are
//! drawn as they were. The chip is painted over the room after the text box, from the plan of the frame ([`Plan`]) and never from one kept: the colour and the words may change with
//! the index while the room is the same.

use super::line_height_at;
use super::view::{Base, View};
use super::window::Windowed;
use crate::fonts::EditorFonts;
use crate::link_chip::{self, Chip};
use crate::lists::WebLink;
use crate::markdown;
use eframe::egui::{
    self,
    text::{LayoutJob, TextWrapping},
    Color32, FontId, Galley, Pos2, Rect, Ui, Vec2,
};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

/// The room a chip has at each side of its words, in points.
const PAD: f32 = 3.0;

/// One chip of a frame: the bytes of the text box it takes the room of, and what is painted there.
#[derive(Clone)]
pub(super) struct ChipMark {
    /// the whole bare address, or the `[` of a link with words (bytes of the box's text)
    pub range: Range<usize>,
    /// a link with the person's words: only the glyph is painted, before the words
    pub label: bool,
    /// the width of the room in points (what [`super::format::inline_mark`] is made with)
    pub room: f32,
    /// the words in the colour of the state
    pub galley: Arc<Galley>,
}

/// The chips of the text of a frame, found once for it. The text itself is not kept: [`Plan::at`] is given it.
#[derive(Default)]
pub(super) struct Plan {
    marks: Vec<ChipMark>,
}

/// What planning the chips of a frame reads.
pub(super) struct Cx<'a> {
    pub ui: &'a Ui,
    /// the note
    pub text: &'a str,
    pub base: Base,
    /// the raw lines of the preview (none: the preview is off)
    pub preview: &'a Option<Range<usize>>,
    pub fold: &'a crate::fold_ui::Frame,
    pub fonts: &'a EditorFonts,
    /// the width of the text column
    pub column: f32,
}

/// What of the note is looked at only for an address that is known: the lines of the front matter and the comments.
#[derive(Default)]
struct Hidden {
    front: Option<usize>,
    comments: Option<Vec<Range<usize>>>,
}

impl Hidden {
    /// Whether the address at `at` of the note, in line `line`, is in the front matter or in a comment (no chip there).
    fn holds(&mut self, cx: &Cx, line: usize, at: usize) -> bool {
        let front = *self.front.get_or_insert_with(|| markdown::front_matter_lines(cx.text));
        if line < front {
            return true;
        }
        let end = cx.base.end.min(cx.text.len());
        let comments = self.comments.get_or_insert_with(|| cx.text.get(cx.base.byte..end).map(markdown::comments::find).unwrap_or_default());
        markdown::comments::contains(comments, at - cx.base.byte)
    }
}

/// Whether an address is one of the web (an add-on knows no other).
fn is_http(url: &str) -> bool {
    url.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("http"))
}

/// The chips of the slice of the note the text box shows: those of the addresses an add-on knows that stand in lines the preview draws. None when the preview is off, when no add-on
/// is on or the slice has no `http` (nothing is looked up then, FRG-207). A picture, an iframe, code, a comment, the front matter and a line a fold hides have none; the grids of
/// tables, query blocks and diagrams are left out by the layouter, which sees what covers a line.
pub(super) fn plan(cx: &Cx, win: &mut Windowed) -> Plan {
    let Some(raw) = cx.preview.as_ref() else { return Plan::default() };
    let (text, base) = (cx.text, cx.base);
    let end = base.end.min(text.len());
    if !link_chip::active() || !text.get(base.byte..end).is_some_and(|s| s.contains("http")) {
        return Plan::default();
    }
    let mut marks = Vec::new();
    let mut hidden = Hidden::default();
    let (mut line, mut counted) = (base.line, base.byte);
    for w in win.web_links(text, base.byte..end).iter().filter(|w| w.range.start >= base.byte && w.range.end <= end) {
        // the lines are counted from the link before
        let from = if w.range.start >= counted { counted } else { base.byte };
        let before = if from == base.byte { base.line } else { line };
        line = before + text.as_bytes()[from..w.range.start].iter().filter(|b| **b == b'\n').count();
        counted = w.range.start;
        // a picture `![..](..)` and an iframe are no chips
        if matches!(text.as_bytes()[w.range.start], b'!' | b'<') || !is_http(&w.url) || raw.contains(&line) || cx.fold.view.is_hidden(line) {
            continue;
        }
        let Some(chip) = link_chip::chip(&w.url) else { continue };
        if hidden.holds(cx, line, w.range.start) {
            continue;
        }
        marks.push(make(cx, w, &chip));
    }
    Plan { marks }
}

/// What the chips of the whole note `text` say, as one number: the addresses that are known, in order, with what takes room in the line (the glyph, and the words of a bare
/// address; not the colour). 0 when there is none, and then nothing was looked up without an add-on or without `http` in the note (FRG-207).
pub(super) fn answers(win: &mut Windowed, text: &str) -> u64 {
    if !link_chip::active() || !text.contains("http") {
        return 0;
    }
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    let mut any = false;
    for w in win.web_links(text, 0..text.len()).iter().filter(|w| is_http(&w.url)) {
        let Some(chip) = link_chip::chip(&w.url) else { continue };
        let label = text[w.range.clone()].starts_with('[');
        (&w.url, label, chip.icon, if label { "" } else { chip.bare.as_str() }).hash(&mut hash);
        any = true;
    }
    if any {
        hash.finish()
    } else {
        0
    }
}

/// The chip of the web link `w`: its galley, its room and the bytes of the text box it takes the room of.
fn make(cx: &Cx, w: &WebLink, chip: &Chip) -> ChipMark {
    let label = cx.text[w.range.clone()].starts_with('[');
    // the size of the line as it is drawn: a chip in a heading is in the heading's size
    let size = line_height_at(cx.text, w.range.start, cx.fonts.rendered.size) / 1.5;
    let (words, range, pad) = if label {
        (chip.icon.to_string(), w.range.start..w.range.start + 1, size * 0.3)
    } else {
        // (what a forge said is one line of words whatever it holds)
        let bare: String = chip.bare.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        (format!("{} {bare}", chip.icon), w.range.clone(), 2.0 * PAD)
    };
    let mut job = LayoutJob::simple_singleline(words, FontId::new(size, cx.fonts.rendered.family.clone()), link_chip::colour_of(chip.tone));
    // one piece that does not break: no wider than the column, longer words are cut with "…"
    job.wrap = TextWrapping { max_width: (cx.column - pad).max(16.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let galley = cx.ui.painter().layout_job(job);
    let room = (galley.size().x + pad).ceil();
    ChipMark { range: range.start - cx.base.byte..range.end - cx.base.byte, label, room, galley }
}

impl Plan {
    /// The chips of the text `new` the text box is laid out for, when `old` is the text they were planned for. The same text: the chips as planned (the texts are compared first,
    /// nothing is diffed in a quiet frame). Another one (a key typed in this frame): the chips outside the lines it changed, moved with the text; one inside them is dropped for
    /// this frame.
    pub(super) fn at(&self, old: &str, new: &str) -> Vec<ChipMark> {
        if self.marks.is_empty() || old == new {
            return self.marks.clone();
        }
        let Some(span) = markdown::line_edit::Span::between(old, new) else { return self.marks.clone() };
        self.marks.iter().filter_map(|m| span.shift_range(&m.range).map(|range| ChipMark { range, ..m.clone() })).collect()
    }

    /// A plan of these chips (tests).
    #[cfg(test)]
    pub(super) fn of(marks: Vec<ChipMark>) -> Plan {
        Plan { marks }
    }
}

/// Paints the chips over the room the layout left for them, on the baseline of the text of their row, the ones that are in view.
pub(super) fn paint(ui: &Ui, marks: &[ChipMark], view: &View) {
    if marks.is_empty() {
        return;
    }
    let painter = ui.painter().with_clip_rect(ui.clip_rect());
    let clip = ui.clip_rect();
    let (galley, index, galley_pos) = (view.galley(), view.index(), view.pos());
    let (top, bottom) = (clip.min.y - galley_pos.y, clip.max.y - galley_pos.y);
    let text = view.text();
    // the marks are in the order of the text: the char of each is found going on from the last
    let (mut byte, mut chars) = (0, 0);
    for m in marks {
        let Some(between) = text.get(byte..m.range.start) else { continue };
        chars += between.chars().count();
        byte = m.range.start;
        if index.off_screen(chars, top, bottom) {
            continue;
        }
        let Some((x, baseline)) = crate::math::paint::place_in_row(galley, chars, |height| height * 0.75) else { continue };
        let ascent = m.galley.rows.first().and_then(|r| r.row.glyphs.first()).map_or(m.galley.size().y * 0.8, |g| g.pos.y);
        let y = galley_pos.y + baseline - ascent;
        if m.label {
            painter.galley(Pos2::new(galley_pos.x + x, y), m.galley.clone(), Color32::PLACEHOLDER);
        } else {
            let rect = Rect::from_min_size(Pos2::new(galley_pos.x + x, y - 1.0), Vec2::new(m.room, m.galley.size().y + 2.0));
            painter.rect_filled(rect, egui::CornerRadius::same(3), crate::theme::palette().faint_bg);
            painter.galley(Pos2::new(rect.min.x + PAD, y), m.galley.clone(), Color32::PLACEHOLDER);
        }
    }
}
