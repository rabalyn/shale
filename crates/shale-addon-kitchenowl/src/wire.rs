//! KitchenOwl's JSON, read as hostile input (KOW-017, KOW-018): a missing or wrong field never panics, names are cleaned and cut, the
//! limits of the protocol hold. An entry that cannot be read is counted in `more`, so that the person sees that the list is not all
//! there instead of losing it silently; a household or list that cannot be read has no such count and is left out.

use crate::amount;
use crate::clean;
use serde_json::Value;
use shale_source_protocol::{EntryState, ListContent, ListEntry, ListSection, MAX_LIST_ENTRIES, MAX_LIST_GROUPS, MAX_LIST_NAME};
use std::collections::{BTreeMap, BTreeSet};

/// The most recently bought things of a list (KOW-018).
pub const MAX_RECENT: usize = 20;

/// The most bytes of the entries of one list, so that any list fits the answer (EXT-563).
pub const MAX_LIST_BYTES: usize = 800_000;

/// The longest name of a picture kept.
const MAX_PICTURE: usize = 128;

/// A household of the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Household {
    pub id: u64,
    pub name: String,
    pub people: Vec<(u64, String)>,
}

/// A shopping list as the server sent it.
#[derive(Debug, Clone, Copy)]
pub struct Shopping<'a> {
    pub id: u64,
    name: &'a str,
    items: &'a [Value],
    recent: &'a [Value],
}

impl Shopping<'_> {
    pub fn name(&self) -> String {
        named(Some(self.name), self.id)
    }

    /// Whether an entry was added by someone who is not in `people`.
    pub fn unknown_creator(&self, people: &BTreeMap<u64, String>) -> bool {
        self.items.iter().filter_map(|i| i["created_by"].as_u64()).any(|id| !people.contains_key(&id))
    }
}

/// The cleaned name, else the number.
fn named(name: Option<&str>, id: u64) -> String {
    let name = clean::line(name.unwrap_or_default(), MAX_LIST_NAME);
    if name.is_empty() {
        format!("#{id}")
    } else {
        name
    }
}

fn person(value: &Value) -> Option<(u64, String)> {
    let id = value["id"].as_u64()?;
    let name = clean::line(value["name"].as_str().or_else(|| value["username"].as_str())?, MAX_LIST_NAME);
    (!name.is_empty()).then_some((id, name))
}

/// The households of `GET /household`. One without `member` is the public part of a household the person is not in (KOW-023).
pub fn households(value: &Value) -> Option<Vec<Household>> {
    let mut seen = BTreeSet::new();
    let households = value.as_array()?.iter().filter_map(|h| {
        let id = h["id"].as_u64()?;
        let member = h["member"].as_array()?;
        seen.insert(id).then(|| Household { id, name: named(h["name"].as_str(), id), people: member.iter().filter_map(person).collect() })
    });
    Some(households.take(MAX_LIST_GROUPS).collect())
}

/// The lists of `GET /household/<h>/shoppinglist`, by number, so that the default list is first (KOW-017).
pub fn shoppinglists(value: &Value) -> Option<Vec<Shopping<'_>>> {
    let mut lists: Vec<Shopping<'_>> = value
        .as_array()?
        .iter()
        .filter_map(|list| {
            let items = list["items"].as_array().map_or(&[][..], Vec::as_slice);
            let recent = list["recentItems"].as_array().map_or(&[][..], Vec::as_slice);
            Some(Shopping { id: list["id"].as_u64()?, name: list["name"].as_str().unwrap_or_default(), items, recent })
        })
        .collect();
    lists.sort_by_key(|l| l.id);
    lists.dedup_by_key(|l| l.id);
    Some(lists)
}

/// A section: where it stands among the others, its id and its name.
type Place = (u64, u64, String);

/// The category of an entry.
fn category(item: &Value) -> Option<Place> {
    let category = &item["category"];
    let id = category["id"].as_u64()?;
    let name = clean::line(category["name"].as_str()?, MAX_LIST_NAME);
    (!name.is_empty()).then_some((category["ordering"].as_u64().unwrap_or(u64::MAX), id, name))
}

fn entry(item: &Value, state: EntryState, people: &BTreeMap<u64, String>) -> Option<(ListEntry, Option<Place>)> {
    let id = item["id"].as_u64()?;
    let name = clean::line(item["name"].as_str()?, MAX_LIST_NAME);
    if name.is_empty() {
        return None;
    }
    // the picture's name belongs to the server and is kept as it came (EXT-573)
    let picture = item["icon"].as_str().filter(|p| !p.is_empty() && p.chars().count() <= MAX_PICTURE && !p.chars().any(char::is_control));
    let open = state == EntryState::Open;
    // the server does not say when something was bought, and its other times of a bought thing are those of the item
    let added_by = item["created_by"].as_u64().filter(|_| open).and_then(|by| people.get(&by).cloned());
    let added_at = if open { time(&item["created_at"]) } else { None };
    let section = category(item);
    let entry = ListEntry {
        id: id.to_string(),
        name,
        state,
        amount: amount::read(item["description"].as_str().unwrap_or_default()),
        section: section.as_ref().map(|s| s.1.to_string()),
        picture: picture.map(str::to_string),
        added_by,
        added_at,
        done_at: None,
    };
    Some((entry, section))
}

/// Entries and sections as they are collected.
#[derive(Default)]
struct Collected {
    entries: Vec<ListEntry>,
    sections: BTreeSet<Place>,
    seen: BTreeSet<String>,
    bytes: usize,
    more: u64,
}

impl Collected {
    /// Takes one entry, or counts why not. An entry twice would make the whole list a bad one (EXT-564).
    fn take(&mut self, item: &Value, state: EntryState, people: &BTreeMap<u64, String>) {
        let Some((entry, section)) = entry(item, state.clone(), people) else {
            self.more += 1;
            return;
        };
        if self.seen.contains(&entry.id) {
            // a thing that is on the list again is shown there; only a double among the open ones hides something
            self.more += u64::from(state == EntryState::Open);
            return;
        }
        let bytes = serde_json::to_string(&entry).map_or(MAX_LIST_BYTES, |s| s.len());
        if self.entries.len() >= MAX_LIST_ENTRIES || self.bytes + bytes > MAX_LIST_BYTES {
            self.more += 1;
            return;
        }
        self.bytes += bytes;
        self.seen.insert(entry.id.clone());
        if let Some(section) = section {
            // one name and place for each id: the first one seen
            if !self.sections.iter().any(|s| s.1 == section.1) {
                self.sections.insert(section);
            }
        }
        self.entries.push(entry);
    }
}

/// The content of a list: what is on it is open, the recently bought is done (KOW-018).
pub fn content(list: &Shopping<'_>, people: &BTreeMap<u64, String>) -> ListContent {
    let mut collected = Collected::default();
    for item in list.items {
        collected.take(item, EntryState::Open, people);
    }
    for item in list.recent.iter().take(MAX_RECENT) {
        collected.take(item, EntryState::Done, people);
    }
    let sections = collected.sections.into_iter().map(|(_, id, name)| ListSection { id: id.to_string(), name }).collect();
    ListContent { sections, entries: collected.entries, more: collected.more }
}

/// A time of the server, in milliseconds since 1970 or written out, as RFC 3339.
pub fn time(value: &Value) -> Option<String> {
    match value {
        Value::Number(n) => from_millis(n.as_u64()?),
        Value::String(s) => written(s),
        _ => None,
    }
}

/// The calendar date of a day counted from 1970-01-01.
fn civil(day: u64) -> (u64, u64, u64) {
    let z = day + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + u64::from(month <= 2), month, day)
}

fn from_millis(millis: u64) -> Option<String> {
    let seconds = millis / 1000;
    let (year, month, day) = civil(seconds / 86_400);
    let rest = seconds % 86_400;
    (year <= 9999).then(|| format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest / 60 % 60, rest % 60))
}

/// Whether `text` has the shape of `pattern`, where `0` stands for any digit.
fn shaped(text: &[u8], pattern: &str) -> bool {
    text.len() == pattern.len() && text.iter().zip(pattern.bytes()).all(|(c, p)| if p == b'0' { c.is_ascii_digit() } else { *c == p })
}

/// A written time; one without a zone is UTC, as KitchenOwl keeps its times.
fn written(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    if !shaped(bytes.get(..19)?, "0000-00-00T00:00:00") {
        return None;
    }
    let mut zone = &bytes[19..];
    if let Some(fraction) = zone.strip_prefix(b".") {
        let digits = fraction.iter().take_while(|c| c.is_ascii_digit()).count();
        zone = &fraction[digits..];
        if digits == 0 || digits > 9 {
            return None;
        }
    }
    let signed = |sign: &str| shaped(zone, &format!("{sign}00:00"));
    if zone.is_empty() {
        Some(format!("{text}Z"))
    } else {
        (zone == b"Z" || signed("+") || signed("-")).then(|| text.to_string())
    }
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
