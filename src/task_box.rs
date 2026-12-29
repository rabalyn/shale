//! The box of a task and the dot of a list bullet (EDIT-016, NAV-056): the bundled fonts have no ☐ / ☑
//! and `•` is not drawn the same at every size, so both are painted. The editor's Markdown preview and
//! the hits of the search both make room for them in their text (a section with leading space, see
//! [`room`]) and paint them there with [`paint_in_galley`].

use crate::galley_index::GalleyIndex;
use crate::markdown;
use crate::theme;
use eframe::egui::text::{CCursor, LayoutJob};
use eframe::egui::{self, Color32, CornerRadius, Galley, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};
use std::ops::Range;

/// The room before the hidden marker of a task, in em of its text; the box is [`SIDE_EM`] wide in it.
const ROOM_EM: f32 = 1.1;
const SIDE_EM: f32 = 0.8;
/// The radius of a dot, in sides of the square it is painted in.
const DOT_RADIUS: f32 = 0.22;

/// The leading space of the hidden section that stands for a task's box in text of size `em`.
pub fn room(em: f32) -> f32 {
    em * ROOM_EM
}

/// What is painted in a gap: the box of a task (ticked or not) or the dot of a list bullet, filled
/// on the top level and hollow on the next, and so on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Box {
        done: bool,
    },
    /// the box of a line of an attendee list, ticked for a person who is there (EDIT-469)
    Present {
        here: bool,
    },
    Bullet {
        level: usize,
    },
}

/// A box or a dot in a laid-out text: the hidden marker it stands for (bytes of the job's text), the
/// room it has before it and what is painted.
#[derive(Clone, Debug, PartialEq)]
pub struct Gap {
    pub marker: Range<usize>,
    pub room: f32,
    pub kind: Kind,
}

/// Whether a section is the hidden marker of a task or bullet: invisible text of one point with room
/// before it (a cheap pre-filter), and its bytes are what [`marker_range`], the parser of list lines the
/// format hides them by, finds on its line of the text, less the first character, which is a section of
/// its own (the room is before the rest). So hidden text with room that is no list marker (the room of
/// a callout head or of a link, `a [ ] b`, a numbered item's number) is never taken for one (#1127).
fn is_marker(job: &LayoutJob, s: &egui::text::LayoutSection) -> bool {
    if !(s.leading_space > 0.0 && s.format.color == Color32::TRANSPARENT && s.format.font_id.size <= 1.0) {
        return false;
    }
    let (start, end) = (s.byte_range.start.0, s.byte_range.end.0);
    let Some(before) = job.text.get(..start) else { return false };
    let line_start = before.rfind('\n').map_or(0, |n| n + 1);
    let line = job.text[line_start..].split('\n').next().unwrap_or("");
    let cut = quote_marks(line);
    let line_start = line_start + cut;
    let line = &line[cut..];
    marker_range(line).is_some_and(|m| {
        let first = line[m.start..].chars().next().map_or(0, char::len_utf8);
        line_start + m.start + first == start && line_start + m.end == end
    })
}

/// The bytes of the quote marks a line begins with, none for any other line. Only the lines of an attendee list get a box behind them.
fn quote_marks(line: &str) -> usize {
    if line.trim_start().starts_with('>') {
        crate::quote_levels::split_marks(line).1
    } else {
        0
    }
}

/// The boxes and dots of `job`, in the order of its text. A bullet's marker is the space after its
/// hidden `-` (a task's has brackets); its level is its indent as the list code counts it.
pub fn gaps(job: &LayoutJob) -> Vec<Gap> {
    job.sections
        .iter()
        .filter(|s| is_marker(job, s))
        .map(|s| {
            let marker = s.byte_range.start.0..s.byte_range.end.0;
            let kind = if job.text[marker.clone()].trim().is_empty() {
                let line = job.text[..marker.start].rfind('\n').map_or(0, |n| n + 1);
                let width: usize = job.text[line..marker.start.saturating_sub(1)].chars().map(|c| if c == '\t' { crate::lists::INDENT.len() } else { 1 }).sum();
                Kind::Bullet { level: width / crate::lists::INDENT.len() }
            } else {
                let done = job.text[marker.clone()].contains(['x', 'X']);
                let line = job.text[..marker.start].rfind('\n').map_or(0, |n| n + 1);
                if quote_marks(&job.text[line..marker.start]) > 0 {
                    Kind::Present { here: done }
                } else {
                    Kind::Box { done }
                }
            };
            Gap { marker, room: s.leading_space, kind }
        })
        .collect()
}

#[cfg(test)]
thread_local! {
    static PAINTED: std::cell::RefCell<Vec<(Rect, Kind)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The boxes and dots painted since the last call (tests).
#[cfg(test)]
pub fn take_painted() -> Vec<(Rect, Kind)> {
    PAINTED.with(|p| std::mem::take(&mut *p.borrow_mut()))
}

/// Paint one box (a rounded square with the tick of a ticked task) or dot (filled on even levels,
/// a ring on odd ones) in `rect`.
pub fn paint(painter: &Painter, rect: Rect, kind: Kind) {
    #[cfg(test)]
    PAINTED.with(|p| p.borrow_mut().push((rect, kind)));
    let p = theme::palette();
    match kind {
        Kind::Box { done } => check_box(painter, rect, done.then_some(p.accent), p.faint),
        // (on the tint of a callout the box needs an outline that stands out, EDIT-469)
        Kind::Present { here } => check_box(painter, rect, here.then_some(p.good), p.muted),
        Kind::Bullet { level } => {
            let radius = rect.width() * DOT_RADIUS;
            if level % 2 == 0 {
                painter.circle_filled(rect.center(), radius, p.text);
            } else {
                painter.circle_stroke(rect.center(), radius - 0.5, Stroke::new(1.0, p.text));
            }
        }
    }
}

/// A rounded square outlined in `outline`, with a tick of the colour `tick` when it has one.
fn check_box(painter: &Painter, rect: Rect, tick: Option<Color32>, outline: Color32) {
    let p = theme::palette();
    painter.rect(rect, CornerRadius::same(2), p.widget_bg, Stroke::new(1.0, outline), StrokeKind::Inside);
    if let Some(colour) = tick {
        let r = rect.shrink(rect.width() * 0.22);
        let points = [Pos2::new(r.left(), r.center().y), Pos2::new(r.center().x - r.width() * 0.1, r.bottom()), Pos2::new(r.right(), r.top())];
        painter.add(egui::Shape::line(points.to_vec(), Stroke::new(1.6, colour)));
    }
}

/// Where the box of `gap` is in `galley` laid out at `pos`: left in its room, sitting on the baseline
/// of the text of its row. `None` when the marker is not in the galley.
pub fn rect_in_galley(galley: &Galley, index: &GalleyIndex, pos: Pos2, at_char: usize, room: f32) -> Option<Rect> {
    let at = galley.pos_from_cursor(CCursor::new(at_char));
    let row = galley.rows.get(index.row_of_char(at_char)?)?;
    let baseline = row.row.glyphs.iter().filter(|g| g.font_height > 2.0).map(|g| g.pos.y).reduce(f32::max).unwrap_or(row.rect().height() * 0.78);
    let side = room / ROOM_EM * SIDE_EM;
    // (a point in: the layout rounds the room to pixels, and the box must not reach into the text before it)
    let min = Pos2::new(at.min.x - room + 1.0, row.pos.y + baseline - side);
    Some(Rect::from_min_size(pos + min.to_vec2(), Vec2::splat(side)))
}

/// Paint the box or dot of every gap of `galley` (at `pos`) that is on the screen (the clip rect of
/// `painter`) and say where each box is: its rect and the byte of its check (the `x` or space
/// between the brackets).
pub fn paint_in_galley(painter: &Painter, (galley, index): (&Galley, &GalleyIndex), pos: Pos2) -> Vec<(Rect, usize)> {
    let text = &galley.job.text;
    let mut out = Vec::new();
    let clip = painter.clip_rect();
    let (top, bottom) = (clip.min.y - pos.y, clip.max.y - pos.y);
    // the gaps are in the order of the text: the char index of each is found going on from the last (EDIT-105)
    let (mut chars, mut byte) = (0, 0);
    for gap in gaps(&galley.job) {
        chars += text[byte..gap.marker.start].chars().count();
        byte = gap.marker.start;
        if index.off_screen(chars, top, bottom) {
            continue;
        }
        let Some(rect) = rect_in_galley(galley, index, pos, chars, gap.room) else { continue };
        if matches!(gap.kind, Kind::Box { .. } | Kind::Present { .. }) {
            // the marker ends in `x]` / ` ]`
            out.push((rect, gap.marker.end - 2));
        }
        paint(painter, rect, gap.kind);
    }
    out
}

/// The byte of the check of the task whose box has `rect` under the point `p`, if any.
pub fn check_under(boxes: &[(Rect, usize)], p: Pos2) -> Option<usize> {
    boxes.iter().find(|(r, _)| r.expand(2.0).contains(p)).map(|(_, c)| *c)
}

/// The marker of a list line (its bytes) that the preview and the hits hide: a bullet task loses its
/// bullet too, a numbered one keeps its number; a plain bullet is `- ` (a rule, `**bold**` or
/// `*italic*` is not a list item, a numbered item keeps its number).
pub fn marker_range(line: &str) -> Option<Range<usize>> {
    if let Some((check, _, _, indent)) = markdown::parse_task_line(line) {
        let numbered = line[indent..].starts_with(|c: char| c.is_ascii_digit());
        return Some(if numbered { check - 1..check + 2 } else { indent..check + 2 });
    }
    let p = crate::lists::list_prefix(line)?;
    (matches!(p.marker, crate::lists::Marker::Bullet(_)) && line[p.indent + 1..].starts_with(' ')).then_some(p.indent..p.indent + 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EDIT-016
    #[test]
    fn a_bullet_task_hides_its_bullet_and_a_numbered_one_keeps_its_number() {
        assert_eq!(marker_range("- [ ] a"), Some(0..5));
        assert_eq!(marker_range("  * [x] a"), Some(2..7));
        assert_eq!(marker_range("1. [ ] a"), Some(3..6));
        assert_eq!(marker_range("- plain"), Some(0..2), "a plain bullet is its dash and the space");
        assert_eq!(marker_range("\t+ plain"), Some(1..3));
        for not in ["---", "- - -", "***", "**bold** x", "*italic* x", "1. first", "text - not", "-no space", "-"] {
            assert_eq!(marker_range(not), None, "{not}");
        }
    }

    /// A hidden 1-pt transparent section with room over `range` of `text`, as the format makes one.
    fn hidden_with_room(text: &str, range: Range<usize>) -> LayoutJob {
        use eframe::egui::text::{ByteIndex, LayoutSection};
        use eframe::egui::{FontId, TextFormat};
        let hidden = TextFormat { font_id: FontId::proportional(1.0), color: Color32::TRANSPARENT, ..Default::default() };
        let mut job = LayoutJob { text: text.to_string(), ..Default::default() };
        for (leading_space, byte_range) in [(0.0, 0..range.start), (room(12.0), range.clone()), (0.0, range.end..text.len())] {
            if !byte_range.is_empty() || leading_space > 0.0 {
                let format = if leading_space > 0.0 { hidden.clone() } else { TextFormat::default() };
                job.sections.push(LayoutSection { leading_space, byte_range: ByteIndex(byte_range.start)..ByteIndex(byte_range.end), format });
            }
        }
        job
    }

    // spec: EDIT-016
    #[test]
    fn edit_016_only_the_list_parsers_marker_is_a_gap_not_any_hidden_glyph_with_room() {
        // positive: the room section of a bullet (after its dash) and of a task (after its first character)
        assert_eq!(gaps(&hidden_with_room("- plain", 1..2)).len(), 1);
        assert_eq!(gaps(&hidden_with_room("- [x] done", 1..5)).len(), 1);
        assert_eq!(gaps(&hidden_with_room("a\n  * [ ] t", 5..9)).len(), 1, "on a later line, indented");
        // negative: the same hidden glyph where no list marker is
        let not = [
            ("> [!note]", 8..9),
            ("> [!note] ", 9..10),
            ("Intro\n\n> [!info]", 15..16),
            ("a [ ] b", 3..6),
            ("1. numbered", 2..3),
            ("see [[Target]] here", 5..6),
            ("- item with [[Target]]", 14..15),
            ("- [ ] task [link](x)", 12..13),
            ("text - not", 5..6),
        ];
        for (text, range) in not {
            assert!(gaps(&hidden_with_room(text, range.clone())).is_empty(), "{text:?} {range:?}: no list marker there");
        }
        // a marker section that is not exactly the parser's marker is none either
        assert!(gaps(&hidden_with_room("- [x] done", 1..3)).is_empty());
    }
}
