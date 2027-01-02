//! Which item of a household a typed name means, by the official app's rule (KOW-006): trimmed, without case, accents and ligatures.
//! The official app parts name and amount at the first comma; the host gives them apart, so only the name rule is here.
//!
//! Covered: the accented Latin letters of Latin-1 and Latin Extended-A, some of Extended-B, the ligatures and `ß`, and a combining mark
//! typed or stored after an ASCII letter. **Not covered**: the Latin letters beyond these (Vietnamese among them) and the accents of
//! other scripts; those names are compared ignoring case only, so that two different things are never taken for one.

use crate::clean;

/// The plain letters and the ones that are compared as them.
const FOLDS: [(&str, &str); 33] = [
    ("a", "àáâãäåāăąǎ"),
    ("c", "çćĉċč"),
    ("d", "ðďđ"),
    ("e", "èéêëēĕėęě"),
    ("g", "ĝğġģǧ"),
    ("h", "ĥħ"),
    ("i", "ìíîïĩīĭįıǐ"),
    ("j", "ĵ"),
    ("k", "ķ"),
    ("l", "ĺļľŀł"),
    ("n", "ñńņň"),
    ("o", "òóôõöøōŏőǒ"),
    ("r", "ŕŗř"),
    ("s", "śŝşšș"),
    ("t", "ţťŧț"),
    ("u", "ùúûüũūŭůűųǔ"),
    ("w", "ŵ"),
    ("y", "ýÿŷ"),
    ("z", "źżž"),
    ("ae", "æǽ"),
    ("oe", "œ"),
    ("ss", "ß"),
    ("ij", "ĳ"),
    ("dz", "ǆǳ"),
    ("lj", "ǉ"),
    ("nj", "ǌ"),
    ("ff", "\u{fb00}"),
    ("fi", "\u{fb01}"),
    ("fl", "\u{fb02}"),
    ("ffi", "\u{fb03}"),
    ("ffl", "\u{fb04}"),
    ("st", "\u{fb05}\u{fb06}"),
    ("th", "þ"),
];

/// `name` as names are compared.
pub fn folded(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        // an accent written as a mark of its own belongs to the letter before it
        if ('\u{300}'..='\u{36f}').contains(&c) && out.ends_with(|p: char| p.is_ascii_lowercase()) {
            continue;
        }
        match FOLDS.iter().find(|(_, from)| from.contains(c)) {
            Some((to, _)) => out.push_str(to),
            None => out.push(c),
        }
    }
    out
}

/// An item of the household, its name as the server has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: u64,
    pub name: String,
}

/// What a typed name means among the items of a household.
#[derive(Debug, PartialEq, Eq)]
pub enum Found<'a> {
    One(&'a Item),
    Several(Vec<&'a Item>),
    Nothing,
}

/// The exact name wins: letter for letter, else as it is shown (cleaned, as a chosen candidate comes back). Else every item that
/// matches by the rule.
pub fn find<'a>(items: &'a [Item], typed: &str) -> Found<'a> {
    let typed = typed.trim();
    if let Some(item) = items.iter().find(|i| i.name == typed) {
        return Found::One(item);
    }
    let mut fits: Vec<&Item> = items.iter().filter(|i| clean::line(&i.name, usize::MAX) == typed).collect();
    if fits.is_empty() {
        let wanted = folded(typed);
        fits = items.iter().filter(|i| folded(&i.name) == wanted).collect();
    }
    match fits.len() {
        0 => Found::Nothing,
        1 => Found::One(fits[0]),
        _ => Found::Several(fits),
    }
}

#[cfg(test)]
#[path = "matching_tests.rs"]
mod tests;
