//! The geometry of the box around a selection: its resize corners and the corners that stay fixed
//! while one is dragged (DRAW-019, DRAW-020), the marquee, and the scale factors of a resize.
//! All in world coordinates, so nothing here knows what is selected.

use eframe::egui::{Pos2, Rect};

/// How close (screen pixels) the pointer must be to a corner of the box to grab it.
pub const CORNER_HIT_PX: f32 = 9.0;

/// The box drawn around the selection `b`: `b` grown by 4 screen pixels at `zoom`.
pub fn selection_box(b: Rect, zoom: f32) -> Rect {
    b.expand(4.0 / zoom)
}

/// The four resize corners of the selection `b`: (the corner of the drawn box to grab, the opposite
/// corner of `b` that stays fixed), top left, top right, bottom left, bottom right.
pub fn resize_corners(b: Rect, zoom: f32) -> [(Pos2, Pos2); 4] {
    let be = selection_box(b, zoom);
    [(be.left_top(), b.right_bottom()), (be.right_top(), b.left_bottom()), (be.left_bottom(), b.right_top()), (be.right_bottom(), b.left_top())]
}

/// The corner of `b` that is opposite to `anchor` (the one that was grabbed).
pub fn far_corner(b: Rect, anchor: Pos2) -> Pos2 {
    Pos2::new(b.min.x + b.max.x - anchor.x, b.min.y + b.max.y - anchor.y)
}

/// The rectangle a marquee drag from `start` to `to` spans.
pub fn marquee_rect(start: Pos2, to: Pos2) -> Rect {
    Rect::from_two_pos(start, to)
}

/// The factor a dragged corner gives one axis of the resize box: how far the pointer is from the
/// fixed corner, relative to how far the grabbed corner was. Negative past the fixed corner.
pub fn box_scale(now: f32, was: f32) -> f32 {
    if was.abs() <= 0.5 {
        1.0
    } else {
        now / was
    }
}

/// `k` such that the box (`size` wide before) is at least `MIN_BOX` wide, keeping its direction.
pub fn min_scale(k: f32, size: f32) -> f32 {
    const MIN_BOX: f32 = 4.0;
    if size <= 0.5 || k.abs() * size >= MIN_BOX {
        return k;
    }
    MIN_BOX / size * if k < 0.0 { -1.0 } else { 1.0 }
}

/// A click on a unit of elements (one element, or a whole group): with `toggle` (Shift) it is added
/// to the selection, or taken from it when it is all there; otherwise it becomes the selection.
pub fn pick(selection: &mut Vec<String>, unit: Vec<String>, toggle: bool) {
    if !toggle {
        *selection = unit;
    } else if unit.iter().all(|id| selection.contains(id)) {
        selection.retain(|id| !unit.contains(id));
    } else {
        add(selection, unit);
    }
}

/// Adds what is not yet selected.
pub fn add(selection: &mut Vec<String>, ids: Vec<String>) {
    for id in ids {
        if !selection.contains(&id) {
            selection.push(id);
        }
    }
}
