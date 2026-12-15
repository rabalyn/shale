//! The types of properties (EDIT-178, EDIT-183, ADR-0051): which of Obsidian's six a property is,
//! read from the vault's declarations or inferred from its value. Pure text, no UI.
//!
//! A value is never changed because of its type: a value that does not fit the declared type is
//! text (EDIT-178).

use std::collections::HashMap;

/// What a property holds (EDIT-178), Obsidian's six types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PropType {
    Text,
    List,
    Number,
    Checkbox,
    Date,
    DateTime,
}

impl PropType {
    /// The six, in the order a menu lists them.
    pub const ALL: [PropType; 6] = [PropType::Text, PropType::List, PropType::Number, PropType::Checkbox, PropType::Date, PropType::DateTime];

    /// The word of Obsidian's `types.json` (and of Shale's own declarations) for the type.
    pub fn name(self) -> &'static str {
        match self {
            PropType::Text => "text",
            PropType::List => "multitext",
            PropType::Number => "number",
            PropType::Checkbox => "checkbox",
            PropType::Date => "date",
            PropType::DateTime => "datetime",
        }
    }

    /// What a menu says for the type.
    pub fn label(self) -> &'static str {
        match self {
            PropType::Text => "Text",
            PropType::List => "List",
            PropType::Number => "Number",
            PropType::Checkbox => "Checkbox",
            PropType::Date => "Date",
            PropType::DateTime => "Date and time",
        }
    }

    /// The type an Obsidian `types.json` names (`text`, `multitext`, `number`, `checkbox`, `date`,
    /// `datetime`, and `tags` and `aliases`, which are lists).
    pub fn from_obsidian(name: &str) -> Option<PropType> {
        Some(match name {
            "text" => PropType::Text,
            "multitext" | "tags" | "aliases" => PropType::List,
            "number" => PropType::Number,
            "checkbox" => PropType::Checkbox,
            "date" => PropType::Date,
            "datetime" => PropType::DateTime,
            _ => return None,
        })
    }
}

fn leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn digits(s: &str, n: usize) -> Option<i64> {
    (s.len() == n && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}

/// `YYYY-MM-DD`, a day that exists.
pub fn is_date(s: &str) -> bool {
    let mut it = s.split('-');
    let (Some(y), Some(m), Some(d), None) = (it.next().and_then(|y| digits(y, 4)), it.next().and_then(|m| digits(m, 2)), it.next().and_then(|d| digits(d, 2)), it.next()) else { return false };
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap(y) => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&d)
}

/// `YYYY-MM-DDTHH:MM`, with `:SS`, a fraction and a zone (`Z` or `+01:00`) as ISO 8601 has them; a space
/// for the `T` is read too.
pub fn is_datetime(s: &str) -> bool {
    let Some((date, time)) = s.split_once(['T', ' ']) else { return false };
    if !is_date(date) {
        return false;
    }
    let (clock, zone) = match time.find(['Z', '+', '-']) {
        Some(at) => (&time[..at], &time[at..]),
        None => (time, ""),
    };
    let parts: Vec<&str> = clock.split(':').collect();
    let clock_ok = matches!(parts.len(), 2 | 3)
        && digits(parts[0], 2).is_some_and(|h| h < 24)
        && digits(parts[1], 2).is_some_and(|m| m < 60)
        && parts.get(2).is_none_or(|s| {
            let (whole, frac) = s.split_once('.').map_or((*s, None), |(w, f)| (w, Some(f)));
            digits(whole, 2).is_some_and(|x| x < 60) && frac.is_none_or(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))
        });
    let zone_ok = match zone {
        "" | "Z" => true,
        z => z.strip_prefix(['+', '-']).and_then(|r| r.split_once(':')).is_some_and(|(h, m)| digits(h, 2).is_some_and(|h| h < 24) && digits(m, 2).is_some_and(|m| m < 60)),
    };
    clock_ok && zone_ok
}

/// A number as YAML and Obsidian read it: digits with an optional sign and fraction, no leading zero (`007` is text).
pub fn is_number(s: &str) -> bool {
    let body = s.strip_prefix('-').unwrap_or(s);
    let (int, frac) = body.split_once('.').map_or((body, None), |(i, f)| (i, Some(f)));
    !int.is_empty() && int.bytes().all(|b| b.is_ascii_digit()) && (int == "0" || !int.starts_with('0')) && frac.is_none_or(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))
}

/// `true` or `false`, as a checkbox holds it.
pub fn is_bool(s: &str) -> bool {
    matches!(s, "true" | "false")
}

/// The type of a value that is written plain (`key: value`), when nothing says otherwise.
fn of_scalar(v: &str) -> PropType {
    if is_bool(v) {
        PropType::Checkbox
    } else if is_number(v) {
        PropType::Number
    } else if is_date(v) {
        PropType::Date
    } else if is_datetime(v) {
        PropType::DateTime
    } else {
        PropType::Text
    }
}

/// The type of a property by its value, with nothing declared (EDIT-178): a list is a list (`tags`,
/// `aliases` and `cssclasses` always are, as in Obsidian), `true`/`false` a checkbox, then a number, a
/// date, a date and time, else text. `plain`: the value was written as one plain string, not as a list.
pub fn infer(key: &str, values: &[String], plain: bool) -> PropType {
    if matches!(key.to_lowercase().as_str(), "tags" | "aliases" | "cssclasses") {
        return PropType::List;
    }
    match values {
        _ if !plain && !values.is_empty() => PropType::List,
        [one] if plain => of_scalar(one.trim()),
        _ => PropType::Text,
    }
}

/// Whether a value fits `ty`. A property with no value fits every type.
pub fn fits(ty: PropType, values: &[String], plain: bool) -> bool {
    let one = match values {
        [] => return true,
        [one] if plain => Some(one.trim()),
        _ => None,
    };
    match ty {
        PropType::Text => plain || values.len() <= 1,
        PropType::List => true,
        PropType::Number => one.is_some_and(is_number),
        PropType::Checkbox => one.is_some_and(is_bool),
        PropType::Date => one.is_some_and(is_date),
        PropType::DateTime => one.is_some_and(is_datetime),
    }
}

/// The types a vault declares, by property name in lower case (EDIT-183): the ones of Obsidian's
/// `.obsidian/types.json`, and Shale's own for the names Obsidian does not type (the vault's settings). A name
/// that both type is the Obsidian one's: Shale never overrules another program's file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Declared {
    obsidian: HashMap<String, PropType>,
    own: HashMap<String, PropType>,
}

/// The most bytes of a `types.json` that are read.
pub const MAX_TYPES_BYTES: usize = 1 << 20;

impl Declared {
    /// The declarations of the text of an Obsidian `types.json` (`{"types": {"due": "date"}}`); a text that is
    /// no such file, a name or a type that is none, or a text over [`MAX_TYPES_BYTES`] declares nothing.
    pub fn from_obsidian(json: &str) -> Declared {
        let mut d = Declared::default();
        if json.len() > MAX_TYPES_BYTES {
            return d;
        }
        let Ok(serde_json::Value::Object(root)) = serde_json::from_str::<serde_json::Value>(json) else { return d };
        if let Some(serde_json::Value::Object(types)) = root.get("types") {
            d.obsidian = types.iter().filter_map(|(k, v)| Some((k.trim().to_lowercase(), PropType::from_obsidian(v.as_str()?)?))).filter(|(k, _)| !k.is_empty()).collect();
        }
        d
    }

    /// The declared type of `key`: Obsidian's, else Shale's own.
    pub fn get(&self, key: &str) -> Option<PropType> {
        let k = key.trim().to_lowercase();
        self.obsidian.get(&k).or_else(|| self.own.get(&k)).copied()
    }

    /// The declarations in a fixed order (Obsidian's and Shale's own, each sorted by name), so that a hash of them compares two states.
    pub fn in_order(&self) -> [Vec<(&str, PropType)>; 2] {
        [&self.obsidian, &self.own].map(|m| {
            let mut all: Vec<(&str, PropType)> = m.iter().map(|(k, t)| (k.as_str(), *t)).collect();
            all.sort_by_key(|(k, _)| *k);
            all
        })
    }

    /// Whether Obsidian's `types.json` types `key`: Shale does not change that type.
    pub fn by_obsidian(&self, key: &str) -> bool {
        self.obsidian.contains_key(&key.trim().to_lowercase())
    }

    /// Take Shale's own declarations from the vault settings (`name` to a type word, as `types.json` has them); a name
    /// or a word that is none is skipped. Nothing is assigned when they are the ones already held.
    pub fn set_own(&mut self, own: &std::collections::BTreeMap<String, String>) {
        let parsed: HashMap<String, PropType> = own.iter().filter_map(|(k, v)| Some((k.trim().to_lowercase(), PropType::from_obsidian(v)?))).filter(|(k, _)| !k.is_empty()).collect();
        if parsed != self.own {
            self.own = parsed;
        }
    }

    /// The type of a property (EDIT-178): the declared one when its value fits, text when it does not,
    /// and the inferred one when nothing is declared.
    pub fn type_of(&self, key: &str, values: &[String], plain: bool) -> PropType {
        match self.get(key) {
            Some(ty) if fits(ty, values, plain) => ty,
            Some(_) => PropType::Text,
            None => infer(key, values, plain),
        }
    }
}
