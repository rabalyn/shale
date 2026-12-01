//! The detectors of the personal-data check (SITE-090): e-mail addresses, phone numbers, IBANs,
//! payment card numbers and postal addresses in one line of text. Plain text rules, no network,
//! no model; they find what looks like personal data, not everything that is.

use regex::Regex;
use std::sync::LazyLock;

/// What a detector found in a line: the kind, the text as it stands, and its normal form (what two
/// spellings of the same thing share, e.g. an IBAN with and without spaces).
pub struct Hit {
    pub kind: super::Kind,
    pub text: String,
    pub normal: String,
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a fixed pattern")
}

static EMAIL: LazyLock<Regex> = LazyLock::new(|| re(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}"));
/// A number with a country code (`+49 30 1234567`, `0049 …`), or a national one that starts with
/// an area code and has a separator after it (`030 1234567`, `0170/1234567`).
static PHONE: LazyLock<Regex> = LazyLock::new(|| re(r"(?:\+|\b00)\d{1,3}[\s./()-]*\d(?:[\s./()-]?\d){6,11}|\b0\d{2,4}[\s/-]\d{3,}(?:[\s-]\d+)*"));
static IBAN: LazyLock<Regex> = LazyLock::new(|| re(r"\b[A-Z]{2}\d{2}(?: ?[A-Z0-9]{4}){2,7}(?: ?[A-Z0-9]{1,4})?\b"));
static CARD: LazyLock<Regex> = LazyLock::new(|| re(r"\b\d(?:[ -]?\d){12,18}\b"));
/// A German street with its number (`Musterstraße 12`), then a postcode and a city (`12345 Berlin`).
static STREET_DE: LazyLock<Regex> = LazyLock::new(|| re(r"\p{Lu}[\p{L}.-]*(?:[Ss]tra(?:ß|ss)e|[Ss]tr\.|weg|platz|allee|gasse|ring|damm|ufer)\s+\d+\s?[a-z]?\b"));
static CITY_DE: LazyLock<Regex> = LazyLock::new(|| re(r"\b\d{5}\s+\p{Lu}\p{Ll}+"));
/// An English street with its number (`12 Baker Street`).
static STREET_EN: LazyLock<Regex> = LazyLock::new(|| re(r"\b\d{1,5}\s+(?:\p{Lu}\p{Ll}+\s+){1,3}(?:Street|St|Road|Rd|Avenue|Ave|Lane|Ln|Drive|Dr|Boulevard|Blvd)\b"));

fn digits(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

/// The Luhn check of a payment card number.
fn luhn(d: &str) -> bool {
    let sum: u32 = d
        .chars()
        .rev()
        .enumerate()
        .map(|(i, c)| {
            let v = c.to_digit(10).unwrap_or(0);
            if i % 2 == 1 {
                let double = v * 2;
                if double > 9 {
                    double - 9
                } else {
                    double
                }
            } else {
                v
            }
        })
        .sum();
    sum.is_multiple_of(10)
}

/// The mod-97 check of an IBAN without spaces.
fn iban_ok(iban: &str) -> bool {
    if !(15..=34).contains(&iban.len()) {
        return false;
    }
    let moved: String = iban[4..].chars().chain(iban[..4].chars()).collect();
    let mut rest = 0u32;
    for c in moved.chars() {
        let Some(v) = c.to_digit(36) else { return false };
        rest = if v < 10 { (rest * 10 + v) % 97 } else { (rest * 100 + v) % 97 };
    }
    rest == 1
}

/// Every hit of one line, in the order of the detectors.
pub fn line(line: &str) -> Vec<Hit> {
    let mut out = Vec::new();
    // where the hits so far are in the line: a number inside one is part of it, not a phone number
    let mut taken: Vec<std::ops::Range<usize>> = Vec::new();
    for m in EMAIL.find_iter(line) {
        taken.push(m.range());
        out.push(Hit { kind: super::Kind::Email, text: m.as_str().into(), normal: m.as_str().to_lowercase() });
    }
    for m in IBAN.find_iter(line) {
        // a trailing group that is not part of the number (`… 00 Bank`) is dropped until the check passes
        let mut text = m.as_str().to_string();
        loop {
            let plain: String = text.chars().filter(|c| *c != ' ').collect();
            if iban_ok(&plain) {
                taken.push(m.start()..m.start() + text.len());
                out.push(Hit { kind: super::Kind::Iban, text, normal: plain });
                break;
            }
            match text.rfind(' ') {
                Some(at) => text.truncate(at),
                None => break,
            }
        }
    }
    for m in CARD.find_iter(line) {
        let d = digits(m.as_str());
        if (13..=19).contains(&d.len()) && luhn(&d) && !d.chars().all(|c| c == d.as_bytes()[0] as char) {
            taken.push(m.range());
            out.push(Hit { kind: super::Kind::Card, text: m.as_str().into(), normal: d });
        }
    }
    for m in PHONE.find_iter(line) {
        let d = digits(m.as_str());
        // a date (`2026-11-28`) or a long number is not a phone number
        if (8..=15).contains(&d.len()) && !taken.iter().any(|t| t.start < m.end() && m.start() < t.end) {
            out.push(Hit { kind: super::Kind::Phone, text: m.as_str().trim().into(), normal: d });
        }
    }
    if let Some(m) = STREET_EN.find(line) {
        out.push(Hit { kind: super::Kind::Address, text: m.as_str().into(), normal: m.as_str().to_lowercase() });
    }
    out
}

/// A German street and a postcode with a city in these two lines (a postal address is often two lines).
pub fn address_de(this: &str, next: &str) -> Option<Hit> {
    let street = STREET_DE.find(this)?;
    let city = CITY_DE.find(this).or_else(|| CITY_DE.find(next))?;
    let text = format!("{}, {}", street.as_str(), city.as_str());
    Some(Hit { kind: super::Kind::Address, normal: text.to_lowercase(), text })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::personal_data::Kind;

    fn kinds(s: &str) -> Vec<Kind> {
        line(s).into_iter().map(|h| h.kind).collect()
    }

    // spec: SITE-090
    #[test]
    fn the_detectors_find_what_they_name_and_leave_dates_and_plain_numbers_alone() {
        assert_eq!(kinds("write to ada.lovelace@example.org today"), [Kind::Email]);
        assert_eq!(kinds("IBAN DE89 3704 0044 0532 0130 00 at the Example Bank"), [Kind::Iban]);
        assert_eq!(kinds("DE89370400440532013000"), [Kind::Iban]);
        assert!(!kinds("DE90 3704 0044 0532 0130 00").contains(&Kind::Iban), "a wrong check digit is no IBAN");
        assert_eq!(kinds("card 4111 1111 1111 1111 expires soon"), [Kind::Card]);
        assert_eq!(kinds("order 1234 5678 9012 3456"), Vec::<Kind>::new(), "fails the Luhn check");
        assert_eq!(kinds("call +49 30 1234567"), [Kind::Phone]);
        assert_eq!(kinds("call 030 1234567 or 0170/1234567"), [Kind::Phone, Kind::Phone]);
        assert_eq!(kinds("on 2026-11-28 at 10:30, version 1.2.3, 12345"), Vec::<Kind>::new());
        assert_eq!(kinds("she lives at 12 Baker Street"), [Kind::Address]);
        assert_eq!(kinds("12 pieces of fruit"), Vec::<Kind>::new());
    }

    // spec: SITE-090
    #[test]
    fn a_german_address_is_a_street_with_a_postcode_and_a_city_on_the_same_or_the_next_line() {
        assert!(address_de("Beispielstraße 12, 12345 Musterstadt", "").is_some());
        assert!(address_de("Beispielstraße 12", "12345 Musterstadt").is_some());
        assert!(address_de("Beispielstraße 12", "nothing").is_none());
        assert!(address_de("12345 Musterstadt", "").is_none());
    }
}
