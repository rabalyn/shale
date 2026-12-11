//! When an idle window next needs a frame (PERF-020, ADR-0066 rule 2): every tick that has work
//! due at a time says when, and the window asks the context for **one** repaint, at the earliest
//! of them. A window with nothing due, no job running and nothing animated asks for nothing but
//! the safety frame.
//!
//! egui keeps the earliest of the `request_repaint_after` calls of a pass (`egui-0.37.0/src/context.rs`,
//! `request_repaint_after`: `if delay < viewport.repaint.repaint_delay`), and starts every pass
//! with no delay at all, so every frame that runs names its due times again (a new `Scheduler`
//! and [`Scheduler::ask`] at its end). The scheduler is the only
//! caller for the due times it knows; things that need frames while they run (animations, the
//! typing rest, a job that is polled) still ask for themselves, and the earliest of all wins.

use eframe::egui;
use std::time::{Duration, Instant};

/// A frame at least this often, whatever else is due (PERF-024): the window of a feature whose
/// timer is only looked at in its tick (a sync interval of minutes, "5 min ago") is never more
/// than this late. The one slow net under all the due times.
pub const SAFETY_EVERY: Duration = Duration::from_secs(60);

/// A due time that has passed but was not acted on (an autosave that waits for a running sync)
/// is tried again after this, not in a loop of frames without pause.
const RETRY_AFTER: Duration = Duration::from_millis(100);

/// The due times the ticks of the frame in progress have named.
#[derive(Default)]
pub struct Scheduler {
    wakes: Vec<(&'static str, Instant)>,
}

impl Scheduler {
    /// `who` has work due at `when`.
    pub fn wake_at(&mut self, who: &'static str, when: Instant) {
        self.wakes.push((who, when));
    }

    /// `who` has work due `after` `now`.
    pub fn wake_in(&mut self, who: &'static str, now: Instant, after: Duration) {
        self.wake_at(who, now + after);
    }

    /// Who is due first and how long from `now` (none: nothing is due). A due time that is past
    /// is [`RETRY_AFTER`] away, not zero.
    pub fn next(&self, now: Instant) -> Option<(&'static str, Duration)> {
        self.wakes.iter().min_by_key(|(_, when)| *when).map(|(who, when)| (*who, when.saturating_duration_since(now).max(RETRY_AFTER)))
    }

    /// End of the frame: one repaint for the earliest due time, and the safety frame after it.
    pub fn ask(&self, ctx: &egui::Context, now: Instant) {
        let after = self.next(now).map_or(SAFETY_EVERY, |(_, d)| d.min(SAFETY_EVERY));
        ctx.request_repaint_after(after);
    }
}

/// How long work that failed waits before it is tried again (PERF-025): a second, then twice as long
/// each time, never more than half a minute.
pub fn backoff(failures: u32) -> Duration {
    Duration::from_secs(1u64 << failures.saturating_sub(1).min(5)).min(Duration::from_secs(30))
}

/// The wait of work that failed and stays due, such as a note that cannot be saved: without it the
/// work is due in the past and the window would try it at every pause of the scheduler for good. A new
/// edit (a later `edit` stamp) is not held back by it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Retry {
    edit: Option<Instant>,
    at: Option<Instant>,
    failures: u32,
}

impl Retry {
    /// The work for the edit stamped `edit` failed at `now`; the failures count again from one for a new edit.
    pub fn failed(&mut self, edit: Instant, now: Instant) {
        if self.edit != Some(edit) {
            self.failures = 0;
        }
        self.failures += 1;
        self.edit = Some(edit);
        self.at = Some(now + backoff(self.failures));
    }

    /// The work is done: nothing waits.
    pub fn clear(&mut self) {
        *self = Retry::default();
    }

    /// When the work for the edit stamped `edit` is due: `base`, or later while a failure of this very edit waits.
    pub fn due(&self, edit: Instant, base: Instant) -> Instant {
        match (self.edit, self.at) {
            (Some(e), Some(at)) if e == edit => base.max(at),
            _ => base,
        }
    }
}

/// The clock of the due times: the real one; a test moves it forward with [`advance`] instead of
/// waiting (DEV-058), and a window of tests that holds the wall clock (`ui_test_support::HeldClock`) does not run on
/// while the frames take their time: it stands where it was until a test moves it.
pub fn now() -> Instant {
    #[cfg(test)]
    {
        test_clock::now()
    }
    #[cfg(not(test))]
    {
        Instant::now()
    }
}

/// The unix seconds of the same clock, for what is stamped in seconds (the undo histories).
pub fn unix_now() -> u64 {
    crate::time::now().max(0) as u64 + offset().as_secs()
}

/// How far a test has moved the clock; none in the program.
fn offset() -> Duration {
    #[cfg(test)]
    {
        test_clock::offset()
    }
    #[cfg(not(test))]
    {
        Duration::ZERO
    }
}

/// The seconds from `now` until the next local midnight, and one more: the day changes (the task
/// reminders of the day, "today" of the calendar and of the daily note).
pub fn until_next_day(unix: i64) -> Duration {
    let (_, secs_of_day) = crate::time::utc_to_local(unix);
    Duration::from_secs((86_400 - secs_of_day).max(1) as u64 + 1)
}

/// Moves the clock of the due times of this test thread.
#[cfg(test)]
pub(crate) fn advance(by: Duration) {
    test_clock::advance(by);
}

#[cfg(test)]
mod test_clock {
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    thread_local! {
        static OFFSET: Cell<Duration> = const { Cell::new(Duration::ZERO) };
        /// where the clock stands while the wall clock is held
        static HELD_AT: Cell<Option<Instant>> = const { Cell::new(None) };
    }

    pub(super) fn now() -> Instant {
        let real = if crate::ui_test_support::clock_held() {
            HELD_AT.with(|h| {
                let at = h.get().unwrap_or_else(Instant::now);
                h.set(Some(at));
                at
            })
        } else {
            HELD_AT.with(|h| h.set(None));
            Instant::now()
        };
        real + offset()
    }

    pub(super) fn offset() -> Duration {
        OFFSET.with(Cell::get)
    }

    pub(super) fn advance(by: Duration) {
        OFFSET.with(|o| o.set(o.get() + by));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: PERF-020
    #[test]
    fn perf_020_the_earliest_due_time_wins_and_a_frame_starts_with_none() {
        let t0 = Instant::now();
        let mut s = Scheduler::default();
        assert_eq!(s.next(t0), None, "nothing due, nothing asked for");
        s.wake_in("state", t0, Duration::from_secs(5));
        s.wake_in("autosave", t0, Duration::from_secs(1));
        s.wake_at("undo", t0 + Duration::from_secs(3));
        assert_eq!(s.next(t0), Some(("autosave", Duration::from_secs(1))));
        assert_eq!(s.next(t0 + Duration::from_secs(1)).map(|(w, _)| w), Some("autosave"), "a due time that is past stays the first");
        assert_eq!(s.next(t0 + Duration::from_secs(2)), Some(("autosave", RETRY_AFTER)), "and is tried again soon, not at once");
        s = Scheduler::default();
        assert_eq!(s.next(t0), None, "the ticks name their due times again in each frame");
    }

    // spec: PERF-020, PERF-024
    #[test]
    fn perf_020_the_safety_frame_is_the_longest_wait_the_context_is_asked_for() {
        let ctx = egui::Context::default();
        let t0 = Instant::now();
        let ask = |s: &Scheduler| {
            // (the first passes of a context repaint at once)
            for _ in 0..3 {
                ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
            }
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| s.ask(ui.ctx(), t0));
            out.textures_delta.clear();
            out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
        };
        let mut s = Scheduler::default();
        assert_eq!(ask(&s), SAFETY_EVERY, "nothing due: the safety frame");
        s.wake_in("autosave", t0, Duration::from_secs(2));
        assert_eq!(ask(&s), Duration::from_secs(2), "egui keeps the earliest of this and the safety frame");
        s = Scheduler::default();
        s.wake_in("midnight", t0, Duration::from_secs(3600));
        assert_eq!(ask(&s), SAFETY_EVERY, "a later due time does not delay the safety frame");
    }

    // spec: PERF-025
    #[test]
    fn perf_025_a_failure_waits_a_second_then_longer_up_to_half_a_minute_and_a_new_edit_is_not_held_back() {
        let t0 = Instant::now();
        let secs: Vec<u64> = (1..=9).map(|n| backoff(n).as_secs()).collect();
        assert_eq!(secs, [1, 2, 4, 8, 16, 30, 30, 30, 30]);
        let mut r = Retry::default();
        let base = t0 + Duration::from_millis(800);
        assert_eq!(r.due(t0, base), base, "nothing failed");
        r.failed(t0, t0 + Duration::from_secs(1));
        assert_eq!(r.due(t0, base), t0 + Duration::from_secs(2));
        r.failed(t0, t0 + Duration::from_secs(2));
        assert_eq!(r.due(t0, base), t0 + Duration::from_secs(4), "twice as long");
        let edited = t0 + Duration::from_secs(3);
        assert_eq!(r.due(edited, edited + Duration::from_millis(800)), edited + Duration::from_millis(800), "a new edit is tried at once");
        r.failed(edited, edited + Duration::from_secs(1));
        assert_eq!(r.due(edited, edited), edited + Duration::from_secs(2), "and counts from one again");
        r.clear();
        assert_eq!(r.due(edited, base), base);
    }

    // spec: PERF-020
    #[test]
    fn perf_020_the_test_clock_moves_the_due_times_without_waiting() {
        let before = now();
        advance(Duration::from_secs(90));
        assert!(now() >= before + Duration::from_secs(90));
        assert!(unix_now() >= crate::time::now() as u64 + 90);
    }

    // spec: PERF-023
    #[test]
    fn perf_023_the_day_changes_one_second_after_local_midnight() {
        let day = crate::time::days_from_civil(2026, 12, 7) * 86_400;
        let midnight_minus_10 = day - 10 - crate::time::local_offset(day);
        let wait = until_next_day(midnight_minus_10);
        assert!((10..=12).contains(&wait.as_secs()), "{wait:?}");
        assert!(until_next_day(midnight_minus_10 + 86_400).as_secs() >= 1);
    }
}
