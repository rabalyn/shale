//! Quote bars in the editor's Markdown preview (ZAM-020): a `>` line is drawn with one bar per level in
//! the margin at the left of its text (level 1 at the far left), each level in its own colour and width (`quote_levels.rs`). A
//! callout (EDIT-160) has its own bar and tint, and a quote in its body (`> > text`) gets one bar per level between
//! that bar and the text (EDIT-308). The lines in code are no quote, so they get none.

use super::callout_ui::Draw;
use crate::fold_ui::Painted;
use crate::markdown;
use crate::quote_levels::{bar_colour, bar_width, split_marks};
use crate::theme;
use eframe::egui::{Color32, Pos2, Rect, Shape, Ui};

/// The distance from one bar to the next, and the space before the first bar and after the last one. The text
/// is not indented by the level (a wrapped row would not follow), so a note with quotes has room for the bars of
/// its deepest level between the line numbers and the text, as the reading view has it: level 1 at the far left,
/// the deeper levels to the right of it, the same place in every line.
const STEP: f32 = 7.0;
const PAD: f32 = 3.0;

/// How many levels get a bar in the editor.
const LEVELS: usize = crate::quote_levels::CYCLE;

/// The deepest level of quote marks of any line of `text` (at most [`LEVELS`]).
pub(crate) fn deepest(text: &str) -> usize {
    if !text.contains('>') {
        return 0;
    }
    text.lines().map(|l| split_marks(l).0).max().unwrap_or(0).min(LEVELS)
}

/// The room before the text of a note drawn with the preview, for its deepest quote level: none without quote lines.
pub(crate) fn room_for(deepest: usize) -> f32 {
    if deepest == 0 {
        0.0
    } else {
        deepest as f32 * STEP + PAD
    }
}

/// The room before the text of a note drawn with the preview: none without quote lines, else for the deepest level.
pub(crate) fn room(text: &str) -> f32 {
    room_for(deepest(text))
}

/// One bar: the line it is drawn at, its level (from 1), where and in which colour.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Bar {
    pub line: usize,
    pub level: usize,
    pub rect: Rect,
    pub colour: Color32,
}

/// The bars of the quote lines in view. None without the preview (every line is raw text then).
pub(crate) fn bars(ui: &Ui, draw: &Draw) -> Vec<Bar> {
    let Draw { frame, painted, raw, .. } = *draw;
    let mut out = Vec::new();
    let Painted { view, .. } = *painted;
    let (galley, index, pos) = (view.galley(), view.index(), view.pos());
    let now = view.text();
    if raw.is_none() || !now.contains('>') {
        return out;
    }
    let room = room(now);
    let clip = ui.clip_rect();
    let p = theme::palette();
    let doc = crate::fold::Doc::new(now);
    let row_rect = |line: usize, to_end: bool| -> Option<Rect> {
        let (start, len) = *index.lines.get(line)?;
        let row = galley.rows.get(index.row_of_char(if to_end { start + len } else { start })?)?;
        Some(Rect::from_min_size(pos + row.pos.to_vec2(), row.row.size))
    };
    // the quote levels past the marks of the innermost callout a line is in (EDIT-308), and the most of them in any line
    let inner = |line: usize| frame.callouts.iter().filter(|c| c.lines.contains(&line)).map(|c| c.depth).max();
    let lines = markdown::lines_with_offsets(now);
    let own = |line: usize, text: &str| split_marks(text).0.saturating_sub(inner(line).map_or(0, |d| d + 1)).min(LEVELS);
    let most = lines.iter().enumerate().filter(|(i, _)| inner(*i).is_some()).map(|(i, (_, t))| own(i, t)).max().unwrap_or(0);
    for (line, (_, text)) in lines.into_iter().enumerate() {
        let level = own(line, text);
        if level == 0 || doc.skip(line) || frame.view.is_hidden(line) {
            continue;
        }
        let (Some(first), Some(last)) = (row_rect(line, false), row_rect(line, true)) else { continue };
        if last.max.y < clip.min.y || first.min.y > clip.max.y {
            continue;
        }
        for k in 1..=level {
            let left = match inner(line) {
                // in a callout: between its bar and its text, as many levels as the callout's deepest quote needs
                Some(depth) => {
                    let (from, to) = super::callout_ui::quote_span(pos.x, depth);
                    from + ((to - from) / most as f32).min(STEP) * (k - 1) as f32
                }
                None => pos.x - room + PAD / 2.0 + STEP * (k - 1) as f32,
            };
            let rect = Rect::from_min_max(Pos2::new(left, first.min.y), Pos2::new(left + bar_width(k), last.max.y.max(first.max.y)));
            out.push(Bar { line, level: k, rect, colour: bar_colour(&p, k) });
        }
    }
    out
}

/// The shapes of `bars`, for the slot behind the text.
pub(crate) fn shapes(bars: &[Bar]) -> Vec<Shape> {
    bars.iter().map(|b| Shape::rect_filled(b.rect, 0.0, b.colour)).collect()
}
