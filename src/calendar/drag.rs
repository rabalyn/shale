//! Moving and resizing events by dragging them in the calendar views (CAL-036 to CAL-038): the time
//! maths (snapping, lengths, days), the geometry of what is under the pointer and the state of
//! a drag in progress. What is written back is `CalendarStore::reschedule`.

use crate::calendar::ics::Event;
use crate::calendar::store::Occ;
use crate::time as t;
use eframe::egui::{Pos2, Rect};

/// The grid times snap to: 15 minutes (CAL-037).
pub const SNAP_SECS: i64 = 15 * 60;
/// The shortest an event can be made by dragging its bottom edge (CAL-037).
pub const MIN_SECS: i64 = 15 * 60;

/// What a drag does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// the event goes to another time or day
    Move,
    /// the bottom edge goes to another time
    Resize,
    /// the top edge of an event that spans several days goes to another time (CAL-042)
    ResizeStart,
}

/// Where the dragged event was grabbed, which says what the pointer is measured on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Grid {
    /// the days of the month (also the small month with its list)
    Month,
    /// the hours of the week or day view
    Hours,
    /// the all-day lane of the week and day views
    Lane,
}

/// The nearest multiple of [`SNAP_SECS`] (a tie goes up).
pub fn snap(v: i64) -> i64 {
    (v + SNAP_SECS / 2).div_euclid(SNAP_SECS) * SNAP_SECS
}

/// A time on the event's own clock as one number: days × 86 400 + seconds of the day.
fn wall_secs(ev: &Event, v: i64) -> i64 {
    let (d, s) = ev.wall(v);
    d * 86_400 + s
}

/// The opposite of [`wall_secs`].
fn at_wall_secs(ev: &Event, w: i64) -> i64 {
    ev.at_wall(w.div_euclid(86_400), w.rem_euclid(86_400))
}

/// The occurrence `start` .. `end` of `ev` moved by `delta` seconds on the event's clock. A timed
/// event gets its start on the grid when `on_grid`, and keeps its length as the clock shows it
/// (over a summer-time change an hour stays an hour on the clock, CAL-031). An all-day event goes
/// by whole days (the delta rounded to days).
pub fn moved(ev: &Event, start: i64, end: i64, delta: i64, on_grid: bool) -> (i64, i64) {
    if ev.all_day {
        let days = (delta + 43_200).div_euclid(86_400);
        return (start + days * 86_400, end + days * 86_400);
    }
    let len = wall_secs(ev, end) - wall_secs(ev, start);
    let w = wall_secs(ev, start) + delta;
    let w = if on_grid { snap(w) } else { w };
    (at_wall_secs(ev, w), at_wall_secs(ev, w + len))
}

/// The occurrence with its end at `new_end` (UTC), on the grid and at least [`MIN_SECS`] after the
/// start. An all-day event has no end to drag and stays as it is.
pub fn resized(ev: &Event, start: i64, end: i64, new_end: i64) -> (i64, i64) {
    if ev.all_day {
        return (start, end);
    }
    let e = at_wall_secs(ev, snap(wall_secs(ev, new_end)));
    (start, e.max(start + MIN_SECS))
}

/// The occurrence with its start at `new_start` (UTC), on the grid and at least [`MIN_SECS`] before
/// the end; the end never moves (CAL-042). An all-day event has no edge to drag.
pub fn resized_start(ev: &Event, start: i64, end: i64, new_start: i64) -> (i64, i64) {
    if ev.all_day {
        return (start, end);
    }
    let s = at_wall_secs(ev, snap(wall_secs(ev, new_start)));
    (s.min(end - MIN_SECS), end)
}

/// Everything of a drag in progress that is known when it starts.
#[derive(Clone, Debug)]
pub struct Gesture {
    pub occ: Occ,
    pub kind: Kind,
    pub grid: Grid,
    /// the day (local day number) of the chip, block or entry that was grabbed
    pub day: i64,
    /// the time of that day under the pointer when it was grabbed (hours grid)
    pub grab_secs: i64,
    /// why this event cannot be moved, when it cannot (CAL-039)
    pub blocked: Option<String>,
    /// a timed event that spans several days: its edges follow the pointer over the days (CAL-042)
    pub multi: bool,
}

/// The question "only this date or all repeats?" after a drop on a repeating event (CAL-038).
#[derive(Clone, Debug)]
pub struct Ask {
    pub occ: Occ,
    pub start: i64,
    pub end: i64,
    pub kind: Kind,
    pub pos: Pos2,
}

/// The month grid of this frame.
#[derive(Clone, Copy, Debug)]
pub struct MonthGeom {
    pub grid: Rect,
    pub cw: f32,
    pub ch: f32,
    /// the day of the first cell
    pub first: i64,
    pub rows: i64,
}

/// The hour grid of this frame.
#[derive(Clone, Debug)]
pub struct HoursGeom {
    /// the whole grid (more than shown while it is scrolled)
    pub gr: Rect,
    /// the part that is on screen
    pub vis: Rect,
    pub gutter: f32,
    pub col_w: f32,
    pub hour_h: f32,
    pub days: Vec<i64>,
}

/// The all-day lane of this frame.
#[derive(Clone, Debug)]
pub struct LaneGeom {
    pub bounds: Rect,
    pub x0: f32,
    pub col_w: f32,
    pub days: Vec<i64>,
}

/// Where the dragged occurrence would go, and the box that shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub start: i64,
    pub end: i64,
    /// the cell, column or block to light up, when it is on screen
    pub rect: Option<Rect>,
    /// "10:00 – 11:15" for a timed event
    pub label: String,
}

/// The state of the dragging of one calendar view.
#[derive(Default)]
pub struct State {
    pub gesture: Option<Gesture>,
    pub ask: Option<Ask>,
    pub month: Option<MonthGeom>,
    pub hours: Option<HoursGeom>,
    pub lane: Option<LaneGeom>,
    /// drawn where the keys are not this view's (CAL-040)
    pub keys_elsewhere: bool,
}

fn clock_text(start: i64, end: i64) -> String {
    let (_, s) = t::utc_to_local(start);
    let (ed, es) = t::utc_to_local(end);
    let (sd, _) = t::utc_to_local(start);
    format!("{} – {}", t::hhmm(s), if es == 0 && ed > sd { "24:00".to_string() } else { t::hhmm(es) })
}

impl HoursGeom {
    /// The seconds since midnight at height `y`, within the day.
    fn secs_at(&self, y: f32) -> i64 {
        (((y - self.gr.min.y) / self.hour_h * 3600.0).round() as i64).clamp(0, 86_400)
    }

    /// The day of the column under `x`, the first or the last one when the pointer is beside the columns.
    fn day_near(&self, x: f32) -> i64 {
        let c = ((x - self.gr.min.x - self.gutter) / self.col_w).floor().max(0.0) as usize;
        self.days[c.min(self.days.len() - 1)]
    }

    fn col_at(&self, x: f32) -> Option<usize> {
        let c = ((x - self.gr.min.x - self.gutter) / self.col_w).floor();
        (c >= 0.0 && (c as usize) < self.days.len()).then_some(c as usize)
    }

    /// The box of `start` .. `end` in the column of `day` (clipped to that day).
    fn block(&self, day: i64, start: i64, end: i64) -> Option<Rect> {
        let i = self.days.iter().position(|d| *d == day)?;
        let (day0, day1) = (t::local_to_utc(day, 0), t::local_to_utc(day + 1, 0));
        let s = (start.max(day0) - day0) as f32 / 3600.0;
        let e = ((end.min(day1) - day0) as f32 / 3600.0).max(s + 0.25);
        let x0 = self.gr.min.x + self.gutter + self.col_w * i as f32;
        Some(Rect::from_min_max(Pos2::new(x0 + 1.0, self.gr.min.y + s * self.hour_h + 1.0), Pos2::new(x0 + self.col_w - 1.0, self.gr.min.y + e * self.hour_h - 1.0)))
    }
}

impl State {
    /// Forget the geometry of the last frame: the views draw it again.
    pub fn begin_frame(&mut self) {
        self.month = None;
        self.hours = None;
        self.lane = None;
    }

    /// A drag of `occ` starts at `grab`.
    pub fn start(&mut self, occ: &Occ, kind: Kind, grid: Grid, day: i64, grab: Pos2, blocked: Option<String>) {
        let grab_secs = match (&self.hours, grid) {
            (Some(h), Grid::Hours) => h.secs_at(grab.y),
            _ => 0,
        };
        let multi = !occ.all_day && occ.start_day() != occ.end_day();
        self.gesture = Some(Gesture { occ: occ.clone(), kind, grid, day, grab_secs, blocked, multi });
    }

    /// Where `g` would put its event with the pointer at `p`; None when the pointer is not over
    /// the grid this drag works on (the event is then not moved by this view).
    pub fn target(&self, g: &Gesture, ev: &Event, p: Pos2) -> Option<Target> {
        let (o, e) = (&g.occ, ev);
        match (g.kind, g.grid) {
            (Kind::Resize | Kind::ResizeStart, _) => {
                let h = self.hours.as_ref()?;
                // an event within a day keeps its edge on that day; one over several days follows the pointer over the days
                let day = if g.multi { h.day_near(p.x) } else { g.day };
                let at = t::local_to_utc(day, h.secs_at(p.y));
                let (start, end) = if g.kind == Kind::Resize { resized(e, o.start, o.end, at) } else { resized_start(e, o.start, o.end, at) };
                let edge = t::utc_to_local(if g.kind == Kind::Resize { end - 1 } else { start }).0;
                Some(Target { start, end, rect: h.block(edge, start, end), label: clock_text(start, end) })
            }
            (Kind::Move, Grid::Month) => {
                let m = self.month.as_ref()?;
                if !m.grid.contains(p) {
                    return None;
                }
                let (col, row) = (((p.x - m.grid.min.x) / m.cw).floor() as i64, ((p.y - m.grid.min.y) / m.ch).floor() as i64);
                let (col, row) = (col.clamp(0, 6), row.clamp(0, m.rows - 1));
                let day = m.first + row * 7 + col;
                let (start, end) = moved(e, o.start, o.end, (day - g.day) * 86_400, false);
                let cell = Rect::from_min_size(m.grid.min + eframe::egui::Vec2::new(m.cw * col as f32, m.ch * row as f32), eframe::egui::Vec2::new(m.cw, m.ch));
                Some(Target { start, end, rect: Some(cell), label: String::new() })
            }
            (Kind::Move, Grid::Lane) => {
                let l = self.lane.as_ref()?;
                let over = l.bounds.contains(p) || self.hours.as_ref().is_some_and(|h| h.vis.contains(p));
                let c = ((p.x - l.x0) / l.col_w).floor();
                if !over || c < 0.0 || c as usize >= l.days.len() {
                    return None;
                }
                let day = l.days[c as usize];
                let (start, end) = moved(e, o.start, o.end, (day - g.day) * 86_400, false);
                let x = l.x0 + l.col_w * c;
                Some(Target { start, end, rect: Some(Rect::from_min_max(Pos2::new(x, l.bounds.min.y), Pos2::new(x + l.col_w, l.bounds.max.y))), label: String::new() })
            }
            (Kind::Move, Grid::Hours) => {
                let h = self.hours.as_ref()?;
                if !h.vis.contains(p) {
                    return None;
                }
                let day = h.days[h.col_at(p.x)?];
                let delta = (day * 86_400 + h.secs_at(p.y)) - (g.day * 86_400 + g.grab_secs);
                let (start, end) = moved(e, o.start, o.end, delta, true);
                let rect = h.block(t::utc_to_local(start).0, start, end).or_else(|| h.block(day, start, end));
                Some(Target { start, end, rect, label: clock_text(start, end) })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::days_from_civil;

    const H: i64 = 3600;

    fn day(y: i32, m: u32, d: u32) -> i64 {
        days_from_civil(y, m, d)
    }

    fn berlin(y: i32, m: u32, d: u32, h: i64, min: i64, len: i64) -> Option<Event> {
        crate::calendar::ics::register_zones();
        t::zone_known("Europe/Berlin").then(|| {
            let start = t::zoned_to_utc("Europe/Berlin", day(y, m, d), h * H + min * 60);
            Event { uid: "e".into(), start, end: start + len, tzid: Some("Europe/Berlin".into()), ..Default::default() }
        })
    }

    /// An event with no zone: its clock is this computer's.
    fn local(y: i32, m: u32, d: u32, h: i64, min: i64, len: i64) -> Event {
        let start = t::local_to_utc(day(y, m, d), h * H + min * 60);
        Event { uid: "e".into(), start, end: start + len, ..Default::default() }
    }

    // spec: CAL-037
    #[test]
    fn cal_037_times_snap_to_quarter_hours_and_a_tie_goes_up() {
        assert_eq!([snap(0), snap(449), snap(450), snap(900), snap(1349), snap(1350)], [0, 0, 900, 900, 900, 1800]);
        assert_eq!(snap(-450), 0, "before midnight too");
        assert_eq!(snap(-451), -900);
        assert_eq!(snap(86_400 * 3 + 440), 86_400 * 3);
    }

    // spec: CAL-036, CAL-037
    #[test]
    fn cal_036_a_move_snaps_the_start_and_keeps_the_length_across_days() {
        let e = local(2026, 11, 20, 10, 7, 90 * 60);
        // 10:07 + 2 h 20 min = 12:27, which snaps to 12:30; the length stays 90 minutes
        let (s, en) = moved(&e, e.start, e.end, 2 * H + 20 * 60, true);
        assert_eq!(t::utc_to_local(s), (day(2026, 11, 20), 12 * H + 30 * 60));
        assert_eq!(en - s, 90 * 60);
        // over midnight: 23:00 + 2 h goes to the next day
        let late = local(2026, 11, 20, 23, 0, H);
        let (s, en) = moved(&late, late.start, late.end, 2 * H, true);
        assert_eq!((t::utc_to_local(s), t::utc_to_local(en)), ((day(2026, 11, 21), H), (day(2026, 11, 21), 2 * H)));
        // back over a month end: -3 days from 2 December
        let first = local(2026, 12, 2, 9, 0, H);
        let (s, _) = moved(&first, first.start, first.end, -3 * 86_400, false);
        assert_eq!(t::utc_to_local(s), (day(2026, 11, 29), 9 * H));
    }

    // spec: CAL-036
    #[test]
    fn cal_036_a_move_by_days_keeps_the_clock_time_even_off_the_grid() {
        let e = local(2026, 11, 20, 10, 7, H);
        let (s, en) = moved(&e, e.start, e.end, 86_400, false);
        assert_eq!(t::utc_to_local(s), (day(2026, 11, 21), 10 * H + 7 * 60));
        assert_eq!(en - s, H);
        // no move: the same
        assert_eq!(moved(&e, e.start, e.end, 0, false), (e.start, e.end));
    }

    // spec: CAL-037
    #[test]
    fn cal_037_a_move_over_a_summer_time_change_keeps_the_clock_time_and_the_clock_length() {
        // Berlin switched to summer time on Sunday 29 March 2026 at 02:00
        let Some(e) = berlin(2026, 3, 28, 10, 0, H) else { return };
        let (s, en) = moved(&e, e.start, e.end, 86_400, false);
        assert_eq!(e.wall(s), (day(2026, 3, 29), 10 * H), "10:00 stays 10:00 on the clock");
        assert_eq!(e.wall(en), (day(2026, 3, 29), 11 * H));
        assert_eq!(s - e.start, 86_400 - H, "an hour less in UTC");
        // an event over the change is 7 hours long in real time but 8 on the clock; moved a day on, the clock still says 8 (and it is 8 real hours)
        let Some(mut night) = berlin(2026, 3, 28, 22, 0, 0) else { return };
        night.end = t::zoned_to_utc("Europe/Berlin", day(2026, 3, 29), 6 * H);
        assert_eq!(night.end - night.start, 7 * H);
        let (s, en) = moved(&night, night.start, night.end, 86_400, false);
        assert_eq!((night.wall(s), night.wall(en)), ((day(2026, 3, 29), 22 * H), (day(2026, 3, 30), 6 * H)));
        assert_eq!(en - s, 8 * H);
    }

    // spec: CAL-037
    #[test]
    fn cal_037_the_end_snaps_and_is_at_least_15_minutes_after_the_start() {
        let e = local(2026, 11, 20, 10, 0, H);
        let at = |h: i64, m: i64| t::local_to_utc(day(2026, 11, 20), h * H + m * 60);
        assert_eq!(resized(&e, e.start, e.end, at(11, 53)), (e.start, at(12, 0)), "11:53 snaps to 12:00");
        assert_eq!(resized(&e, e.start, e.end, at(11, 37)), (e.start, at(11, 30)));
        assert_eq!(resized(&e, e.start, e.end, at(10, 2)), (e.start, at(10, 15)), "the shortest is 15 minutes");
        assert_eq!(resized(&e, e.start, e.end, at(9, 0)), (e.start, at(10, 15)), "never before the start");
        // an event that starts off the grid keeps its start
        let off = local(2026, 11, 20, 10, 7, H);
        assert_eq!(resized(&off, off.start, off.end, at(10, 20)).0, off.start);
    }

    // spec: CAL-037
    #[test]
    fn cal_037_an_all_day_event_moves_by_whole_days_and_has_no_end_to_drag() {
        let d = day(2026, 11, 20);
        let e = Event { uid: "a".into(), start: d * 86_400, end: (d + 2) * 86_400, all_day: true, ..Default::default() };
        assert_eq!(moved(&e, e.start, e.end, 3 * 86_400 + 600, false), ((d + 3) * 86_400, (d + 5) * 86_400));
        assert_eq!(moved(&e, e.start, e.end, -86_400, true), ((d - 1) * 86_400, (d + 1) * 86_400));
        assert_eq!(resized(&e, e.start, e.end, e.end + 86_400), (e.start, e.end));
    }

    fn geom() -> State {
        let gr = Rect::from_min_size(Pos2::new(0.0, 0.0), eframe::egui::Vec2::new(440.0, 2400.0));
        let days = vec![day(2026, 11, 20), day(2026, 11, 21)];
        State {
            hours: Some(HoursGeom { gr, vis: Rect::from_min_size(Pos2::new(0.0, 0.0), eframe::egui::Vec2::new(440.0, 1000.0)), gutter: 40.0, col_w: 200.0, hour_h: 100.0, days }),
            month: Some(MonthGeom { grid: Rect::from_min_size(Pos2::new(0.0, 0.0), eframe::egui::Vec2::new(700.0, 300.0)), cw: 100.0, ch: 100.0, first: day(2026, 11, 1) - 6, rows: 3 }),
            ..Default::default()
        }
    }

    // spec: CAL-036
    #[test]
    fn cal_036_the_pointer_in_the_hour_grid_gives_the_day_and_the_snapped_time() {
        let mut s = geom();
        let e = local(2026, 11, 20, 10, 0, H);
        let o = Occ { source: 0, event: 0, start: e.start, end: e.end, all_day: false };
        // grabbed at 10:20 (y = 1033)
        s.start(&o, Kind::Move, Grid::Hours, day(2026, 11, 20), Pos2::new(100.0, 1033.0 - 800.0), None);
        let g = s.gesture.clone().unwrap();
        assert_eq!(g.grab_secs, (233.0f32 / 100.0 * 3600.0).round() as i64, "the grab point of the block");
        // dropped in the second column, 2 hours lower: the next day, 12:00
        let y = 233.0 + 200.0;
        let tg = s.target(&g, &e, Pos2::new(40.0 + 200.0 + 50.0, y)).unwrap();
        assert_eq!((t::utc_to_local(tg.start), tg.end - tg.start), ((day(2026, 11, 21), 12 * H), H));
        assert_eq!(tg.label, "12:00 – 13:00");
        assert!(tg.rect.is_some_and(|r| r.min.x > 240.0), "the box is in the second column");
        // over the gutter, or below the visible part: no target
        assert!(s.target(&g, &e, Pos2::new(10.0, y)).is_none());
        assert!(s.target(&g, &e, Pos2::new(100.0, 1500.0)).is_none());
        // a pointer that did not move is no change
        let same = s.target(&g, &e, Pos2::new(100.0, 233.0)).unwrap();
        assert_eq!((same.start, same.end), (e.start, e.end));
    }

    // spec: CAL-037
    #[test]
    fn cal_037_the_bottom_edge_follows_the_pointer_within_the_day_of_the_block() {
        let mut s = geom();
        let e = local(2026, 11, 20, 10, 0, H);
        let o = Occ { source: 0, event: 0, start: e.start, end: e.end, all_day: false };
        s.start(&o, Kind::Resize, Grid::Hours, day(2026, 11, 20), Pos2::new(100.0, 1100.0), None);
        let g = s.gesture.clone().unwrap();
        let tg = s.target(&g, &e, Pos2::new(900.0, 1180.0)).unwrap();
        assert_eq!((tg.start, tg.end), (e.start, t::local_to_utc(day(2026, 11, 20), 11 * H + 45 * 60)), "11:48 snaps to 11:45, whatever the column under the pointer");
    }

    // spec: CAL-036
    #[test]
    fn cal_036_the_pointer_in_the_month_gives_the_day_and_nothing_outside() {
        let mut s = geom();
        let e = local(2026, 11, 20, 10, 7, H);
        let o = Occ { source: 0, event: 0, start: e.start, end: e.end, all_day: false };
        let from = day(2026, 11, 20);
        s.start(&o, Kind::Move, Grid::Month, from, Pos2::new(10.0, 10.0), None);
        let g = s.gesture.clone().unwrap();
        // the cell at column 3, row 1 is the first day plus 7 + 3
        let first = s.month.as_ref().unwrap().first;
        let tg = s.target(&g, &e, Pos2::new(350.0, 150.0)).unwrap();
        assert_eq!(t::utc_to_local(tg.start), (first + 10, 10 * H + 7 * 60), "the clock time is kept");
        assert!(s.target(&g, &e, Pos2::new(350.0, 350.0)).is_none(), "below the grid");
        assert!(s.target(&g, &e, Pos2::new(-5.0, 150.0)).is_none(), "left of the grid");
    }

    // spec: CAL-042
    #[test]
    fn cal_042_the_start_snaps_stays_before_the_end_and_an_all_day_event_has_none() {
        let e = local(2026, 11, 20, 15, 0, 44 * H);
        let at = |d: u32, h: i64, m: i64| t::local_to_utc(day(2026, 11, d), h * H + m * 60);
        // 08:07 on the 21st snaps to 08:00; the end stays
        assert_eq!(resized_start(&e, e.start, e.end, at(21, 8, 7)), (at(21, 8, 0), e.end));
        // behind the end: 15 minutes before it
        assert_eq!(resized_start(&e, e.start, e.end, e.end + 5 * H), (e.end - MIN_SECS, e.end));
        let all = Event { all_day: true, start: 86_400, end: 3 * 86_400, ..Default::default() };
        assert_eq!(resized_start(&all, all.start, all.end, 0), (all.start, all.end));
    }

    // spec: CAL-042
    #[test]
    fn cal_042_the_edges_of_an_event_over_several_days_follow_the_pointer_over_the_days_and_those_of_one_day_do_not() {
        let mut s = geom();
        let h = s.hours.as_ref().unwrap().clone();
        let (x0, w) = (h.gr.min.x + h.gutter, h.col_w);
        let e = local(2026, 11, 20, 15, 0, 20 * H);
        let o = Occ { source: 0, event: 0, start: e.start, end: e.end, all_day: false };
        let first = h.days[0];
        s.start(&o, Kind::Resize, Grid::Hours, first + 1, Pos2::new(x0, 100.0), None);
        let g = s.gesture.clone().unwrap();
        assert!(g.multi);
        // a column further on and a pointer beside the columns (the last one)
        let y = h.gr.min.y + h.hour_h * 10.0;
        assert_eq!(t::utc_to_local(s.target(&g, &e, Pos2::new(x0 + w * 1.5, y)).unwrap().end), (h.days[1], 10 * H));
        assert_eq!(t::utc_to_local(s.target(&g, &e, Pos2::new(x0 + w * 99.0, y)).unwrap().end).0, *h.days.last().unwrap());
        assert_eq!(t::utc_to_local(s.target(&g, &e, Pos2::new(x0 - 50.0, y)).unwrap().end).0, first);
        // an event within one day stays on its day
        let one = local(2026, 11, 20, 10, 0, H);
        let o = Occ { source: 0, event: 0, start: one.start, end: one.end, all_day: false };
        s.start(&o, Kind::Resize, Grid::Hours, day(2026, 11, 20), Pos2::new(x0, 100.0), None);
        let g = s.gesture.clone().unwrap();
        assert!(!g.multi);
        let y = h.gr.min.y + h.hour_h * 12.0;
        assert_eq!(t::utc_to_local(s.target(&g, &one, Pos2::new(x0 + w * 1.5, y)).unwrap().end), (day(2026, 11, 20), 12 * H));
    }
}
