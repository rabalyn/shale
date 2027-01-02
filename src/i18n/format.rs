//! The one formatter for numbers, dates, money and durations (LANG-011, LANG-023 to LANG-025, #1218). Fluent's own
//! `NUMBER()` and `DATETIME()` are not locale-aware in `fluent-bundle` 0.16 (ADR-0071 §5), so the separators, the names
//! of months and weekdays and the date patterns are messages of the language file, and this module puts them together.

use super::spaces::{content, Unit};
use super::{I18n, CURRENT};
use crate::time;

/// A separator is at most this many characters, whatever a language file says.
const MAX_SEPARATOR_CHARS: usize = 4;
/// A longer text is not read as a number.
const MAX_NUMBER_CHARS: usize = 64;

/// The separator a message of a language file gives, not longer than it may be.
fn separator(message: &str) -> String {
    message.chars().take(MAX_SEPARATOR_CHARS).collect()
}

/// A decimal number as text with a point: whether it is negative, its whole digits and its digits after the point.
fn decimal_parts(number: &str) -> Option<(bool, &str, &str)> {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let (negative, plain) = number.strip_prefix('-').map_or((false, number), |rest| (true, rest));
    let (whole, part) = plain.split_once('.').unwrap_or((plain, ""));
    let good = number.len() <= MAX_NUMBER_CHARS && digits(whole) && (part.is_empty() && !plain.ends_with('.') || digits(part));
    good.then_some((negative, whole, part))
}

/// `whole.part` with `places` digits after the point, rounded half away from zero; only ever for showing (LANG-025).
fn rounded(whole: &str, part: &str, places: usize) -> (String, String) {
    let after = part.bytes().chain(std::iter::repeat(b'0')).take(places);
    let mut digits: Vec<u8> = whole.bytes().chain(after).collect();
    if part.as_bytes().get(places).is_some_and(|d| *d >= b'5') {
        let mut at = digits.len();
        loop {
            if at == 0 {
                digits.insert(0, b'1');
                break;
            }
            at -= 1;
            if digits[at] == b'9' {
                digits[at] = b'0';
            } else {
                digits[at] += 1;
                break;
            }
        }
    }
    let at = digits.len() - places;
    (String::from_utf8_lossy(&digits[..at]).into_owned(), String::from_utf8_lossy(&digits[at..]).into_owned())
}

/// The digits after the point of a currency (ISO 4217).
fn currency_places(currency: &str) -> usize {
    match currency {
        "CLP" | "ISK" | "JPY" | "KRW" | "VND" => 0,
        "BHD" | "JOD" | "KWD" | "OMR" | "TND" => 3,
        _ => 2,
    }
}

/// The sign of a currency that has a well known one.
fn currency_sign(currency: &str) -> Option<&'static str> {
    match currency {
        "EUR" => Some("€"),
        "GBP" => Some("£"),
        "JPY" => Some("¥"),
        "USD" => Some("$"),
        _ => None,
    }
}

/// "25 min", "2 h", "1 h 30 min": the signs of the units are the same in every language (LANG-023).
pub(super) fn minutes(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, rest) => format!("{rest} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, rest) => format!("{hours} h {rest} min"),
    }
}

/// The day number of exactly `YYYY-MM-DD`.
fn day_number(day: &str) -> Option<i64> {
    let shape = day.len() == 10 && day.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() });
    if shape {
        time::parse_ymd(day)
    } else {
        None
    }
}

/// Two digits of `text` at `at`, at most `max`.
fn two_digits(text: &str, at: usize, max: i64) -> Option<i64> {
    let part = text.get(at..at + 2).filter(|p| p.bytes().all(|b| b.is_ascii_digit()))?;
    part.parse().ok().filter(|n| *n <= max)
}

/// Seconds east of UTC of the zone that ends an RFC 3339 moment: `Z` or `±HH:MM`.
fn zone_seconds(zone: &str) -> Option<i64> {
    if zone.eq_ignore_ascii_case("z") {
        return Some(0);
    }
    let sign = match zone.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let shape = zone.len() == 6 && zone.as_bytes()[3] == b':';
    if !shape {
        return None;
    }
    Some(sign * (two_digits(zone, 1, 23)? * 3600 + two_digits(zone, 4, 59)? * 60))
}

/// An RFC 3339 moment as UTC seconds.
fn moment_seconds(moment: &str) -> Option<i64> {
    if !moment.is_ascii() || !(20..=40).contains(&moment.len()) {
        return None;
    }
    let day = day_number(&moment[..10])?;
    let b = moment.as_bytes();
    if !matches!(b[10], b'T' | b't' | b' ') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let seconds = two_digits(moment, 11, 23)? * 3600 + two_digits(moment, 14, 59)? * 60 + two_digits(moment, 17, 60)?;
    let mut zone = &moment[19..];
    if let Some(fraction) = zone.strip_prefix('.') {
        zone = fraction.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    Some(day * 86_400 + seconds - zone_seconds(zone)?)
}

impl I18n {
    /// `n` with the language's separator between groups of three digits (`12,345` in English, `12.345` in German).
    pub(super) fn int(&self, n: usize) -> String {
        self.group(&n.to_string())
    }

    /// The digits of a whole number in groups of three.
    pub(super) fn group(&self, digits: &str) -> String {
        let sep = separator(&self.tr("number-group"));
        let mut out = String::with_capacity(digits.len() + digits.len() / 3 * sep.len());
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push_str(&sep);
            }
            out.push(c);
        }
        out
    }

    /// `whole` in groups, and `part` after the decimal separator when there is one.
    fn joined(&self, whole: &str, part: &str) -> String {
        let mut out = self.group(whole);
        if !part.is_empty() {
            out.push_str(&separator(&self.tr("number-decimal")));
            out.push_str(part);
        }
        out
    }

    /// A decimal number with the separators of the language, every digit kept; a text that is no number stays content.
    pub(super) fn decimal(&self, number: &str) -> String {
        match decimal_parts(number) {
            Some((negative, whole, part)) => format!("{}{}", if negative { "-" } else { "" }, self.joined(whole, part)),
            None => content(number),
        }
    }

    /// An amount: the number, never rounded, and the sign of its unit; a piece is "2x" (LANG-024).
    pub(super) fn amount(&self, number: &str, unit: Unit) -> String {
        let number = self.decimal(number);
        let sign = match unit {
            Unit::None => return number,
            Unit::Piece => return format!("{number}x"),
            Unit::Mg => "mg",
            Unit::G => "g",
            Unit::Kg => "kg",
            Unit::Ml => "ml",
            Unit::L => "l",
        };
        format!("{number} {sign}")
    }

    /// An amount of money: the language decides the separators and where the sign or the letters stand (LANG-025).
    pub(super) fn money(&self, number: &str, currency: &str) -> String {
        let Some((negative, whole, part)) = decimal_parts(number) else { return content(number) };
        let (whole, part) = rounded(whole, part, currency_places(currency));
        let minus = if negative && whole.bytes().chain(part.bytes()).any(|d| d != b'0') { "-" } else { "" };
        let number = self.joined(&whole, &part);
        match currency_sign(currency) {
            Some(sign) => self.tr_args("money-sign", &[("minus", minus), ("sign", sign), ("number", number.as_str())]),
            None => {
                let letters = content(currency);
                self.tr_args("money-letters", &[("minus", minus), ("sign", letters.as_str()), ("number", number.as_str())])
            }
        }
    }

    /// A size in bytes, in steps of 1024 with one digit after the point.
    pub(super) fn bytes(&self, bytes: u64) -> String {
        const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
        let (mut size, mut unit) = (bytes as f64, 0);
        while size >= 1024.0 && unit < UNITS.len() - 1 {
            size /= 1024.0;
            unit += 1;
        }
        if unit == 0 {
            return format!("{bytes} B");
        }
        format!("{} {}", self.decimal(&format!("{size:.1}")), UNITS[unit])
    }

    fn month_name(&self, month: u32) -> String {
        match month {
            1 => self.tr("date-month-1"),
            2 => self.tr("date-month-2"),
            3 => self.tr("date-month-3"),
            4 => self.tr("date-month-4"),
            5 => self.tr("date-month-5"),
            6 => self.tr("date-month-6"),
            7 => self.tr("date-month-7"),
            8 => self.tr("date-month-8"),
            9 => self.tr("date-month-9"),
            10 => self.tr("date-month-10"),
            11 => self.tr("date-month-11"),
            _ => self.tr("date-month-12"),
        }
    }

    fn short_month_name(&self, month: u32) -> String {
        match month {
            1 => self.tr("date-month-short-1"),
            2 => self.tr("date-month-short-2"),
            3 => self.tr("date-month-short-3"),
            4 => self.tr("date-month-short-4"),
            5 => self.tr("date-month-short-5"),
            6 => self.tr("date-month-short-6"),
            7 => self.tr("date-month-short-7"),
            8 => self.tr("date-month-short-8"),
            9 => self.tr("date-month-short-9"),
            10 => self.tr("date-month-short-10"),
            11 => self.tr("date-month-short-11"),
            _ => self.tr("date-month-short-12"),
        }
    }

    /// `weekday` as [`time::weekday`] counts it: 0 is Monday.
    fn weekday_name(&self, weekday: u32) -> String {
        match weekday {
            0 => self.tr("date-weekday-1"),
            1 => self.tr("date-weekday-2"),
            2 => self.tr("date-weekday-3"),
            3 => self.tr("date-weekday-4"),
            4 => self.tr("date-weekday-5"),
            5 => self.tr("date-weekday-6"),
            _ => self.tr("date-weekday-7"),
        }
    }

    fn short_weekday_name(&self, weekday: u32) -> String {
        match weekday {
            0 => self.tr("date-weekday-short-1"),
            1 => self.tr("date-weekday-short-2"),
            2 => self.tr("date-weekday-short-3"),
            3 => self.tr("date-weekday-short-4"),
            4 => self.tr("date-weekday-short-5"),
            5 => self.tr("date-weekday-short-6"),
            _ => self.tr("date-weekday-short-7"),
        }
    }

    /// A day `YYYY-MM-DD` with the long date pattern; a text that is no day stays content.
    pub(super) fn day(&self, day: &str) -> String {
        let Some(number) = day_number(day) else { return content(day) };
        let (year, month, of_month) = time::civil_from_days(number);
        let (weekday, month) = (self.weekday_name(time::weekday(number)), self.month_name(month));
        let (of_month, year) = (of_month.to_string(), year.to_string());
        self.tr_args("date-long", &[("weekday", weekday.as_str()), ("day", of_month.as_str()), ("month", month.as_str()), ("year", year.as_str())])
    }

    fn short_day(&self, number: i64) -> String {
        let (year, month, of_month) = time::civil_from_days(number);
        let (weekday, month) = (self.short_weekday_name(time::weekday(number)), self.short_month_name(month));
        let (of_month, year) = (of_month.to_string(), year.to_string());
        self.tr_args("date-short", &[("weekday", weekday.as_str()), ("day", of_month.as_str()), ("month", month.as_str()), ("year", year.as_str())])
    }

    /// An RFC 3339 moment with the short date pattern and the time of day, in the zone whose seconds east of UTC at an
    /// instant `offset` gives; a text that is no moment stays content.
    pub(super) fn moment_at(&self, moment: &str, offset: impl Fn(i64) -> i64) -> String {
        let Some(utc) = moment_seconds(moment) else { return content(moment) };
        let local = utc + offset(utc);
        let date = self.short_day(local.div_euclid(86_400));
        let clock = time::hhmm(local.rem_euclid(86_400));
        self.tr_args("date-moment", &[("date", date.as_str()), ("time", clock.as_str())])
    }
}

/// A decimal number with the separators of this thread's language.
pub fn decimal(number: &str) -> String {
    CURRENT.with_borrow(|i| i.decimal(number))
}

/// An amount in this thread's language (LANG-024).
pub fn amount(number: &str, unit: Unit) -> String {
    CURRENT.with_borrow(|i| i.amount(number, unit))
}

/// An RFC 3339 moment in the time zone of the computer, in this thread's language.
pub fn moment(moment: &str) -> String {
    CURRENT.with_borrow(|i| i.moment_at(moment, time::local_offset))
}
