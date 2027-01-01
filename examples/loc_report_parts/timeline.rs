//! Where things go in the chart of the lines of code (DEV-046, DEV-129): the time axis, its ticks,
//! the labels of the releases, the hover columns and the numbered markers. No SVG here, only
//! numbers, so that each rule has tests of its own.

use super::{MARK_R, PLOT_BOTTOM, PLOT_LEFT, PLOT_RIGHT};

const DAY: i64 = 86_400;
/// The top of the space the markers may use: below the legend of the lines.
const MARKER_TOP: f64 = 34.0;
/// The free space between a marker's circle and a drawn line.
const MARKER_AIR: f64 = 2.0;
/// Two rotated labels of releases are this far apart, a line of text across the slope.
pub(super) const LABEL_APART: f64 = 17.0;
/// The labels of the date axis are at least this far apart.
const TICK_APART: f64 = 60.0;
/// The width of a character of a label of the date axis, a little more than the font needs.
const CHAR_W: f64 = 6.0;
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The days from 1970-01-01 to a date of the civil calendar.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// The date (year, month, day) of a day counted from 1970-01-01.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z - era * 146_097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * of_year + 2) / 153;
    let day = of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (year_of_era + era * 400 + i64::from(month <= 2), month, day)
}

/// The seconds since 1970 and the offset from UTC in seconds of a strict ISO time
/// (`2026-12-08T00:52:12+01:00`, or `Z`); None when it is something else.
fn parse_iso(text: &str) -> Option<(i64, i64)> {
    if !text.is_ascii() || !matches!(text.len(), 20 | 25) {
        return None;
    }
    let bytes = text.as_bytes();
    if [bytes[4], bytes[7], bytes[10], bytes[13], bytes[16]] != *b"--T::" {
        return None;
    }
    let number = |from: usize, to: usize| text[from..to].bytes().all(|b| b.is_ascii_digit()).then(|| text[from..to].parse::<i64>().ok()).flatten();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    let days = days_from_civil(year, month, day);
    if !(1..=12).contains(&month) || civil_from_days(days) != (year, month, day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let offset = match (text.len(), bytes[19]) {
        (20, b'Z') => 0,
        (25, sign @ (b'+' | b'-')) if bytes[22] == b':' => {
            let (hours, minutes) = (number(20, 22)?, number(23, 25)?);
            if hours > 23 || minutes > 59 {
                return None;
            }
            (hours * 3600 + minutes * 60) * if sign == b'-' { -1 } else { 1 }
        }
        _ => return None,
    };
    Some((days * DAY + hour * 3600 + minute * 60 + second - offset, offset))
}

pub(super) fn iso_seconds(text: &str) -> Option<i64> {
    parse_iso(text).map(|(seconds, _)| seconds)
}

pub(super) fn iso_offset(text: &str) -> i64 {
    parse_iso(text).map_or(0, |(_, offset)| offset)
}

/// The moment of a row: its time, else noon UTC of its date.
pub(super) fn row_seconds(time: &str, date: &str) -> i64 {
    iso_seconds(time).or_else(|| iso_seconds(&format!("{date}T12:00:00Z"))).unwrap_or(0)
}

/// What the popup says about the moment of a row: date and time of day as written, without a change
/// of zone; only the date when the time is not known.
pub(super) fn moment_text(time: &str, date: &str) -> String {
    match iso_seconds(time) {
        Some(_) => format!("{} {}", &time[..10], &time[11..16]),
        None => date.to_string(),
    }
}

/// The x of the moment `t` between `first` and `last`, linear in time; the middle when there is no
/// span.
pub(super) fn x_of(t: i64, t0: i64, t1: i64, first: f64, last: f64) -> f64 {
    if t1 <= t0 {
        (first + last) / 2.0
    } else {
        first + (last - first) * (t - t0) as f64 / (t1 - t0) as f64
    }
}

/// A label of the date axis at `x`; `grid`: it is a midnight with a line through the plot.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Tick {
    pub(super) x: f64,
    pub(super) label: String,
    pub(super) grid: bool,
}

fn label_width(label: &str) -> f64 {
    label.len() as f64 * CHAR_W
}

fn date_label(day: i64, with_year: bool) -> String {
    let (year, month, day) = civil_from_days(day);
    let month = MONTHS[usize::try_from(month - 1).unwrap_or(0)];
    if with_year {
        format!("{day} {month} {year}")
    } else {
        format!("{day} {month}")
    }
}

/// The steps between two ticks in days, smallest first.
fn tick_steps() -> impl Iterator<Item = i64> {
    [1, 2, 3, 7, 14, 28, 56, 91, 182, 364].into_iter().chain((1..40).map(|k| 364 << k))
}

/// The labels of the date axis from `t0` to `t1`, which lie at `first` and `last`: midnights of the
/// zone `offset`, in equal steps. With fewer than two of them in the range, the dates of the first
/// and the last moment instead.
pub(super) fn ticks(t0: i64, t1: i64, offset: i64, first: f64, last: f64) -> Vec<Tick> {
    let day_of = |t: i64| (t + offset).div_euclid(DAY);
    let x = |t: i64| x_of(t, t0, t1, first, last);
    let (from, to) = ((t0 + offset + DAY - 1).div_euclid(DAY), day_of(t1));
    for step in tick_steps() {
        if t1 <= t0 || from + step > to {
            break;
        }
        let mut year = None;
        let found: Vec<Tick> = (0..=(to - from) / step)
            .map(|k| {
                let day = from + k * step;
                let new_year = year != Some(civil_from_days(day).0);
                year = Some(civil_from_days(day).0);
                Tick { x: x(day * DAY - offset), label: date_label(day, new_year), grid: true }
            })
            .collect();
        if found.windows(2).all(|w| w[1].x - w[0].x >= TICK_APART.max((label_width(&w[0].label) + label_width(&w[1].label)) / 2.0 + 4.0)) {
            return found;
        }
    }
    let (start, end) = (date_label(day_of(t0), true), date_label(day_of(t1), true));
    if day_of(t0) == day_of(t1) || x(t1) - x(t0) < (label_width(&start) + label_width(&end)) / 2.0 + 4.0 {
        return vec![Tick { x: (x(t0) + x(t1)) / 2.0, label: end, grid: false }];
    }
    vec![Tick { x: x(t0), label: start, grid: false }, Tick { x: x(t1), label: end, grid: false }]
}

/// Which releases get a label. `releases`: the x of each in the order of time and whether it is an
/// `x.y.0`. Those come first, the newest first, then the others, the newest first; one is labelled
/// when it is `LABEL_APART` or more from every labelled one.
pub(super) fn labelled(releases: &[(f64, bool)]) -> Vec<bool> {
    let mut chosen = vec![false; releases.len()];
    let mut taken: Vec<f64> = Vec::new();
    for major in [true, false] {
        for (i, &(x, is_major)) in releases.iter().enumerate().rev() {
            if is_major == major && taken.iter().all(|t| (t - x).abs() >= LABEL_APART) {
                chosen[i] = true;
                taken.push(x);
            }
        }
    }
    chosen
}

/// The columns that show a popup, one per x (in order): their borders lie in the middle between
/// neighbours and the outer ones at `left` and `right`; they are at least 3 wide (less only when
/// there are more than the room holds) and never overlap.
pub(super) fn columns(xs: &[f64], left: f64, right: f64) -> Vec<(f64, f64)> {
    let n = xs.len();
    if n == 0 {
        return Vec::new();
    }
    let least = 3.0_f64.min((right - left) / n as f64);
    let mut borders = vec![left];
    borders.extend(xs.windows(2).map(|w| (w[0] + w[1]) / 2.0));
    borders.push(right);
    for i in 1..n {
        borders[i] = borders[i].max(borders[i - 1] + least);
    }
    for i in (1..n).rev() {
        borders[i] = borders[i].min(borders[i + 1] - least);
    }
    borders.windows(2).map(|w| (w[0], w[1])).collect()
}

pub(super) type Point = (f64, f64);

/// The distance of `p` from the segment from `a` to `b`.
pub(super) fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    let along = if length == 0.0 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length).clamp(0.0, 1.0) };
    (p.0 - a.0 - along * dx).hypot(p.1 - a.1 - along * dy)
}

/// Where the numbered markers go (DEV-129): straight up from the point of each in steps until the
/// circle touches no marker placed before it and none of the drawn `lines` and stays below the
/// legend; if nothing is free straight up, the same a step to the side, then two, and so on.
pub(super) fn marker_centres(points: &[Point], lines: &[(Point, Point)]) -> Vec<Point> {
    let step = 2.0 * MARK_R + 2.0;
    let sideways = ((PLOT_RIGHT - PLOT_LEFT) / step) as i32;
    let mut placed: Vec<Point> = Vec::new();
    for &(px, py) in points {
        let free = |c: Point| placed.iter().all(|p| (p.0 - c.0).hypot(p.1 - c.1) >= 2.0 * MARK_R + 1.0) && lines.iter().all(|&(a, b)| segment_distance(c, a, b) >= MARK_R + MARKER_AIR);
        let up = |cx: f64| (0..).map(move |k| (cx, py - MARK_R - 6.0 - step / 2.0 * f64::from(k))).take_while(|c| c.1 - MARK_R >= MARKER_TOP);
        let pick = (0..=sideways)
            .flat_map(|k| [f64::from(-k), f64::from(k)].into_iter().take(if k == 0 { 1 } else { 2 }))
            .map(|k| px + k * step)
            .filter(|&cx| cx - MARK_R >= PLOT_LEFT && cx + MARK_R <= PLOT_RIGHT)
            .flat_map(up)
            .find(|&c| c.1 + MARK_R <= PLOT_BOTTOM && free(c))
            .unwrap_or((px, MARKER_TOP + MARK_R));
        placed.push(pick);
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: f64 = 80.0;
    const LAST: f64 = 920.0;

    fn at(text: &str) -> i64 {
        iso_seconds(text).unwrap_or_else(|| panic!("{text}"))
    }

    // spec: DEV-046
    #[test]
    fn dev_046_an_iso_time_is_read_with_its_offset_and_garbage_is_not() {
        // the break: leave `- offset` out of the sum in parse_iso
        assert_eq!(at("1970-01-01T00:00:00Z"), 0);
        assert_eq!(at("1970-01-02T01:00:00+01:00"), 86_400);
        assert_eq!(at("1969-12-31T23:00:00-01:00"), 0);
        assert_eq!(at("2026-12-08T00:52:12+01:00"), at("2026-12-07T23:52:12+00:00"));
        assert_eq!(at("2028-03-01T00:00:00Z") - at("2028-02-28T00:00:00Z"), 2 * DAY, "29 February");
        assert_eq!(at("2027-01-01T00:00:00Z") - at("2026-12-31T23:59:59Z"), 1, "new year");
        assert_eq!(iso_offset("2026-12-08T00:52:12-03:30"), -12_600);
        for bad in
            ["", "2026-12-08", "2026-02-29T00:00:00Z", "2026-13-01T00:00:00Z", "2026-12-08T24:00:00Z", "2026-12-08 00:52:12Z", "2026-12-08T00:52:12+0100 ", "2026-12-08T00:52:12*01:00", "+026-12-08T00:52:12Z", "2026-12-08T00:52:1ä+01:0"]
        {
            assert_eq!(iso_seconds(bad), None, "{bad:?}");
        }
        assert_eq!(row_seconds("", "2026-12-08"), at("2026-12-08T12:00:00Z"), "noon of the date");
        assert_eq!(row_seconds("junk", "junk"), 0);
        assert_eq!(moment_text("2026-11-17T16:23:40+01:00", "2026-11-17"), "2026-11-17 16:23");
        assert_eq!(moment_text("", "2026-11-17"), "2026-11-17");
    }

    // spec: DEV-046
    #[test]
    fn dev_046_the_date_axis_has_equal_steps_apart_and_a_year_where_it_starts() {
        // the break: compare the labels with 0.0 instead of TICK_APART and their widths in ticks
        let check = |from: &str, to: &str| {
            let (t0, t1) = (at(from), at(to));
            let found = ticks(t0, t1, iso_offset(to), FIRST, LAST);
            assert!(found.len() >= 2 && found.iter().all(|t| t.grid), "{from} {to}: {found:?}");
            let steps: Vec<f64> = found.windows(2).map(|w| w[1].x - w[0].x).collect();
            assert!(steps.iter().all(|s| (s - steps[0]).abs() < 1e-6 && *s >= TICK_APART), "{steps:?}");
            for w in found.windows(2) {
                assert!(w[1].x - w[0].x > (label_width(&w[0].label) + label_width(&w[1].label)) / 2.0, "{found:?}");
            }
            assert!(found.iter().all(|t| t.x >= FIRST - 1e-9 && t.x <= LAST + 1e-9 && t.x - label_width(&t.label) / 2.0 >= 0.0 && t.x + label_width(&t.label) / 2.0 <= 960.0));
            found
        };
        let two = check("2026-12-01T06:00:00+01:00", "2026-12-03T06:00:00+01:00");
        assert_eq!(two.iter().map(|t| t.label.as_str()).collect::<Vec<_>>(), ["2 Dec 2026", "3 Dec"]);
        let few = check("2026-11-17T16:23:00+01:00", "2027-01-14T10:00:00+01:00");
        let years: Vec<&str> = few.iter().filter(|t| t.label.len() > 7).map(|t| t.label.as_str()).collect();
        assert_eq!(years.len(), 2, "the first tick and the first of the new year: {few:?}");
        assert!(years[0].ends_with("2026") && years[1].ends_with("2027"));
        check("2026-01-10T00:00:00Z", "2027-02-14T00:00:00Z");
        let five = check("2026-01-10T00:00:00Z", "2031-01-10T00:00:00Z");
        assert!(five.iter().filter(|t| t.label.len() > 7).count() >= 4, "{five:?}");
    }

    // spec: DEV-046
    #[test]
    fn dev_046_a_range_without_two_midnights_names_its_first_and_last_date() {
        // the break: leave out the `day_of(t0) == day_of(t1) ||` in ticks
        let day = ticks(at("2026-12-01T01:00:00Z"), at("2026-12-01T23:00:00Z"), 0, FIRST, LAST);
        assert_eq!(day, [Tick { x: 500.0, label: "1 Dec 2026".into(), grid: false }]);
        let night = ticks(at("2026-12-01T13:00:00Z"), at("2026-12-02T11:00:00Z"), 0, FIRST, LAST);
        assert_eq!(night.iter().map(|t| (t.x, t.label.as_str(), t.grid)).collect::<Vec<_>>(), [(FIRST, "1 Dec 2026", false), (LAST, "2 Dec 2026", false)]);
        let one = ticks(at("2026-12-01T13:00:00Z"), at("2026-12-01T13:00:00Z"), 0, FIRST, LAST);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].x, 500.0);
    }

    // spec: DEV-046
    #[test]
    fn dev_046_a_release_x_y_0_is_labelled_before_its_neighbours_and_labels_keep_apart() {
        // the break: take `[true, false]` in labelled for `[false]` with `is_major == major` removed
        let releases = [(100.0, true), (105.0, false), (130.0, false), (140.0, false), (200.0, true), (210.0, false)];
        assert_eq!(labelled(&releases), [true, false, false, true, true, false]);
        let newest = [(100.0, true), (110.0, true), (200.0, false), (205.0, false)];
        assert_eq!(labelled(&newest), [false, true, false, true], "the newest of a kind first");
        let many: Vec<(f64, bool)> = (0..300).map(|i| (80.0 + 2.8 * f64::from(i), i % 7 == 0)).collect();
        let kept: Vec<f64> = many.iter().zip(labelled(&many)).filter(|(_, k)| *k).map(|(r, _)| r.0).collect();
        assert!(kept.len() > 20 && kept.windows(2).all(|w| w[1] - w[0] >= LABEL_APART), "{kept:?}");
    }

    // spec: DEV-046
    #[test]
    fn dev_046_the_hover_columns_cover_the_plot_without_overlap_and_are_wide_enough() {
        // the break: leave out the pass from the left in columns
        let check = |xs: &[f64]| {
            let found = columns(xs, 64.0, 936.0);
            let least = 3.0_f64.min(872.0 / xs.len() as f64);
            assert_eq!(found.len(), xs.len());
            assert_eq!((found[0].0, found[found.len() - 1].1), (64.0, 936.0));
            assert!(found.windows(2).all(|w| w[0].1 == w[1].0), "no gap and no overlap");
            assert!(found.iter().all(|c| c.1 - c.0 >= least - 1e-9), "{found:?}");
        };
        check(&[500.0]);
        check(&[80.0, 80.0, 80.0, 81.0, 500.0, 919.0, 920.0, 920.0, 920.0]);
        check(&vec![500.0; 40]);
        check(&(0..1000).map(|i| 80.0 + 0.84 * f64::from(i)).collect::<Vec<_>>());
        assert_eq!(columns(&[100.0, 300.0], 64.0, 936.0), [(64.0, 200.0), (200.0, 936.0)]);
        assert!(columns(&[], 64.0, 936.0).is_empty());
    }

    // spec: DEV-129
    #[test]
    fn dev_129_markers_cover_neither_each_other_nor_a_line() {
        // the break: leave the `lines.iter().all(..)` out of `free` in marker_centres
        let steep: Vec<Point> = (0..40).map(|i| (80.0 + 3.0 * f64::from(i), 340.0 - 6.0 * f64::from(i))).chain((0..7).map(|i| (400.0 + 80.0 * f64::from(i), 100.0))).collect();
        let second: Vec<Point> = steep.iter().map(|p| (p.0, p.1 + 9.0)).collect();
        let lines: Vec<(Point, Point)> = steep.windows(2).chain(second.windows(2)).map(|w| (w[0], w[1])).collect();
        let same: Vec<Point> = vec![(500.0, 200.0); 6];
        for points in [steep.clone(), same] {
            let centres = marker_centres(&points, &lines);
            assert_eq!(centres.len(), points.len());
            for (i, a) in centres.iter().enumerate() {
                assert!(a.1 - MARK_R >= MARKER_TOP && a.1 + MARK_R <= PLOT_BOTTOM && a.0 - MARK_R >= PLOT_LEFT && a.0 + MARK_R <= PLOT_RIGHT, "{a:?} is inside");
                assert!(centres[i + 1..].iter().all(|b| (a.0 - b.0).hypot(a.1 - b.1) >= 2.0 * MARK_R), "{a:?} touches");
                assert!(lines.iter().all(|&(p, q)| segment_distance(*a, p, q) >= MARK_R + MARKER_AIR), "{a:?} is on a line");
            }
        }
        // straight up when there is room: above the line and over its own point
        assert_eq!(marker_centres(&[(300.0, 300.0)], &[((64.0, 300.0), (936.0, 300.0))]), [(300.0, 286.0)]);
    }
}
