//! "Enter" with a shape or text tool chosen (DRAW-072): one item of the standard size on free room, made as a click of the tool
//! makes it.

use super::{library, pointer, ring, Document, Tool};
use crate::diagram_canvas::keep_point;
use eframe::egui::{Event, Key, Modifiers, Pos2, Ui};

/// Whether Enter puts an item of this tool on the drawing.
pub(super) fn puts(tool: Tool) -> bool {
    matches!(tool, Tool::Rectangle | Tool::Diamond | Tool::Ellipse | Tool::Arrow | Tool::Line | Tool::Text)
}

/// Takes Enter for the chosen tool. A picked point and typing come first; a key that is held puts one item only.
pub(super) fn enter<D: Document>(doc: &mut D, ui: &mut Ui) {
    let ed = doc.editor();
    let tool = ed.tool;
    if !puts(tool) || ed.picked_point.is_some() || ed.editing_text.is_some() || doc.history().is_none() {
        return;
    }
    let fresh = ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Key { key: Key::Enter, pressed: true, repeat: false, .. })));
    if !ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) || !fresh {
        return;
    }
    let at = place(doc, tool);
    // no reach around the place: it is free room, and a text near it is not to be opened instead
    pointer::click(doc, ui, at, 0.0, false, false);
    ring::placed(doc);
}

/// Where the click of the tool goes, so that its item lies on free room beside the selection, else beside the ringed item, else
/// around the middle of the view.
fn place<D: Document>(doc: &D, tool: Tool) -> Pos2 {
    let area = doc.drop_area(tool, Pos2::ZERO);
    let taken = doc.shape_boxes(&[]).1;
    let ed = doc.editor();
    let middle = library::free_room(ed, &taken, doc.selection_bounds().or_else(|| ring::area(ed)), area.size());
    keep_point(middle - area.center().to_vec2())
}
