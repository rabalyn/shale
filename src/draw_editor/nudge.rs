//! Moving and resizing the selection by keyboard (DRAW-070), with the calls of a drag of the pointer. A held key is one gesture and
//! one undo step; a gesture that changes nothing has no step and writes nothing.

use super::{ring, Document};
use crate::diagram_canvas::{keep_move, keep_point, resize_factors};
use eframe::egui::{self, Event, Key, Pos2, Rect, Ui, Vec2};

enum Kind {
    /// nothing of the selection can be changed so
    Nothing,
    /// the box of what is held as it was, and how far it has been moved
    Move { held: Rect, done: Vec2 },
    /// `id`: the one thing that is resized; `done`: how far the far corner is from where it was
    Size { id: Option<String>, anchor: Pos2, far: Pos2, done: Vec2 },
}

/// The gesture of a held key.
pub(super) struct Nudge {
    key: Key,
    resize: bool,
    /// what was selected when it began
    ids: Vec<String>,
    kind: Kind,
    /// it has changed something, and so has its undo step
    stepped: bool,
    /// the file as our own last press left it, seen after the frame's picture (which moves cables along)
    stamp: Option<u64>,
}

impl Nudge {
    pub(super) fn changes(&self) -> bool {
        self.stepped
    }
}

/// A press of another key, or a new press of the same one, and what else takes the keyboard's turn.
fn interrupts(e: &Event, held: Key) -> bool {
    match e {
        Event::Key { key, pressed: true, repeat, .. } => *key != held || !repeat,
        Event::Cut | Event::Copy | Event::Paste(_) => true,
        _ => false,
    }
}

/// The gesture ends when the key is let go or something else happens. Asked before the keys and the pointer of a frame are read.
pub(super) fn follow<D: Document>(doc: &mut D, ui: &Ui, resp: &egui::Response) {
    let stamp = doc.stamp();
    let ed = doc.editor();
    let Some(n) = &ed.nudge else { return };
    // a reload, a sync or another command changed it: the kept boxes are not put back over that
    let over = !(resp.has_focus() || ed.take_keys)
        || ed.menu.is_some()
        || ed.selection != n.ids
        || n.stamp.is_some_and(|s| s != stamp)
        || super::keys::covered(ui.ctx())
        || ui.input(|i| !i.key_down(n.key) || i.pointer.any_pressed() || i.events.iter().any(|e| interrupts(e, n.key)));
    if over {
        end(doc);
    }
}

/// Asked before each press of a frame that has several (DRAW-074): another key ends the gesture before it acts.
pub(super) fn interrupted<D: Document>(doc: &mut D, ui: &Ui) {
    let held = doc.editor().nudge.as_ref().map(|n| n.key);
    if held.is_some_and(|held| ui.input(|i| i.events.iter().any(|e| interrupts(e, held)))) {
        end(doc);
    }
}

/// Called when the picture of a frame is made.
pub(super) fn painted<D: Document>(doc: &mut D) {
    let stamp = doc.stamp();
    if let Some(n) = &mut doc.editor_mut().nudge {
        n.stamp.get_or_insert(stamp);
    }
}

/// As the end of a drag. Also asked before the document is written, so that what is written is finished.
pub fn end<D: Document>(doc: &mut D) {
    if doc.editor_mut().nudge.take().is_some_and(|n| n.stepped) {
        doc.finish_change();
    }
}

/// What a resize of `ids` works on. A single line has its ends instead, as under the pointer.
fn resizing<D: Document>(doc: &D, ids: &[String]) -> Kind {
    let id = match ids {
        [id] => Some(id.clone()),
        _ => None,
    };
    match doc.selection_bounds() {
        Some(b) if !id.as_deref().is_some_and(|id| doc.is_line(id)) => Kind::Size { id, anchor: b.min, far: b.max, done: Vec2::ZERO },
        _ => Kind::Nothing,
    }
}

fn start<D: Document>(doc: &mut D, key: Key, resize: bool) -> Nudge {
    let ids = doc.editor().selection.clone();
    // of what is selected, only what is not fixed goes along (DRAW-055); what is left out is said here, once a gesture
    let kind = if !doc.hold(&ids) {
        Kind::Nothing
    } else if resize {
        resizing(doc, &ids)
    } else {
        Kind::Move { held: doc.selected_boxes().into_iter().fold(Rect::NOTHING, Rect::union), done: Vec2::ZERO }
    };
    Nudge { key, resize, ids, kind, stepped: false, stamp: None }
}

/// The undo step, before the first change of the gesture.
fn begin<D: Document>(doc: &mut D, stepped: &mut bool, detach: bool) {
    if !std::mem::replace(stepped, true) {
        doc.begin_step();
        if detach {
            doc.detach_unselected();
        }
    }
}

fn move_step<D: Document>(doc: &mut D, stepped: &mut bool, held: Rect, done: &mut Vec2, by: Vec2) {
    // nothing is put out of reach by hand (DRAW-047)
    let to = keep_move(held, *done + by);
    if to == *done {
        return;
    }
    begin(doc, stepped, true);
    doc.move_by(to - *done);
    *done = to;
}

/// The far corner goes `by`, as if the pointer had it: the same rule, smallest size and edge (DRAW-054).
fn size_step<D: Document>(doc: &mut D, stepped: &mut bool, id: Option<&str>, (anchor, far): (Pos2, Pos2), done: &mut Vec2, by: Vec2) {
    let was = far - anchor;
    let rule = doc.resize_rule();
    let mut want = *done + by;
    // an axis without a size has none to change
    if was.x < 0.5 {
        want.x = 0.0;
    }
    if was.y < 0.5 {
        want.y = 0.0;
    }
    if want == *done {
        return;
    }
    // what keeps its proportions goes along the diagonal: the side of the key says how far
    if rule.proportions {
        let k = if by.x != 0.0 { (was.x + want.x) / was.x } else { (was.y + want.y) / was.y };
        want = was * k.max((1.0 / was.x.max(was.y)).min(1.0)) - was;
    }
    // never turned over
    let wp = keep_point(far + want).max(anchor + was.min(Vec2::splat(1.0)));
    let to = if rule.proportions || rule.least > 0.0 { anchor + was * resize_factors(wp - anchor, was, rule.proportions, rule.least) } else { wp };
    if ((to - far) - *done).length() < 0.001 {
        return;
    }
    match id {
        Some(id) => {
            begin(doc, stepped, false);
            doc.resize(id, anchor, to);
        }
        None => {
            begin(doc, stepped, true);
            let k = resize_factors(to - anchor, was, rule.proportions, rule.least);
            doc.scale(anchor, k.x, k.y);
        }
    }
    *done = to - far;
}

/// An arrow with something selected: it moves by `by` units, or with `resize` is made that much larger or smaller.
pub(super) fn press<D: Document>(doc: &mut D, ctx: &egui::Context, key: Key, resize: bool, by: Vec2) {
    if doc.editor().nudge.as_ref().is_some_and(|n| n.key != key || n.resize != resize) {
        end(doc);
    }
    let mut n = match doc.editor_mut().nudge.take() {
        Some(n) => n,
        None => start(doc, key, resize),
    };
    match &mut n.kind {
        Kind::Nothing => {}
        Kind::Move { held, done } => move_step(doc, &mut n.stepped, *held, done, by),
        Kind::Size { id, anchor, far, done } => size_step(doc, &mut n.stepped, id.as_deref(), (*anchor, *far), done, by),
    }
    n.stamp = None;
    if !matches!(n.kind, Kind::Nothing) {
        if let Some(area) = doc.selection_bounds() {
            ring::keep_in_view(doc.editor_mut(), area);
        }
    }
    doc.editor_mut().nudge = Some(n);
    // so that a release in the same frame is seen
    ctx.request_repaint();
}
