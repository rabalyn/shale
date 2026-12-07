//! The chips of a view in the vault's state (EXT-124): `.shale/state.json`, per add-on view, next to the folds of the tree (EXT-122) and not in
//! `settings.json`, which travels with the vault and could carry the names of people. A chip is one text; the state is read leniently:
//! a damaged, oversized or unknown entry costs only itself, a chip whose filter the manifest no longer declares (a key, a kind, a via, no
//! date key, no state type key) is dropped when the chips are read. A value that no note has at the moment is kept (the index may still be
//! loading).

use super::model::{identity, iso, parse_day, Chip, Chips, Spec, TimeRule, Unit, MAX_CHIPS, MAX_N, MAX_VALUE};
use crate::addon_ui::tree::item::StateType;
use serde_json::Value;
use std::collections::BTreeMap;

/// The longest key of a view that is kept.
pub const MAX_KEY: usize = 512;
/// The longest entry (one chip) that is kept, in characters: more than the longest chip that can be made (a group of 8 levels of 120
/// characters, or a declared value of 120 characters behind the longest identity of a filter).
pub const MAX_ENTRY: usize = 2048;
/// The most views whose chips are kept.
pub const MAX_VIEWS: usize = 32;

const SEP: char = '\u{1f}';

fn state_code(s: StateType) -> &'static str {
    super::model::state_word(s)
}

/// One chip as the text that is saved.
pub fn encode(chip: &Chip, spec: &Spec) -> Option<String> {
    Some(match chip {
        Chip::Time(TimeRule::ThisYear) => format!("time{SEP}year"),
        Chip::Time(TimeRule::Younger(n, u)) => format!("time{SEP}younger{SEP}{n}{SEP}{}", u.code()),
        Chip::Time(TimeRule::Older(n, u)) => format!("time{SEP}older{SEP}{n}{SEP}{}", u.code()),
        Chip::Time(TimeRule::Between(a, b)) => format!("time{SEP}between{SEP}{}{SEP}{}", iso(*a), iso(*b)),
        Chip::State(s) => format!("state{SEP}{}", state_code(*s)),
        Chip::Group(path) => path.iter().fold("group".to_string(), |s, p| format!("{s}{SEP}{p}")),
        Chip::Declared(i, v) => {
            let id = identity(spec.filters().get(*i)?);
            match v {
                Some(v) => format!("filter{SEP}{id}{SEP}v{SEP}{v}"),
                None => format!("filter{SEP}{id}{SEP}n{SEP}"),
            }
        }
    })
}

fn value_ok(v: &str) -> bool {
    !v.trim().is_empty() && v.chars().count() <= MAX_VALUE && !v.chars().any(char::is_control) && v.trim() == v
}

/// One saved chip, or none when it is damaged or the manifest does not declare what it needs.
pub fn decode(text: &str, spec: &Spec) -> Option<Chip> {
    if text.chars().count() > MAX_ENTRY {
        return None;
    }
    let mut parts = text.splitn(6, SEP);
    match parts.next()? {
        "time" if spec.has_time() => {
            let kind = parts.next()?;
            let (a, b) = (parts.next(), parts.next());
            let n = |s: Option<&str>| s.and_then(|s| s.parse::<u32>().ok()).filter(|n| (1..=MAX_N).contains(n));
            Some(Chip::Time(match kind {
                "year" if a.is_none() => TimeRule::ThisYear,
                "younger" => TimeRule::Younger(n(a)?, Unit::parse(b?)?),
                "older" => TimeRule::Older(n(a)?, Unit::parse(b?)?),
                "between" => TimeRule::between(parse_day(a?)?, parse_day(b?)?),
                _ => return None,
            }))
        }
        "state" if spec.has_state() => {
            let word = parts.next()?;
            let s = super::model::STATES.into_iter().find(|s| state_code(*s) == word)?;
            parts.next().is_none().then_some(Chip::State(s))
        }
        "group" => {
            let path: Vec<String> = text.split(SEP).skip(1).map(str::to_string).collect();
            (path.len() <= crate::addon_ui::tree::item::MAX_DEPTH && path.iter().all(|p| value_ok(p))).then_some(Chip::Group(path))
        }
        "filter" => {
            let rest: Vec<&str> = text.splitn(6, SEP).skip(1).collect();
            let [kind, keys, via, mode, value] = rest[..] else { return None };
            let id = format!("{kind}{SEP}{keys}{SEP}{via}");
            let i = spec.filters().iter().position(|f| identity(f) == id)?;
            match mode {
                "v" if value_ok(value) => Some(Chip::Declared(i, Some(value.to_string()))),
                "n" if value.is_empty() => Some(Chip::Declared(i, None)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The chips a saved list holds, for the view `spec` declares.
pub fn load(saved: &[String], spec: &Spec) -> Chips {
    Chips::from_list(saved.iter().filter_map(|s| decode(s, spec)).take(MAX_CHIPS * 2).collect())
}

/// The list to save for the chips.
pub fn to_saved(chips: &Chips, spec: &Spec) -> Vec<String> {
    chips.list().iter().filter_map(|c| encode(c, spec)).collect()
}

/// Puts the chips of the view `view` into the saved state: none removes the entry; a new view is not kept when [`MAX_VIEWS`] are saved.
pub fn save(store: &mut BTreeMap<String, Vec<String>>, view: &str, chips: &Chips, spec: &Spec) {
    if chips.is_empty() {
        store.remove(view);
    } else if store.contains_key(view) || store.len() < MAX_VIEWS {
        store.insert(view.to_string(), to_saved(chips, spec));
    }
}

/// The saved chips as `state.json` is read: what is no list loses its non-text parts, a view with a name that is too long is dropped, an entry
/// that is too long is dropped, and the lists and the number of views are bounded; the state stays readable.
pub fn lenient(value: Value) -> BTreeMap<String, Vec<String>> {
    match value {
        Value::Object(m) => m
            .into_iter()
            .filter(|(k, _)| k.chars().count() <= MAX_KEY)
            .filter_map(|(k, v)| match v {
                Value::Array(a) => Some((k, a.into_iter().filter_map(|x| x.as_str().map(str::to_string)).filter(|s| s.chars().count() <= MAX_ENTRY).take(MAX_CHIPS).collect())),
                _ => None,
            })
            .take(MAX_VIEWS)
            .collect(),
        _ => BTreeMap::new(),
    }
}
