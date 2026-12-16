//! The labels of the year rings as things to click and to read (LINK-073 to LINK-076): what a label says (a week with the date it
//! starts), what a click on it zooms to (`Target`), which labels carry a "−" because their click zooms out, and the sticky label at
//! the top edge that says where the view is in time. What depends on where the view is (`Labels`) is worked out when the view
//! moves and never by an idle frame (PERF-013, #1104); the drawing in `rings_draw` only reads it.

use super::rings::{month_at, month_box, span_box, Arranged, Ring, SECTOR};
use super::rings_draw::{month_radius, tracks, year_anchor, MONTH_WIDE, WEEK_NAME};
use super::rings_weeks::{detail, level, Level, DAYS_FROM, FADE, WEEKS_FROM};
use super::{Cam, GraphClick, GraphFilter, GraphView, FIT_NEAR};
use crate::i18n::{tr, tr_args};
use eframe::egui::{self, Pos2, Rect, Vec2};
use std::collections::HashSet;
use std::f32::consts::TAU;

/// A label is hit within this many points of the line it is written on, across it.
const HALF: f32 = 6.5;

/// What a label of the rings zooms to when it is clicked (LINK-075). The months are 0 to 11, the days 1-based.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Target {
    /// the ring of a year
    Year(i32),
    /// one month of the ring of a year
    Month(i32, u32),
    /// the part of a week that lies in a month: its days `first` to `last` of a month of `days` days
    Week { year: i32, month: u32, first: u32, last: u32, days: u32, number: u32 },
    /// one day of a month of `days` days
    Day { year: i32, month: u32, day: u32, days: u32 },
}

impl Target {
    /// The year of the ring the label is on.
    pub(super) fn year(self) -> i32 {
        match self {
            Target::Year(year) | Target::Month(year, _) | Target::Week { year, .. } | Target::Day { year, .. } => year,
        }
    }

    /// The corners of the box the view fits for this target, in the ring `ring` (the ring of `self.year()`).
    pub(super) fn bbox(self, ring: &Ring) -> (Vec2, Vec2) {
        match self {
            Target::Year(_) => (Vec2::splat(-ring.outer), Vec2::splat(ring.outer)),
            Target::Month(_, month) => month_box(ring, month),
            Target::Week { month, first, last, days, .. } => span_box(ring, month, days, first, last),
            Target::Day { month, day, days, .. } => span_box(ring, month, days, day, day),
        }
    }

    /// What the target is called in a tooltip: "2025", "December 2025", "W50 · 7 Dec", "15 December 2025".
    fn what(self) -> String {
        match self {
            Target::Year(year) => year.to_string(),
            Target::Month(year, month) => format!("{} {year}", month_long(month)),
            Target::Week { month, first, number, .. } => week_text(number, month, first, true),
            Target::Day { year, month, day, .. } => tr_args("graph-label-day", &[("day", &day.to_string()), ("month", &month_long(month)), ("year", &year.to_string())]),
        }
    }
}

/// The short name of a month (`month` 0 to 11) in the language of the window.
pub(super) fn month_short(month: u32) -> String {
    match month {
        0 => tr("graph-month-short-1"),
        1 => tr("graph-month-short-2"),
        2 => tr("graph-month-short-3"),
        3 => tr("graph-month-short-4"),
        4 => tr("graph-month-short-5"),
        5 => tr("graph-month-short-6"),
        6 => tr("graph-month-short-7"),
        7 => tr("graph-month-short-8"),
        8 => tr("graph-month-short-9"),
        9 => tr("graph-month-short-10"),
        10 => tr("graph-month-short-11"),
        _ => tr("graph-month-short-12"),
    }
}

/// The full name of a month (`month` 0 to 11) in the language of the window.
pub(super) fn month_long(month: u32) -> String {
    match month {
        0 => tr("graph-month-long-1"),
        1 => tr("graph-month-long-2"),
        2 => tr("graph-month-long-3"),
        3 => tr("graph-month-long-4"),
        4 => tr("graph-month-long-5"),
        5 => tr("graph-month-long-6"),
        6 => tr("graph-month-long-7"),
        7 => tr("graph-month-long-8"),
        8 => tr("graph-month-long-9"),
        9 => tr("graph-month-long-10"),
        10 => tr("graph-month-long-11"),
        _ => tr("graph-month-long-12"),
    }
}

/// What a week label says (LINK-073): the week's number, and with `dated` also the date the part of the week in this month starts on,
/// "W50 · 7 Dec" ("KW 50 · 7. Dez."); else only "W50". `month` is 0 to 11, `first` the first day of the part in that month.
pub(super) fn week_text(number: u32, month: u32, first: u32, dated: bool) -> String {
    let number = number.to_string();
    if dated {
        tr_args("graph-week-dated", &[("number", &number), ("day", &first.to_string()), ("month", &month_short(month))])
    } else {
        tr_args("graph-week-short", &[("number", &number)])
    }
}

/// A label's text with the "−" in front of it when its click zooms out (LINK-076).
pub(super) fn marked(out: &HashSet<Target>, target: Target, text: String) -> String {
    if out.contains(&target) {
        tr_args("graph-label-out", &[("label", &text)])
    } else {
        text
    }
}

/// The text of the sticky label (LINK-074): "2025 · December · W50", the week only when there is one.
pub(super) fn sticky_text(year: i32, month: u32, week: Option<u32>) -> String {
    let (year, month) = (year.to_string(), month_long(month));
    match week {
        Some(number) => {
            let week = tr_args("graph-week-short", &[("number", &number.to_string())]);
            tr_args("graph-sticky-week", &[("year", &year), ("month", &month), ("week", &week)])
        }
        None => tr_args("graph-sticky", &[("year", &year), ("month", &month)]),
    }
}

/// The day (1-based) of a month of `days` days that the point at `angle` (clockwise from the top, 0 to the full circle) is in.
pub(super) fn day_at(angle: f32, month: u32, days: u32) -> u32 {
    (((angle - month as f32 * SECTOR) / SECTOR * days as f32) as u32 + 1).clamp(1, days.max(1))
}

/// What depends on where the view is: the sticky label and the labels that carry a "−". Worked out when the view changes.
#[derive(Default)]
pub(super) struct Labels {
    /// what the labels were worked out for
    key: Option<Key>,
    /// the sticky label at the top edge, when the labels of the ring under the middle of the view are off the screen (LINK-074)
    pub(super) sticky: Option<String>,
    /// the labels whose click zooms out (LINK-076)
    pub(super) out: HashSet<Target>,
    /// the year the twelve month names outside the rings belong to: the ring under the middle of the view, else the newest (LINK-075)
    pub(super) year: Option<i32>,
    /// raised when the rings are arranged again, so the labels are worked out again
    pub(super) generation: u64,
    /// how often the labels were worked out (the tests count it)
    #[cfg(test)]
    pub(super) made: usize,
}

/// Where the view was when the labels were worked out.
#[derive(Clone, PartialEq)]
struct Key {
    offset: Vec2,
    zoom: f32,
    rect: Rect,
    generation: u64,
    /// the language of the window: the texts are made again when it changes (LINK-074)
    language: String,
}

impl Labels {
    fn clear(&mut self) {
        self.key = None;
        self.sticky = None;
        self.out.clear();
        self.year = None;
    }
}

impl GraphView {
    /// Work the sticky label and the "−" labels out when the view moved, the area changed or the rings were arranged again; a frame in
    /// which none of these happened compares four values and does nothing else (PERF-013).
    pub(super) fn refresh_labels(&mut self, rect: Rect) {
        if self.rings.is_none() {
            self.labels.clear();
            return;
        }
        let language = crate::i18n::language_tag();
        let key = Key { offset: self.offset, zoom: self.zoom, rect, generation: self.labels.generation, language };
        if self.labels.key.as_ref() == Some(&key) {
            return;
        }
        let (out, year, sticky) = self.label_facts(rect);
        self.labels.key = Some(key);
        self.labels.out = out;
        self.labels.year = year;
        self.labels.sticky = sticky;
        #[cfg(test)]
        {
            self.labels.made += 1;
        }
    }

    /// The labels that zoom out, the year of the month names and the sticky text, for the view as it is now in `rect`.
    fn label_facts(&self, rect: Rect) -> (HashSet<Target>, Option<i32>, Option<String>) {
        let Some(a) = &self.rings else { return Default::default() };
        let zoom = self.zoom;
        let origin = rect.center() + self.offset;
        // the point of the graph at the middle of the graph area
        let centre = -self.offset / zoom;
        let under = month_at(&a.rings, centre);
        let year = under.map(|(year, _)| year).or_else(|| a.rings.first().map(|r| r.year));
        // the zoom a click fits is the one the move to it ends at (`fit`), so the marker says what the click will do
        let zooms_out = |target: Target, ring: &Ring| self.target_zoom(rect, target, ring) < zoom - FIT_NEAR;
        let mut out = HashSet::new();
        for ring in &a.rings {
            let target = Target::Year(ring.year);
            if zooms_out(target, ring) {
                out.insert(target);
            }
        }
        if let Some(ring) = year.and_then(|y| a.rings.iter().find(|r| r.year == y)) {
            for month in 0..12 {
                let target = Target::Month(ring.year, month);
                if zooms_out(target, ring) {
                    out.insert(target);
                }
            }
        }
        let clip = rect.expand(60.0);
        for (i, (ring, weeks)) in a.rings.iter().zip(a.weeks.iter()).enumerate() {
            let month_px = ring.inner * zoom * SECTOR;
            if month_px < WEEKS_FROM {
                continue;
            }
            let room = (ring.inner - if i == 0 { 0.0 } else { a.rings[i - 1].outer }) * zoom;
            for (m, month) in weeks.iter().enumerate() {
                let (lo, hi) = month_box(ring, m as u32);
                if !clip.intersects(Rect::from_two_pos(origin + lo * zoom, origin + hi * zoom)) {
                    continue;
                }
                let days = month.last().map_or(28, |w| w.last);
                let places = tracks(detail(month_px, days), room);
                if places.weeks.is_some() {
                    for w in month {
                        let target = Target::Week { year: ring.year, month: m as u32, first: w.first, last: w.last, days, number: w.number };
                        if zooms_out(target, ring) {
                            out.insert(target);
                        }
                    }
                }
                if places.days.is_some() {
                    for day in 1..=days {
                        let target = Target::Day { year: ring.year, month: m as u32, day, days };
                        if zooms_out(target, ring) {
                            out.insert(target);
                        }
                    }
                }
            }
        }
        let sticky = under.and_then(|(y, month)| {
            let (i, ring) = a.rings.iter().enumerate().find(|(_, r)| r.year == y)?;
            // the labels of the ring are in view while the place of its year is
            if rect.contains(year_anchor(origin, ring, zoom)) {
                return None;
            }
            let week = (level(ring.inner * zoom * SECTOR) != Level::None).then(|| week_number_at(a, i, month, centre)).flatten();
            Some(sticky_text(y, month, week))
        });
        (out, year, sticky)
    }

    /// The zoom a click on the label of `target` (on `ring`) moves the view to: the fit of its box (`box_zoom`, the one rule of the move and of
    /// the "−"). A week or a day label only shows at its level's zoom, so its click goes at least to the zoom where that level shows at full
    /// strength for the ring, and never below the zoom now: it never zooms out (LINK-075). A year or a month keeps the plain fit.
    pub(super) fn target_zoom(&self, rect: Rect, target: Target, ring: &Ring) -> f32 {
        let most = self.zoom_range().1;
        let fit = self.box_zoom(rect, target.bbox(ring), 16.0, 10.0, most);
        let month_px = match target {
            Target::Week { .. } => WEEKS_FROM * (1.0 + FADE),
            Target::Day { days, .. } => DAYS_FROM * (1.0 + FADE) * days as f32,
            Target::Year(_) | Target::Month(..) => return fit,
        };
        fit.max(month_px / (ring.inner * SECTOR)).max(self.zoom).min(most)
    }

    /// The label under the screen point `p`, if one is written there (LINK-075): a year on its plate, a month name outside the rings,
    /// a week or a day number inside a ring. The places are the ones `rings_draw` writes them at.
    pub(super) fn label_at(&self, cam: Cam, p: Pos2) -> Option<Target> {
        if let Some((_, year)) = self.year_labels.iter().find(|(r, _)| r.contains(p)) {
            return Some(Target::Year(*year));
        }
        let a = self.rings.as_ref()?;
        let from_middle = p - cam.center;
        let r = from_middle.length();
        let angle = from_middle.x.atan2(-from_middle.y).rem_euclid(TAU);
        let month = ((angle / SECTOR) as u32).min(11);
        if let (Some(last), Some(year)) = (a.rings.last(), self.labels.year) {
            let radius = month_radius(last, cam.zoom);
            if radius * SECTOR >= MONTH_WIDE / 2.0 && (r - radius).abs() <= HALF {
                return Some(Target::Month(year, month));
            }
        }
        for (i, ring) in a.rings.iter().enumerate() {
            let inner = ring.inner * cam.zoom;
            let month_px = inner * SECTOR;
            if month_px < WEEKS_FROM {
                continue;
            }
            let weeks = &a.weeks[i][month as usize];
            let Some(days) = weeks.last().map(|w| w.last) else { continue };
            let room = (ring.inner - if i == 0 { 0.0 } else { a.rings[i - 1].outer }) * cam.zoom;
            let places = tracks(detail(month_px, days), room);
            let day = day_at(angle, month, days);
            if places.days.is_some_and(|track| (r - (inner - track)).abs() <= HALF) {
                return Some(Target::Day { year: ring.year, month, day, days });
            }
            if let Some(track) = places.weeks.filter(|track| (r - (inner - track)).abs() <= HALF) {
                let w = weeks.iter().find(|w| w.first <= day && day <= w.last)?;
                let share = (w.last - w.first + 1) as f32 / days as f32 * SECTOR * (inner - track);
                if share >= WEEK_NAME {
                    return Some(Target::Week { year: ring.year, month, first: w.first, last: w.last, days, number: w.number });
                }
            }
        }
        None
    }

    /// What the pointer over a label says (LINK-075, LINK-076): "Zoom to W50 · 7 Dec", "Zoom out to 2025", and for a month that the
    /// filter is not focused on yet what the click does, "Show only December 2025" (LINK-039).
    pub(super) fn label_hint(&self, target: Target) -> String {
        if let Target::Month(year, month) = target {
            if self.filter.focus != Some((year, month + 1)) {
                return tr_args("graph-month-only", &[("month", &month_long(month)), ("year", &year.to_string())]);
            }
        }
        let what = target.what();
        if self.labels.out.contains(&target) {
            tr_args("graph-label-zoom-out", &[("what", &what)])
        } else {
            tr_args("graph-label-zoom", &[("what", &what)])
        }
    }

    /// A click on a label (LINK-075). A month not yet focused on is a change of the filter (LINK-039), which the window gives back and
    /// whose change of focus starts the move; everything else is one smooth move of the view to the target, started here, then rest.
    pub(super) fn label_click(&mut self, ctx: &egui::Context, target: Target) -> Option<GraphClick> {
        if let Target::Month(year, month) = target {
            if self.filter.focus != Some((year, month + 1)) {
                return Some(GraphClick::Filter(GraphFilter { focus: Some((year, month + 1)), ..self.filter.clone() }));
            }
        }
        self.fit_to = Some(target);
        self.auto_fit = true;
        self.glide = None;
        ctx.request_repaint();
        None
    }
}

/// The number of the week the graph point `at` is in, in month `month` of ring `i`.
fn week_number_at(a: &Arranged, i: usize, month: u32, at: Vec2) -> Option<u32> {
    let weeks = &a.weeks[i][month as usize];
    let days = weeks.last()?.last;
    let day = day_at(at.x.atan2(-at.y).rem_euclid(TAU), month, days);
    weeks.iter().find(|w| w.first <= day && day <= w.last).map(|w| w.number)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// puts this thread's language back, also when an assertion fails
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            crate::i18n::select("en");
        }
    }

    // spec: LINK-073
    #[test]
    fn link_073_a_week_label_is_the_number_and_the_day_and_month_its_part_starts_on() {
        let _restore = Restore;
        crate::i18n::select("en");
        assert_eq!(week_text(50, 11, 7, true), "W50 · 7 Dec");
        assert_eq!(week_text(50, 11, 7, false), "W50");
        // the part of a week that goes on from the month before starts on the 1st of its own month
        assert_eq!(week_text(1, 0, 1, true), "W1 · 1 Jan");
        crate::i18n::select("de");
        assert_eq!(week_text(50, 11, 7, true), "KW 50 · 7. Dez.");
        assert_eq!(week_text(50, 11, 7, false), "KW50");
    }

    // spec: LINK-074
    #[test]
    fn link_074_the_sticky_text_names_year_month_and_the_week_when_there_is_one() {
        let _restore = Restore;
        crate::i18n::select("en");
        assert_eq!(sticky_text(2025, 11, Some(50)), "2025 · December · W50");
        assert_eq!(sticky_text(2025, 11, None), "2025 · December");
        crate::i18n::select("de");
        assert_eq!(sticky_text(2025, 11, Some(50)), "2025 · Dezember · KW50");
    }

    // spec: LINK-076
    #[test]
    fn link_076_a_label_with_the_marker_says_minus_and_a_label_without_is_unchanged() {
        let _restore = Restore;
        crate::i18n::select("en");
        let mut out = HashSet::new();
        out.insert(Target::Year(2025));
        assert_eq!(marked(&out, Target::Year(2025), "2025".into()), "− 2025");
        assert_eq!(marked(&out, Target::Year(2024), "2024".into()), "2024");
        assert_eq!(marked(&out, Target::Month(2025, 2), "Mar".into()), "Mar");
    }

    // spec: LINK-075
    #[test]
    fn link_075_the_day_of_an_angle_and_the_box_of_a_target() {
        // March has 31 days: the first third of a day after the start of the month is day 1, the end is day 31
        let start = 2.0 * SECTOR;
        assert_eq!(day_at(start + 0.001, 2, 31), 1);
        assert_eq!(day_at(start + SECTOR * 0.5, 2, 31), 16);
        assert_eq!(day_at(start + SECTOR - 0.0001, 2, 31), 31);
        assert_eq!(day_at(start - 0.01, 2, 31), 1, "a hair before the month is still its first day");
        let ring = Ring { year: 2025, inner: 100.0, outer: 114.0, empty_before: 0 };
        let (lo, hi) = Target::Year(2025).bbox(&ring);
        assert_eq!((lo, hi), (Vec2::splat(-114.0), Vec2::splat(114.0)), "the ring of a year: its whole disc");
        let week = Target::Week { year: 2025, month: 2, first: 3, last: 9, days: 31, number: 10 };
        let day = Target::Day { year: 2025, month: 2, day: 3, days: 31 };
        assert!(week.bbox(&ring).1.x - week.bbox(&ring).0.x >= day.bbox(&ring).1.x - day.bbox(&ring).0.x - 0.01, "a week holds its days");
        assert_eq!((week.year(), day.year(), Target::Month(2024, 1).year()), (2025, 2025, 2024));
    }
}
