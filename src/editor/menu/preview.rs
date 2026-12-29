//! The preview of a menu entry in the note (EDIT-327): how the note would look after it. It is only painted. The text
//! box, the note's text, the undo history, the caret and the scroll position are not touched: what the editor painted
//! is moved apart at the lines the entry would change, and the lines as they would be are painted in the gap.

use super::{apply, popup, Entry};
use crate::editor::view::View;
use crate::editor::{highlight_preview, EditorFonts, NoteEditor};
use crate::format::Cmd;
use crate::i18n::tr;
use crate::markdown;
use crate::theme;
use eframe::egui::{self, layers::ShapeIdx, text::CCursor, Align2, FontId, Galley, Pos2, Rect, Shape, Stroke, Ui, Vec2};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

/// The height of the row that says it is a preview.
const MARK: f32 = 15.0;

/// Whether what `entry` does can be shown before it is chosen: not for those that first ask for a link or a file.
pub(super) fn has_one(entry: Entry) -> bool {
    !matches!(entry, Entry::Cmd(Cmd::WikiLink | Cmd::WebLink | Cmd::Embed))
}

/// The lines `old` of the note become the lines of `new`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Change {
    old: Range<usize>,
    new: String,
}

fn change(before: &str, after: &str) -> Option<Change> {
    if before == after {
        return None;
    }
    let (a, b): (Vec<&str>, Vec<&str>) = (before.split('\n').collect(), after.split('\n').collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let most = a.len().min(b.len()) - head;
    let tail = a.iter().rev().zip(b.iter().rev()).take(most).take_while(|(x, y)| x == y).count();
    let new: Vec<&str> = b[head..b.len() - tail].iter().map(|l| l.trim_end_matches('\r')).collect();
    Some(Change { old: head..a.len() - tail, new: new.join("\n") })
}

/// What was laid out for the entry shown, kept while it stays the same.
#[derive(Clone)]
struct Kept {
    of: (Entry, Range<usize>, u32, (u64, u64)),
    /// the text the entry was applied to; holding it keeps its address from being given to another text
    text: Arc<String>,
    change: Option<(Change, Arc<Galley>)>,
    /// how often lines were laid out since the editor began
    layouts: usize,
}

fn kept_id(editor: egui::Id) -> egui::Id {
    editor.with("menu-preview")
}

/// How often the lines of a preview were laid out, and how many lines the last one has.
#[cfg(test)]
pub(crate) fn work(ctx: &egui::Context, editor: egui::Id) -> (usize, usize) {
    let kept = ctx.data(|d| d.get_temp::<Kept>(kept_id(editor)));
    kept.map_or((0, 0), |k| (k.layouts, k.change.map_or(0, |(_, galley)| galley.job.text.split('\n').count())))
}

/// Where the painting of the editor begins, to move it apart afterwards.
pub(crate) fn begin(ui: &Ui) -> ShapeIdx {
    ui.painter().add(Shape::Noop)
}

impl NoteEditor {
    /// Paint the preview of the menu's entry over what was painted since `from`.
    pub(crate) fn paint_menu_preview(&self, ui: &Ui, from: ShapeIdx, (rel, text): (&Path, &str), fonts: &EditorFonts) {
        let Some((entry, sel, opened_on)) = popup::previewed(ui.ctx(), self.id, rel, text) else { return };
        let Some(view) = self.view.as_ref() else { return };
        let wrap = view.galley().job.wrap.max_width;
        // the galley holds the colours of the palette and points into the glyph atlas (CFG-062)
        let of = (entry, sel.clone(), wrap.to_bits(), (theme::generation(), crate::fonts::atlas(ui.ctx())));
        let kept = ui.ctx().data(|d| d.get_temp::<Kept>(kept_id(self.id)));
        let layouts = kept.as_ref().map_or(0, |k| k.layouts);
        let kept = kept.filter(|k| k.of == of && Arc::ptr_eq(&k.text, &opened_on)).unwrap_or_else(|| {
            let change = apply(entry, text, sel).and_then(|(after, _)| change(text, &after)).map(|change| {
                let mut job = highlight_preview(&change.new, &[], fonts, &[], None);
                job.wrap.max_width = wrap;
                let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
                (change, galley)
            });
            let layouts = layouts + usize::from(change.is_some());
            let kept = Kept { of, text: opened_on, change, layouts };
            ui.ctx().data_mut(|d| d.insert_temp(kept_id(self.id), kept.clone()));
            kept
        });
        if let Some((change, galley)) = kept.change {
            paint(ui, from, view, text, (&change.old, galley));
        }
    }
}

/// Where the lines `old` are on the screen: the top of the first and the bottom of the last; none when they are not in
/// the text box.
fn place(view: &View, text: &str, old: &Range<usize>) -> Option<(f32, f32)> {
    let row = |note_byte: usize| {
        let at = view.to_slice_byte(note_byte)?;
        let c = view.galley().pos_from_cursor(CCursor::new(markdown::byte_to_char(view.text(), at)));
        Some((view.pos().y + c.min.y, view.pos().y + c.max.y))
    };
    let starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect();
    let Some(&first) = starts.get(old.start) else {
        // behind the last line
        let end = view.pos().y + view.galley().size().y;
        return Some((end, end));
    };
    let top = row(first)?.0;
    if old.is_empty() {
        return Some((top, top));
    }
    let end = starts.get(old.end).map_or(text.len(), |next| next - 1);
    Some((top, row(end)?.1))
}

/// Move what was painted below `bottom` so that `galley` and its mark fit between, and paint them there.
fn paint(ui: &Ui, from: ShapeIdx, view: &View, text: &str, (old, galley): (&Range<usize>, Arc<Galley>)) {
    let Some((top, bottom)) = place(view, text, old) else { return };
    let height = galley.size().y + MARK;
    move_apart(ui, from, (top, bottom), height - (bottom - top));
    let painter = ui.painter();
    let palette = theme::palette();
    let left = view.pos().x;
    let area = Rect::from_min_size(Pos2::new(left - 4.0, top), Vec2::new(view.galley().job.wrap.max_width.min(ui.clip_rect().right() - left) + 4.0, height));
    painter.rect_filled(area, 3.0, palette.accent.gamma_multiply(0.14));
    painter.line_segment([area.left_top(), area.left_bottom()], Stroke::new(3.0, palette.accent));
    // at the left: the menu opens at the click and covers what is right of it
    painter.text(area.left_top() + Vec2::new(6.0, 1.0), Align2::LEFT_TOP, tr("menu-preview"), FontId::proportional(11.0), palette.accent);
    painter.galley(Pos2::new(left, top + MARK), galley, palette.text);
}

/// Cut what was painted since `from` at `top` and `bottom`, drop what is between and move what is below by `down`.
fn move_apart(ui: &Ui, from: ShapeIdx, (top, bottom): (f32, f32), down: f32) {
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        let end = list.next_idx();
        let painted: Vec<_> = list.all_entries().skip(from.0).take(end.0 - from.0).cloned().collect();
        (from.0..end.0).for_each(|i| list.reset_shape(ShapeIdx(i)));
        let shift = egui::emath::TSTransform::from_translation(Vec2::new(0.0, down));
        for clipped in painted {
            let bounds = clipped.shape.visual_bounding_rect();
            let clip = clipped.clip_rect;
            let mut upper = clip;
            upper.max.y = upper.max.y.min(top);
            let mut lower = clip;
            lower.min.y = lower.min.y.max(bottom);
            let lower = lower.translate(Vec2::new(0.0, down));
            // (half a point: rows that touch are not cut)
            let above = bounds.max.y <= top + 0.5;
            let below = bounds.min.y >= bottom - 0.5;
            if above {
                list.add(clip, clipped.shape);
                continue;
            }
            if !below {
                list.add(upper, clipped.shape.clone());
            }
            let mut moved = clipped.shape;
            moved.transform(shift);
            list.add(lower, moved);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EDIT-327
    #[test]
    fn edit_327_only_the_lines_that_differ_are_the_change() {
        let of = |a: &str, b: &str| change(a, b).map(|c| (c.old, c.new));
        assert_eq!(of("a\nb\nc", "a\n## b\nc"), Some((1..2, "## b".to_string())));
        assert_eq!(of("a\nc", "a\nb\nc"), Some((1..1, "b".to_string())), "an added line replaces none");
        assert_eq!(of("a", "a\n\n---\n"), Some((1..1, "\n---\n".to_string())));
        assert_eq!(of("a\r\nb\r\n", "a\r\n**b**\r\n"), Some((1..2, "**b**".to_string())));
        assert_eq!(of("same", "same"), None);
    }
}
