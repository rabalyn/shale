//! The local connection log (SEC-077, #1042, ADR-0065 section 5.12): one line for each connection Shale makes or refuses,
//! in `connections.log` in Shale's data folder, for the person to read and clear (Settings, Data, Connections).
//!
//! A line is JSON: the time (UTC, RFC 3339), who asked (the connector key of SEC-065, or the program's name), the host and port,
//! the verdict with its reason, the bytes sent and received and the duration in milliseconds. The functions take a host and a
//! port, never an address, so a URL path, query, header, credential or content cannot get into the file; the words of a
//! reason and the names are cut at a length and lose their control characters. The log never leaves the computer.
//!
//! Retention: a line older than [`KEEP_DAYS`] days goes, and the file stays at most [`MAX_BYTES`] big, the oldest lines first.
//! This is done on a write and not for every line: the age once an hour (and at the first write of a run), the size when the
//! file has passed the limit, which then shrinks to nine tenths of it, so the file is not rewritten at the next line.
//! One process writes the file, under a lock, so threads do not mix their lines.
//!
//! [`record`] never fails loudly: a log that cannot be written must not break a connection.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

/// How long a line is kept.
const KEEP_DAYS: i64 = 30;
/// The most the file holds.
const MAX_BYTES: u64 = 5 * 1024 * 1024;
/// What the file shrinks to when it has passed [`MAX_BYTES`].
const TRIM_TO: u64 = MAX_BYTES / 10 * 9;
/// A file this big (or bigger) is not read whole: it is not ours, and starts again.
const READ_LIMIT: usize = 2 * MAX_BYTES as usize;
/// The age of the lines is looked at again after this many seconds.
const AGE_CHECK_SECS: i64 = 3600;
/// The longest reason that is kept, in characters.
const MAX_REASON: usize = 200;
/// The longest name of who asked or of a host that is kept, in characters.
const MAX_NAME: usize = 200;
/// The file's name.
const FILE_NAME: &str = "connections.log";

/// What became of a connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allowed,
    /// not made: the reason in words
    Refused(String),
    /// a limit or an error ended a connection that was allowed: the reason in words
    Closed(String),
}

/// One connection, as the caller tells it. Only a host and a port: no address, so no path or query can be logged.
pub struct Line<'a> {
    /// the connector key (`caldav/<host:port>`, `matrix/<account>`, `addon/<id>/<account>`, ...) or the program's name
    pub who: &'a str,
    pub host: &'a str,
    pub port: u16,
    pub verdict: Verdict,
    /// bytes sent and received (what the caller knows; a count that is not exact says so where it is made)
    pub sent: u64,
    pub received: u64,
    pub duration: Duration,
}

/// A line of the log as it is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// UTC seconds since 1970
    pub time: i64,
    pub who: String,
    pub host: String,
    pub port: u16,
    pub verdict: Verdict,
    pub sent: u64,
    pub received: u64,
    pub duration_ms: u64,
}

fn clean(text: &str, most: usize) -> String {
    text.chars().filter(|c| !c.is_control()).take(most).collect()
}

impl Entry {
    fn of(line: &Line<'_>, time: i64) -> Entry {
        let verdict = match &line.verdict {
            Verdict::Allowed => Verdict::Allowed,
            Verdict::Refused(reason) => Verdict::Refused(clean(reason, MAX_REASON)),
            Verdict::Closed(reason) => Verdict::Closed(clean(reason, MAX_REASON)),
        };
        Entry { time, who: clean(line.who, MAX_NAME), host: clean(line.host, MAX_NAME), port: line.port, verdict, sent: line.sent, received: line.received, duration_ms: u64::try_from(line.duration.as_millis()).unwrap_or(u64::MAX) }
    }
}

/// A line of the file.
#[derive(Serialize, Deserialize)]
struct Stored {
    t: String,
    who: String,
    host: String,
    port: u16,
    /// `allowed`, `refused` or `closed`
    verdict: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    reason: String,
    sent: u64,
    received: u64,
    ms: u64,
}

impl Stored {
    fn of(e: &Entry) -> Stored {
        let (verdict, reason) = match &e.verdict {
            Verdict::Allowed => ("allowed", String::new()),
            Verdict::Refused(reason) => ("refused", reason.clone()),
            Verdict::Closed(reason) => ("closed", reason.clone()),
        };
        Stored { t: format_time(e.time), who: e.who.clone(), host: e.host.clone(), port: e.port, verdict: verdict.to_string(), reason, sent: e.sent, received: e.received, ms: e.duration_ms }
    }

    fn entry(self) -> Option<Entry> {
        let verdict = match self.verdict.as_str() {
            "allowed" => Verdict::Allowed,
            "refused" => Verdict::Refused(self.reason),
            "closed" => Verdict::Closed(self.reason),
            _ => return None,
        };
        Some(Entry { time: parse_time(&self.t)?, who: self.who, host: self.host, port: self.port, verdict, sent: self.sent, received: self.received, duration_ms: self.ms })
    }
}

/// `2026-12-12T10:00:00Z` for UTC seconds.
fn format_time(t: i64) -> String {
    let (y, m, d) = crate::time::civil_from_days(t.div_euclid(86_400));
    let s = t.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600, s % 3600 / 60, s % 60)
}

/// The UTC seconds of what [`format_time`] wrote.
fn parse_time(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if b.len() != 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' || b[19] != b'Z' {
        return None;
    }
    let num = |a: usize, z: usize| text.get(a..z)?.parse::<u32>().ok();
    let (y, m, d) = (text.get(0..4)?.parse::<i32>().ok()?, num(5, 7)?, num(8, 10)?);
    let (h, mi, s) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&m) || d < 1 || d > crate::time::days_in_month(y, m) || h > 23 || mi > 59 || s > 59 {
        return None;
    }
    Some(crate::time::days_from_civil(y, m, d) * 86_400 + i64::from(h * 3600 + mi * 60 + s))
}

/// When a file was last looked at for old lines, by path (the lock of every write is this one).
static STATE: Mutex<BTreeMap<PathBuf, i64>> = Mutex::new(BTreeMap::new());

/// A log file.
struct Log {
    path: PathBuf,
}

impl Log {
    /// `<data folder>/shale/connections.log`; in a test the file of the thread's [`testing::scoped`] place, if it has one.
    fn default_log() -> Log {
        #[cfg(test)]
        if let Some(path) = testing::PATH.with(|p| p.borrow().clone()) {
            return Log { path };
        }
        Log { path: crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join(FILE_NAME) }
    }

    /// Add a line, then keep the file within its limits when that is due (`now`: UTC seconds).
    fn append(&self, entry: &Entry, now: i64) -> std::io::Result<()> {
        let mut checked = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let mut text = serde_json::to_string(&Stored::of(entry)).map_err(std::io::Error::other)?;
        text.push('\n');
        crate::fsutil::open_private_log(&self.path, true)?.write_all(text.as_bytes())?;
        let big = std::fs::metadata(&self.path).is_ok_and(|m| m.len() > MAX_BYTES);
        let due = checked.get(&self.path).is_none_or(|last| now < *last || now - *last >= AGE_CHECK_SECS);
        if big || due {
            self.trim(now);
            checked.insert(self.path.clone(), now);
        }
        Ok(())
    }

    /// Drop the lines older than [`KEEP_DAYS`] and what cannot be read, and, when the file is over [`MAX_BYTES`], the oldest
    /// lines down to [`TRIM_TO`]. A file too big to read whole is started again.
    fn trim(&self, now: i64) {
        let Some(bytes) = crate::fsutil::read_small(&self.path, READ_LIMIT) else {
            let _ = std::fs::remove_file(&self.path);
            return;
        };
        let text = String::from_utf8_lossy(&bytes);
        let oldest = now - KEEP_DAYS * 86_400;
        let mut kept: Vec<&str> = text.lines().filter(|l| serde_json::from_str::<Stored>(l).ok().and_then(|s| parse_time(&s.t)).is_some_and(|t| t >= oldest)).collect();
        let mut total: u64 = kept.iter().map(|l| l.len() as u64 + 1).sum();
        if total > MAX_BYTES {
            let mut gone = 0;
            while total > TRIM_TO && gone < kept.len() {
                total -= kept[gone].len() as u64 + 1;
                gone += 1;
            }
            kept.drain(..gone);
        }
        let mut out = kept.join("\n");
        if !out.is_empty() {
            out.push('\n');
        }
        if out.len() != bytes.len() {
            let _ = crate::fsutil::write_atomic_private(&self.path, out.as_bytes());
        }
    }

    /// The lines, newest first; a line that cannot be read is left out.
    fn entries(&self) -> Vec<Entry> {
        let Some(bytes) = crate::fsutil::read_small(&self.path, READ_LIMIT) else { return Vec::new() };
        let mut all: Vec<Entry> = String::from_utf8_lossy(&bytes).lines().filter_map(|l| serde_json::from_str::<Stored>(l).ok()?.entry()).collect();
        all.reverse();
        all
    }

    fn clear(&self) -> Result<(), String> {
        let mut checked = STATE.lock().unwrap_or_else(|e| e.into_inner());
        checked.remove(&self.path);
        match std::fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("the connection log could not be cleared: {e}")),
        }
    }
}

/// Log one connection. Never fails loudly: a log that cannot be written must not break a connection.
pub fn record(line: &Line<'_>) {
    let now = crate::time::now();
    let _ = Log::default_log().append(&Entry::of(line, now), now);
}

/// The log, newest line first (Settings, Data, Connections).
pub fn read() -> Vec<Entry> {
    Log::default_log().entries()
}

/// Delete the whole log. It cannot be undone.
pub fn clear() -> Result<(), String> {
    Log::default_log().clear()
}

/// Tests only: a place of this thread's own for the log, so that a test never shares the file with another test.
#[cfg(test)]
pub(crate) mod testing {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};

    thread_local! {
        pub(super) static PATH: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    }

    /// The place `scoped` set on this thread, for a thread the test starts (its sessions) to log into the same file.
    #[cfg(unix)]
    pub(crate) fn current() -> Option<PathBuf> {
        PATH.with(|p| p.borrow().clone())
    }

    /// Ends [`scoped`].
    pub(crate) struct Scoped(Option<PathBuf>);

    /// Until the guard is dropped, `record`, `read` and `clear` on this thread use the file `path`.
    pub(crate) fn scoped(path: &Path) -> Scoped {
        Scoped(PATH.with(|p| p.borrow_mut().replace(path.to_path_buf())))
    }

    impl Drop for Scoped {
        fn drop(&mut self) {
            let before = self.0.take();
            PATH.with(|p| *p.borrow_mut() = before);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;
    const DAY: i64 = 86_400;

    fn entry(who: &str, time: i64) -> Entry {
        Entry { time, who: who.into(), host: "a.example".into(), port: 443, verdict: Verdict::Allowed, sent: 10, received: 20, duration_ms: 30 }
    }

    fn log(dir: &test_dir::TestDir) -> Log {
        Log { path: dir.join("connections.log") }
    }

    fn whos(log: &Log) -> Vec<String> {
        log.entries().into_iter().map(|e| e.who).collect()
    }

    // spec: SEC-077
    #[test]
    fn sec_077_a_line_has_the_fields_and_nothing_else() {
        let dir = test_dir::TestDir::new("connlog-fields");
        let path = dir.join("connections.log");
        let _place = testing::scoped(&path);
        record(&Line { who: "caldav/dav.example:8443", host: "dav.example", port: 8443, verdict: Verdict::Allowed, sent: 11, received: 2222, duration: Duration::from_millis(345) });
        record(&Line { who: "matrix/@me:example.org\nforged", host: "evil.example", port: 443, verdict: Verdict::Refused("not on the list\r\nsecond line".into()), sent: 0, received: 0, duration: Duration::ZERO });
        record(&Line { who: "addon/x/y", host: "slow.example", port: 993, verdict: Verdict::Closed("too many bytes".into()), sent: 5, received: 6, duration: Duration::from_secs(2) });
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 3, "one line each, a line break in a name cannot make another line: {text}");
        let keys = |l: &str| {
            let mut keys = serde_json::from_str::<serde_json::Value>(l).unwrap().as_object().unwrap().keys().cloned().collect::<Vec<_>>();
            keys.sort();
            keys
        };
        let first = text.lines().next().unwrap();
        assert_eq!(keys(first), ["host", "ms", "port", "received", "sent", "t", "verdict", "who"], "an allowed line has no reason");
        assert_eq!(keys(text.lines().nth(1).unwrap()), ["host", "ms", "port", "reason", "received", "sent", "t", "verdict", "who"]);
        let all = read();
        assert_eq!(all.len(), 3);
        assert_eq!(all[2], Entry { time: all[2].time, who: "caldav/dav.example:8443".into(), host: "dav.example".into(), port: 8443, verdict: Verdict::Allowed, sent: 11, received: 2222, duration_ms: 345 });
        assert_eq!((all[0].who.as_str(), &all[0].verdict, all[0].duration_ms), ("addon/x/y", &Verdict::Closed("too many bytes".into()), 2000));
        assert_eq!((all[1].who.as_str(), &all[1].verdict), ("matrix/@me:example.orgforged", &Verdict::Refused("not on the listsecond line".into())));
    }

    // spec: SEC-077
    #[test]
    fn sec_077_the_time_is_utc_rfc_3339() {
        assert_eq!(format_time(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_time(1_709_209_845), "2024-02-29T12:30:45Z");
        assert_eq!(parse_time("2024-02-29T12:30:45Z"), Some(1_709_209_845));
        for t in [0, 1, NOW, -DAY, 4_102_444_799] {
            assert_eq!(parse_time(&format_time(t)), Some(t), "{t}");
        }
        for bad in ["", "yesterday", "2023-02-29T12:30:45Z", "2024-13-01T00:00:00Z", "2024-02-29T12:30:45+02:00", "2024-02-29 12:30:45Z", "2024-02-29T24:00:00Z"] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
    }

    // spec: SEC-077
    #[test]
    fn sec_077_the_newest_line_is_read_first() {
        let dir = test_dir::TestDir::new("connlog-order");
        let log = log(&dir);
        assert!(log.entries().is_empty(), "no file, no lines");
        for (i, who) in ["one", "two", "three"].into_iter().enumerate() {
            log.append(&entry(who, NOW + i as i64), NOW + i as i64).unwrap();
        }
        assert_eq!(whos(&log), ["three", "two", "one"]);
        // a line that is not one of ours is left out, the others stay
        let mut text = std::fs::read_to_string(&log.path).unwrap();
        text.push_str("not json\n{\"t\":\"x\"}\n");
        std::fs::write(&log.path, text).unwrap();
        assert_eq!(whos(&log), ["three", "two", "one"]);
    }

    // spec: SEC-077
    #[test]
    fn sec_077_lines_older_than_30_days_go_when_the_file_is_looked_at() {
        let dir = test_dir::TestDir::new("connlog-age");
        let log = log(&dir);
        let old = [entry("31 days", NOW - 31 * DAY), entry("29 days", NOW - 29 * DAY)];
        let mut text: String = old.iter().map(|e| serde_json::to_string(&Stored::of(e)).unwrap() + "\n").collect();
        text.push_str("not json\n");
        std::fs::write(&log.path, text).unwrap();
        // the first write of a run looks at the age
        log.append(&entry("now", NOW), NOW).unwrap();
        assert_eq!(whos(&log), ["now", "29 days"]);
        assert!(!std::fs::read_to_string(&log.path).unwrap().contains("not json"));
        // within the hour it does not look again: an old line written by hand stays
        std::fs::write(&log.path, serde_json::to_string(&Stored::of(&entry("ancient", NOW - 40 * DAY))).unwrap() + "\n").unwrap();
        log.append(&entry("later", NOW + 60), NOW + 60).unwrap();
        assert_eq!(whos(&log), ["later", "ancient"]);
        // an hour on, it does: "ancient" goes, and "29 days" would have gone with the days that passed
        log.append(&entry("hour", NOW + AGE_CHECK_SECS + 60), NOW + AGE_CHECK_SECS + 60).unwrap();
        assert_eq!(whos(&log), ["hour", "later"]);
        log.append(&entry("month", NOW + 31 * DAY), NOW + 31 * DAY).unwrap();
        assert_eq!(whos(&log), ["month"], "the lines of 31 days ago are gone");
    }

    // spec: SEC-077
    #[test]
    fn sec_077_a_file_over_5_mib_loses_its_oldest_lines() {
        let dir = test_dir::TestDir::new("connlog-size");
        let log = log(&dir);
        let pad = "x".repeat(1000);
        let count = 5300;
        let text: String = (0..count).map(|i| serde_json::to_string(&Stored::of(&entry(&format!("n{i:05}{pad}"), NOW))).unwrap() + "\n").collect();
        assert!(text.len() as u64 > MAX_BYTES);
        std::fs::write(&log.path, text).unwrap();
        log.append(&entry("last", NOW + 1), NOW + 1).unwrap();
        let size = std::fs::metadata(&log.path).unwrap().len();
        assert!(size <= TRIM_TO, "{size} bytes: shrunk to nine tenths of the limit");
        let all = log.entries();
        assert_eq!(all[0].who, "last", "the newest line stays");
        let numbers: Vec<usize> = all[1..].iter().map(|e| e.who[1..6].parse().unwrap()).collect();
        assert!(numbers.windows(2).all(|w| w[0] == w[1] + 1) && numbers[0] == count - 1, "what is kept is the newest lines, whole and in order");
        assert!(*numbers.last().unwrap() > 0, "the oldest lines went");
        // the next line does not rewrite the file again
        let before = std::fs::metadata(&log.path).unwrap().len();
        log.append(&entry("next", NOW + 2), NOW + 2).unwrap();
        assert!(std::fs::metadata(&log.path).unwrap().len() > before);
        assert_eq!(whos(&log)[..2], ["next", "last"]);
    }

    // spec: SEC-077
    #[test]
    fn sec_077_clear_deletes_the_log_and_clearing_nothing_is_fine() {
        let dir = test_dir::TestDir::new("connlog-clear");
        let path = dir.join("connections.log");
        let _place = testing::scoped(&path);
        clear().unwrap();
        record(&Line { who: "w", host: "h.example", port: 1, verdict: Verdict::Allowed, sent: 0, received: 0, duration: Duration::ZERO });
        assert_eq!(read().len(), 1);
        clear().unwrap();
        assert!(read().is_empty() && !path.exists());
        record(&Line { who: "again", host: "h.example", port: 1, verdict: Verdict::Allowed, sent: 0, received: 0, duration: Duration::ZERO });
        assert_eq!(read().len(), 1, "the log starts again");
    }

    // spec: SEC-077
    #[test]
    fn sec_077_threads_do_not_mix_their_lines() {
        let dir = test_dir::TestDir::new("connlog-threads");
        let path = dir.join("connections.log");
        let handles: Vec<_> = (0..8)
            .map(|t| {
                let path = path.clone();
                std::thread::spawn(move || {
                    let log = Log { path };
                    for i in 0..50 {
                        log.append(&entry(&format!("t{t}-{i}"), NOW), NOW).unwrap();
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let log = Log { path };
        let all = whos(&log);
        assert_eq!(all.len(), 400, "every line is whole");
        for t in 0..8 {
            let mine: Vec<&String> = all.iter().rev().filter(|w| w.starts_with(&format!("t{t}-"))).collect();
            assert_eq!(mine.len(), 50);
            assert!(mine.iter().enumerate().all(|(i, w)| **w == format!("t{t}-{i}")), "the lines of one thread are in order");
        }
    }
}
