//! The weeks and days of the year rings (LINK-038): which calendar weeks a month holds and where each starts, and from which width of a
//! month on the screen the weeks and the days are drawn. Pure functions of the calendar and of a width, so they are worked out
//! with the places of the notes (`rings::arrange`), never by a frame; `rings_draw` only reads them.

use crate::time::{days_from_civil, days_in_month, week_number, week_start};

/// The weeks show (as lines and numbers) when a month is this wide on the screen, in points, at the inner edge of its ring, and
/// are fully there at `1 + FADE` times that.
pub const WEEKS_FROM: f32 = 110.0;
/// The days show when one day is this wide at the inner edge of the ring.
pub const DAYS_FROM: f32 = 16.0;
/// How much wider than its threshold something has to be to be at full strength: below that it fades in.
pub const FADE: f32 = 0.35;

/// One calendar week as far as it lies in a month: a week that spans two months is cut at the month border, so the month stays the
/// unit of the ring. `first` and `last` are days of the month, 1-based.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Week {
    /// the week number: ISO 8601 for weeks that start on Monday, else week 1 holds 1 January (`time::week_number`)
    pub number: u32,
    pub first: u32,
    pub last: u32,
}

/// The weeks of a month (`month` 1 to 12) in order: every day is in exactly one of them. Weeks start on Monday, or on Sunday
/// (`monday` off, the calendar's setting `week_starts_monday`).
pub fn month_weeks(year: i32, month: u32, monday: bool) -> Vec<Week> {
    #[cfg(test)]
    MADE.with(|m| m.set(m.get() + 1));
    let first = days_from_civil(year, month, 1);
    let mut weeks: Vec<Week> = vec![];
    for day in 1..=days_in_month(year, month) {
        let at = first + day as i64 - 1;
        match weeks.last_mut() {
            Some(w) if week_start(at, monday) == week_start(first + w.first as i64 - 1, monday) => w.last = day,
            _ => weeks.push(Week { number: week_number(at, monday), first: day, last: day }),
        }
    }
    weeks
}

/// The weeks of the twelve months of a year.
pub fn year_weeks(year: i32, monday: bool) -> [Vec<Week>; 12] {
    std::array::from_fn(|m| month_weeks(year, m as u32 + 1, monday))
}

/// How strongly the weeks and the days are drawn, each from 0 (not at all) to 1 (fully).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Detail {
    pub weeks: f32,
    pub days: f32,
}

/// What a month shows when it is `month_px` wide on the screen (at the inner edge of its ring) and has `days` days: the weeks fade in
/// from `WEEKS_FROM` on, the days from `DAYS_FROM` a day on. The width is the only input, so the same rule holds in the graph tab
/// and in the narrow side panel, at any zoom.
pub fn detail(month_px: f32, days: u32) -> Detail {
    Detail { weeks: ramp(month_px, WEEKS_FROM), days: ramp(month_px / days as f32, DAYS_FROM) }
}

/// How much of the calendar a ring shows, in three steps (LINK-056): the notes lie in the slice of their week or day when it shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    /// the months only: the notes of a day lie on its place of the month (LINK-032)
    #[default]
    None,
    /// the weeks show
    Weeks,
    /// the days show
    Days,
}

/// The level of a ring whose months are `month_px` wide on the screen at its inner edge: the rule of [`detail`] (LINK-038) for a month of
/// 31 days, so the days of the longest month are all there when the level says days.
pub fn level(month_px: f32) -> Level {
    let d = detail(month_px, 31);
    if d.days > 0.0 {
        Level::Days
    } else if d.weeks > 0.0 {
        Level::Weeks
    } else {
        Level::None
    }
}

fn ramp(width: f32, from: f32) -> f32 {
    ((width - from) / (from * FADE)).clamp(0.0, 1.0)
}

#[cfg(test)]
thread_local! {
    /// How many months' weeks were worked out on this thread (the tests count it).
    static MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many months' weeks this thread has worked out so far.
#[cfg(test)]
pub fn made() -> usize {
    MADE.with(|m| m.get())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn week_of(y: i32, m: u32, d: u32) -> u32 {
        crate::time::iso_week(days_from_civil(y, m, d))
    }

    // spec: LINK-038
    #[test]
    fn link_038_iso_weeks_follow_the_standard_at_year_borders_and_in_leap_years() {
        // Monday first; week 1 is the week with the first Thursday
        assert_eq!(week_of(2024, 12, 29), 52, "a Sunday");
        assert_eq!(week_of(2024, 12, 30), 1, "the Monday after belongs to week 1 of 2025");
        assert_eq!(week_of(2024, 12, 31), 1);
        assert_eq!(week_of(2025, 1, 1), 1);
        assert_eq!(week_of(2025, 1, 5), 1);
        assert_eq!(week_of(2025, 1, 6), 2);
        // 1 January in the last week of the year before: 53 in a long year, 52 in a short one
        assert_eq!(week_of(2021, 1, 1), 53, "2020 has 53 weeks");
        assert_eq!(week_of(2023, 1, 1), 52);
        assert_eq!(week_of(2016, 1, 3), 53);
        assert_eq!(week_of(2026, 1, 1), 1, "a Thursday");
        assert_eq!(week_of(2027, 1, 1), 53, "2026 has 53 weeks");
        // the leap day
        assert_eq!(week_of(2024, 2, 29), 9);
        assert_eq!(week_of(2024, 3, 1), 9);
        assert_eq!(week_of(2023, 3, 1), 9);
        assert_eq!(week_of(2023, 12, 31), 52);
    }

    // spec: LINK-038
    #[test]
    fn link_038_a_week_that_spans_two_months_is_cut_at_the_month_border_and_every_day_is_in_one_week() {
        let w = |n, first, last| Week { number: n, first, last };
        // 1 December 2024 is a Sunday: its week began in November; the last week goes on into January
        assert_eq!(month_weeks(2024, 12, true), [w(48, 1, 1), w(49, 2, 8), w(50, 9, 15), w(51, 16, 22), w(52, 23, 29), w(1, 30, 31)]);
        assert_eq!(month_weeks(2025, 1, true), [w(1, 1, 5), w(2, 6, 12), w(3, 13, 19), w(4, 20, 26), w(5, 27, 31)], "week 1 goes on from December");
        assert_eq!(month_weeks(2024, 2, true), [w(5, 1, 4), w(6, 5, 11), w(7, 12, 18), w(8, 19, 25), w(9, 26, 29)], "the leap day is the end of week 9");
        assert_eq!(month_weeks(2023, 2, true).last(), Some(&w(9, 27, 28)));
        // a month that starts on a Monday is cut nowhere at its start
        assert_eq!(month_weeks(2024, 1, true)[0], w(1, 1, 7));
        for year in [1999, 2000, 2023, 2024, 2026, 2100] {
            for (m, weeks) in year_weeks(year, true).iter().enumerate() {
                let days = days_in_month(year, m as u32 + 1);
                assert_eq!(weeks[0].first, 1, "{year}-{}", m + 1);
                assert_eq!(weeks.last().unwrap().last, days);
                assert!(weeks.windows(2).all(|p| p[0].last + 1 == p[1].first), "no day twice or none: {year}-{}", m + 1);
                assert!((4..=6).contains(&weeks.len()), "{year}-{}: {}", m + 1, weeks.len());
                assert!(weeks.iter().skip(1).all(|k| weekday_of(year, m as u32 + 1, k.first) == 0), "a week starts on a Monday, the first of a month aside");
            }
        }
    }

    fn weekday_of(y: i32, m: u32, d: u32) -> u32 {
        crate::time::weekday(days_from_civil(y, m, d))
    }

    // spec: LINK-038
    #[test]
    fn link_038_weeks_and_days_show_by_the_screen_width_of_a_month_and_fade_in() {
        let d = |px, days| detail(px, days);
        assert_eq!(d(WEEKS_FROM - 1.0, 31), Detail::default(), "a month too narrow shows no week and no day");
        assert_eq!(d(0.0, 28), Detail::default());
        let half = d(WEEKS_FROM * (1.0 + FADE / 2.0), 31);
        assert!((half.weeks - 0.5).abs() < 1e-4 && half.days == 0.0, "the weeks fade in: {half:?}");
        assert_eq!(d(WEEKS_FROM * (1.0 + FADE), 31).weeks, 1.0);
        assert_eq!(d(10_000.0, 31), Detail { weeks: 1.0, days: 1.0 });
        // the days need a day to be wide enough for its number, so a longer month needs more room
        let wide = 31.0 * DAYS_FROM * (1.0 + FADE);
        assert_eq!(d(wide, 31).days, 1.0);
        assert_eq!(d(31.0 * DAYS_FROM, 31).days, 0.0);
        assert!(d(wide - 1.0, 31).days < 1.0 && d(wide - 1.0, 31).days > 0.9, "just under full strength");
        assert!(d(28.0 * DAYS_FROM * (1.0 + FADE), 28).days == 1.0, "February is wide enough sooner");
        // more width never shows less
        let widths: Vec<f32> = (0..200).map(|i| i as f32 * 5.0).collect();
        assert!(widths.windows(2).all(|w| d(w[0], 30).weeks <= d(w[1], 30).weeks && d(w[0], 30).days <= d(w[1], 30).days));
    }
}

#[cfg(test)]
mod level_tests {
    use super::*;

    // spec: LINK-056
    #[test]
    fn link_056_the_level_follows_the_width_rule_of_the_weeks_and_the_days_and_never_goes_back_with_more_width() {
        assert_eq!(level(0.0), Level::None);
        assert_eq!(level(WEEKS_FROM), Level::None, "at the threshold itself nothing shows yet");
        assert_eq!(level(WEEKS_FROM + 1.0), Level::Weeks);
        assert_eq!(level(31.0 * DAYS_FROM), Level::Weeks);
        assert_eq!(level(31.0 * DAYS_FROM + 1.0), Level::Days);
        assert_eq!(level(100_000.0), Level::Days);
        let widths: Vec<f32> = (0..400).map(|i| i as f32 * 3.0).collect();
        let rank = |l: Level| match l {
            Level::None => 0,
            Level::Weeks => 1,
            Level::Days => 2,
        };
        assert!(widths.windows(2).all(|w| rank(level(w[0])) <= rank(level(w[1]))));
    }
}

#[cfg(test)]
mod sunday_tests {
    use super::*;

    fn w(number: u32, first: u32, last: u32) -> Week {
        Week { number, first, last }
    }

    // spec: LINK-038
    #[test]
    fn link_038_weeks_that_start_on_sunday_number_the_week_with_1_january_as_week_1_also_at_a_year_border() {
        let n = |y, m, d| week_number(days_from_civil(y, m, d), false);
        // 1 January 2025 is a Wednesday: Sunday 29 December 2024 to Saturday 4 January is week 1 of 2025
        assert_eq!((n(2024, 12, 28), n(2024, 12, 29), n(2024, 12, 31), n(2025, 1, 1), n(2025, 1, 4)), (52, 1, 1, 1, 1));
        assert_eq!((n(2025, 1, 5), n(2025, 1, 11), n(2025, 1, 12)), (2, 2, 3));
        // 1 January 2023 is a Sunday: it starts week 1; 31 December 2022 (Saturday) ends week 53 of 2022
        assert_eq!((n(2022, 12, 31), n(2023, 1, 1), n(2023, 1, 7), n(2023, 1, 8)), (53, 1, 1, 2));
        // 1 January 2022 is a Saturday: week 1 is only the week of that day, 26 December to 1 January
        assert_eq!((n(2021, 12, 25), n(2021, 12, 26), n(2022, 1, 1), n(2022, 1, 2)), (52, 1, 1, 2));
        // the leap day
        assert_eq!((n(2024, 2, 29), n(2024, 3, 2), n(2024, 3, 3)), (9, 9, 10));
        // monday: ISO, as before
        assert_eq!(week_number(days_from_civil(2024, 12, 30), true), 1);
        assert_eq!(week_start(days_from_civil(2025, 1, 1), true), days_from_civil(2024, 12, 30));
        assert_eq!(week_start(days_from_civil(2025, 1, 1), false), days_from_civil(2024, 12, 29));
    }

    // spec: LINK-038
    #[test]
    fn link_038_a_sunday_start_cuts_the_months_at_other_days_and_every_day_is_still_in_one_week() {
        // December 2024 starts on a Sunday: 1 to 7 is one week, the last week 29 to 31 holds 1 January 2025
        assert_eq!(month_weeks(2024, 12, false), [w(49, 1, 7), w(50, 8, 14), w(51, 15, 21), w(52, 22, 28), w(1, 29, 31)]);
        assert_eq!(month_weeks(2025, 1, false), [w(1, 1, 4), w(2, 5, 11), w(3, 12, 18), w(4, 19, 25), w(5, 26, 31)], "the week of 1 January goes on from December");
        for year in [1999, 2022, 2023, 2024, 2100] {
            for (m, weeks) in year_weeks(year, false).iter().enumerate() {
                assert_eq!((weeks[0].first, weeks.last().unwrap().last), (1, days_in_month(year, m as u32 + 1)));
                assert!(weeks.windows(2).all(|p| p[0].last + 1 == p[1].first));
                assert!(weeks.iter().skip(1).all(|k| crate::time::weekday(days_from_civil(year, m as u32 + 1, k.first)) == 6), "a week starts on a Sunday, the first of a month aside");
            }
        }
        assert_ne!(month_weeks(2024, 3, true), month_weeks(2024, 3, false));
    }
}
