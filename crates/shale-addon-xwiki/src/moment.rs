//! The date of a page as the XWiki's save form wants it (XWIKI-173, #1412): `editingVersionDate` is the page's last modification in **milliseconds since 1970**
//! (UTC), and the REST answer of the page writes it as an `xs:dateTime`, `2026-12-15T10:11:12.345Z` or with an offset, `2026-12-15T11:11:12.345+01:00`. Pure
//! text to number, no clock and no library. What is not exactly such a date is `None`, never a guess: the push then uses the old way for that page.

/// The milliseconds since 1970-01-01 00:00:00 UTC of an `xs:dateTime` with a time zone (`Z` or `±hh:mm`), seconds always there, a fraction of any length
/// whose digits after the third are all zero (a finer fraction would be cut, and a cut date is no date the server holds).
pub fn editing_version_date(modified: &str) -> Option<i64> {
    let (date, rest) = modified.trim().split_once('T')?;
    let (year, month, day) = civil(date)?;
    let (clock, offset_minutes) = zone(rest)?;
    let (hms, fraction) = clock.split_once('.').unwrap_or((clock, ""));
    let mut parts = hms.split(':');
    let (hour, minute, second) = (number(parts.next()?, 2)?, number(parts.next()?, 2)?, number(parts.next()?, 2)?);
    if parts.next().is_some() || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let millis = fraction_millis(fraction)?;
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset_minutes * 60;
    Some(seconds * 1000 + millis)
}

/// A number of exactly `width` ASCII digits.
fn number(text: &str, width: usize) -> Option<i64> {
    if text.len() == width && text.bytes().all(|b| b.is_ascii_digit()) {
        text.parse().ok()
    } else {
        None
    }
}

/// `YYYY-MM-DD` as year, month and day, the day within the month.
fn civil(date: &str) -> Option<(i64, i64, i64)> {
    let mut parts = date.split('-');
    let (year, month, day) = (number(parts.next()?, 4)?, number(parts.next()?, 2)?, number(parts.next()?, 2)?);
    if parts.next().is_some() || !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    Some((year, month, day))
}

fn days_in_month(year: i64, month: i64) -> i64 {
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The clock part of `rest` and the offset to UTC in minutes: `Z`, `+hh:mm` or `-hh:mm`; a time with no zone is `None`.
fn zone(rest: &str) -> Option<(&str, i64)> {
    if let Some(clock) = rest.strip_suffix('Z') {
        return Some((clock, 0));
    }
    let at = rest.rfind(['+', '-'])?;
    let (clock, offset) = rest.split_at(at);
    let (hours, minutes) = offset[1..].split_once(':')?;
    let (hours, minutes) = (number(hours, 2)?, number(minutes, 2)?);
    if hours > 23 || minutes > 59 {
        return None;
    }
    let sign = if offset.starts_with('-') { -1 } else { 1 };
    Some((clock, sign * (hours * 60 + minutes)))
}

/// The milliseconds of a fraction of a second: none is 0; digits after the third must be zeros.
fn fraction_millis(fraction: &str) -> Option<i64> {
    if !fraction.bytes().all(|b| b.is_ascii_digit()) || fraction.len() > 9 {
        return None;
    }
    let (first, rest) = fraction.split_at(fraction.len().min(3));
    if rest.bytes().any(|b| b != b'0') {
        return None;
    }
    format!("{first:0<3}").parse().ok()
}

/// The day number since 1970-01-01 of a date of the proleptic Gregorian calendar.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let year_of_era = y - era * 400;
    let month_from_march = (month + 9) % 12;
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}
