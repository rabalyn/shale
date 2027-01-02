//! The command "Straighten connection" (DRAW-059): the least move of a shape that makes its cable straight. A drag with Shift
//! does the same by hand (`pointer`); both take the geometry from `diagram_canvas`, and the cables from [`Document`].

use super::Document;
use crate::diagram_canvas::{keep_move, straightest, Cable, Room};
use crate::i18n::tr;
use eframe::egui::{Rect, Vec2};

/// The one cable that is selected, if the selection is that.
fn selected_cable<D: Document>(doc: &D) -> Option<&str> {
    match doc.editor().selection.as_slice() {
        [id] if doc.is_line(id) => Some(id),
        _ => None,
    }
}

/// Why the command does nothing for this selection; `None`: it can be done.
pub(super) fn why_off<D: Document>(doc: &D) -> Option<String> {
    if let Some(id) = selected_cable(doc) {
        return doc.cable_shape(id).err();
    }
    doc.cables_out(&doc.editor().selection).is_empty().then(|| tr("draw-straight-none"))
}

/// Whether the menu has the entry: for a selected cable, and for shapes that a cable leaves.
pub(super) fn offered<D: Document>(doc: &D) -> bool {
    selected_cable(doc).is_some() || why_off(doc).is_none()
}

/// Move the selected shapes, or the shape at the arrow end of the selected cable (else at its start). The selection stays.
pub(super) fn run<D: Document>(doc: &mut D) {
    let selection = doc.editor().selection.clone();
    let cable = selected_cable(doc).map(str::to_string);
    if let Some(shape) = cable.as_deref().and_then(|id| doc.cable_shape(id).ok()) {
        doc.pick(&shape, false);
    }
    let moved = doc.editor().selection.clone();
    move_straight(doc, &moved, cable.as_deref());
    doc.editor_mut().selection = selection;
}

/// One step of the history, or none when there is nothing to move.
fn move_straight<D: Document>(doc: &mut D, ids: &[String], cable: Option<&str>) {
    let (names, cables): (Vec<String>, Vec<Cable>) = doc.cables_out(ids).into_iter().unzip();
    let must = cable.and_then(|id| names.iter().position(|n| n == id));
    if cable.is_some() && must.is_none() {
        return;
    }
    let (moved, others) = doc.shape_boxes(ids);
    let room = Room { moved: &moved, others: &others };
    let Some(by) = straightest(&cables, doc.editor().camera.zoom, must, &room).filter(|by| by.length() > 0.01) else { return };
    if !doc.hold(ids) {
        return;
    }
    doc.begin_step();
    doc.detach_unselected();
    let held = doc.selected_boxes().into_iter().fold(Rect::NOTHING, Rect::union);
    let by: Vec2 = keep_move(held, by);
    doc.move_by(by);
    doc.finish_change();
}
