//! The points of the one selected line (DRAW-066): their marks, the drag of one, and the keys. What a line is and how it is kept
//! is the document's matter.

use super::{Document, Drag, Editor};
use crate::diagram_canvas::points::{mark_at, marks, LinePoints, Mark, PointEdit, MOST_EDITED};
use crate::diagram_canvas::{keep_move, keep_point, paint_middle_mark, paint_point_mark, Locks, View};
use eframe::egui::{self, Color32, Key, Modifiers, Painter, Pos2, Ui, Vec2};

/// A point that is being dragged.
pub struct Dragged {
    id: String,
    index: usize,
    /// a mark was taken: the new point goes after this one, once the pointer moves
    insert: Option<(usize, Pos2)>,
    /// the line as it was taken, with the new point in it
    line: LinePoints,
    begin: Pos2,
    locks: Locks,
    moved: bool,
}

/// The one selected line whose points can be edited.
fn one_line<D: Document>(doc: &D) -> Option<(String, LinePoints)> {
    match doc.editor().selection.as_slice() {
        [id] => doc.line_points(id).map(|l| (id.clone(), l)),
        _ => None,
    }
}

/// The picked point of the line that is selected.
fn picked<D: Document>(doc: &D) -> Option<(String, usize, LinePoints)> {
    let (id, i) = doc.editor().picked_point.clone()?;
    let (one, line) = one_line(doc)?;
    (one == id && i < line.points.len()).then_some((id, i, line))
}

/// A picked point is let go when its line is no longer the selection.
pub(super) fn forget_stale(ed: &mut Editor) {
    let still = |id: &String| ed.selection.as_slice() == std::slice::from_ref(id);
    if ed.picked_point.as_ref().is_some_and(|(id, _)| !still(id)) {
        ed.picked_point = None;
    }
}

fn pick<D: Document>(doc: &mut D, id: &str, i: usize) {
    doc.editor_mut().picked_point = Some((id.to_string(), i));
}

/// The marks of `line`, placed by `place`.
fn shown(line: &LinePoints, keep: Option<usize>, place: impl Fn(Pos2) -> Pos2) -> Vec<(Mark, Pos2)> {
    let all = |v: &[Pos2]| v.iter().map(|p| place(*p)).collect::<Vec<_>>();
    marks(&all(&line.points), &all(&line.middles), keep)
}

/// Whether point `i` is an end of an open line, which the end handles drag.
fn is_open_end(line: &LinePoints, i: usize) -> bool {
    !line.closed && (i == 0 || i + 1 == line.points.len())
}

/// A press at the screen place `sp`; true when a point or mark was taken.
pub(super) fn press<D: Document>(doc: &mut D, sp: Pos2, wp: Pos2, view: &View) -> bool {
    let Some((id, mut line)) = one_line(doc) else { return false };
    let keep = picked(doc).map(|p| p.1);
    let (index, insert) = match mark_at(&shown(&line, keep, |p| view.to_screen(p)), sp) {
        Some(Mark::Point(i)) => {
            pick(doc, &id, i);
            if is_open_end(&line, i) {
                return false;
            }
            (i, None)
        }
        Some(Mark::Middle(i)) => {
            let Some(&at) = line.middles.get(i) else { return false };
            line.points.insert(i + 1, at);
            (i + 1, Some((i, at)))
        }
        None => return false,
    };
    doc.editor_mut().drag = Drag::Point(Box::new(Dragged { id, index, insert, line, begin: wp, locks: Locks::default(), moved: false }));
    true
}

/// A click at `wp`: on a point it picks it, on a mark in the middle of a piece it does nothing. True when the click is used up.
pub(super) fn click<D: Document>(doc: &mut D, wp: Pos2) -> bool {
    let zoom = doc.editor().camera.zoom;
    let found = one_line(doc).and_then(|(id, line)| {
        let at = |p: Pos2| (p.to_vec2() * zoom).to_pos2();
        mark_at(&shown(&line, picked(doc).map(|p| p.1), at), at(wp)).map(|m| (id, m))
    });
    doc.editor_mut().picked_point = None;
    match found {
        Some((id, Mark::Point(i))) => pick(doc, &id, i),
        Some((_, Mark::Middle(_))) => {}
        None => return false,
    }
    true
}

/// The dragged point follows the pointer. The first movement is what begins the step.
pub(super) fn drag<D: Document>(doc: &mut D, wp: Pos2, shift: bool) {
    let zoom = doc.editor().camera.zoom;
    let Drag::Point(d) = &mut doc.editor_mut().drag else { return };
    if !d.moved && wp == d.begin {
        return;
    }
    let from = d.line.points[d.index];
    let to = if shift {
        let (to, locks) = d.line.straightened(d.index, from, wp - d.begin, zoom, d.locks);
        d.locks = locks;
        to
    } else {
        d.locks = Locks::default();
        from + (wp - d.begin)
    };
    let (id, index, insert, first) = (d.id.clone(), d.index, d.insert, !std::mem::replace(&mut d.moved, true));
    if first {
        doc.begin_step();
        if let Some((after, at)) = insert {
            doc.edit_point(&id, PointEdit::Insert(after, at));
        }
        pick(doc, &id, index);
    }
    doc.edit_point(&id, PointEdit::Move(index, keep_point(to)));
}

/// The point was let go: a bend that is none goes away, and the step ends.
pub(super) fn release<D: Document>(doc: &mut D, d: Dragged) {
    if !d.moved {
        return;
    }
    let zoom = doc.editor().camera.zoom;
    if doc.line_points(&d.id).is_some_and(|l| !is_open_end(&l, d.index) && l.can_remove() && l.is_straight_at(d.index, zoom)) {
        doc.edit_point(&d.id, PointEdit::Remove(d.index));
        doc.editor_mut().picked_point = None;
    }
    doc.finish_points(&d.id);
}

/// One change as one step.
fn step<D: Document>(doc: &mut D, id: &str, edit: PointEdit) -> bool {
    doc.begin_step();
    let done = doc.edit_point(id, edit);
    doc.finish_points(id);
    done
}

/// Whether the commands of points have a line to work on.
pub(super) fn offered<D: Document>(doc: &D) -> bool {
    one_line(doc).is_some()
}

pub(super) fn has_picked<D: Document>(doc: &D) -> bool {
    picked(doc).is_some()
}

pub(super) fn can_add<D: Document>(doc: &D) -> bool {
    picked(doc).is_some_and(|(_, _, line)| line.points.len() < MOST_EDITED)
}

pub(super) fn can_remove<D: Document>(doc: &D) -> bool {
    picked(doc).is_some_and(|(_, _, line)| line.can_remove())
}

/// Pick the next point, or the one before; the first or last one when none is.
pub(super) fn go<D: Document>(doc: &mut D, forward: bool) {
    let Some((id, line)) = one_line(doc) else { return };
    // the last point of a closed line is its first one
    let n = line.points.len() - usize::from(line.closed);
    let next = match picked(doc) {
        Some((_, i, _)) => (i % n + if forward { 1 } else { n - 1 }) % n,
        None if forward => 0,
        None => n - 1,
    };
    pick(doc, &id, next);
}

/// A new point after the picked one, before it when it is the last.
pub(super) fn add<D: Document>(doc: &mut D) {
    let Some((id, i, line)) = picked(doc) else { return };
    let after = i.min(line.points.len() - 2);
    let Some(&at) = line.middles.get(after) else { return };
    if step(doc, &id, PointEdit::Insert(after, at)) {
        pick(doc, &id, after + 1);
    }
}

pub(super) fn remove<D: Document>(doc: &mut D) {
    let Some((id, i, line)) = picked(doc) else { return };
    if line.can_remove() && step(doc, &id, PointEdit::Remove(i)) {
        // a closed line has one point less to pick than it keeps
        pick(doc, &id, i.min(line.points.len() - 2 - usize::from(line.closed)));
    }
}

/// Esc lets the picked point go, Delete removes it, the arrow keys move it by 1, with Shift by 10.
pub(super) fn keys<D: Document>(doc: &mut D, ui: &mut Ui) {
    let Some((id, i, line)) = picked(doc) else { return };
    let take = |ui: &mut Ui, m: Modifiers, k: Key| ui.input_mut(|input| input.consume_key(m, k));
    if take(ui, Modifiers::NONE, Key::Escape) {
        doc.editor_mut().picked_point = None;
        return;
    }
    if take(ui, Modifiers::NONE, Key::Delete) || take(ui, Modifiers::NONE, Key::Backspace) {
        remove(doc);
        return;
    }
    let ways = [(Key::ArrowLeft, Vec2::new(-1.0, 0.0)), (Key::ArrowRight, Vec2::new(1.0, 0.0)), (Key::ArrowUp, Vec2::new(0.0, -1.0)), (Key::ArrowDown, Vec2::new(0.0, 1.0))];
    for (key, way) in ways {
        // Shift is asked first: egui takes a key with Shift as the key without it too
        let by = if take(ui, Modifiers::SHIFT, key) {
            way * 10.0
        } else if take(ui, Modifiers::NONE, key) {
            way
        } else {
            continue;
        };
        // (a move stops at the edge, and a point beyond it is not pulled back)
        let at = line.points[i];
        step(doc, &id, PointEdit::Move(i, at + keep_move(egui::Rect::from_min_max(at, at), by)));
        return;
    }
}

/// The marks of the selected line; the end handles of an open line show its two ends.
pub(super) fn paint<D: Document>(doc: &D, painter: &Painter, view: &View, fill: Color32) {
    let Some((_, line)) = one_line(doc) else { return };
    let keep = picked(doc).map(|p| p.1);
    for (mark, at) in shown(&line, keep, |p| view.to_screen(p)) {
        match mark {
            Mark::Point(i) if keep == Some(i) || !is_open_end(&line, i) => paint_point_mark(painter, at, keep == Some(i), fill),
            Mark::Point(_) => {}
            Mark::Middle(_) => paint_middle_mark(painter, at, fill),
        }
    }
}
