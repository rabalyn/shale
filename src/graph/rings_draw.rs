//! How the year rings are drawn (LINK-031): the bands of the years, the lines between the months, the years and the months written
//! on them. Only what a few dozen shapes make, whatever the number of notes, and only when the graph is drawn at all.

use super::rings::{Arranged, Ring, EMPTY_MAX, SECTOR};
use super::Cam;
use crate::theme;
use eframe::egui::{Align2, FontId, Painter, Pos2, Rect, Stroke, Vec2};

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/// The size of the text on the rings, in points: the same at every zoom, so it stays readable.
const TEXT: f32 = 10.5;
/// Years are written on every ring that is at least this many points from the last one written.
const YEAR_APART: f32 = 14.0;
/// A month is written in full when its part of the circle is this wide, as its first letter when it is half of it.
const MONTH_WIDE: f32 = 30.0;

/// The bands, the lines of the months and the writing, under the links and notes; where each year is written, to click on.
pub(super) fn draw(painter: &Painter, cam: Cam, a: &Arranged) -> Vec<(Rect, i32)> {
    let Some((first, last)) = a.rings.first().zip(a.rings.last()) else { return vec![] };
    let p = theme::palette();
    let middle = cam.to_screen(Vec2::ZERO);
    let at = |r: f32| r * cam.zoom;
    // from the outside in: a band, then the space inside it, so what lies inside is painted over
    for ring in a.rings.iter().rev() {
        painter.circle(middle, at(ring.outer), p.bg_secondary, Stroke::new(1.0, p.border));
        painter.circle_filled(middle, at(ring.inner), p.bg_primary);
    }
    for (ring, older) in a.rings.iter().zip(a.rings.iter().skip(1)) {
        empty_years(painter, middle, cam.zoom, ring, older);
    }
    let line = Stroke::new(0.8, p.border.gamma_multiply(0.7));
    for m in 0..12 {
        let dir = super::rings::polar(m as f32 * SECTOR, 1.0);
        let stroke = if m == 0 { Stroke::new(1.4, p.muted.gamma_multiply(0.8)) } else { line };
        painter.line_segment([middle + dir * at(first.inner), middle + dir * at(last.outer)], stroke);
    }
    months(painter, middle, at(last.outer) + 11.0);
    if at(first.inner) > 46.0 {
        months(painter, middle, at(first.inner) - 11.0);
    }
    years(painter, middle, cam.zoom, &a.rings)
}

/// A thin line for each year without notes between two rings, as many as `EMPTY_MAX`, so the gap shows as a gap.
fn empty_years(painter: &Painter, middle: Pos2, zoom: f32, newer: &Ring, older: &Ring) {
    let n = older.empty_before.min(EMPTY_MAX);
    let (from, to) = (newer.outer, older.inner);
    for k in 1..=n {
        let r = from + (to - from) * k as f32 / (n + 1) as f32;
        painter.circle_stroke(middle, r * zoom, Stroke::new(0.6, theme::palette().faint.gamma_multiply(0.6)));
    }
}

/// The twelve months at `radius` (on the screen): in full when the room allows it, else a letter, else nothing.
fn months(painter: &Painter, middle: Pos2, radius: f32) {
    let room = radius * SECTOR;
    if room < MONTH_WIDE / 2.0 {
        return;
    }
    for (m, name) in MONTHS.iter().enumerate() {
        let text = if room >= MONTH_WIDE { name } else { &name[..1] };
        let at = middle + super::rings::polar((m as f32 + 0.5) * SECTOR, radius);
        painter.text(at, Align2::CENTER_CENTER, text, FontId::proportional(TEXT), theme::palette().muted);
    }
}

/// The year of a ring, on the line above its top, in the space outside the ring; not on every ring when they are close on the
/// screen: the first, and then each one far enough from the one written before.
fn years(painter: &Painter, middle: Pos2, zoom: f32, rings: &[Ring]) -> Vec<(Rect, i32)> {
    let p = theme::palette();
    let mut shown = f32::MIN;
    let mut labels = vec![];
    for ring in rings {
        let y = middle.y - (ring.outer + super::rings::PITCH * 0.5) * zoom;
        if (shown - y).abs() < YEAR_APART && shown != f32::MIN {
            continue;
        }
        shown = y;
        let at = Pos2::new(middle.x, y);
        let galley = painter.layout_no_wrap(ring.year.to_string(), FontId::proportional(TEXT), p.text_strong);
        let back = p.bg_primary.gamma_multiply(0.85);
        let rect = Align2::CENTER_CENTER.anchor_size(at, galley.size());
        painter.rect_filled(rect.expand2(Vec2::new(3.0, 0.0)), 3.0, back);
        labels.push((rect.expand2(Vec2::new(3.0, 1.0)), ring.year));
        painter.galley(rect.min, galley, p.text_strong);
    }
    labels
}
