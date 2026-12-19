//! The clock of the add-on (FRG-101): the cache, the rate limit and the back-off read the time only here, so a test moves it by hand and never waits (DEV-130).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Milliseconds since 1970.
pub trait Clock: Send + Sync {
    fn now_ms(&self) -> u64;
}

/// The system's clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
    }
}

/// A clock that moves only when told: the tests' (DEV-130).
#[derive(Debug, Clone, Default)]
pub struct ManualClock(Arc<AtomicU64>);

impl ManualClock {
    pub fn new(start_ms: u64) -> ManualClock {
        ManualClock(Arc::new(AtomicU64::new(start_ms)))
    }

    pub fn advance(&self, by: Duration) {
        self.0.fetch_add(u64::try_from(by.as_millis()).unwrap_or(u64::MAX), Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// The civil date of a day count since 1970-01-01 (the algorithm of H. Hinnant).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month as u32, day as u32)
}

/// A time as RFC 3339 in UTC (`2026-12-14T10:00:00Z`), the shape the protocol checks for `fetched_at`.
pub fn rfc3339(ms: u64) -> String {
    let secs = ms / 1000;
    let (year, month, day) = civil_from_days(i64::try_from(secs / 86_400).unwrap_or(0));
    let rest = secs % 86_400;
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// The day count since 1970-01-01 of a civil date (the inverse of [`civil_from_days`]).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = i64::from((month + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// A number of exactly the digits of `bytes`, or none.
fn digits(bytes: &[u8]) -> Option<i64> {
    if bytes.is_empty() || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    bytes.iter().try_fold(0i64, |n, b| n.checked_mul(10)?.checked_add(i64::from(b - b'0')))
}

/// Milliseconds since 1970 of an RFC 3339 time with `Z` or an offset (`2026-12-14T11:00:00+01:00`; a fraction of a second is read and dropped), or none when the text is
/// no such time or lies before 1970. Gitea and Forgejo answer with offsets, so two times of the forges can only be compared through this.
pub fn parse_rfc3339(text: &str) -> Option<u64> {
    let b = text.trim().as_bytes();
    let at = |i: usize| b.get(i).copied();
    if b.len() < 20 || !matches!(at(4), Some(b'-')) || !matches!(at(7), Some(b'-')) || !matches!(at(10), Some(b'T' | b't' | b' ')) || !matches!(at(13), Some(b':')) || !matches!(at(16), Some(b':')) {
        return None;
    }
    let (year, month, day) = (digits(&b[0..4])?, u32::try_from(digits(&b[5..7])?).ok()?, u32::try_from(digits(&b[8..10])?).ok()?);
    let (hour, minute, second) = (digits(&b[11..13])?, digits(&b[14..16])?, digits(&b[17..19])?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let mut rest = &b[19..];
    if rest.first() == Some(&b'.') {
        let fraction = rest[1..].iter().take_while(|c| c.is_ascii_digit()).count();
        if fraction == 0 {
            return None;
        }
        rest = &rest[1 + fraction..];
    }
    let offset = match rest {
        [b'Z' | b'z'] => 0,
        [sign @ (b'+' | b'-'), h1, h2, b':', m1, m2] => {
            let minutes = digits(&[*h1, *h2])? * 60 + digits(&[*m1, *m2])?;
            if *sign == b'+' {
                minutes
            } else {
                -minutes
            }
        }
        _ => return None,
    };
    let secs = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset * 60;
    u64::try_from(secs).ok().map(|s| s * 1000)
}

/// The whole seconds from `from` to `to` (RFC 3339 both), or none when either is no time or `to` lies before `from`: how long a run took when its forge gives only the two times.
pub fn seconds_between(from: &str, to: &str) -> Option<u64> {
    let (a, b) = (parse_rfc3339(from)?, parse_rfc3339(to)?);
    b.checked_sub(a).map(|ms| ms / 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: FRG-101
    #[test]
    fn frg_101_the_manual_clock_moves_only_when_told_and_times_are_rfc_3339() {
        let clock = ManualClock::new(1_700_000_000_000);
        assert_eq!(rfc3339(clock.now_ms()), "2023-11-14T22:13:20Z");
        assert_eq!(clock.now_ms(), 1_700_000_000_000, "reading does not move it");
        clock.advance(Duration::from_secs(61));
        assert_eq!(rfc3339(clock.now_ms()), "2023-11-14T22:14:21Z");
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_400_000), "2000-02-29T00:00:00Z", "a leap day");
        assert!(SystemClock.now_ms() > 1_700_000_000_000);
    }

    // spec: FRG-189
    #[test]
    fn frg_189_a_time_of_a_forge_is_read_with_its_offset_and_a_bad_one_is_none() {
        assert_eq!(parse_rfc3339("2023-11-14T22:13:20Z"), Some(1_700_000_000_000));
        assert_eq!(parse_rfc3339("2023-11-14T23:13:20+01:00"), Some(1_700_000_000_000), "an offset is taken into account");
        assert_eq!(parse_rfc3339("2023-11-14T17:13:20-05:00"), Some(1_700_000_000_000));
        assert_eq!(parse_rfc3339("2023-11-14T22:13:20.987654Z"), Some(1_700_000_000_000), "the fraction of a second is dropped");
        assert_eq!(parse_rfc3339("2000-02-29T00:00:00Z"), Some(951_782_400_000));
        assert_eq!(parse_rfc3339(&rfc3339(1_800_000_123_000)), Some(1_800_000_123_000), "what rfc3339 writes is read back");
        for bad in ["", "yesterday", "2023-11-14", "2023-13-14T22:13:20Z", "2023-11-14T25:13:20Z", "2023-11-14T22:13:20", "2023-11-14T22:13:20+0100", "2023-11-14T22:13:20.Z", "1969-12-31T23:59:59Z", "20x3-11-14T22:13:20Z"] {
            assert_eq!(parse_rfc3339(bad), None, "{bad:?}");
        }
    }

    // spec: FRG-231
    #[test]
    fn frg_231_the_seconds_between_two_times_are_whole_and_none_for_a_bad_or_reversed_pair() {
        assert_eq!(seconds_between("2026-12-14T15:40:22Z", "2026-12-14T15:40:31Z"), Some(9));
        assert_eq!(seconds_between("2026-12-14T15:40:22.900Z", "2026-12-14T16:40:22Z"), Some(3600));
        assert_eq!(seconds_between("2026-12-14T15:40:31Z", "2026-12-14T15:40:22Z"), None);
        assert_eq!(seconds_between("", "2026-12-14T15:40:22Z"), None);
        assert_eq!(seconds_between("2026-12-14T15:40:22Z", "later"), None);
    }
}
