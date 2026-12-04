//! Times as Zammad and HTTP write them, and the computer's zone (EXT-099): the host sends its zone as a POSIX TZ rule and
//! the add-on formats the times of the headings and finds the month of a new note with the evaluator of
//! `shale_source_protocol::tzrule`. Without a rule (a host that sent none) the zone is UTC.

use shale_source_protocol::tzrule::{civil_from_days, days_from_civil, days_in_month, Rule};

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The seconds since 1970 now.
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The seconds since 1970 of an HTTP `Date` header (`Sat, 28 Nov 2026 17:28:00 GMT`).
pub fn parse_http_date(s: &str) -> Option<i64> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    let [_, day, month, year, time, zone] = parts[..] else { return None };
    if zone != "GMT" && zone != "UTC" {
        return None;
    }
    let (day, year): (u32, i32) = (day.parse().ok()?, year.parse().ok()?);
    let month = MONTHS.iter().position(|m| m.eq_ignore_ascii_case(month))? as u32 + 1;
    let mut t = time.split(':').map(|p| p.parse::<i64>().ok());
    let (h, m, sec) = (t.next()??, t.next()??, t.next()??);
    if t.next().is_some() || !(1..=31).contains(&day) || !(0..24).contains(&h) || !(0..60).contains(&m) || !(0..61).contains(&sec) {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86_400 + h * 3600 + m * 60 + sec)
}

/// The seconds since 1970 as `2026-11-28T17:28:00Z`, the form the range query takes (findings §3).
pub fn iso_utc(secs: i64) -> String {
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let rest = secs.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// The day number (days since 1970) of `YYYY-MM-DD`.
fn parse_ymd(date: &str) -> Option<i64> {
    let mut parts = date.split('-');
    let (y, m, d): (i32, u32, u32) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    if parts.next().is_some() || !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) {
        return None;
    }
    Some(days_from_civil(y, m, d))
}

/// The seconds since 1970 of a timestamp as Zammad writes it (`2026-11-28T17:28:00.000Z`).
pub fn parse_iso_utc(s: &str) -> Option<i64> {
    let (date, time) = s.trim().strip_suffix('Z')?.split_once('T')?;
    let day = parse_ymd(date)?;
    let mut t = time.split(':');
    let (h, m): (i64, i64) = (t.next()?.parse().ok()?, t.next()?.parse().ok()?);
    let sec: i64 = t.next()?.split('.').next()?.parse().ok()?;
    ((0..24).contains(&h) && (0..60).contains(&m) && (0..61).contains(&sec)).then_some(day * 86_400 + h * 3600 + m * 60 + sec)
}

/// `2026-10-14T08:00:00.000Z` as `2026-10-14T08:00:00Z`; a text that is no time stays as it is.
pub fn iso_seconds(s: &str) -> String {
    parse_iso_utc(s).map_or_else(|| s.trim().to_string(), iso_utc)
}

/// The zone of the computer, from the rule the host sent.
#[derive(Debug, Default)]
pub struct Zone(Option<Rule>);

impl Zone {
    /// UTC.
    pub fn utc() -> Zone {
        Zone(None)
    }

    /// The zone of a POSIX TZ rule; a text that is no rule gives UTC (the host checked it, EXT-099).
    pub fn of(rule: Option<&str>) -> Zone {
        Zone(rule.and_then(Rule::parse))
    }

    /// The day number and the second of that day, by the zone's clock, at a UTC instant.
    fn local(&self, utc: i64) -> (i64, i64) {
        let at = utc + self.0.as_ref().map_or(0, |r| r.offset(utc));
        (at.div_euclid(86_400), at.rem_euclid(86_400))
    }

    /// The time in this computer's zone for the heading of an article (`2026-10-14 08:00`); a text that is no time stays.
    pub fn heading_time(&self, created_at: &str) -> String {
        let Some(secs) = parse_iso_utc(created_at) else { return created_at.trim().to_string() };
        let (days, sod) = self.local(secs);
        let (y, m, d) = civil_from_days(days);
        format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", sod / 3600, sod % 3600 / 60)
    }

    /// The month (`YYYY-MM`) of an instant in this zone.
    pub fn month(&self, utc: i64) -> String {
        let (y, m, _) = civil_from_days(self.local(utc).0);
        format!("{y:04}-{m:02}")
    }

    /// The month of a ticket's creation (ZAM-050, EXT-099): never the time of the sync. A ticket without a readable creation
    /// time (Zammad always gives one) has no date of its own and takes the month it is first written in.
    pub fn month_of_created(&self, created_at: &str) -> String {
        self.month(parse_iso_utc(created_at).unwrap_or_else(now))
    }
}

/// `months` calendar months before `now`, in seconds since 1970 (the 31st becomes the last day of a shorter month).
pub fn months_before(now: i64, months: u32) -> i64 {
    let (y, m, d) = civil_from_days(now.div_euclid(86_400));
    let index = y * 12 + (m as i32 - 1) - months as i32;
    let (y, m) = (index.div_euclid(12), index.rem_euclid(12) as u32 + 1);
    days_from_civil(y, m, d.min(days_in_month(y, m))) * 86_400 + now.rem_euclid(86_400)
}

#[cfg(test)]
#[path = "clock_tests.rs"]
mod tests;
