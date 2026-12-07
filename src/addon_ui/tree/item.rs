//! The item of the tree (EXT-122): what one note of a family with a `view` gives the tree, read from its front matter once per changed
//! note. No drawing here.

use crate::note_props::parse_timestamp;
use crate::time::{civil_from_days, days_from_civil, utc_to_local};
use shale_source_protocol::ViewDecl;
use std::path::PathBuf;
use std::time::SystemTime;

/// The most levels of groups an item sits below (a hostile value is cut here).
pub const MAX_DEPTH: usize = 8;
/// The most characters of one part of a group and of a state's name.
pub const MAX_PART: usize = 120;
/// The longest value read as a date.
const MAX_DATE_TEXT: usize = 64;

/// The type of an item's state (EXT-121): only `open` counts as open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StateType {
    Open,
    Pending,
    Closed,
    #[default]
    Unknown,
}

impl StateType {
    /// `open`, `pending` or `closed` in any case; anything else is unknown.
    pub fn parse(text: &str) -> StateType {
        match text.trim().to_ascii_lowercase().as_str() {
            "open" => StateType::Open,
            "pending" => StateType::Pending,
            "closed" => StateType::Closed,
            _ => StateType::Unknown,
        }
    }
}

/// The date of an item in the computer's time zone: the year and month the tree files it under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Date {
    /// UTC seconds, which orders the items.
    pub utc: i64,
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl Date {
    /// The date of a UTC time; none for a year outside 1 to 9999.
    pub fn from_utc(utc: i64) -> Option<Date> {
        let (year, month, day) = civil_from_days(utc_to_local(utc).0);
        (1..=9999).contains(&year).then_some(Date { utc, year, month, day })
    }

    /// The date a front matter value says; none when it is no date (a date alone is midnight).
    pub fn parse(text: &str) -> Option<Date> {
        let text = text.trim();
        (text.len() <= MAX_DATE_TEXT).then(|| parse_timestamp(text)).flatten().and_then(Date::from_utc)
    }

    /// The local day number of the date.
    pub fn days(&self) -> i64 {
        days_from_civil(self.year, self.month, self.day)
    }
}

/// What the tree reads of a note's front matter.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fields {
    /// The branches below the account, outermost first; empty: "No group".
    pub group: Vec<String>,
    pub date: Option<Date>,
    pub state: String,
    pub state_type: StateType,
    /// What the view's declared filters read of the note, one list per filter (EXT-124); empty for a view without filters.
    pub declared: Vec<Vec<String>>,
    /// The checked address of the item at its source, when the family names the key (EXT-125): the entry of the tree's menu.
    pub source_url: Option<String>,
}

/// One note of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// The note, vault-relative.
    pub rel: PathBuf,
    pub title: String,
    pub account_id: String,
    /// The account's name as shown.
    pub account: String,
    pub fields: Fields,
    /// The file's modified time, which orders the items without a date.
    pub modified: Option<SystemTime>,
}

pub fn clean(part: &str) -> String {
    let part: String = part.chars().map(|c| if c.is_control() { ' ' } else { c }).take(MAX_PART).collect();
    part.trim().to_string()
}

/// The branches a group value names: split at `separator`, parts trimmed, empty parts ignored, at most [`MAX_DEPTH`] of them, each cut
/// at [`MAX_PART`] characters and without control characters.
pub fn group_path(value: &str, separator: Option<&str>) -> Vec<String> {
    let parts: Vec<&str> = match separator.filter(|s| !s.is_empty()) {
        Some(sep) => value.split(sep).collect(),
        None => vec![value],
    };
    parts.into_iter().map(clean).filter(|p| !p.is_empty()).take(MAX_DEPTH).collect()
}

fn first_of<'a>(values: &'a [(String, Vec<String>)], key: &str) -> Option<&'a str> {
    values.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).and_then(|(_, v)| v.iter().map(String::as_str).find(|s| !s.trim().is_empty()))
}

/// The fields of a note whose front matter has `values`, as the family's `view` declares them.
pub fn fields_of(view: &ViewDecl, values: &[(String, Vec<String>)]) -> Fields {
    let key = |k: &Option<String>| k.as_deref().and_then(|k| first_of(values, k));
    Fields {
        group: first_of(values, &view.group_key).map(|v| group_path(v, view.group_separator.as_deref())).unwrap_or_default(),
        date: key(&view.date_key).and_then(Date::parse),
        state: key(&view.state_key).map(clean).unwrap_or_default(),
        state_type: key(&view.state_type_key).map(StateType::parse).unwrap_or_default(),
        declared: Vec::new(),
        source_url: None,
    }
}

/// How long ago a date is, in whole days and whole months (EXT-122): the months are the ones the age shows ("N mo" is `months`, "N y" is
/// twelve of them); none for a date in the future. The filters of EXT-124 use the same numbers, so "younger than 3 months" agrees with the age
/// shown.
pub fn elapsed(date: &Date, today: (i32, u32, u32)) -> Option<(i64, i64)> {
    let days = days_from_civil(today.0, today.1, today.2) - date.days();
    if days < 0 {
        return None;
    }
    let mut months = (today.0 as i64 * 12 + today.1 as i64) - (date.year as i64 * 12 + date.month as i64);
    if today.2 < date.day {
        months -= 1;
    }
    Some((days, months))
}

/// The age of an item that was dated `date`, on the local day `today` (year, month, day): "today", "3 d", "5 mo", "2 y", in whole
/// units. Days up to the day before the same day of the next month, then whole calendar months up to eleven, then whole years (twelve
/// months). A date in the future has no age.
pub fn age(date: &Date, today: (i32, u32, u32)) -> Option<String> {
    let (days, months) = elapsed(date, today)?;
    Some(match (days, months) {
        (0, _) => "today".to_string(),
        (d, m) if m <= 0 => format!("{d} d"),
        (_, m) if m < 12 => format!("{m} mo"),
        (_, m) => format!("{} y", m / 12),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> ViewDecl {
        ViewDecl { group_key: "group".into(), group_separator: Some("::".into()), date_key: Some("created".into()), state_key: Some("state".into()), state_type_key: Some("kind".into()), ..ViewDecl::default() }
    }

    fn values(pairs: &[(&str, &str)]) -> Vec<(String, Vec<String>)> {
        pairs.iter().map(|(k, v)| (k.to_string(), vec![v.to_string()])).collect()
    }

    fn on(y: i32, m: u32, d: u32) -> Date {
        Date { utc: days_from_civil(y, m, d) * 86_400 + 43_200, year: y, month: m, day: d }
    }

    // spec: EXT-122
    #[test]
    fn ext_122_a_group_is_split_at_the_separator_with_empty_parts_ignored_and_the_depth_bounded() {
        assert_eq!(group_path("Support::Level 1", Some("::")), ["Support", "Level 1"]);
        assert_eq!(group_path(" ::A:: ::B::", Some("::")), ["A", "B"]);
        assert_eq!(group_path("A::B", None), ["A::B"], "no separator: one branch");
        assert!(group_path("", Some("::")).is_empty() && group_path(" :: ", Some("::")).is_empty());
        let deep = vec!["x"; 50].join("::");
        assert_eq!(group_path(&deep, Some("::")).len(), MAX_DEPTH);
        let long = "é".repeat(5000);
        assert_eq!(group_path(&long, Some("::"))[0].chars().count(), MAX_PART);
        assert_eq!(group_path("a\u{1f}b\nc", None), ["a b c"], "control characters are blanks");
    }

    // spec: EXT-122
    #[test]
    fn ext_122_the_fields_come_from_the_declared_keys_and_odd_values_are_unknown_not_a_panic() {
        let f = fields_of(&view(), &values(&[("group", "Support::Level1"), ("created", "2026-11-05T12:00:00Z"), ("state", "open"), ("kind", "Pending")]));
        assert_eq!(f.group, ["Support", "Level1"]);
        assert_eq!((f.state.as_str(), f.state_type), ("open", StateType::Pending));
        assert!(f.date.is_some());
        for odd in ["", "soon", "2026-13-40", "0000-01-01", "99999-01-01T00:00:00Z", &"9".repeat(10_000), "2026-11-05T25:00:00Z"] {
            let f = fields_of(&view(), &values(&[("created", odd), ("kind", odd), ("group", odd), ("state", odd)]));
            assert!(f.date.is_none(), "{odd:?}");
            assert_eq!(f.state_type, StateType::Unknown);
        }
        assert_eq!(fields_of(&view(), &[]), Fields::default());
        let none = ViewDecl { group_key: "group".into(), ..ViewDecl::default() };
        let f = fields_of(&none, &values(&[("group", "G"), ("created", "2026-11-05"), ("state", "x")]));
        assert_eq!((f.group.len(), f.date, f.state.as_str()), (1, None, ""), "keys that are not declared are not read");
        assert_eq!(StateType::parse(" OPEN "), StateType::Open);
        assert_eq!(StateType::parse("merged"), StateType::Unknown);
    }

    // spec: EXT-122
    #[test]
    fn ext_122_the_age_is_in_whole_units_with_exact_borders() {
        let d = on(2026, 1, 15);
        let at = |t: (i32, u32, u32)| age(&d, t);
        assert_eq!(at((2026, 1, 15)).as_deref(), Some("today"));
        assert_eq!(at((2026, 1, 16)).as_deref(), Some("1 d"));
        assert_eq!(at((2026, 2, 14)).as_deref(), Some("30 d"), "the day before the same day of the next month is still days");
        assert_eq!(at((2026, 2, 15)).as_deref(), Some("1 mo"));
        assert_eq!(at((2026, 12, 14)).as_deref(), Some("10 mo"));
        assert_eq!(at((2026, 12, 15)).as_deref(), Some("11 mo"));
        assert_eq!(at((2027, 1, 14)).as_deref(), Some("11 mo"));
        assert_eq!(at((2027, 1, 15)).as_deref(), Some("1 y"));
        assert_eq!(at((2028, 1, 14)).as_deref(), Some("1 y"));
        assert_eq!(at((2028, 1, 15)).as_deref(), Some("2 y"));
        assert_eq!(at((2026, 1, 14)), None, "a date in the future has no age");
        assert_eq!(at((2025, 1, 15)), None);
        // the end of a short month
        assert_eq!(age(&on(2026, 1, 31), (2026, 2, 28)).as_deref(), Some("28 d"));
        assert_eq!(age(&on(2026, 1, 31), (2026, 3, 1)).as_deref(), Some("1 mo"), "a month that is too short for the day counts at its end");
        assert_eq!(age(&on(2026, 1, 31), (2026, 3, 31)).as_deref(), Some("2 mo"));
    }
}
