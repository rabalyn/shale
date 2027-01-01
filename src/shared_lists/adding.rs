//! How a typed line is read as a name and an amount (EXT-603), and how two amounts are added up
//! (EXT-601). It knows numbers and the units of [`crate::i18n::Unit`], no add-on.

/// The units an amount may carry; `x` counts pieces.
const UNITS: [&str; 6] = ["mg", "g", "kg", "ml", "l", "x"];

/// What a typed line means.
#[derive(Debug, PartialEq, Eq)]
pub struct Understood {
    pub name: String,
    pub amount: Option<String>,
}

fn is_unit(word: &str) -> bool {
    UNITS.iter().any(|u| word.eq_ignore_ascii_case(u))
}

/// Digits, with at most one comma or point between them.
fn is_number(text: &str) -> bool {
    let separators = text.chars().filter(|c| matches!(c, ',' | '.')).count();
    let edge = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    separators <= 1 && edge(text.chars().next()) && edge(text.chars().last()) && text.chars().all(|c| c.is_ascii_digit() || matches!(c, ',' | '.'))
}

/// The number and the unit (which may be empty) of a text that is an amount and nothing else.
fn quantity(text: &str) -> Option<(&str, &str)> {
    let text = text.trim();
    let end = text.find(|c: char| !(c.is_ascii_digit() || matches!(c, ',' | '.'))).unwrap_or(text.len());
    let (number, rest) = text.split_at(end);
    let unit = rest.trim_start();
    (is_number(number) && (unit.is_empty() || is_unit(unit))).then_some((number, unit))
}

/// An amount behind the last comma that is not the comma of a number.
fn behind_a_comma(text: &str) -> Option<Understood> {
    for (i, _) in text.rmatch_indices(',') {
        let (before, after) = (&text[..i], &text[i + 1..]);
        let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        if digit(before.chars().last()) && digit(after.chars().next()) {
            continue;
        }
        if !before.trim().is_empty() && quantity(after).is_some() {
            return Some(Understood { name: before.trim().to_string(), amount: Some(after.trim().to_string()) });
        }
    }
    None
}

/// An amount before the name: "2 l milk", "2l milk", "3 apples".
fn before_the_name(text: &str) -> Option<Understood> {
    let mut words = text.split_whitespace();
    let (first, second, third) = (words.next()?, words.next()?, words.next());
    let (_, unit) = quantity(first)?;
    let after_first = text[first.len()..].trim_start();
    if unit.is_empty() && is_unit(second) {
        // a number and a unit with nothing behind them are a name
        third?;
        let name = after_first[second.len()..].trim_start();
        return Some(Understood { name: name.to_string(), amount: Some(format!("{first} {second}")) });
    }
    Some(Understood { name: after_first.to_string(), amount: Some(first.to_string()) })
}

/// The name and the amount of a typed line; none for an empty one. Only a number with a known unit,
/// or a bare number, is an amount; everything else belongs to the name.
pub fn understand(text: &str) -> Option<Understood> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let plain = || Understood { name: text.to_string(), amount: None };
    Some(behind_a_comma(text).or_else(|| before_the_name(text)).unwrap_or_else(plain))
}

/// Thousandths of a number; none when it cannot be read exactly. "1,000" may be one thousand or one,
/// so three places behind anything but 0 are not taken.
fn thousandths(number: &str) -> Option<u64> {
    let (whole, places) = number.split_once([',', '.']).unwrap_or((number, ""));
    if places.len() > 3 || (places.len() == 3 && whole.chars().any(|c| c != '0')) {
        return None;
    }
    let whole: u64 = whole.parse().ok()?;
    let part: u64 = format!("{places:0<3}").parse().ok()?;
    whole.checked_mul(1000)?.checked_add(part)
}

/// The sum of two amounts of one unit, written as `mine` is; none when it cannot be said exactly.
pub fn add_up(theirs: &str, mine: &str) -> Option<String> {
    let ((a, unit_a), (b, unit_b)) = (quantity(theirs)?, quantity(mine)?);
    if !unit_a.eq_ignore_ascii_case(unit_b) {
        return None;
    }
    let sum = thousandths(a)?.checked_add(thousandths(b)?)?;
    let mut number = (sum / 1000).to_string();
    if sum % 1000 != 0 {
        let comma = a.contains(',') || b.contains(',');
        let places = format!("{:03}", sum % 1000);
        let places = places.trim_end_matches('0');
        // three places behind a number above 0 would read as thousands
        if places.len() == 3 && sum >= 1000 {
            return None;
        }
        number = format!("{number}{}{places}", if comma { ',' } else { '.' });
    }
    let written = mine.trim();
    Some(format!("{number}{}", &written[b.len()..]))
}
