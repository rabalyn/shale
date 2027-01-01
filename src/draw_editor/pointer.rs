//! The mouse gestures of the editor: press, drag, release and click, turned into requests to the document.

use super::points::{self, Dragged};
use super::{Document, Snap, Tool};
use crate::diagram_canvas::{add_to_selection, far_corner, keep_move, keep_point, lock_45, marquee_rect, resize_corners, resize_factors, straighten, Cable, Locks, View, CORNER_HIT_PX};
use eframe::egui::{Pos2, Rect, Ui, Vec2};

/// A selection that is dragged, measured from where the drag began, so that Shift can be pressed and let go (DRAW-059).
pub struct Moving {
    begin: Pos2,
    /// the box of what is held, as it was
    held: Rect,
    /// how far it has been moved by now
    pub(super) done: Vec2,
    /// the cables that leave it, as they were
    pub(super) cables: Vec<Cable>,
    locks: Locks,
    /// whether Shift is held
    pub(super) locked: bool,
}

#[cfg(test)]
impl Moving {
    /// A gesture for a test that only asks whether one goes on.
    pub(crate) fn nothing() -> Box<Moving> {
        Box::new(Moving { begin: Pos2::ZERO, held: Rect::NOTHING, done: Vec2::ZERO, cables: Vec::new(), locks: Locks::default(), locked: false })
    }
}

/// What the pointer is doing while its button is down.
pub enum Drag {
    None,
    Create {
        id: String,
        start: Pos2,
        bind_start: Option<(String, [f32; 2])>,
        bind_end: Option<(String, [f32; 2])>,
    },
    Endpoint {
        id: String,
        start: bool,
        target: Option<(String, [f32; 2])>,
        /// Shift keeps it at a multiple of 45 degrees, and no port is under the pointer
        straight: bool,
    },
    Move(Box<Moving>),
    /// a point of the selected line, or a new one (DRAW-066)
    Point(Box<Dragged>),
    Resize {
        id: String,
        anchor: Pos2,
        far: Pos2,
    },
    /// resizing a selection of several elements by a corner of their common box
    ResizeMany {
        anchor: Pos2,
        far: Pos2,
    },
    Marquee {
        start: Pos2,
    },
    Pan,
    Erase,
}

pub(super) fn begin_drag<D: Document>(doc: &mut D, sp: Pos2, wp: Pos2, view: &View, tol: f32, (add, only): (bool, bool)) {
    match doc.editor().tool {
        Tool::Select => begin_select_drag(doc, sp, wp, view, tol, (add, only)),
        Tool::Eraser => {
            doc.begin_erase();
            doc.editor_mut().drag = Drag::Erase;
            doc.erase(wp, tol);
        }
        Tool::Text | Tool::Hand => {}
        t => {
            doc.begin_step();
            // lines and arrows that start on a shape attach to its nearest anchor
            let snap = if matches!(t, Tool::Arrow | Tool::Line) { doc.snap(wp, None) } else { None };
            let start = keep_point(snap.as_ref().map(|sn| sn.2).unwrap_or(wp));
            let id = doc.begin_item(t, start);
            let ed = doc.editor_mut();
            ed.selection = vec![id.clone()];
            ed.drag = Drag::Create { id, start, bind_start: snap.map(|sn| (sn.0, sn.1)), bind_end: None };
        }
    }
}

fn begin_select_drag<D: Document>(doc: &mut D, sp: Pos2, wp: Pos2, view: &View, tol: f32, (add, only): (bool, bool)) {
    let selection = doc.editor().selection.clone();
    if points::press(doc, sp, wp, view) {
        return;
    }
    // ends of a selected line / arrow: drag to move or re-attach them
    if let [id] = selection.as_slice() {
        if let Some(ends) = doc.line_ends(id) {
            for (start, (p, _)) in [true, false].into_iter().zip(ends) {
                if (view.to_screen(p) - sp).length() < 10.0 {
                    doc.begin_step();
                    doc.editor_mut().drag = Drag::Endpoint { id: id.clone(), start, target: None, straight: false };
                    return;
                }
            }
        }
    }
    if begin_resize(doc, &selection, sp, view) {
        return;
    }
    match doc.hit(wp, tol) {
        Some(id) => {
            if !doc.editor().selection.contains(&id) {
                // a drag with Shift takes this shape alone, so that it can be put straight to one that stays (DRAW-059)
                doc.pick(&id, add && !only);
            }
            // of what is selected, only what is not fixed goes along (DRAW-055)
            let picked = doc.editor().selection.clone();
            if doc.hold(&picked) {
                doc.begin_step();
                doc.detach_unselected();
                let held = doc.selected_boxes().into_iter().fold(Rect::NOTHING, Rect::union);
                let cables = doc.cables_out(&doc.editor().selection).into_iter().map(|c| c.1).collect();
                doc.editor_mut().drag = Drag::Move(Box::new(Moving { begin: wp, held, done: Vec2::ZERO, cables, locks: Locks::default(), locked: false }));
            }
        }
        None => {
            if !add {
                doc.clear_selection();
            }
            doc.editor_mut().drag = Drag::Marquee { start: wp };
        }
    }
}

/// Start resizing when the press is on a corner of the box around the selection (a single line has end handles instead).
fn begin_resize<D: Document>(doc: &mut D, selection: &[String], sp: Pos2, view: &View) -> bool {
    let single_line = matches!(selection, [id] if doc.is_line(id));
    if selection.is_empty() || single_line {
        return false;
    }
    let Some(b) = doc.selection_bounds() else { return false };
    for (corner, anchor) in resize_corners(b, doc.editor().camera.zoom) {
        if (view.to_screen(corner) - sp).length() < CORNER_HIT_PX {
            // nothing to resize: the press is used up all the same
            if !doc.hold(selection) {
                return true;
            }
            doc.begin_step();
            let far = far_corner(b, anchor);
            doc.editor_mut().drag = match selection {
                [id] => Drag::Resize { id: id.clone(), anchor, far },
                _ => {
                    doc.detach_unselected();
                    Drag::ResizeMany { anchor, far }
                }
            };
            return true;
        }
    }
    false
}

pub(super) fn continue_drag<D: Document>(doc: &mut D, ui: &Ui, wp: Pos2, tol: f32, shift: bool) {
    // nothing is put out of reach by hand (DRAW-047)
    let wp = if matches!(doc.editor().drag, Drag::Create { .. } | Drag::Resize { .. } | Drag::ResizeMany { .. } | Drag::Endpoint { .. }) { keep_point(wp) } else { wp };
    // where a connection end would snap to (not onto the shape the other end is on)
    let snap = match &doc.editor().drag {
        Drag::Create { id, bind_start, .. } if doc.is_line(id) => doc.snap(wp, bind_start.as_ref().map(|b| b.0.as_str())),
        Drag::Endpoint { id, start, .. } => {
            let other = doc.attached_to(id, !*start);
            doc.snap(wp, other.as_deref())
        }
        _ => None,
    };
    doc.editor_mut().snap_hint = snap.as_ref().map(|sn| (sn.0.clone(), sn.2));
    let square = matches!(&doc.editor().drag, Drag::Endpoint { id, .. } if doc.has_right_angles(id));
    match &mut doc.editor_mut().drag {
        Drag::Endpoint { id, start, target, straight } => {
            *straight = shift && snap.is_none() && !square;
            *target = snap.as_ref().map(|sn| (sn.0.clone(), sn.1));
            let (id, start) = (id.clone(), *start);
            let to = keep_point(match &snap {
                Some(sn) => sn.2,
                None if shift => doc.end_neighbour(&id, start).map_or(wp, |other| lock_45(other, wp)),
                None => wp,
            });
            // the dragged end is free until the button goes up; a binding that stayed would pull
            // it back to its shape on the next frame
            doc.move_end(&id, start, to);
        }
        Drag::Create { id, start, bind_end, .. } => {
            *bind_end = snap.as_ref().map(|sn| (sn.0.clone(), sn.1));
            let (id, start) = (id.clone(), *start);
            draw_new(doc, &id, start, wp, snap.map(|sn| sn.2), shift);
        }
        Drag::Pan => {
            let delta = ui.input(|i| i.pointer.delta());
            doc.editor_mut().camera.pan(delta);
        }
        Drag::Move(_) => move_to(doc, wp, shift),
        Drag::Point(_) => points::drag(doc, wp, shift),
        Drag::Resize { id, anchor, far } => {
            let (id, anchor, far) = (id.clone(), *anchor, *far);
            // Shift turns the rule of the selection round (DRAW-054)
            let rule = doc.resize_rule();
            let (keep, least) = (rule.proportions != shift, rule.least);
            let to = if keep || least > 0.0 { anchor + (far - anchor) * resize_factors(wp - anchor, far - anchor, keep, least) } else { wp };
            doc.resize(&id, anchor, to);
        }
        Drag::ResizeMany { anchor, far } => {
            let (anchor, far) = (*anchor, *far);
            let rule = doc.resize_rule();
            let k = resize_factors(wp - anchor, far - anchor, rule.proportions != shift, rule.least);
            doc.scale(anchor, k.x, k.y);
        }
        Drag::Marquee { start } => {
            let area = marquee_rect(*start, wp);
            doc.editor_mut().marquee = Some(area);
        }
        Drag::Erase => doc.erase(wp, tol),
        Drag::None => {}
    }
}

/// What is dragged follows the pointer; with Shift to where its cables are straight (DRAW-059).
fn move_to<D: Document>(doc: &mut D, wp: Pos2, shift: bool) {
    let zoom = doc.editor().camera.zoom;
    let Drag::Move(moving) = &mut doc.editor_mut().drag else { return };
    let mut to = wp - moving.begin;
    moving.locked = shift;
    if shift {
        (to, moving.locks) = straighten(&moving.cables, to, zoom, moving.locks);
    } else {
        moving.locks = Locks::default();
    }
    let to = keep_move(moving.held, to);
    let by = to - moving.done;
    moving.done = to;
    if by != Vec2::ZERO {
        doc.move_by(by);
    }
}

/// An arrow from one place to another, made by the same requests as a drag with the arrow tool (DRAW-071).
pub(super) fn connect<D: Document>(doc: &mut D, from: Snap, to: Snap) {
    doc.begin_step();
    let start = keep_point(from.2);
    let id = doc.begin_item(Tool::Arrow, start);
    draw_new(doc, &id, start, to.2, Some(to.2), false);
    // no smallest size: ports that are near each other get a short arrow, however far the view is zoomed out
    doc.finish_item(&id, Some((from.0, from.1)), Some((to.0, to.1)), 0.0);
    doc.editor_mut().selection = vec![id];
}

/// One end of the line `id` goes to another place, by the same requests as a drag of its end (DRAW-071).
pub(super) fn reconnect<D: Document>(doc: &mut D, id: &str, start: bool, to: Snap) {
    // where it is already: no change and no step
    if doc.attached_to(id, start).as_deref() == Some(to.0.as_str()) {
        return;
    }
    doc.begin_step();
    doc.move_end(id, start, keep_point(to.2));
    doc.attach_end(id, start, Some((to.0, to.1)));
}

/// The new item follows the pointer: a line to its anchor or in steps of 45 degrees, a shape as a square with Shift.
fn draw_new<D: Document>(doc: &mut D, id: &str, start: Pos2, wp: Pos2, snapped: Option<Pos2>, shift: bool) {
    if doc.is_line(id) {
        let end = match snapped {
            Some(p) => p,
            None if shift => lock_45(start, wp),
            None => wp,
        };
        doc.draw_line(id, start, keep_point(end));
    } else if doc.is_scribble(id) {
        let min_step = 1.5 / doc.editor().camera.zoom as f64;
        doc.draw_scribble(id, start, wp, min_step);
    } else {
        let mut d = wp - start;
        if shift {
            let m = d.x.abs().max(d.y.abs());
            d = Vec2::new(m * d.x.signum(), m * d.y.signum());
        }
        doc.draw_box(id, Rect::from_two_pos(start, keep_point(start + d)));
    }
}

pub(super) fn end_drag<D: Document>(doc: &mut D) {
    doc.editor_mut().snap_hint = None;
    match std::mem::replace(&mut doc.editor_mut().drag, Drag::None) {
        Drag::Endpoint { id, start, target, .. } => doc.attach_end(&id, start, target),
        Drag::Point(d) => points::release(doc, *d),
        Drag::Create { id, bind_start, bind_end, .. } => {
            let min = 3.0 / doc.editor().camera.zoom;
            doc.finish_item(&id, bind_start, bind_end, min);
            let ed = doc.editor_mut();
            if !ed.tool_locked && ed.tool != Tool::Draw {
                ed.tool = Tool::Select;
            }
        }
        Drag::Marquee { .. } => {
            if let Some(m) = doc.editor_mut().marquee.take() {
                let ids = doc.items_within(m);
                add_to_selection(&mut doc.editor_mut().selection, ids);
            }
        }
        Drag::Move(_) | Drag::Resize { .. } | Drag::ResizeMany { .. } => doc.finish_change(),
        _ => {}
    }
    doc.editor_mut().marquee = None;
}

pub(super) fn click<D: Document>(doc: &mut D, ui: &Ui, wp: Pos2, tol: f32, add: bool, double: bool) {
    if doc.editor().editing_text.is_some() {
        doc.commit_text(ui);
        return;
    }
    let tool = doc.editor().tool;
    match tool {
        Tool::Text => doc.type_at(wp, tol),
        Tool::Select if double => {
            // the first click of the two may have gone into a group already (DRAW-042)
            doc.restore_selection();
            // a grouped element is gone into first; its text is edited by the next one
            if doc.hit(wp, tol).is_some_and(|id| doc.enter_group(&id)) {
                return;
            }
            doc.open_at(wp, tol);
        }
        Tool::Select if !add && points::click(doc, wp) => {}
        Tool::Select => match doc.hit(wp, tol) {
            // a click on what is selected as a group goes one level in (DRAW-042)
            Some(id) => {
                if add || !doc.enter_selected_group(&id) {
                    doc.pick(&id, add);
                }
            }
            None => {
                if !add {
                    doc.clear_selection();
                }
            }
        },
        Tool::Eraser => {
            doc.begin_erase();
            doc.erase(wp, tol);
        }
        Tool::Hand => {}
        t => {
            doc.drop_item(t, keep_point(wp));
            let ed = doc.editor_mut();
            if !ed.tool_locked && t != Tool::Draw {
                ed.tool = Tool::Select;
            }
        }
    }
}
