//! Date and time helpers (core module, #985), without a date library:
//! civil dates ↔ day numbers, local time through the C library, and named time zones (TZID)
//! read from TZif data: the system's zoneinfo files, on Windows the database bundled in the program.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

// The POSIX TZ rule and the calendar arithmetic it needs live in the protocol crate (EXT-099): one copy.
use shale_source_protocol::tzrule::Rule;
pub use shale_source_protocol::tzrule::{civil_from_days, days_from_civil, days_in_month, weekday};

/// The day number of `2026-11-12` (a valid civil date), else none.
pub fn parse_ymd(s: &str) -> Option<i64> {
    let mut it = s.trim().splitn(3, '-');
    let y: i32 = it.next()?.trim().parse().ok()?;
    let m: u32 = it.next()?.trim().parse().ok()?;
    let d: u32 = it.next()?.trim().parse().ok()?;
    ((1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)).then(|| days_from_civil(y, m, d))
}

/// The first day of the week that holds `day`: a Monday, or a Sunday when weeks do not start on Monday.
pub fn week_start(day: i64, monday: bool) -> i64 {
    day - if monday { weekday(day) as i64 } else { (weekday(day) as i64 + 1) % 7 }
}

/// The ISO 8601 week number (1 to 53, Monday first) of a day number: the week of the Thursday of its week, counted from the
/// Thursday's own year, so 1 January can be in week 52 or 53 and 31 December in week 1 (LINK-038).
pub fn iso_week(day: i64) -> u32 {
    let thursday = day - weekday(day) as i64 + 3;
    let year = civil_from_days(thursday).0;
    ((thursday - days_from_civil(year, 1, 1)) / 7 + 1) as u32
}

/// The number of the week of a day for weeks that start on Monday (ISO 8601, `iso_week`) or on Sunday: then week 1 of a year is the
/// week, Sunday to Saturday, that holds 1 January (so a week that begins in December and holds 1 January is week 1 of the new
/// year, and a year has 53 or 54 weeks at most) (LINK-038).
pub fn week_number(day: i64, monday: bool) -> u32 {
    if monday {
        return iso_week(day);
    }
    let start = week_start(day, false);
    let year = civil_from_days(start + 6).0;
    ((start - week_start(days_from_civil(year, 1, 1), false)) / 7 + 1) as u32
}

pub fn add_months(y: i32, m: u32, n: i32) -> (i32, u32) {
    let t = y * 12 + (m as i32 - 1) + n;
    (t.div_euclid(12), (t.rem_euclid(12) + 1) as u32)
}

pub const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
/// The three-letter English month names, also the ones RFC 2822 dates and IMAP `SINCE` use (the protocols need English, whatever the language of the window).
pub const MONTHS_SHORT: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
pub const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// Seconds east of UTC of the computer's local time zone at the UTC instant `utc`.
pub fn local_offset(utc: i64) -> i64 {
    #[cfg(unix)]
    {
        let t: libc::time_t = utc as libc::time_t;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        if !unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
            return tm.tm_gmtoff as i64;
        }
    }
    #[cfg(windows)]
    if let Some(off) = windows_offset(utc) {
        return off;
    }
    let _ = utc;
    0
}

/// The same on Windows, from the system's time zone settings (summer time included).
#[cfg(windows)]
fn windows_offset(utc: i64) -> Option<i64> {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::Time::SystemTimeToTzSpecificLocalTime;
    let (days, sod) = (utc.div_euclid(86_400), utc.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(days);
    // the range the Windows calls take
    if !(1601..=30_827).contains(&y) {
        return None;
    }
    let st = SYSTEMTIME { wYear: y as u16, wMonth: m as u16, wDayOfWeek: 0, wDay: d as u16, wHour: (sod / 3600) as u16, wMinute: (sod % 3600 / 60) as u16, wSecond: (sod % 60) as u16, wMilliseconds: 0 };
    // SAFETY: both structs are valid for the call; a null zone means the computer's own.
    let mut local: SYSTEMTIME = unsafe { std::mem::zeroed() };
    if unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &st, &mut local) } == 0 {
        return None;
    }
    let wall = days_from_civil(local.wYear as i32, local.wMonth as u32, local.wDay as u32) * 86_400 + local.wHour as i64 * 3600 + local.wMinute as i64 * 60 + local.wSecond as i64;
    Some(wall - utc)
}

/// Local wall clock → UTC (handles summer time changes).
pub fn local_to_utc(days: i64, secs_of_day: i64) -> i64 {
    wall_to_utc(days * 86_400 + secs_of_day, local_offset)
}

/// UTC → (local day number, seconds since local midnight).
pub fn utc_to_local(utc: i64) -> (i64, i64) {
    let w = utc + local_offset(utc);
    (w.div_euclid(86_400), w.rem_euclid(86_400))
}

/// Local day number of "now".
pub fn today() -> i64 {
    utc_to_local(now()).0
}

/// The one clock of the app (UTC seconds): the real time, except in screenshot mode with
/// `SHALE_FAKE_NOW` set (see `freeze`), so that pictures do not change from day to day.
pub fn now() -> i64 {
    #[cfg(test)]
    if let Some(t) = PINNED.with(std::cell::Cell::get) {
        return t;
    }
    FROZEN.get().copied().unwrap_or_else(real_now)
}

#[cfg(test)]
thread_local! {
    static PINNED: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) };
}

/// Tests only: `now()` answers `secs` on this thread until the guard is dropped, so a test that
/// builds an expectation at one moment and saves (and stamps `modified:`, `DTSTAMP:`) at another
/// cannot race a second boundary (#626).
#[cfg(test)]
pub(crate) fn pin_now(secs: i64) -> PinGuard {
    PinGuard(PINNED.with(|p| p.replace(Some(secs))))
}

/// Ends [`pin_now`].
#[cfg(test)]
pub(crate) struct PinGuard(Option<i64>);

#[cfg(test)]
impl Drop for PinGuard {
    fn drop(&mut self) {
        PINNED.with(|p| p.set(self.0));
    }
}

fn real_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

static FROZEN: OnceLock<i64> = OnceLock::new();

/// Screenshot mode only: from now on `now()` answers `secs`. Only the first call counts.
pub fn freeze(secs: i64) {
    let _ = FROZEN.set(secs);
}

/// The frozen time, if screenshot mode froze it.
pub fn frozen() -> Option<i64> {
    FROZEN.get().copied()
}

/// "2026-11-15T10:00:00" (UTC; the seconds and the T may be left out or be a space) as UTC seconds.
pub fn parse_fake_now(s: &str) -> Option<i64> {
    let s = s.trim();
    let (date, time) = s.split_once(['T', ' ']).unwrap_or((s, "00:00:00"));
    let mut d = date.split('-').map(|n| n.parse::<u32>().ok());
    let (y, m, dd) = (d.next()??, d.next()??, d.next()??);
    if d.next().is_some() || !(1..=12).contains(&m) || dd < 1 || dd > days_in_month(y as i32, m) {
        return None;
    }
    let mut t = time.split(':').map(|n| n.parse::<i64>().ok());
    let (h, mi, se) = (t.next()??, t.next().unwrap_or(Some(0))?, t.next().unwrap_or(Some(0))?);
    if t.next().is_some() || !(0..24).contains(&h) || !(0..60).contains(&mi) || !(0..60).contains(&se) {
        return None;
    }
    Some(days_from_civil(y as i32, m, dd) * 86_400 + h * 3600 + mi * 60 + se)
}

fn wall_to_utc(wall: i64, offset_at: impl Fn(i64) -> i64) -> i64 {
    let mut utc = wall - offset_at(wall);
    for _ in 0..2 {
        utc = wall - offset_at(utc);
    }
    utc
}

/// A zone read from a TZif file: transition times and the offset in effect after each, and the
/// rule from the file's footer for the time after the last transition.
struct Zone {
    transitions: Vec<(i64, i64)>,
    initial: i64,
    footer: Option<Rule>,
    /// the footer as the file wrote it (a POSIX TZ rule), which is what [`local_tz_rule`] hands on
    footer_text: Option<String>,
}

impl Zone {
    fn offset(&self, utc: i64) -> i64 {
        if let (Some(rule), true) = (&self.footer, self.transitions.last().is_none_or(|last| utc >= last.0)) {
            return rule.offset(utc);
        }
        match self.transitions.binary_search_by(|t| t.0.cmp(&utc)) {
            Ok(i) => self.transitions[i].1,
            Err(0) => self.initial,
            Err(i) => self.transitions[i - 1].1,
        }
    }

    /// The changes of the offset in [from, to): (UTC instant, offset before, offset after).
    fn changes(&self, from: i64, to: i64) -> Vec<(i64, i64, i64)> {
        let mut out = Vec::new();
        let mut before = self.initial;
        for (at, after) in &self.transitions {
            if *at >= to {
                break;
            }
            if *at >= from && *after != before {
                out.push((*at, before, *after));
            }
            before = *after;
        }
        // past the last transition the changes come from the rule of the footer
        if let Some(rule) = &self.footer {
            let last = self.transitions.last().map_or(i64::MIN, |t| t.0);
            let year_of = |t: i64| civil_from_days(t.div_euclid(86_400)).0;
            let (first_year, last_year) = (year_of(from.max(last)) - 1, year_of(to) + 1);
            let mut ats: Vec<i64> = (first_year..=last_year).flat_map(|y| rule.changes_in_year(y)).map(|c| c.0).filter(|at| *at > last && (from..to).contains(at)).collect();
            ats.sort();
            out.extend(ats.into_iter().map(|at| (at, self.offset(at - 1), self.offset(at))).filter(|c| c.1 != c.2));
        }
        out
    }
}

fn parse_tzif(data: &[u8]) -> Option<Zone> {
    if data.len() < 44 || &data[0..4] != b"TZif" {
        return None;
    }
    let be32 = |o: usize| -> Option<u32> { data.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]])) };
    let counts = |base: usize| -> Option<[usize; 6]> { Some([be32(base + 20)? as usize, be32(base + 24)? as usize, be32(base + 28)? as usize, be32(base + 32)? as usize, be32(base + 36)? as usize, be32(base + 40)? as usize]) };
    let [isutc, isstd, leap, timecnt, typecnt, charcnt] = counts(0)?;
    let v1_len = 44 + timecnt * 4 + timecnt + typecnt * 6 + charcnt + leap * 8 + isstd + isutc;
    // prefer the 64-bit section of version 2+ files
    let (base, tsize) = if data[4] >= b'2' && data.len() > v1_len + 44 { (v1_len, 8) } else { (0, 4) };
    let [isutc, isstd, leap, timecnt, typecnt, charcnt] = counts(base)?;
    let mut o = base + 44;
    let mut times = Vec::with_capacity(timecnt);
    for _ in 0..timecnt {
        let t = if tsize == 8 { i64::from_be_bytes(data.get(o..o + 8)?.try_into().ok()?) } else { be32(o)? as i32 as i64 };
        times.push(t);
        o += tsize;
    }
    let idx: Vec<usize> = data.get(o..o + timecnt)?.iter().map(|b| *b as usize).collect();
    o += timecnt;
    let mut types = Vec::with_capacity(typecnt);
    for _ in 0..typecnt {
        types.push(be32(o)? as i32 as i64);
        o += 6;
    }
    let transitions = times.into_iter().zip(idx).map(|(t, i)| (t, *types.get(i).unwrap_or(&0))).collect();
    // after the abbreviations, leap seconds and indicators of the 64-bit section: "\n<TZ rule>\n"
    let footer_text = (tsize == 8)
        .then(|| {
            let end = o + charcnt + leap * 12 + isstd + isutc;
            let tail = data.get(end..)?.strip_prefix(b"\n")?;
            Some(std::str::from_utf8(&tail[..tail.iter().position(|b| *b == b'\n')?]).ok()?.to_string())
        })
        .flatten();
    let footer = footer_text.as_deref().and_then(Rule::parse);
    let footer_text = footer.is_some().then_some(footer_text).flatten();
    Some(Zone { transitions, initial: *types.first().unwrap_or(&0), footer, footer_text })
}

fn zone(tzid: &str) -> Option<std::sync::Arc<Zone>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<std::sync::Arc<Zone>>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(z) = cache.lock().unwrap().get(tzid) {
        return z.clone();
    }
    let clean = tzid.trim_matches('"').trim_start_matches('/');
    #[cfg(windows)]
    let z = bundled_zone(clean);
    #[cfg(not(windows))]
    let z = system_zone(clean);
    let z = z.map(std::sync::Arc::new);
    cache.lock().unwrap().insert(tzid.to_string(), z.clone());
    z
}

/// A zone from the zoneinfo files of the system (none on Windows). Names that are paths are refused.
#[cfg(not(windows))]
fn system_zone(name: &str) -> Option<Zone> {
    if name.contains("..") {
        return None;
    }
    ["/usr/share/zoneinfo", "/usr/lib/zoneinfo", "/usr/share/lib/zoneinfo"].iter().find_map(|dir| crate::fsutil::read(std::path::Path::new(dir).join(name)).ok()).and_then(|d| parse_tzif(&d))
}

/// A zone from the time zone database compiled into the program (the only one on Windows).
#[cfg(any(windows, test))]
fn bundled_zone(name: &str) -> Option<Zone> {
    parse_tzif(jiff_tzdb::get(name)?.1)
}

/// Wall clock in a named zone (e.g. "Europe/Berlin") → UTC. Unknown zones are treated as
/// the computer's local time.
pub fn zoned_to_utc(tzid: &str, days: i64, secs_of_day: i64) -> i64 {
    match zone(tzid) {
        Some(z) => wall_to_utc(days * 86_400 + secs_of_day, |u| z.offset(u)),
        None => local_to_utc(days, secs_of_day),
    }
}

/// UTC → (day number, seconds since midnight) on the wall clock of a named zone. An unknown zone
/// is treated as the computer's local time, like [`zoned_to_utc`] does.
pub fn utc_to_zoned(tzid: &str, utc: i64) -> (i64, i64) {
    match zone(tzid) {
        Some(z) => {
            let w = utc + z.offset(utc);
            (w.div_euclid(86_400), w.rem_euclid(86_400))
        }
        None => utc_to_local(utc),
    }
}

/// Do we know the zone (a zoneinfo file of that name, on Windows an entry of the bundled database)?
pub fn zone_known(tzid: &str) -> bool {
    !tzid.trim().is_empty() && zone(tzid).is_some()
}

/// Seconds east of UTC of a named zone at a UTC instant (None for an unknown zone).
pub fn zone_offset(tzid: &str, utc: i64) -> Option<i64> {
    zone(tzid).map(|z| z.offset(utc))
}

/// The changes of a zone's offset in [from, to): (UTC instant, offset before, offset after).
pub fn zone_changes(tzid: &str, from: i64, to: i64) -> Vec<(i64, i64, i64)> {
    zone(tzid).map(|z| z.changes(from, to)).unwrap_or_default()
}

/// The name of the computer's time zone ("Europe/Berlin"), when it can be told and its zone is
/// known: from `TZ`, else from where `/etc/localtime` points. Windows names its zones differently
/// and has neither, so there it is None (unless `TZ` holds an IANA name).
pub fn local_zone_name() -> Option<String> {
    let from_env = std::env::var("TZ").ok().map(|v| v.trim_start_matches(':').to_string()).filter(|v| v.contains('/') && !v.starts_with('/'));
    let from_link = || {
        let target = std::fs::read_link("/etc/localtime").ok()?;
        let s = target.to_string_lossy().into_owned();
        s.rfind("zoneinfo/").map(|p| s[p + "zoneinfo/".len()..].to_string())
    };
    from_env.or_else(from_link).filter(|n| zone_known(n))
}

/// The computer's time zone as a POSIX TZ rule (`CET-1CEST,M3.5.0,M10.5.0/3`), which a source in another process evaluates with the
/// same code as this one (EXT-099): the rule of the zone's file when the zone is known (see [`local_zone_name`]), else a fixed
/// offset of the offset in force now (`<+0100>-1`; no summer time then, which a computer that cannot name its zone does not tell).
pub fn local_tz_rule() -> String {
    if let Some(rule) = local_zone_name().and_then(|n| zone(&n)).and_then(|z| z.footer_text.clone()) {
        return rule;
    }
    fixed_rule(local_offset(now()))
}

/// The POSIX TZ rule of a fixed offset `east` of UTC in seconds: `<+0100>-1`, `<-0330>3:30`, `<+0000>0`.
fn fixed_rule(east: i64) -> String {
    let (sign, abs) = (if east < 0 { '-' } else { '+' }, east.abs());
    let (h, m) = (abs / 3600, abs % 3600 / 60);
    let name = format!("<{sign}{h:02}{m:02}>");
    // (POSIX counts the offset west of UTC)
    let west = if east > 0 { "-" } else { "" };
    if m == 0 {
        format!("{name}{west}{h}")
    } else {
        format!("{name}{west}{h}:{m:02}")
    }
}

/// "14:05"
pub fn hhmm(secs_of_day: i64) -> String {
    format!("{:02}:{:02}", secs_of_day / 3600, secs_of_day % 3600 / 60)
}

/// "2026-11-13 10:22" (local time).
pub fn full_date(ts: i64) -> String {
    let (day, secs) = utc_to_local(ts);
    let (y, m, d) = civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02} {}", hhmm(secs))
}

/// "Thu, 12 Nov 2026"
pub fn long_date(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{}, {} {} {}", WEEKDAYS[weekday(days) as usize], d, &MONTHS[m as usize - 1][..3], y)
}

#[cfg(test)]
mod time_tests;
