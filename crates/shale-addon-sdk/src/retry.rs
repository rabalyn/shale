//! The retry wait (EXT-251): a request the server answers with 429 or 503 is tried again after the wait the server names in `Retry-After`
//! (whole seconds), or else after a back-off. The attempts are counted, so a server that never stops asking ends the run with an error, and the
//! wait goes through [`Host::wait`], so a fake host records it and a test never waits (DEV-130: a test counts waits, it does not time them).

use crate::host::Host;
use std::time::Duration;

/// What to do after the first try fails with a status that says "come back later".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Tries after the first one.
    pub retries: u32,
    /// The wait before the first retry when the server names none; each retry doubles it, up to `backoff_cap` (`Fixed`: it stays the same).
    pub first: Duration,
    /// The longest back-off without a `Retry-After`.
    pub backoff_cap: Duration,
    /// The longest a `Retry-After` is obeyed.
    pub retry_after_cap: Duration,
    /// The back-off doubles with each retry (`false`: it is always `first`).
    pub doubling: bool,
}

impl RetryPolicy {
    /// Five retries, back-off 1 s, 2 s, 4 s ... up to 30 s, a `Retry-After` obeyed up to 5 minutes.
    pub const DEFAULT: RetryPolicy = RetryPolicy { retries: 5, first: Duration::from_secs(1), backoff_cap: Duration::from_secs(30), retry_after_cap: Duration::from_secs(300), doubling: true };

    /// The wait before try number `attempt + 1` (`attempt` counts from 0 for the first retry): `Retry-After` when the server named a number of
    /// seconds, else the back-off. A `Retry-After` that is a date, or any other text, is taken as none.
    pub fn delay(&self, attempt: u32, retry_after: Option<&str>) -> Duration {
        match retry_after.and_then(|r| r.trim().parse::<u64>().ok()) {
            Some(secs) => Duration::from_secs(secs).min(self.retry_after_cap),
            None if self.doubling => self.first.saturating_mul(1u32 << attempt.min(10)).min(self.backoff_cap),
            None => self.first.min(self.backoff_cap),
        }
    }
}

impl Default for RetryPolicy {
    fn default() -> RetryPolicy {
        RetryPolicy::DEFAULT
    }
}

/// The retries of one request: counts the attempts against a [`RetryPolicy`].
#[derive(Debug, Clone)]
pub struct Retry {
    policy: RetryPolicy,
    done: u32,
}

impl Retry {
    pub fn new(policy: RetryPolicy) -> Retry {
        Retry { policy, done: 0 }
    }

    /// How many retries were made.
    pub fn attempts(&self) -> u32 {
        self.done
    }

    /// The wait before the next retry, which counts as made; `None` when the policy allows no more (the caller fails the request).
    pub fn next_delay(&mut self, retry_after: Option<&str>) -> Option<Duration> {
        if self.done >= self.policy.retries {
            return None;
        }
        let wait = self.policy.delay(self.done, retry_after);
        self.done += 1;
        Some(wait)
    }

    /// Waits through the host for the next retry; `false` when no retry is left, or when the person cancelled the task meanwhile (no wait is made then).
    pub fn wait(&mut self, host: &mut (impl Host + ?Sized), retry_after: Option<&str>) -> bool {
        if host.cancelled() {
            return false;
        }
        match self.next_delay(retry_after) {
            Some(wait) => {
                host.wait(wait);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeHost;

    // spec: EXT-251
    #[test]
    fn ext_251_the_wait_is_retry_after_when_named_else_a_doubling_back_off_with_caps() {
        let p = RetryPolicy::DEFAULT;
        let secs = |a, r| p.delay(a, r).as_secs();
        assert_eq!([secs(0, None), secs(1, None), secs(2, None), secs(5, None), secs(40, None)], [1, 2, 4, 30, 30]);
        assert_eq!(secs(0, Some(" 7 ")), 7);
        assert_eq!(secs(0, Some("100000")), 300);
        assert_eq!(secs(1, Some("Wed, 21 Oct 2026 07:28:00 GMT")), 2);
        let fixed = RetryPolicy { doubling: false, first: Duration::from_secs(2), ..RetryPolicy::DEFAULT };
        assert_eq!([fixed.delay(0, None).as_secs(), fixed.delay(3, None).as_secs()], [2, 2]);
    }

    // spec: EXT-251
    #[test]
    fn ext_251_the_attempts_are_counted_and_the_waits_go_through_the_host() {
        let mut host = FakeHost::new();
        let mut retry = Retry::new(RetryPolicy { retries: 3, ..RetryPolicy::DEFAULT });
        let mut made = 0;
        while retry.wait(&mut host, if made == 1 { Some("9") } else { None }) {
            made += 1;
        }
        assert_eq!((made, retry.attempts()), (3, 3));
        assert_eq!(host.waits, [Duration::from_secs(1), Duration::from_secs(9), Duration::from_secs(4)]);
        assert_eq!(retry.next_delay(None), None);
    }

    // spec: EXT-251
    #[test]
    fn ext_251_a_cancelled_task_waits_no_more() {
        let mut host = FakeHost::new();
        host.cancelled = true;
        let mut retry = Retry::new(RetryPolicy::DEFAULT);
        assert!(!retry.wait(&mut host, None));
        assert!(host.waits.is_empty());
        assert_eq!(retry.attempts(), 0);
    }
}
