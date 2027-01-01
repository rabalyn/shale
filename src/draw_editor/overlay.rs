//! What the editor paints over the items (selection, anchors, marquee) and the pointer's shape over the canvas.

use super::{points, Document, Drag, Tool};
use crate::diagram_canvas::{paint_anchor_markers, paint_corner_handles, paint_line_end_handle, paint_marquee, paint_selection_box, paint_snap_marker, paint_straight_guide, selection_box, straight_after, Cable, View};
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Ui, Vec2};

pub(super) fn paint_selection<D: Document>(doc: &mut D, painter: &Painter, view: &View, dark: bool, background: Color32) {
    let units = paint_highlight(doc, painter, view, dark);
    let ed = doc.editor();
    if ed.selection.is_empty() || ed.editing_text.is_some() {
        return;
    }
    let on_screen = |b: Rect| Rect::from_min_max(view.to_screen(b.min), view.to_screen(b.max));
    // the group that is gone into stays framed, dimmed (DRAW-042)
    if let Some(b) = doc.entered_bounds() {
        let mut dimmed = painter.clone();
        dimmed.multiply_opacity(0.4);
        paint_selection_box(&dimmed, on_screen(selection_box(b, ed.camera.zoom)));
    }
    let ends = if let [id] = ed.selection.as_slice() { doc.line_ends(id) } else { None };
    if let Some(ends) = ends {
        for (p, attached) in ends {
            paint_line_end_handle(painter, view.to_screen(p), attached, background);
        }
        points::paint(doc, painter, view, background);
    } else if let Some(b) = doc.selection_bounds() {
        let b = selection_box(b, ed.camera.zoom);
        // one thing has its highlight; several also have the box that the corners resize
        if units >= 2 {
            paint_selection_box(painter, on_screen(b));
        }
        paint_corner_handles(painter, [b.left_top(), b.right_top(), b.left_bottom(), b.right_bottom()].map(|c| view.to_screen(c)), background);
    }
}

/// The highlight of the selection (DRAW-049, DRAW-050); how many things are selected, a group counting as one.
fn paint_highlight<D: Document>(doc: &mut D, painter: &Painter, view: &View, dark: bool) -> usize {
    if doc.editor().selection.is_empty() || doc.editor().editing_text.is_some() {
        return 0;
    }
    let stamp = doc.stamp();
    let dragged = matches!(doc.editor().drag, Drag::Create { .. } | Drag::Move(_) | Drag::Resize { .. } | Drag::ResizeMany { .. } | Drag::Endpoint { .. } | Drag::Point(_));
    let mut held = std::mem::take(&mut doc.editor_mut().highlight);
    held.refresh(stamp, &doc.editor().selection, dragged, || doc.highlight(), |ids| doc.outlines(ids));
    painter.extend(held.shapes(view, painter.clip_rect()));
    doc.paint_over(held.on_top(), painter, view, dark);
    let units = held.units();
    doc.editor_mut().highlight = held;
    units
}

/// Connection anchors (shown while drawing or re-attaching a line) and the marquee.
pub(super) fn paint_guides<D: Document>(doc: &D, ui: &Ui, painter: &Painter, view: &View) {
    let ed = doc.editor();
    let connecting = matches!(ed.drag, Drag::Create { .. } | Drag::Endpoint { .. }) || matches!(ed.tool, Tool::Arrow | Tool::Line);
    if connecting {
        let hp = ui.input(|i| i.pointer.hover_pos()).map(|p| view.to_world(p));
        let target = ed.snap_hint.clone().map(|sn| sn.0).or_else(|| hp.and_then(|p| doc.snap(p, None)).map(|sn| sn.0));
        if let Some(tid) = target {
            paint_anchor_markers(painter, doc.anchors(&tid).into_iter().map(|p| view.to_screen(p)));
        }
        if let Some((_, p)) = &ed.snap_hint {
            paint_snap_marker(painter, view.to_screen(*p));
        }
    }
    paint_straight(doc, ui, painter, view);
    if let Some(m) = ed.marquee {
        paint_marquee(painter, Rect::from_min_max(view.to_screen(m.min), view.to_screen(m.max)));
    }
}

/// Each cable that Shift holds straight gets a thin line and its angle (DRAW-059).
fn paint_straight<D: Document>(doc: &D, ui: &Ui, painter: &Painter, view: &View) {
    let guides: Vec<(Pos2, Pos2, u16)> = match &doc.editor().drag {
        Drag::Move(m) if m.locked => straight_after(&m.cables, m.done).into_iter().map(|(i, degrees)| (m.cables[i].other, m.cables[i].end + m.done, degrees)).collect(),
        Drag::Endpoint { id, start, straight: true, .. } => {
            let ends = doc.line_ends(id).zip(doc.end_neighbour(id, *start));
            let cable = ends.map(|(e, other)| Cable { end: e[usize::from(!*start)].0, other });
            cable.map(|c| straight_after(&[c], Vec2::ZERO).into_iter().map(|(_, degrees)| (c.other, c.end, degrees)).collect()).unwrap_or_default()
        }
        _ => return,
    };
    let font = egui::TextStyle::Body.resolve(ui.style());
    let colours = (ui.visuals().text_color(), ui.visuals().window_fill);
    for (from, to, degrees) in guides {
        paint_straight_guide(painter, view.to_screen(from), view.to_screen(to), &format!("{degrees}\u{b0}"), font.clone(), colours);
    }
}

pub(super) fn set_cursor<D: Document>(doc: &D, ui: &Ui, view: &View, space_down: bool, on_link: bool, tol: f32) {
    let ed = doc.editor();
    let icon = if space_down || matches!(ed.drag, Drag::Pan) {
        egui::CursorIcon::Grabbing
    } else if on_link {
        egui::CursorIcon::PointingHand
    } else {
        match ed.tool {
            Tool::Hand => egui::CursorIcon::Grab,
            Tool::Select => {
                let hp = ui.input(|i| i.pointer.hover_pos());
                if hp.map(|p| doc.hit(view.to_world(p), tol).is_some()).unwrap_or(false) {
                    egui::CursorIcon::Move
                } else {
                    egui::CursorIcon::Default
                }
            }
            Tool::Text => egui::CursorIcon::Text,
            _ => egui::CursorIcon::Crosshair,
        }
    };
    ui.ctx().set_cursor_icon(icon);
}
