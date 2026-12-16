//! The year rings layout of the graph (LINK-031, LINK-032): every calendar year is a ring, divided into the twelve months,
//! January at the top and clockwise, so where a note lies says when it was made. The places are worked out here, from the days
//! alone: no window and no physics. How they are drawn is `rings_draw`.

use super::rings_weeks::{year_weeks, Week};
use crate::time::{civil_from_days, days_in_month};
use eframe::egui::Vec2;
use std::collections::BTreeMap;
use std::f32::consts::TAU;

/// How the notes of a graph are laid out (LINK-031).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// the notes push each other away and the links pull them together (LINK-011)
    #[default]
    Force,
    /// a ring for each year, a part for each month (LINK-031)
    Rings,
}

impl Layout {
    pub const ALL: [Layout; 2] = [Layout::Force, Layout::Rings];

    /// The name the vault's settings keep it by; the default has none (`""`).
    pub fn name(self) -> &'static str {
        match self {
            Layout::Force => "",
            Layout::Rings => "rings",
        }
    }

    /// The layout a name in the settings stands for; a name this version does not know is the default.
    pub fn from_name(name: &str) -> Layout {
        Layout::ALL.into_iter().find(|l| l.name() == name).unwrap_or_default()
    }

    /// The words the menus show.
    pub fn label(self) -> &'static str {
        match self {
            Layout::Force => "Force-directed",
            Layout::Rings => "Year rings",
        }
    }
}

/// The room one note needs on a ring, along the ring and across it.
pub const PITCH: f32 = 14.0;
/// The ring of the newest year starts at least this far from the middle.
const MIN_INNER: f32 = 64.0;
/// The space between two rings of years that follow each other.
const RING_GAP: f32 = 14.0;
/// The space between two rings is this much more for each year between them that has no notes, up to `EMPTY_MAX` years.
const EMPTY_STEP: f32 = 4.0;
pub const EMPTY_MAX: u32 = 5;
/// The notes without a date lie on a sunflower spiral around the middle, this far apart.
const UNDATED_STEP: f32 = PITCH * 0.95;
const GOLDEN: f32 = 2.399_963;
/// One month is this much of the circle.
pub const SECTOR: f32 = TAU / 12.0;

/// The ring of one year.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring {
    pub year: i32,
    pub inner: f32,
    pub outer: f32,
    /// how many years between this one and the next newer ring have no note (the space between the rings is wider for them)
    pub empty_before: u32,
}

/// Where every note lies, and the rings they lie on.
#[derive(Debug, Default)]
pub struct Arranged {
    pub pos: Vec<Vec2>,
    /// the newest year first, which is the innermost
    pub rings: Vec<Ring>,
    /// the calendar weeks of every month of every ring (LINK-038), in the order of `rings`, worked out with the places
    pub weeks: Vec<[Vec<Week>; 12]>,
    /// the radius of the whole picture
    pub radius: f32,
}

/// The year, month (0 to 11), day of the month and days of that month of a day number.
pub fn civil(day: i64) -> (i32, u32, u32, u32) {
    let (y, m, d) = civil_from_days(day);
    (y, m - 1, d, days_in_month(y, m))
}

/// How far into its month a day lies, as an angle from the start of the month's part: the middle of the day's share of it.
pub fn month_angle(day_of_month: u32, days: u32) -> f32 {
    (day_of_month as f32 - 0.5) / days as f32 * SECTOR
}

/// The point at `angle` (clockwise from the top) and `radius` from the middle.
pub fn polar(angle: f32, radius: f32) -> Vec2 {
    Vec2::new(radius * angle.sin(), -radius * angle.cos())
}

/// The year and month (0 to 11) of the part of a ring that the point `p` (graph units from the middle) is in; none in the middle,
/// in a space between two rings and outside them all (LINK-039).
pub fn month_at(rings: &[Ring], p: Vec2) -> Option<(i32, u32)> {
    let r = p.length();
    let ring = rings.iter().find(|ring| r >= ring.inner && r <= ring.outer)?;
    let angle = p.x.atan2(-p.y).rem_euclid(TAU);
    Some((ring.year, ((angle / SECTOR) as u32).min(11)))
}

/// The corners of the box around one month's part of a ring (`month` 0 to 11): what the view zooms to (LINK-039).
pub fn month_box(ring: &Ring, month: u32) -> (Vec2, Vec2) {
    let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
    for k in 0..=8 {
        let angle = (month as f32 + k as f32 / 8.0) * SECTOR;
        for radius in [ring.inner, ring.outer] {
            let p = polar(angle, radius);
            (lo, hi) = (lo.min(p), hi.max(p));
        }
    }
    (lo, hi)
}

/// The corners of the box around the slice of a ring that holds the days `first` to `last` (1-based) of a month of `days` days
/// (`month` 0 to 11), from the inner to the outer edge: what the view zooms to for a week or a day (LINK-075).
pub fn span_box(ring: &Ring, month: u32, days: u32, first: u32, last: u32) -> (Vec2, Vec2) {
    let from = month as f32 * SECTOR + (first.saturating_sub(1)) as f32 / days.max(1) as f32 * SECTOR;
    let to = month as f32 * SECTOR + last as f32 / days.max(1) as f32 * SECTOR;
    let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
    for k in 0..=8 {
        let angle = from + (to - from) * k as f32 / 8.0;
        for radius in [ring.inner, ring.outer] {
            let p = polar(angle, radius);
            (lo, hi) = (lo.min(p), hi.max(p));
        }
    }
    (lo, hi)
}

/// Which links the year rings leave out (LINK-036): a note with more than `over` links draws only its `keep` newest, by the day of the
/// note at the other end (the newest first, a note without a date last, notes of one day by key, so the choice is the same every
/// time). A link is left out when either of its ends leaves it out. One flag for each link.
pub fn left_out_links(items: &[(&str, Option<i64>)], edges: &[(usize, usize)], over: usize, keep: usize) -> Vec<bool> {
    let mut at: Vec<Vec<(usize, usize)>> = vec![vec![]; items.len()];
    for (e, (a, b)) in edges.iter().enumerate() {
        at[*a].push((e, *b));
        at[*b].push((e, *a));
    }
    let mut out = vec![false; edges.len()];
    for list in at.iter_mut().filter(|l| l.len() > over) {
        list.sort_by(|(_, x), (_, y)| (items[*x].1.is_none(), std::cmp::Reverse(items[*x].1), items[*x].0).cmp(&(items[*y].1.is_none(), std::cmp::Reverse(items[*y].1), items[*y].0)));
        for (e, _) in list.iter().skip(keep) {
            out[*e] = true;
        }
    }
    out
}

/// A note with a date: its month and day, and where it is in the list.
struct Dated {
    month: u32,
    day: u32,
    days: u32,
    at: usize,
}

/// Where the notes lie: `items` are a key and the day (`note_props::created_day`) of each. The note at `center` lies in the middle;
/// the ones without a day lie on a spiral around it; the others on the ring of their year, in the part of their month, at their day
/// of the month, and where several have the same place, further out along the ring in the order of their day and key.
/// The newest year is the innermost ring. Years that have no note have no ring, only more room between the rings; a year that is
/// switched off (`hidden_years`, LINK-034) has none either and no room: the rings close up. The year of the month the filter is
/// focused on (`focus`, LINK-039) has its ring even when no note is left in it, so the empty month can be shown and zoomed to. The weeks of the months start
/// on Monday or on Sunday (`monday`, LINK-038).
pub fn arrange(items: &[(&str, Option<i64>)], center: Option<usize>, hidden_years: &[i32], focus: Option<(i32, u32)>, monday: bool) -> Arranged {
    let mut pos = vec![Vec2::ZERO; items.len()];
    let mut undated = vec![];
    let mut years: BTreeMap<i32, Vec<Dated>> = BTreeMap::new();
    for (at, (_, day)) in items.iter().enumerate().filter(|(i, _)| Some(*i) != center) {
        match day {
            Some(d) => {
                let (year, month, day, days) = civil(*d);
                years.entry(year).or_default().push(Dated { month, day, days, at });
            }
            None => undated.push(at),
        }
    }
    if let Some((year, _)) = focus {
        years.entry(year).or_default();
    }
    undated.sort_by(|a, b| items[*a].0.cmp(items[*b].0));
    for (j, at) in undated.iter().enumerate() {
        let n = (j + 1) as f32;
        pos[*at] = polar(n * GOLDEN, UNDATED_STEP * n.sqrt());
    }
    let middle = if undated.is_empty() { 0.0 } else { UNDATED_STEP * ((undated.len() + 1) as f32).sqrt() + 2.0 * RING_GAP };
    let mut inner = MIN_INNER.max(middle);
    let mut rings: Vec<Ring> = vec![];
    for (year, mut list) in years.into_iter().rev() {
        let empty_before = rings.last().map_or(0, |r| (year + 1..r.year).filter(|y| !hidden_years.contains(y)).count() as u32);
        if let Some(last) = rings.last() {
            inner = last.outer + RING_GAP + EMPTY_STEP * empty_before.min(EMPTY_MAX) as f32;
        }
        list.sort_by(|a, b| (a.month, a.day).cmp(&(b.month, b.day)).then_with(|| items[a.at].0.cmp(items[b.at].0)));
        let lanes = place_year(&list, inner, &mut pos);
        rings.push(Ring { year, inner, outer: inner + lanes as f32 * PITCH, empty_before });
    }
    let radius = rings.last().map_or(inner.min(middle.max(PITCH)), |r| r.outer);
    let weeks = rings.iter().map(|r| year_weeks(r.year, monday)).collect();
    Arranged { pos, rings, weeks, radius }
}

/// Place the notes of one year (sorted by month, day, key) on the ring that starts at `inner`; how many lanes the ring needs.
fn place_year(list: &[Dated], inner: f32, pos: &mut [Vec2]) -> usize {
    let mut lanes = 1;
    for month in list.chunk_by(|a, b| a.month == b.month) {
        lanes = lanes.max(place_month(month, inner, pos));
    }
    lanes
}

/// Place the notes of one month, in order. Each goes to its day's angle in the innermost lane that has room for it there: the
/// ones before it in the lane are at least `PITCH` away along the lane, and it stays inside the month's part with half that
/// room at both ends. A note that finds no room in a lane goes to the next lane out; how many lanes were used.
fn place_month(month: &[Dated], inner: f32, pos: &mut [Vec2]) -> usize {
    let mut last: Vec<f32> = vec![];
    for d in month {
        let want = month_angle(d.day, d.days);
        for lane in 0.. {
            let radius = inner + (lane as f32 + 0.5) * PITCH;
            let gap = PITCH / radius;
            if lane == last.len() {
                last.push(f32::NEG_INFINITY);
            }
            let angle = want.clamp(gap / 2.0, SECTOR - gap / 2.0).max(last[lane] + gap);
            if angle <= SECTOR - gap / 2.0 {
                last[lane] = angle;
                pos[d.at] = polar(d.month as f32 * SECTOR + angle, radius);
                break;
            }
        }
    }
    last.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::days_from_civil;

    fn day(y: i32, m: u32, d: u32) -> Option<i64> {
        Some(days_from_civil(y, m, d))
    }

    /// The ring (index, newest first), month (0 to 11) and angle of a point, as a person reads the picture.
    fn read(a: &Arranged, p: Vec2) -> (i32, u32) {
        let r = p.length();
        let ring = a.rings.iter().find(|ring| r > ring.inner && r < ring.outer).unwrap_or_else(|| panic!("no ring at {r}: {:?}", a.rings));
        let angle = p.x.atan2(-p.y).rem_euclid(TAU);
        (ring.year, (angle / SECTOR) as u32)
    }

    // spec: LINK-075
    #[test]
    fn link_075_the_box_of_a_slice_holds_its_days_and_nothing_of_the_others() {
        let ring = Ring { year: 2025, inner: 100.0, outer: 114.0, empty_before: 0 };
        // the whole month as one slice is the box of the month
        assert_eq!(span_box(&ring, 2, 31, 1, 31).0.x.round(), month_box(&ring, 2).0.x.round());
        // a day lies inside the box of its month, and the boxes of two days of one month are two different boxes
        let (lo, hi) = month_box(&ring, 2);
        let (d1, d2) = (span_box(&ring, 2, 31, 3, 3), span_box(&ring, 2, 31, 20, 20));
        assert!(d1.0.x >= lo.x - 0.01 && d1.0.y >= lo.y - 0.01 && d1.1.x <= hi.x + 0.01 && d1.1.y <= hi.y + 0.01, "{d1:?} in {:?}", (lo, hi));
        assert_ne!(d1, d2);
        // a week is wider than a day of it, and it reaches from the inner to the outer edge of the ring
        let week = span_box(&ring, 2, 31, 3, 9);
        assert!((week.1 - week.0).length() > (d1.1 - d1.0).length());
        let middle = (week.0 + week.1) / 2.0;
        assert!(middle.length() > ring.inner * 0.9 && middle.length() < ring.outer * 1.1, "the slice is on the ring");
        // a day that is not there (a month of 0 days) does not divide by zero
        let _ = span_box(&ring, 0, 0, 1, 1);
    }

    // spec: LINK-031
    #[test]
    fn link_031_a_date_lies_on_the_ring_of_its_year_in_the_part_of_its_month_january_at_the_top_clockwise() {
        let items = [("a", day(2024, 1, 15)), ("b", day(2024, 4, 15)), ("c", day(2024, 7, 15)), ("d", day(2024, 10, 15)), ("e", day(2023, 4, 2))];
        let a = arrange(&items, None, &[], None, true);
        assert_eq!(a.rings.iter().map(|r| r.year).collect::<Vec<_>>(), [2024, 2023], "the newest year is the innermost ring");
        assert!(a.rings[0].outer < a.rings[1].inner, "the older ring lies outside");
        for (i, (year, month)) in [(2024, 0), (2024, 3), (2024, 6), (2024, 9), (2023, 3)].into_iter().enumerate() {
            assert_eq!(read(&a, a.pos[i]), (year, month), "{}", items[i].0);
        }
        // January lies right of the top, April at the right, July at the bottom, October at the left
        assert!(a.pos[0].x > 0.0 && a.pos[0].y < 0.0, "{:?}", a.pos[0]);
        assert!(a.pos[1].x > 0.0 && a.pos[1].y.abs() < a.pos[1].x, "{:?}", a.pos[1]);
        assert!(a.pos[2].y > 0.0, "{:?}", a.pos[2]);
        assert!(a.pos[3].x < 0.0, "{:?}", a.pos[3]);
    }

    // spec: LINK-031
    #[test]
    fn link_031_the_days_of_a_month_follow_each_other_clockwise_and_leap_day_and_year_borders_stay_in_their_parts() {
        let items = [("1", day(2024, 2, 1)), ("2", day(2024, 2, 15)), ("3", day(2024, 2, 29)), ("4", day(2024, 3, 1)), ("5", day(2023, 12, 31)), ("6", day(2024, 1, 1)), ("7", day(2024, 12, 31))];
        let a = arrange(&items, None, &[], None, true);
        let angle = |i: usize| a.pos[i].x.atan2(-a.pos[i].y).rem_euclid(TAU);
        assert!(angle(0) < angle(1) && angle(1) < angle(2) && angle(2) < angle(3), "Feb 1, 15, 29, Mar 1 go clockwise");
        assert_eq!(read(&a, a.pos[2]), (2024, 1), "the leap day is the end of February");
        assert_eq!(read(&a, a.pos[3]), (2024, 2));
        assert_eq!(read(&a, a.pos[4]), (2023, 11), "New Year's Eve is December of the old year's ring");
        assert_eq!(read(&a, a.pos[5]), (2024, 0), "New Year's Day is January of the new year's ring");
        assert_eq!(read(&a, a.pos[6]), (2024, 11));
        assert_eq!(civil(days_from_civil(2024, 2, 29)), (2024, 1, 29, 29));
        assert_eq!(civil(days_from_civil(2023, 2, 28)), (2023, 1, 28, 28));
    }

    // spec: LINK-031
    #[test]
    fn link_031_the_open_note_lies_in_the_middle_and_notes_without_a_date_lie_beside_it_inside_every_ring() {
        let items = [("open", day(2024, 5, 5)), ("contact1", None), ("contact2", None), ("t", day(2020, 1, 1))];
        let a = arrange(&items, Some(0), &[], None, true);
        assert_eq!(a.pos[0], Vec2::ZERO, "its own date does not move it");
        let first = a.rings[0].inner;
        for i in [1, 2] {
            assert!(a.pos[i].length() > 0.0 && a.pos[i].length() < first, "an undated note is inside the first ring: {}", a.pos[i].length());
        }
        assert_eq!(a.rings.len(), 1, "the open note is in no ring");
        // the whole vault: the middle stays empty of dated notes, nothing at the exact middle
        let a = arrange(&items, None, &[], None, true);
        assert_eq!(a.rings.len(), 2);
        assert!(a.pos.iter().all(|p| p.length() > 0.0));
        assert!(arrange(&[("x", None)], None, &[], None, true).rings.is_empty() && arrange(&[], None, &[], None, true).pos.is_empty());
    }

    // spec: LINK-031
    #[test]
    fn link_031_years_without_notes_have_no_ring_but_a_wider_gap_up_to_a_limit() {
        let items = [("a", day(2024, 6, 1)), ("b", day(2023, 6, 1)), ("c", day(2020, 6, 1)), ("d", day(1960, 6, 1))];
        let a = arrange(&items, None, &[], None, true);
        let gap = |i: usize| a.rings[i + 1].inner - a.rings[i].outer;
        assert_eq!(a.rings.iter().map(|r| r.empty_before).collect::<Vec<_>>(), [0, 0, 2, 59]);
        assert!(gap(1) > gap(0) && gap(2) > gap(1), "more empty years, more room: {} {} {}", gap(0), gap(1), gap(2));
        assert!((gap(2) - (RING_GAP + EMPTY_STEP * EMPTY_MAX as f32)).abs() < 1e-3, "fifty years do not take fifty rings of space");
    }

    // spec: LINK-032
    #[test]
    fn link_032_many_notes_in_one_month_do_not_overlap_and_stay_in_their_part_in_the_order_of_their_days() {
        let mut items: Vec<(String, Option<i64>)> = (0..400).map(|i| (format!("n{i:03}"), day(2024, 3, 1 + (i % 31) as u32))).collect();
        items.push(("other".into(), day(2024, 4, 10)));
        let refs: Vec<(&str, Option<i64>)> = items.iter().map(|(k, d)| (k.as_str(), *d)).collect();
        let a = arrange(&refs, None, &[], None, true);
        let min = (0..a.pos.len()).flat_map(|i| (i + 1..a.pos.len()).map(move |j| (i, j))).map(|(i, j)| (a.pos[i] - a.pos[j]).length()).fold(f32::MAX, f32::min);
        assert!(min >= PITCH * 0.99, "the nearest two notes are {min} apart");
        for p in &a.pos[..400] {
            assert_eq!(read(&a, *p), (2024, 2), "all in March");
        }
        assert!(a.rings[0].outer - a.rings[0].inner > 4.0 * PITCH, "the ring is as wide as its notes need");
        // going clockwise along any one lane the days never go back
        let angle = |i: usize| a.pos[i].x.atan2(-a.pos[i].y).rem_euclid(TAU);
        let lane = |i: usize| ((a.pos[i].length() - a.rings[0].inner) / PITCH).floor() as usize;
        let mut by_lane: std::collections::BTreeMap<usize, Vec<(f32, i64)>> = Default::default();
        for (i, item) in items.iter().take(400).enumerate() {
            by_lane.entry(lane(i)).or_default().push((angle(i), item.1.unwrap()));
        }
        assert!(by_lane.len() > 4, "the notes lie in several lanes");
        for (k, notes) in by_lane.iter_mut() {
            notes.sort_by(|x, y| x.0.total_cmp(&y.0));
            assert!(notes.windows(2).all(|w| w[0].1 <= w[1].1), "lane {k}: in the order of their days");
        }
    }

    // spec: LINK-032
    #[test]
    fn link_032_a_new_note_moves_no_note_of_another_month_or_before_it_and_the_older_rings_keep_their_angles() {
        let base: Vec<(String, Option<i64>)> = (0..120).map(|i| (format!("n{i:03}"), day(2024 - (i % 3), 1 + (i % 12) as u32, 1 + (i % 28) as u32))).collect();
        let place = |items: &[(String, Option<i64>)]| {
            let refs: Vec<(&str, Option<i64>)> = items.iter().map(|(k, d)| (k.as_str(), *d)).collect();
            let a = arrange(&refs, None, &[], None, true);
            items.iter().zip(a.pos.iter()).map(|((k, _), p)| (k.clone(), *p)).collect::<std::collections::HashMap<_, _>>()
        };
        let before = place(&base);
        // one more note on the 20th of June 2024 (the newest ring) that sorts after every note of that month with a name before "zzz"
        let mut more = base.clone();
        more.push(("zzz".into(), day(2024, 6, 20)));
        let after = place(&more);
        let angle = |p: Vec2| p.x.atan2(-p.y).rem_euclid(TAU);
        for (k, d) in &base {
            let (year, month, day, _) = civil(d.unwrap());
            let (b, a) = (before[k], after[k]);
            if year != 2024 {
                assert!((angle(b) - angle(a)).abs() < 1e-3, "{k}: an older ring keeps its angles, it may move outwards");
            } else if month != 5 || day < 20 {
                assert!((b - a).length() < 1e-3, "{k} of {year}-{} lies where it lay", month + 1);
            }
        }
    }

    // spec: LINK-031
    #[test]
    fn link_031_the_layout_names_round_trip_and_an_unknown_one_is_the_default() {
        assert_eq!(Layout::from_name(Layout::Rings.name()), Layout::Rings);
        assert_eq!(Layout::from_name(""), Layout::Force);
        assert_eq!(Layout::from_name("spiral"), Layout::Force);
        assert_ne!(Layout::Force.label(), Layout::Rings.label());
    }

    // spec: LINK-034
    #[test]
    fn link_034_a_year_that_is_off_closes_its_ring_up_without_a_gap_and_a_month_that_is_off_leaves_its_part_empty() {
        let items = [("a", day(2024, 6, 1)), ("b", day(2023, 6, 1)), ("c", day(2021, 6, 1))];
        let with_gap = arrange(&items, None, &[], None, true);
        let closed = arrange(&items, None, &[2022], None, true);
        assert_eq!(with_gap.rings[2].empty_before, 1);
        assert_eq!(closed.rings[2].empty_before, 0, "2022 is off: no gap for it");
        assert!(closed.rings[2].inner < with_gap.rings[2].inner);
        // a month that is off is a note that is not there: the other months keep their places
        let both = [("a", day(2024, 3, 5)), ("b", day(2024, 4, 5))];
        let one = [("a", day(2024, 3, 5))];
        assert_eq!(arrange(&both, None, &[], None, true).pos[0], arrange(&one, None, &[], None, true).pos[0]);
    }

    // spec: LINK-036
    #[test]
    fn link_036_a_busy_note_keeps_its_newest_links_the_undated_come_last_and_either_end_can_drop_a_link() {
        // note 0 links 1..=6: days 1 to 4 and two without a date; note 7 links only note 0
        let items = [("hub", None), ("d1", day(2024, 1, 1)), ("d2", day(2024, 1, 2)), ("d3", day(2024, 1, 3)), ("d4", day(2024, 1, 4)), ("u1", None), ("u2", None), ("x", day(2020, 1, 1))];
        let edges: Vec<(usize, usize)> = (1..=7).map(|i| (0, i)).collect();
        let out = left_out_links(&items, &edges, 3, 3);
        assert_eq!(out, [true, false, false, false, true, true, true], "d4, d3, d2 stay; d1, the one of 2020 and the undated go");
        assert!(left_out_links(&items, &edges, 7, 3).iter().all(|o| !o), "not more than `over`: all stay");
        // the same day: by key; a link between two busy notes goes when either drops it
        let same = [("hub", None), ("b", day(2024, 1, 1)), ("a", day(2024, 1, 1)), ("c", day(2024, 1, 1))];
        let e: Vec<(usize, usize)> = (1..=3).map(|i| (0, i)).collect();
        assert_eq!(left_out_links(&same, &e, 1, 1), [true, false, true], "a comes first");
        let pair = [("p", day(2024, 1, 9)), ("q", day(2024, 1, 8)), ("r", day(2024, 1, 7)), ("s", day(2024, 1, 6))];
        let e = [(0, 1), (0, 2), (0, 3), (1, 2)];
        // p has three links and keeps its newest, q; q and r have two and keep both, but p dropped p-r
        assert_eq!(left_out_links(&pair, &e, 2, 1), [false, true, true, false]);
    }

    // spec: LINK-039
    #[test]
    fn link_039_a_point_is_in_the_month_of_the_part_of_the_ring_it_lies_in_and_a_gap_the_middle_and_the_outside_are_none() {
        let items = [("a", day(2024, 3, 5)), ("b", day(2023, 8, 5)), ("c", day(2023, 12, 31)), ("d", day(2024, 1, 1))];
        let a = arrange(&items, None, &[], None, true);
        let (new, old) = (a.rings[0], a.rings[1]);
        let mid = |r: Ring| (r.inner + r.outer) / 2.0;
        assert_eq!(month_at(&a.rings, polar(2.5 * SECTOR, mid(new))), Some((2024, 2)));
        assert_eq!(month_at(&a.rings, polar(7.5 * SECTOR, mid(old))), Some((2023, 7)));
        assert_eq!(month_at(&a.rings, polar(0.01, mid(new))), Some((2024, 0)), "just right of the top: January");
        assert_eq!(month_at(&a.rings, polar(TAU - 0.01, mid(new))), Some((2024, 11)), "just left of it: December");
        assert_eq!(month_at(&a.rings, Vec2::ZERO), None, "the middle");
        assert_eq!(month_at(&a.rings, polar(1.0, (new.outer + old.inner) / 2.0)), None, "the space between two rings");
        assert_eq!(month_at(&a.rings, polar(1.0, a.radius + 5.0)), None, "outside");
        assert_eq!(month_at(&[], Vec2::new(3.0, 4.0)), None);
        // a note lies in the part of the month of its own date
        for (i, (_, d)) in items.iter().enumerate() {
            let (year, month, _, _) = civil(d.unwrap());
            assert_eq!(month_at(&a.rings, a.pos[i]), Some((year, month)), "{i}");
        }
    }

    // spec: LINK-039
    #[test]
    fn link_039_the_box_of_a_month_holds_its_part_of_the_ring_and_nothing_of_the_other_months() {
        let a = arrange(&[("a", day(2024, 6, 1))], None, &[], None, true);
        let ring = a.rings[0];
        for month in 0..12 {
            let (lo, hi) = month_box(&ring, month);
            for k in 0..=20 {
                for radius in [ring.inner + 0.01, ring.outer - 0.01] {
                    let p = polar((month as f32 + k as f32 / 20.0) * SECTOR, radius);
                    assert!(p.x >= lo.x - 0.01 && p.x <= hi.x + 0.01 && p.y >= lo.y - 0.01 && p.y <= hi.y + 0.01, "month {month}: {p:?} in {lo:?} {hi:?}");
                }
            }
            assert!((hi - lo).x < ring.outer * 1.01 && (hi - lo).y < ring.outer * 1.01, "a month is a small part of the picture");
        }
        let (lo, hi) = month_box(&ring, 0);
        assert!((lo.y + ring.outer).abs() < 0.01 && lo.x < 0.01 && hi.x > 0.0, "January starts at the top: {lo:?} {hi:?}");
    }

    // spec: LINK-039
    #[test]
    fn link_039_the_month_the_filter_is_focused_on_has_its_ring_though_no_note_is_left_in_it() {
        let none = arrange(&[], None, &[], Some((2024, 3)), true);
        assert_eq!(none.rings.iter().map(|r| r.year).collect::<Vec<_>>(), [2024], "an empty month still has a ring to show and zoom to");
        assert_eq!(none.weeks.len(), 1);
        assert!(none.rings[0].outer > none.rings[0].inner);
        let items = [("a", day(2023, 5, 5))];
        let other = arrange(&items, None, &[], Some((2024, 3)), true);
        assert_eq!(other.rings.iter().map(|r| r.year).collect::<Vec<_>>(), [2024, 2023]);
        assert!(arrange(&items, None, &[], None, true).rings.iter().all(|r| r.year == 2023), "without a focus no ring is made for nothing");
    }

    // spec: LINK-038
    #[test]
    fn link_038_the_calendar_of_a_ring_is_worked_out_with_the_places_one_list_for_each_ring() {
        let a = arrange(&[("a", day(2024, 6, 1)), ("b", day(2023, 6, 1))], None, &[], None, true);
        assert_eq!(a.weeks.len(), a.rings.len());
        assert_eq!(a.weeks[0][1].last().map(|w| w.last), Some(29), "the February of 2024, the first ring, has 29 days");
        assert_eq!(a.weeks[1][1].last().map(|w| w.last), Some(28), "and that of 2023, the second ring, 28");
    }

    // spec: LINK-038
    #[test]
    fn link_038_the_weeks_of_the_rings_start_on_the_day_the_calendar_setting_says() {
        let items = [("a", day(2024, 6, 1))];
        let monday = arrange(&items, None, &[], None, true);
        let sunday = arrange(&items, None, &[], None, false);
        // December 2024: weeks of Monday 2 to 8, or of Sunday 1 to 7 (and 29 to 31 is week 1 of 2025, not ISO week 1 from the 30th)
        assert_eq!(monday.weeks[0][11].iter().map(|w| w.first).collect::<Vec<_>>(), [1, 2, 9, 16, 23, 30]);
        assert_eq!(sunday.weeks[0][11].iter().map(|w| (w.number, w.first)).collect::<Vec<_>>(), [(49, 1), (50, 8), (51, 15), (52, 22), (1, 29)]);
    }
}
