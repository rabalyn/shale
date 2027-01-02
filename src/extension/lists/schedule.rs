//! When one account is asked again (EXT-566): a plain piece without a clock of its own. The caller says what time it is, in seconds.
//! One request is out for each account; that is the round's business, not the schedule's.

/// The longest wait after errors, in seconds.
pub const MAX_WAIT: i64 = 600;

#[derive(Debug, Default)]
pub struct Schedule {
    /// When the last round ended.
    ended: Option<i64>,
    errors: u32,
    /// Ask at once: something came into view, or the person asked.
    forced: bool,
}

impl Schedule {
    /// The seconds from the end of a round to the next: `interval`, doubled after each error up to [`MAX_WAIT`].
    pub fn wait(&self, interval: i64) -> i64 {
        if self.errors == 0 {
            return interval;
        }
        interval.saturating_mul(1 << self.errors.min(10)).min(MAX_WAIT).max(interval)
    }

    pub fn due(&self, now: i64, interval: i64) -> bool {
        self.forced || self.seconds_left(now, interval) == 0
    }

    /// How long until the interval is over; 0 before the first round and after a clock that went back.
    pub fn seconds_left(&self, now: i64, interval: i64) -> i64 {
        match self.ended {
            Some(ended) if now >= ended => (self.wait(interval) - (now - ended)).max(0),
            _ => 0,
        }
    }

    pub fn started(&mut self) {
        self.forced = false;
    }

    pub fn finished(&mut self, now: i64, ok: bool) {
        self.ended = Some(now);
        self.errors = if ok { 0 } else { self.errors.saturating_add(1) };
    }

    /// Refresh, by hand: at once, and the wait after errors starts again.
    pub fn refresh(&mut self) {
        self.forced = true;
        self.errors = 0;
    }

    /// The view was opened, or a list that was never read came into it.
    pub fn came_into_view(&mut self) {
        self.forced = true;
    }
}

#[cfg(test)]
#[path = "schedule_tests.rs"]
mod tests;
