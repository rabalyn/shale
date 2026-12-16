//! How the year rings are drawn (LINK-031): the bands of the years, the lines between the months, the years and the months written
//! on them (the years on plates over the notes). Only what a few dozen shapes make, whatever the number of notes, and only when the graph is drawn at all.

use super::rings::{polar, Arranged, Ring, EMPTY_MAX, SECTOR};
use super::rings_labels::{marked, week_text, Labels, Target};
use super::rings_weeks::{detail, Detail, Week, WEEKS_FROM};
use super::Cam;
use crate::theme;
use eframe::egui::{self, Align2, FontId, Painter, Pos2, Rect, Stroke, Vec2};
use std::collections::HashSet;

/// The size of the text on the rings, in points: the same at every zoom, so it stays readable.
const TEXT: f32 = 10.5;
/// A month is written in full when its part of the circle is this wide, as its first letter when it is half of it.
pub(super) const MONTH_WIDE: f32 = 30.0;
/// The names of the months are written this far outside the outermost ring, in points.
const MONTH_GAP: f32 = 11.0;

/// The bands, the lines of the months and the months written, under the links and notes. The years come later (`draw_years`).
pub(super) fn draw(painter: &Painter, cam: Cam, a: &Arranged, lit: Option<(i32, u32)>, labels: &Labels) {
    let Some((first, last)) = a.rings.first().zip(a.rings.last()) else { return };
    let p = theme::palette();
    let middle = cam.to_screen(Vec2::ZERO);
    let at = |r: f32| r * cam.zoom;
    // from the outside in: a band, then the space inside it, so what lies inside is painted over
    for ring in a.rings.iter().rev() {
        // the ring of the year of the note pointed at or open is tinted with the accent, quietly
        let (fill, stroke) = if lit.is_some_and(|(y, _)| y == ring.year) { (p.bg_secondary.lerp_to_gamma(p.accent, 0.22), Stroke::new(1.5, p.accent.gamma_multiply(0.7))) } else { (p.bg_secondary, Stroke::new(1.0, p.border)) };
        painter.circle(middle, at(ring.outer), fill, stroke);
        painter.circle_filled(middle, at(ring.inner), p.bg_primary);
    }
    if let Some((ring, month)) = lit.and_then(|(y, m)| a.rings.iter().find(|r| r.year == y).map(|r| (r, m))) {
        month_wedge(painter, middle, cam.zoom, ring, month);
    }
    for (ring, older) in a.rings.iter().zip(a.rings.iter().skip(1)) {
        empty_years(painter, middle, cam.zoom, ring, older);
    }
    let line = Stroke::new(0.8, p.muted.gamma_multiply(0.35));
    for m in 0..12 {
        let dir = super::rings::polar(m as f32 * SECTOR, 1.0);
        let stroke = if m == 0 { Stroke::new(1.4, p.muted.gamma_multiply(0.9)) } else { line };
        painter.line_segment([middle + dir * at(first.inner), middle + dir * at(last.outer)], stroke);
    }
    calendar(painter, cam, a, &labels.out);
    months(painter, middle, month_radius(last, cam.zoom), labels);
}

/// The radius, on the screen, at which the names of the twelve months are written: outside the outermost ring (LINK-033).
pub(super) fn month_radius(outermost: &Ring, zoom: f32) -> f32 {
    outermost.outer * zoom + MONTH_GAP
}

/// Where the year of a ring is written: the middle of the line above its top, `origin` being where the middle of the rings is on the screen.
pub(super) fn year_anchor(origin: Pos2, ring: &Ring, zoom: f32) -> Pos2 {
    Pos2::new(origin.x, origin.y - (ring.outer + super::rings::PITCH * 0.5) * zoom)
}

/// The weeks and the days of the months that are wide enough on the screen (LINK-038), from the weeks the layout worked out: for every
/// ring whose months are too narrow nothing but one comparison, so a picture of many years costs nothing more.
fn calendar(painter: &Painter, cam: Cam, a: &Arranged, out: &HashSet<Target>) {
    let middle = cam.to_screen(Vec2::ZERO);
    let clip = painter.clip_rect().expand(60.0);
    for (i, (ring, weeks)) in a.rings.iter().zip(a.weeks.iter()).enumerate() {
        // how wide a month is at the inside of the ring, the same for each of its months, and the room inside the ring for numbers
        let month_px = ring.inner * cam.zoom * SECTOR;
        if month_px < WEEKS_FROM {
            continue;
        }
        let room = (ring.inner - if i == 0 { 0.0 } else { a.rings[i - 1].outer }) * cam.zoom;
        for (m, month) in weeks.iter().enumerate() {
            let (lo, hi) = super::rings::month_box(ring, m as u32);
            if !clip.intersects(Rect::from_two_pos(middle + lo * cam.zoom, middle + hi * cam.zoom)) {
                continue;
            }
            let days = month.last().map_or(28, |w| w.last);
            let ctx = MonthCal { middle, zoom: cam.zoom, ring, month: m as u32, first: m as f32 * SECTOR, days, room, detail: detail(month_px, days), out };
            month_calendar(painter, &ctx, month);
        }
    }
}

/// One month of a ring that shows its weeks: where it is on the screen, and how much of it shows.
struct MonthCal<'a> {
    middle: Pos2,
    zoom: f32,
    ring: &'a Ring,
    /// the month, 0 to 11, and the angle where it starts
    month: u32,
    first: f32,
    days: u32,
    /// the space inside the ring, in points, which the numbers are written in
    room: f32,
    detail: Detail,
    /// the labels whose click zooms out, which carry a “−” (LINK-076)
    out: &'a HashSet<Target>,
}

/// How far inside the ring a number is written, in points: the days next to it, the weeks beyond them when the days show.
pub(super) const TRACK: f32 = 7.0;
pub(super) const TRACK_NEXT: f32 = 19.0;
/// The days of a month are written in this size, a little smaller than the weeks.
const DAY_TEXT: f32 = 9.0;
/// A week is named when its share of the track is this wide, in points.
pub(super) const WEEK_NAME: f32 = 24.0;
/// A week is named with the date it starts (“W10 · 3 Mar”) when its share of the track is this wide, in points: the width of the longest
/// such label at the size of the ring text (“KW 53 · 31. Dec.”), a constant, so nothing is measured by a frame (LINK-073).
pub(super) const WEEK_DATED: f32 = 88.0;

/// How far inside a ring the days and the weeks are written, in points, when they are written at all: the days need `TRACK` and 9 points
/// more room inside the ring, the weeks come after them when the days show (LINK-038). The drawing and the hit test of the labels read it.
pub(super) struct Tracks {
    pub days: Option<f32>,
    pub weeks: Option<f32>,
}

pub(super) fn tracks(detail: Detail, room: f32) -> Tracks {
    let days = (detail.days > 0.0 && room >= TRACK + 9.0).then_some(TRACK);
    let next = if detail.days > 0.0 { TRACK_NEXT } else { TRACK };
    Tracks { days, weeks: (room >= next + 9.0).then_some(next) }
}

/// The lines between the weeks and the days, and the numbers of the weeks and the days.
fn month_calendar(painter: &Painter, m: &MonthCal, weeks: &[Week]) {
    let p = theme::palette();
    let (inner, outer) = (m.ring.inner * m.zoom, m.ring.outer * m.zoom);
    let angle = |day_start: u32| m.first + (day_start - 1) as f32 / m.days as f32 * SECTOR;
    let line = |at: f32, stroke: Stroke| painter.line_segment([m.middle + polar(at, inner), m.middle + polar(at, outer)], stroke);
    let is_week_start = |d: u32| weeks.iter().any(|w| w.first == d);
    if m.detail.days > 0.0 {
        let stroke = Stroke::new(0.5, p.muted.gamma_multiply(0.28 * m.detail.days));
        (2..=m.days).filter(|d| !is_week_start(*d)).for_each(|d| {
            line(angle(d), stroke);
        });
    }
    for w in weeks.iter().skip(1) {
        line(angle(w.first), Stroke::new(0.9, p.muted.gamma_multiply(0.5 * m.detail.weeks)));
    }
    let places = tracks(m.detail, m.room);
    if places.days.is_some() {
        for d in 1..=m.days {
            let at = m.middle + polar(m.first + (d as f32 - 0.5) / m.days as f32 * SECTOR, inner - TRACK);
            let text = marked(m.out, Target::Day { year: m.ring.year, month: m.month, day: d, days: m.days }, d.to_string());
            painter.text(at, Align2::CENTER_CENTER, text, FontId::proportional(DAY_TEXT), p.muted.gamma_multiply(m.detail.days));
        }
    }
    if let Some(track) = places.weeks {
        for w in weeks {
            let share = (w.last - w.first + 1) as f32 / m.days as f32 * SECTOR * (inner - track);
            let at = m.middle + polar(m.first + (w.first + w.last - 1) as f32 / 2.0 / m.days as f32 * SECTOR, inner - track);
            if share >= WEEK_NAME {
                let text = marked(m.out, Target::Week { year: m.ring.year, month: m.month, first: w.first, last: w.last, days: m.days, number: w.number }, week_text(w.number, m.month, w.first, share >= WEEK_DATED));
                painter.text(at, Align2::CENTER_CENTER, text, FontId::proportional(TEXT), p.muted.gamma_multiply(m.detail.weeks));
            }
        }
    }
}

/// The part of a ring that is one month, a little stronger than the tint of the ring.
fn month_wedge(painter: &Painter, middle: Pos2, zoom: f32, ring: &Ring, month: u32) {
    let color = theme::palette().accent.gamma_multiply(0.28);
    let steps = 8;
    let mut mesh = egui::Mesh::default();
    for k in 0..=steps {
        let angle = (month as f32 + k as f32 / steps as f32) * SECTOR;
        mesh.colored_vertex(middle + super::rings::polar(angle, ring.inner * zoom), color);
        mesh.colored_vertex(middle + super::rings::polar(angle, ring.outer * zoom), color);
    }
    for k in 0..steps as u32 {
        mesh.add_triangle(2 * k, 2 * k + 1, 2 * k + 2);
        mesh.add_triangle(2 * k + 1, 2 * k + 3, 2 * k + 2);
    }
    painter.add(egui::Shape::mesh(mesh));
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
fn months(painter: &Painter, middle: Pos2, radius: f32, labels: &Labels) {
    let room = radius * SECTOR;
    if room < MONTH_WIDE / 2.0 {
        return;
    }
    for (m, name) in crate::time::MONTHS_SHORT.iter().enumerate() {
        let text = if room >= MONTH_WIDE { name.to_string() } else { name[..1].to_string() };
        let text = match labels.year {
            Some(year) => marked(&labels.out, Target::Month(year, m as u32), text),
            None => text,
        };
        let at = middle + super::rings::polar((m as f32 + 0.5) * SECTOR, radius);
        painter.text(at, Align2::CENTER_CENTER, text, FontId::proportional(TEXT), theme::palette().muted);
    }
}

/// Where the year of a ring is written, and what it says.
pub(super) struct Plate {
    pub rect: Rect,
    pub year: i32,
    galley: std::sync::Arc<egui::Galley>,
}

/// Where the years are written: on the line above the top of each ring, in the space outside it, not on every ring when they are
/// close on the screen. The newest ring has one, then each one at least `apart` points above the one before; the oldest ring has one
/// too, in the place of the one before it when that is too close. A year whose plate meets `avoid` (the name of the open note) is
/// left out.
pub(super) fn year_plates(painter: &Painter, cam: Cam, rings: &[Ring], apart: f32, avoid: Option<Rect>, out: &HashSet<Target>) -> Vec<Plate> {
    let p = theme::palette();
    let middle = cam.to_screen(Vec2::ZERO);
    let mut plates: Vec<Plate> = vec![];
    for (i, ring) in rings.iter().enumerate() {
        let y = year_anchor(middle, ring, cam.zoom).y;
        let galley = painter.layout_no_wrap(marked(out, Target::Year(ring.year), ring.year.to_string()), FontId::proportional(TEXT), p.text_strong);
        let rect = Align2::CENTER_CENTER.anchor_size(Pos2::new(middle.x, y), galley.size()).expand2(Vec2::new(4.0, 1.0));
        let far = plates.last().is_none_or(|l| (l.rect.center().y - y).abs() >= apart);
        if avoid.is_some_and(|a| a.intersects(rect)) || !(far || i + 1 == rings.len() && plates.len() > 1) {
            continue;
        }
        if !far {
            plates.pop();
        }
        plates.push(Plate { rect, year: ring.year, galley });
    }
    plates
}

/// The years, over the links and the dots, each on a plate that nothing shows through; the year of the note pointed at or open in the
/// colour of the accent.
pub(super) fn draw_years(painter: &Painter, plates: &[Plate], lit_year: Option<i32>) {
    let p = theme::palette();
    for plate in plates {
        let on = lit_year == Some(plate.year);
        painter.rect(plate.rect, 3.0, p.bg_primary, Stroke::new(if on { 1.2 } else { 0.8 }, if on { p.accent } else { p.border }), egui::StrokeKind::Inside);
        let (at, color) = (plate.rect.center() - plate.galley.size() / 2.0, if on { p.accent } else { p.text_strong });
        painter.galley_with_override_text_color(at, plate.galley.clone(), color);
    }
}

/// The sticky time label at the middle of the top edge of the graph area `rect` (LINK-074), on a plate like the years.
pub(super) fn draw_sticky(painter: &Painter, rect: Rect, text: &str) {
    let p = theme::palette();
    let galley = painter.layout_no_wrap(text.to_string(), FontId::proportional(TEXT), p.text_strong);
    let plate = Align2::CENTER_TOP.anchor_size(rect.center_top() + Vec2::new(0.0, 6.0), galley.size()).expand2(Vec2::new(6.0, 2.0));
    painter.rect(plate, 3.0, p.bg_primary, Stroke::new(0.8, p.border), egui::StrokeKind::Inside);
    painter.galley_with_override_text_color(plate.center() - galley.size() / 2.0, galley, p.text_strong);
}
