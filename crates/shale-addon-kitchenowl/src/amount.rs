//! The amount of an entry (KOW-019, LANG-024): KitchenOwl keeps one free text. It is read as a number and a unit only when the whole
//! text is one of each; what could be read in two ways, or is not understood completely, stays the server's text.

use crate::clean;
use shale_source_protocol::{ListAmount, Unit, MAX_LIST_RAW};

/// The most digits of a number, so that the arithmetic of a fraction cannot overflow.
const MAX_DIGITS: usize = 9;

/// The amount of a `description`; None for an empty one.
pub fn read(description: &str) -> Option<ListAmount> {
    let raw = clean::line(description, MAX_LIST_RAW);
    if raw.is_empty() {
        return None;
    }
    // a text that was cut was not understood completely
    let whole = clean::line(description, usize::MAX) == raw;
    let parsed = if whole { parse(&raw) } else { None };
    let (number, unit) = parsed.map_or((None, None), |(number, unit)| (Some(number), unit));
    Some(ListAmount { raw, number, unit })
}

/// The number and the unit, when the text is exactly one number and at most one unit.
fn parse(text: &str) -> Option<(String, Option<Unit>)> {
    let end = text.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | '/'))).unwrap_or(text.len());
    let (figures, rest) = text.split_at(end);
    let unit = match rest.trim_start().to_ascii_lowercase().as_str() {
        "" => None,
        "x" => Some(Unit::Piece),
        "mg" => Some(Unit::Mg),
        "g" => Some(Unit::G),
        "kg" => Some(Unit::Kg),
        "ml" => Some(Unit::Ml),
        "l" => Some(Unit::L),
        _ => return None,
    };
    Some((number(figures)?, unit))
}

/// Digits only, not too many of them.
fn digits(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_DIGITS && text.bytes().all(|b| b.is_ascii_digit())
}

/// The whole part without leading zeros.
fn whole_part(text: &str) -> &str {
    let kept = text.trim_start_matches('0');
    if kept.is_empty() {
        "0"
    } else {
        kept
    }
}

/// A number with a point: of digits, of a decimal with one comma or point, or of a simple fraction that ends.
fn number(figures: &str) -> Option<String> {
    if let Some((top, bottom)) = figures.split_once('/') {
        return fraction(top, bottom);
    }
    let Some(at) = figures.find(['.', ',']) else {
        return digits(figures).then(|| whole_part(figures).to_string());
    };
    let (whole, after) = (&figures[..at], &figures[at + 1..]);
    // "1,000" can be one or a thousand; with a zero before the sign it can be only one thing
    let two_ways = after.len() == 3 && whole.bytes().any(|b| b != b'0');
    (digits(whole) && digits(after) && !two_ways).then(|| format!("{}.{after}", whole_part(whole)))
}

/// `top / bottom` as a decimal; None when it does not end, so that nothing is ever rounded.
fn fraction(top: &str, bottom: &str) -> Option<String> {
    if !digits(top) || !digits(bottom) {
        return None;
    }
    let (top, bottom) = (top.parse::<u64>().ok()?, bottom.parse::<u64>().ok()?);
    if bottom == 0 {
        return None;
    }
    let mut left = top % bottom;
    let mut after = String::new();
    // a fraction of `bottom` below 10^9 that ends does so within 30 digits (2^30 > 10^9)
    while left != 0 && after.len() < 30 {
        left *= 10;
        after.push(char::from_digit((left / bottom) as u32, 10)?);
        left %= bottom;
    }
    let whole = top / bottom;
    match (left, after.is_empty()) {
        (0, true) => Some(whole.to_string()),
        (0, false) => Some(format!("{whole}.{after}")),
        _ => None,
    }
}

#[cfg(test)]
#[path = "amount_tests.rs"]
mod tests;
