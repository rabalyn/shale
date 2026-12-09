//! Mermaid diagrams in the editor (MERM-001, MERM-007): with the Markdown preview on, a closed `mermaid` block away from
//! the cursor is drawn as its diagram over its hidden lines, the way a query block is drawn as its result
//! ([`super::query_ui`]) and a table as a grid (EDIT-024): its first line is given the height of the diagram, the others
//! one point. The lines are raw, in a code box, when the cursor is in them, and so they are while the diagram is not
//! ready (the job of [`crate::mermaid::view`] answers in the background). A diagram that cannot be drawn stays the code
//! box, with the one line that says why in its opening fence row (MERM-003). The diagram is the reading view's own: the
//! job cache and the painter are the same, and nothing is written into the note (MERM-009).

use super::{lines_overlap, TableRow};
use crate::fold::View;
use crate::markdown;
use crate::mermaid::blocks;
use crate::mermaid::draw;
use crate::mermaid::paint::PaintList;
use crate::mermaid::view::{self, State};
use crate::theme;
use eframe::egui::{self, text::CCursor, Pos2, Rect, Ui, Vec2};
use std::ops::Range;
use std::sync::Arc;

/// Space below a diagram.
const GAP: f32 = 8.0;
/// How far one level of a quote moves a diagram in it.
const QUOTE_STEP: f32 = 8.0;

/// A diagram to draw this frame.
pub(crate) struct Planned {
    pub lines: Range<usize>,
    /// the text of its lines: the key the layout finds it by
    pub src: String,
    pub list: Arc<PaintList>,
    pub size: Vec2,
    /// how far right of the text it is drawn: a diagram in a quote stands right of the bars
    pub indent: f32,
    /// the height its first line is given: the diagram and a gap
    pub height: f32,
}

/// What the preview does with the `mermaid` blocks of a frame.
#[derive(Default)]
pub(crate) struct Plan {
    pub drawn: Vec<Planned>,
    /// the blocks that stay code because they cannot be drawn: the line of the opening fence and why
    pub failed: Vec<(usize, String)>,
}

/// The blocks to draw: those away from the raw lines `raw` and not folded whose diagram is ready, `width` wide at most.
/// Asking starts the job of a block that has none yet; a block still pending, and the one the cursor is in (which is
/// being edited, so no job is started for every key), stay code.
/// `found` are the blocks of the note, `src_of` the text of a block's lines.
pub(crate) fn plan(ctx: &egui::Context, (found, src_of): (Vec<blocks::Block>, &dyn Fn(&Range<usize>) -> String), (raw, folds): (&Range<usize>, &View), width: f32) -> Plan {
    let mut plan = Plan::default();
    for b in found {
        if folds.hides_any(&b.lines) || lines_overlap(&b.lines, raw) {
            continue;
        }
        match view::lookup(ctx, &b.code) {
            State::Drawn(list) => {
                let size = draw::fit(&list, width - b.level as f32 * QUOTE_STEP);
                let src = src_of(&b.lines);
                plan.drawn.push(Planned { lines: b.lines, src, list, height: size.y + GAP, size, indent: b.level as f32 * QUOTE_STEP });
            }
            State::Failed(why) => plan.failed.push((b.lines.start, why)),
            State::Pending => {}
        }
    }
    plan
}

/// The keys of the layout: the text of each drawn block and its height.
pub(crate) fn keys(plan: &Plan) -> Vec<(String, f32)> {
    plan.drawn.iter().map(|p| (p.src.clone(), p.height)).collect()
}

/// The rows of the lines of the blocks of `text` that are drawn (their text is one of `keys`), for the layout: the first
/// line of a block gets the whole height (less one point for each other line, which is one point tall), so that the
/// diagram fits where the hidden text is. For each: the index into `keys` and the rows.
pub(crate) fn hidden(text: &str, keys: &[(String, f32)]) -> Vec<(usize, Vec<TableRow>)> {
    if keys.is_empty() {
        return Vec::new();
    }
    let all = markdown::lines_with_offsets(text);
    let mut out = Vec::new();
    for b in blocks::find(text) {
        let whole = crate::table::byte_range(text, &b.lines);
        let Some(idx) = keys.iter().position(|(k, _)| *k == text[whole.clone()]) else { continue };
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
        out.push((idx, rows));
    }
    out
}

/// The start lines of the drawn blocks: they get no box and no badge of a code block (EDIT-080), the diagram is their
/// frame.
pub(crate) fn drawn_starts(plan: &Plan) -> Vec<usize> {
    plan.drawn.iter().map(|p| p.lines.start).collect()
}

/// Draw the diagrams over their hidden lines, in the galley of the text, and the reason of each block that stays code in
/// the row of its opening fence. Nothing here takes a click: one on a diagram reaches the text box, whose cursor then
/// lands in the block and shows its code.
pub(crate) fn paint(ui: &Ui, view: &super::View, plan: &Plan, base: f32, width: f32) {
    let (galley, at) = (view.galley(), view.pos());
    let text = view.text().to_string();
    for (start, rows) in hidden(&text, &keys(plan)) {
        let p = &plan.drawn[start];
        let first = rows.first().map_or(0, |r| r.0.start);
        let c = galley.pos_from_cursor(CCursor::new(markdown::byte_to_char(&text, first)));
        let rect = Rect::from_min_size(at + Vec2::new(c.min.x + p.indent, c.min.y + 1.0), p.size);
        draw::paint(ui, &p.list, rect);
    }
    if plan.failed.is_empty() {
        return;
    }
    let all = markdown::lines_with_offsets(&text);
    for (open, why) in &plan.failed {
        let Some((offset, _)) = all.get(*open) else { continue };
        let c = galley.pos_from_cursor(CCursor::new(markdown::byte_to_char(&text, *offset)));
        let mut job = egui::text::LayoutJob::single_section(format!("Not drawn as a diagram: {why}."), egui::TextFormat::simple(egui::FontId::proportional((base * 0.8).max(9.0)), theme::palette().faint));
        job.wrap = egui::text::TextWrapping { max_width: (width - 90.0).max(40.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
        let g = ui.painter().layout_job(job);
        let y = at.y + c.center().y - g.size().y / 2.0;
        ui.painter().galley(Pos2::new(at.x + c.min.x, y), g, theme::palette().faint);
    }
}
