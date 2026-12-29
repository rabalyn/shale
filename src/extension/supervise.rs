//! The timing rules of EXT-002 as pure functions of the time they are given (`Instant`s the caller passes), so the
//! backoff, the crash loop and the idle stop are tested without waiting.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Every duration and limit of the supervision. A test passes milliseconds.
#[derive(Debug, Clone)]
pub struct Timing {
    /// The time between two pings of a running extension.
    pub heartbeat: Duration,
    /// An answer to a ping that takes longer than this means the extension hangs: it is stopped and restarted.
    pub heartbeat_timeout: Duration,
    /// The `ssp/hello` must be answered within this.
    pub handshake_timeout: Duration,
    /// The wait before the first restart; it doubles for each failure in the window.
    pub backoff_base: Duration,
    pub backoff_max: Duration,
    /// More than `max_restarts` failures within this window are a crash loop.
    pub crash_window: Duration,
    pub max_restarts: usize,
    /// An extension with no request in flight and no long-lived connection is stopped after this much quiet.
    pub idle_timeout: Duration,
    /// A stopping extension has this long to end after its input is closed before it is killed.
    pub stop_grace: Duration,
}

/// How long an add-on with `[storage]` is given to close its databases before it is killed (EXT-491).
pub const STORAGE_STOP_GRACE: Duration = Duration::from_secs(10);

impl Timing {
    /// These timings for an add-on that has a `[storage]` or not: with one, its stop gets at least [`STORAGE_STOP_GRACE`].
    pub fn allowing_storage(mut self, storage: bool) -> Timing {
        if storage {
            self.stop_grace = self.stop_grace.max(STORAGE_STOP_GRACE);
        }
        self
    }
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            heartbeat: Duration::from_secs(15),
            heartbeat_timeout: Duration::from_secs(10),
            handshake_timeout: Duration::from_secs(10),
            backoff_base: Duration::from_secs(1),
            backoff_max: Duration::from_secs(60),
            crash_window: Duration::from_secs(300),
            max_restarts: 5,
            idle_timeout: Duration::from_secs(300),
            stop_grace: Duration::from_secs(2),
        }
    }
}

/// What to do after a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// Start it again at this time; `attempt` counts the failures of the window (1 for the first).
    RetryAt { at: Instant, attempt: usize },
    /// Too many failures in the window: stay stopped and show a banner until the person retries.
    CrashLoop,
}

/// The failures of the window.
#[derive(Debug, Default)]
pub struct Restarts {
    failures: VecDeque<Instant>,
}

impl Restarts {
    /// Records a failure at `now`; failures older than the window no longer count.
    pub fn record_failure(&mut self, now: Instant, timing: &Timing) -> Next {
        while self.failures.front().is_some_and(|t| now.saturating_duration_since(*t) > timing.crash_window) {
            self.failures.pop_front();
        }
        self.failures.push_back(now);
        let attempt = self.failures.len();
        if attempt > timing.max_restarts {
            return Next::CrashLoop;
        }
        let doublings = u32::try_from(attempt - 1).unwrap_or(u32::MAX).min(30);
        let wait = timing.backoff_base.saturating_mul(1 << doublings).min(timing.backoff_max);
        Next::RetryAt { at: now + wait, attempt }
    }

    /// The person retried after a crash loop.
    pub fn clear(&mut self) {
        self.failures.clear();
    }
}

/// An extension that has been quiet since `last_activity` is stopped when nothing is in flight (`busy` is a pending
/// request or a long-lived connection such as a chat sync) and the idle timeout is over.
pub fn idle_expired(last_activity: Instant, now: Instant, busy: bool, timing: &Timing) -> bool {
    !busy && now.saturating_duration_since(last_activity) >= timing.idle_timeout
}
