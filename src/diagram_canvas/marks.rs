//! What is painted over a diagram, in screen coordinates: the selection box, its corner handles,
//! the round end handles of a line, the marquee, the markers of the points a connection can attach
//! to, the snap marker and the link mark. Every function takes rects and points and paints with
//! the accent colour; none knows what the diagram holds.

use super::view::View;
use eframe::egui::{Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

/// The colour of everything the editor paints over the diagram.
pub const ACCENT: Color32 = Color32::from_rgb(105, 101, 219);

/// A thin box around a selection (`r` on screen).
pub fn paint_selection_box(painter: &Painter, r: Rect) {
    painter.rect_stroke(r, CornerRadius::ZERO, Stroke::new(1.0, ACCENT), StrokeKind::Middle);
}

/// The four square resize handles on the screen points `corners`, filled with `fill` (the colour of the canvas).
pub fn paint_corner_handles(painter: &Painter, corners: [Pos2; 4], fill: Color32) {
    for c in corners {
        let hr = Rect::from_center_size(c, Vec2::splat(8.0));
        painter.rect_filled(hr, CornerRadius::same(2), fill);
        painter.rect_stroke(hr, CornerRadius::same(2), Stroke::new(1.0, ACCENT), StrokeKind::Middle);
    }
}

/// The round handle at an end `at` of a selected line: filled with the accent colour when the end
/// is attached to something, else with `fill` (the colour of the canvas).
pub fn paint_line_end_handle(painter: &Painter, at: Pos2, attached: bool, fill: Color32) {
    painter.circle_filled(at, 5.5, if attached { ACCENT } else { fill });
    painter.circle_stroke(at, 5.5, Stroke::new(1.5, ACCENT));
}

/// A point of a line that can be dragged, at the screen place `at`; the picked one is filled and larger.
pub fn paint_point_mark(painter: &Painter, at: Pos2, picked: bool, fill: Color32) {
    let r = if picked { 6.5 } else { 4.5 };
    painter.circle_filled(at, r, if picked { ACCENT } else { fill });
    painter.circle_stroke(at, r, Stroke::new(1.5, ACCENT));
}

/// The mark in the middle of a piece of a line, which a drag makes a point of.
pub fn paint_middle_mark(painter: &Painter, at: Pos2, fill: Color32) {
    painter.circle_filled(at, 3.0, fill);
    painter.circle_stroke(at, 3.0, Stroke::new(1.0, ACCENT));
}

/// The rectangle of a marquee drag (`r` on screen): a faint fill and a thin outline.
pub fn paint_marquee(painter: &Painter, r: Rect) {
    painter.rect_filled(r, CornerRadius::ZERO, ACCENT.gamma_multiply(0.1));
    painter.rect_stroke(r, CornerRadius::ZERO, Stroke::new(1.0, ACCENT), StrokeKind::Middle);
}

/// A ring on each of the screen points a connection can attach to.
pub fn paint_anchor_markers(painter: &Painter, points: impl IntoIterator<Item = Pos2>) {
    for p in points {
        painter.circle_stroke(p, 4.0, Stroke::new(1.2, ACCENT));
    }
}

/// The dot on the screen point `at` that a connection would snap to.
pub fn paint_snap_marker(painter: &Painter, at: Pos2) {
    painter.circle_filled(at, 6.0, ACCENT);
}

/// The thin line along a connection from `from` to `to` that is held straight, a little beyond both ends, with `label` at its
/// middle.
pub fn paint_straight_guide(painter: &Painter, from: Pos2, to: Pos2, label: &str, font: FontId, (text, back): (Color32, Color32)) {
    let over = (to - from).normalized() * 40.0;
    painter.line_segment([from - over, to + over], Stroke::new(1.0, ACCENT));
    let words = painter.layout_no_wrap(label.to_string(), font, text);
    let at = Rect::from_center_size(from + (to - from) / 2.0, words.size() + Vec2::new(8.0, 4.0));
    painter.rect_filled(at, CornerRadius::same(3), back);
    painter.rect_stroke(at, CornerRadius::same(3), Stroke::new(1.0, ACCENT), StrokeKind::Middle);
    painter.galley(at.min + Vec2::new(4.0, 2.0), words, text);
}

/// Screen rect of the link mark of something with world bounds `b`: on its top right corner.
pub fn link_mark_rect(view: &View, b: Rect) -> Rect {
    Rect::from_center_size(view.to_screen(Pos2::new(b.max.x, b.min.y)), Vec2::splat(18.0))
}

/// The link mark in `r` (from `link_mark_rect`): a disc of `colour` with an arrow, a little brighter while `hot` (the pointer is on it).
pub fn paint_link_mark(painter: &Painter, r: Rect, colour: Color32, hot: bool) {
    painter.circle_filled(r.center(), r.width() / 2.0, if hot { colour } else { colour.gamma_multiply(0.85) });
    painter.text(r.center(), Align2::CENTER_CENTER, "↗", FontId::proportional(12.0), Color32::WHITE);
}
