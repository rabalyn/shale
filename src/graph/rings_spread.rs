//! Notes in the slices of the year rings (LINK-056, #1136): when a ring shows its weeks or its days (the width rule of LINK-038), the notes
//! of a slice spread across it in a small grid, so each note of a day is visible in its day and each note of a week in its week. The places
//! are worked out here from the calendar and the places `rings::arrange` made (the pile of LINK-032), by pure functions; the places are
//! worked out when the zoom crosses a level (none, weeks, days) of any ring or the graph changes, never in a frame inside a level.

use super::rings::{civil, polar, Arranged, Ring, SECTOR};
use super::rings_weeks::{level, Level, Week, DAYS_FROM, WEEKS_FROM};
use super::GraphView;
use eframe::egui::Vec2;

/// A cell of the grid is this many points wide on the screen at the zoom where its level starts, and wider the closer one zooms in.
const CELL_PX: f32 = 12.0;
/// The move to the new places is this many frames, one smooth move (like the follow move, LINK-040), then rest.
const MOVE_STEPS: u32 = 10;

/// The size of a grid cell in graph units for a ring that starts at `inner` and shows `level`: `CELL_PX` at the width where the level
/// starts. Never zero.
pub fn cell_size(inner: f32, level: Level) -> f32 {
    let from = match level {
        Level::None => return CELL_PX,
        Level::Weeks => WEEKS_FROM,
        Level::Days => 31.0 * DAYS_FROM,
    };
    (CELL_PX * inner * SECTOR / from).max(f32::EPSILON)
}

/// The days of a month (first and last, 1-based) of the slice a note of the day `day` lies in: the day itself, or its calendar week as far as it
/// lies in the month.
pub fn slice_of(level: Level, day: u32, weeks: &[Week]) -> (u32, u32) {
    match level {
        Level::None | Level::Days => (day, day),
        Level::Weeks => weeks.iter().find(|w| w.first <= day && day <= w.last).map_or((day, day), |w| (w.first, w.last)),
    }
}

/// How many columns (along the ring) and rows (across it) the `n` notes of a slice take, when `cols_fit` columns and `rows_fit` rows fit
/// in it: the columns first, then rows; when the rows do not fit, as many columns as the rows need (the notes then lie closer than a cell).
pub fn grid(n: usize, cols_fit: usize, rows_fit: usize) -> (usize, usize) {
    let cols = n.min(cols_fit.max(1)).max(1);
    let rows = n.div_ceil(cols);
    if rows > rows_fit.max(1) {
        let cols = n.div_ceil(rows_fit.max(1));
        // no row stays empty: the columns the rows need may need fewer rows than fit
        (cols, n.div_ceil(cols))
    } else {
        (cols, rows)
    }
}

/// The level of every ring at `zoom`: the rule of [`level`] for the width of a month at the inner edge of the ring, as the drawing has it.
fn levels(rings: &[Ring], zoom: f32) -> impl Iterator<Item = Level> + '_ {
    rings.iter().map(move |r| level(r.inner * zoom * SECTOR))
}

/// A dated note of a ring that shows weeks or days: its ring (the index in `Arranged::rings`), month (0 to 11) and slice (first day of it).
struct Member {
    ring: usize,
    month: usize,
    first: u32,
    last: u32,
    at: usize,
}

impl Member {
    fn slice(&self) -> (usize, usize, u32) {
        (self.ring, self.month, self.first)
    }
}

/// Where the notes lie at the `levels` of the rings: `base` are the places of `rings::arrange` and stay for the notes of a ring that shows
/// no weeks, for the open note and for the notes without a date. The others: the notes of a slice, in the order of their keys, fill a grid
/// across the slice (columns along the ring by angle, rows across it by the radial width of the ring), each at the middle of its cell.
/// `items` are the key and the day of every note (the same as for `arrange`).
pub fn places(items: &[(&str, Option<i64>)], center: Option<usize>, a: &Arranged, levels: &[Level], base: &[Vec2]) -> Vec<Vec2> {
    let mut out = base.to_vec();
    let mut members: Vec<Member> = vec![];
    for (at, (_, day)) in items.iter().enumerate().filter(|(i, _)| Some(*i) != center) {
        let Some(day) = day else { continue };
        let (year, month, dom, _) = civil(*day);
        let Some(ring) = a.rings.iter().position(|r| r.year == year) else { continue };
        let level = levels.get(ring).copied().unwrap_or_default();
        if level == Level::None {
            continue;
        }
        let (first, last) = slice_of(level, dom, &a.weeks[ring][month as usize]);
        members.push(Member { ring, month: month as usize, first, last, at });
    }
    members.sort_by(|x, y| x.slice().cmp(&y.slice()).then_with(|| items[x.at].0.cmp(items[y.at].0)));
    for chunk in members.chunk_by(|x, y| x.slice() == y.slice()) {
        let head = &chunk[0];
        let ring = &a.rings[head.ring];
        let days = a.weeks[head.ring][head.month].last().map_or(28, |w| w.last) as f32;
        let start = head.month as f32 * SECTOR + (head.first - 1) as f32 / days * SECTOR;
        let end = head.month as f32 * SECTOR + head.last as f32 / days * SECTOR;
        let cell = cell_size(ring.inner, levels[head.ring]);
        let cols_fit = (((end - start) * ring.inner / cell).floor() as usize).max(1);
        let rows_fit = (((ring.outer - ring.inner) / cell).floor() as usize).max(1);
        let (cols, rows) = grid(chunk.len(), cols_fit, rows_fit);
        for (k, m) in chunk.iter().enumerate() {
            let (row, col) = (k / cols, k % cols);
            let angle = start + (col as f32 + 0.5) / cols as f32 * (end - start);
            let radius = ring.inner + (row as f32 + 0.5) / rows as f32 * (ring.outer - ring.inner);
            out[m.at] = polar(angle, radius);
        }
    }
    out
}

/// What the graph keeps of the spread: the level of each ring the places were worked out for, the places of the pile and of the slices, and
/// the move from one to the other.
#[derive(Debug, Default)]
pub(super) struct Spread {
    levels: Vec<Level>,
    /// the places `rings::arrange` made
    base: Vec<Vec2>,
    /// the places for `levels`
    target: Vec<Vec2>,
    /// where the move started
    from: Vec<Vec2>,
    /// frames of the move to go
    left: u32,
    /// how many times the places were worked out (the tests count it)
    #[cfg(test)]
    pub made: u32,
}

impl Spread {
    /// One frame of the move; whether it goes on. It ends exactly on the places.
    fn advance(&mut self, pos: &mut [Vec2]) -> bool {
        if pos.len() != self.target.len() {
            self.left = 0;
        }
        if self.left == 0 {
            return false;
        }
        self.left -= 1;
        if self.left == 0 {
            pos.copy_from_slice(&self.target);
            return false;
        }
        let t = 1.0 - self.left as f32 / MOVE_STEPS as f32;
        let ease = t * t * (3.0 - 2.0 * t);
        for ((p, from), to) in pos.iter_mut().zip(&self.from).zip(&self.target) {
            *p = *from + (*to - *from) * ease;
        }
        true
    }

    /// Whether the move to the places is going on.
    #[cfg(test)]
    pub fn moving(&self) -> bool {
        self.left > 0
    }

    /// The places the notes move to, or lie at.
    #[cfg(test)]
    pub fn target(&self) -> &[Vec2] {
        &self.target
    }
}

impl GraphView {
    /// The places of the pile have just been worked out (`self.pos`, `arrange_rings`): work out the places of the slices for the zoom of
    /// now and take them at once, as the graph changed anyway, no move.
    pub(super) fn respread(&mut self) {
        let Some(a) = &self.rings else {
            self.spread.left = 0;
            return;
        };
        let s = &mut self.spread;
        s.levels.clear();
        s.levels.extend(levels(&a.rings, self.zoom));
        s.base.clone_from(&self.pos);
        let items: Vec<(&str, Option<i64>)> = self.nodes.iter().map(|n| (n.key.as_str(), n.day)).collect();
        s.target = places(&items, self.center, a, &s.levels, &s.base);
        #[cfg(test)]
        {
            s.made += 1;
        }
        s.left = 0;
        self.pos.clone_from(&s.target);
    }

    /// One frame of the spread (LINK-056): when a ring crossed a level at the zoom of now, the places are worked out again and a move to
    /// them starts; the move goes on a step a frame and rests. A frame inside the levels compares each ring's level and works nothing out.
    /// Whether the move goes on, so the frame asks for another one.
    pub(super) fn spread_step(&mut self) -> bool {
        let Some(a) = &self.rings else { return false };
        let s = &mut self.spread;
        let changed = a.rings.len() != s.levels.len() || levels(&a.rings, self.zoom).zip(s.levels.iter()).any(|(now, was)| now != *was);
        if changed {
            s.levels.clear();
            s.levels.extend(levels(&a.rings, self.zoom));
            let items: Vec<(&str, Option<i64>)> = self.nodes.iter().map(|n| (n.key.as_str(), n.day)).collect();
            s.target = places(&items, self.center, a, &s.levels, &s.base);
            #[cfg(test)]
            {
                s.made += 1;
            }
            s.from.clone_from(&self.pos);
            s.left = if s.target == self.pos { 0 } else { MOVE_STEPS };
        }
        s.advance(&mut self.pos)
    }
}

#[cfg(test)]
mod tests {
    use super::super::rings::{arrange, month_at};
    use super::*;
    use crate::time::days_from_civil;
    use std::f32::consts::TAU;

    fn day(y: i32, m: u32, d: u32) -> Option<i64> {
        Some(days_from_civil(y, m, d))
    }

    fn angle(p: Vec2) -> f32 {
        p.x.atan2(-p.y).rem_euclid(TAU)
    }

    /// The pile of `arrange` and the places at `level` for every ring.
    fn both(items: &[(&str, Option<i64>)], center: Option<usize>, level: Level) -> (Arranged, Vec<Vec2>) {
        let a = arrange(items, center, &[], None, true);
        let out = places(items, center, &a, &vec![level; a.rings.len()], &a.pos);
        (a, out)
    }

    // spec: LINK-056
    #[test]
    fn link_056_a_slice_is_the_day_or_the_week_of_the_note_cut_at_the_month_border() {
        let weeks = crate::graph::rings_weeks::month_weeks(2024, 12, true);
        assert_eq!(slice_of(Level::Days, 15, &weeks), (15, 15));
        assert_eq!(slice_of(Level::None, 15, &weeks), (15, 15));
        assert_eq!(slice_of(Level::Weeks, 1, &weeks), (1, 1), "1 December 2024 is a Sunday: a week of its own in the month");
        assert_eq!(slice_of(Level::Weeks, 2, &weeks), (2, 8));
        assert_eq!(slice_of(Level::Weeks, 8, &weeks), (2, 8));
        assert_eq!(slice_of(Level::Weeks, 31, &weeks), (30, 31), "the last week is cut at the end of the month");
    }

    // spec: LINK-056
    #[test]
    fn link_056_a_grid_fills_columns_first_then_rows_and_takes_more_columns_when_the_rows_do_not_fit() {
        assert_eq!(grid(1, 3, 3), (1, 1));
        assert_eq!(grid(2, 3, 3), (2, 1), "along the ring first");
        assert_eq!(grid(5, 3, 3), (3, 2));
        assert_eq!(grid(7, 1, 3), (3, 3), "one column fits, three rows fit: the rest takes more columns");
        assert_eq!(grid(10, 0, 0), (10, 1), "a slice has at least one cell");
        for n in 1..40 {
            for (c, r) in [(1, 1), (2, 5), (4, 2), (9, 9)] {
                let (cols, rows) = grid(n, c, r);
                assert!(cols * rows >= n && (rows - 1) * cols < n, "{n} notes in {cols} x {rows}");
            }
        }
    }

    // spec: LINK-056
    #[test]
    fn link_056_a_cell_is_as_wide_as_a_note_where_its_level_starts_and_grows_with_the_ring() {
        let (weeks, days) = (cell_size(100.0, Level::Weeks), cell_size(100.0, Level::Days));
        assert!((weeks * WEEKS_FROM / (100.0 * SECTOR) - CELL_PX).abs() < 1e-3, "at the zoom where the weeks start a cell is {CELL_PX} points");
        assert!((days * 31.0 * DAYS_FROM / (100.0 * SECTOR) - CELL_PX).abs() < 1e-3);
        assert!(days < weeks, "the days start further in: a cell is smaller in graph units");
        assert!(cell_size(200.0, Level::Days) > days && cell_size(1.0, Level::None) > 0.0);
    }

    // spec: LINK-056
    #[test]
    fn link_056_with_no_level_nobody_moves_and_notes_without_a_date_and_the_open_note_never_do() {
        let items = [("open", day(2024, 5, 5)), ("a", day(2024, 5, 5)), ("b", day(2024, 5, 5)), ("u", None)];
        let (a, none) = both(&items, Some(0), Level::None);
        assert_eq!(none, a.pos);
        let (a, days) = both(&items, Some(0), Level::Days);
        assert_eq!(days[0], a.pos[0], "the open note is in the middle");
        assert_eq!(days[3], a.pos[3], "an undated note stays on the spiral");
        assert_ne!(days[1], a.pos[1]);
    }

    // spec: LINK-056
    #[test]
    fn link_056_at_the_level_of_days_the_notes_of_a_day_lie_inside_its_day_slice_and_spread_over_the_ring() {
        // one day with many notes: 5 June 2024 in a ring that has other notes too
        let mut items: Vec<(String, Option<i64>)> = (0..12).map(|i| (format!("n{i:02}"), day(2024, 6, 5))).collect();
        items.push(("early".into(), day(2024, 6, 4)));
        items.push(("late".into(), day(2024, 6, 6)));
        items.push(("old".into(), day(2023, 6, 5)));
        let refs: Vec<(&str, Option<i64>)> = items.iter().map(|(k, d)| (k.as_str(), *d)).collect();
        let (a, out) = both(&refs, None, Level::Days);
        let ring = a.rings[0];
        let (start, end) = (5.0 * SECTOR + 4.0 / 30.0 * SECTOR, 5.0 * SECTOR + 5.0 / 30.0 * SECTOR);
        for p in &out[..12] {
            assert!(angle(*p) >= start - 1e-4 && angle(*p) <= end + 1e-4, "inside the slice of the 5th: {} not in {start}..{end}", angle(*p));
            assert!(p.length() > ring.inner && p.length() < ring.outer, "inside the ring");
            assert_eq!(month_at(&a.rings, *p), Some((2024, 5)));
        }
        let distinct: std::collections::BTreeSet<(i32, i32)> = out[..12].iter().map(|p| ((p.x * 100.0) as i32, (p.y * 100.0) as i32)).collect();
        assert_eq!(distinct.len(), 12, "every note of the day has a place of its own");
        // the neighbours' days are before and after the slice, and the older ring keeps its own notes
        assert!(angle(out[12]) < start && angle(out[13]) > end);
        assert_eq!(month_at(&a.rings, out[14]), Some((2023, 5)));
        assert!(out[14].length() > ring.outer, "the ring of 2023 lies outside");
    }

    // spec: LINK-056
    #[test]
    fn link_056_at_the_level_of_weeks_the_notes_of_a_week_lie_inside_its_week_slice() {
        // the week of 2 to 8 December 2024 (Monday first) and the one after it
        let items = [("a", day(2024, 12, 2)), ("b", day(2024, 12, 5)), ("c", day(2024, 12, 8)), ("d", day(2024, 12, 9)), ("e", day(2024, 12, 9))];
        let (a, out) = both(&items, None, Level::Weeks);
        let slice = |first: u32, last: u32| (11.0 * SECTOR + (first - 1) as f32 / 31.0 * SECTOR, 11.0 * SECTOR + last as f32 / 31.0 * SECTOR);
        let (s, e) = slice(2, 8);
        for p in &out[..3] {
            assert!(angle(*p) >= s - 1e-4 && angle(*p) <= e + 1e-4, "{} in {s}..{e}", angle(*p));
        }
        let (s2, e2) = slice(9, 15);
        for p in &out[3..] {
            assert!(angle(*p) >= s2 - 1e-4 && angle(*p) <= e2 + 1e-4);
        }
        assert!(out[..3].iter().all(|p| out[3..].iter().all(|q| angle(*p) < angle(*q))), "the weeks go clockwise");
        let ring = a.rings[0];
        assert!(out.iter().all(|p| p.length() > ring.inner && p.length() < ring.outer));
    }

    // spec: LINK-056
    #[test]
    fn link_056_the_places_do_not_depend_on_the_order_of_the_notes_only_on_their_keys() {
        let items = [("b", day(2024, 3, 3)), ("a", day(2024, 3, 3)), ("c", day(2024, 3, 3))];
        let (_, out) = both(&items, None, Level::Days);
        let swapped = [items[1], items[2], items[0]];
        let (_, out2) = both(&swapped, None, Level::Days);
        // a, b, c are the same places whatever the order they are listed in
        assert_eq!((out[1], out[0], out[2]), (out2[0], out2[2], out2[1]));
        assert!(angle(out[1]) <= angle(out[0]) || out[1].length() < out[0].length(), "a before b");
    }

    // spec: LINK-056
    #[test]
    fn link_056_a_ring_decides_its_own_level_by_the_width_of_its_months() {
        let items = [("a", day(2024, 3, 3)), ("b", day(2020, 3, 3))];
        let a = arrange(&items, None, &[], None, true);
        let inner = a.rings[0].inner;
        assert!(a.rings[1].inner > inner * 1.2);
        // a zoom where the inner ring's months are just too narrow for weeks and the outer's are not
        let zoom = WEEKS_FROM * 0.999 / (inner * SECTOR);
        let got: Vec<Level> = levels(&a.rings, zoom).collect();
        assert_eq!(got[0], Level::None);
        assert_eq!(got[1], Level::Weeks);
    }
}
