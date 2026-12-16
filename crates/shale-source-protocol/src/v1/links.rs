//! The links of an add-on (EXT-238 to EXT-240, #1240): what the manifest's `[[links]]` asks of the host, a link in one of the host's places
//! that opens the add-on's own page. The table is untrusted and **never refuses a package**: the manifest keeps the entries as the raw values
//! it read, and [`read_links`] checks them one by one, so an entry with an unknown place, a wrong type or a section that is not there is
//! refused alone with its reason (EXT-240) and an older or newer Shale loads the add-on all the same. An entry reaches no further than the
//! add-on's own page: there is no field that names another add-on, an address or a command.

use super::importers::plain_part;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The most entries of one add-on (EXT-240); the rest are refused with the reason "too many".
pub const MAX_LINKS: usize = 16;
/// The most entries of one add-on in one place (EXT-240).
pub const MAX_LINKS_PER_PLACE: usize = 4;
/// The most links of all add-ons together that the host draws in one place (EXT-240); the place says "and N more" for the rest.
pub const MAX_LINKS_DRAWN: usize = 8;
/// The longest label, in characters (EXT-238).
pub const MAX_LINKS_LABEL: usize = 60;
/// The longest id of a section in a link (EXT-238).
const MAX_SECTION: usize = 96;

/// A place of the host where an add-on may ask for a link (EXT-239). The list is the core's: an add-on cannot invent one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Place {
    /// Settings → Import: a line at the end of the page.
    SettingsImport,
    /// The Import dialog: the row "More ways to import".
    DialogImport,
    /// The New note dialog, below the template choice.
    DialogNewNote,
    /// The chat view's empty state and its menu.
    ViewChat,
    /// Settings → Add-ons, in the add-on's own row.
    SettingsAddons,
}

impl Place {
    /// Every place, in the order of EXT-239.
    pub const ALL: [Place; 5] = [Place::SettingsImport, Place::DialogImport, Place::DialogNewNote, Place::ViewChat, Place::SettingsAddons];

    /// The text of the place in a manifest.
    pub fn as_str(self) -> &'static str {
        match self {
            Place::SettingsImport => "settings.import",
            Place::DialogImport => "dialog.import",
            Place::DialogNewNote => "dialog.new-note",
            Place::ViewChat => "view.chat",
            Place::SettingsAddons => "settings.addons",
        }
    }

    /// The place a manifest's text names; none for any other text, also one with another case or a blank.
    pub fn parse(text: &str) -> Option<Place> {
        Place::ALL.into_iter().find(|p| p.as_str() == text)
    }
}

/// Where a link leads on the add-on's own page (EXT-238).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    /// The page itself.
    Page,
    /// One of its sections (EXT-232): `status`, `settings`, `accounts`, `importer.<id>`, `sink.<id>`.
    Section(String),
}

/// One link that passed every check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkDecl {
    /// The registry-key part of EXT-043; the key everywhere is `<addon-id>/<id>`. Default `link-<n>` by order.
    pub id: String,
    pub place: Place,
    /// The text of the link, plain, at most [`MAX_LINKS_LABEL`] characters.
    pub label: String,
    /// The text per language (`de`, `pt-BR`), each under the same rules as `label`.
    pub labels: BTreeMap<String, String>,
    pub target: LinkTarget,
}

impl LinkDecl {
    /// The label for the interface language `lang` (`de`, `pt-BR`; case and `_` for `-` do not matter): the entry of `labels` for that tag, then for its
    /// base language, then `label` (EXT-238).
    pub fn label_for(&self, lang: &str) -> &str {
        let tag = lang.replace('_', "-").to_ascii_lowercase();
        let base = tag.split('-').next().unwrap_or_default().to_string();
        let find = |wanted: &str| self.labels.iter().find(|(k, _)| k.eq_ignore_ascii_case(wanted)).map(|(_, v)| v.as_str());
        find(&tag).or_else(|| find(&base)).unwrap_or(&self.label)
    }

    /// The section the link opens, none for the page itself.
    pub fn section(&self) -> Option<&str> {
        match &self.target {
            LinkTarget::Page => None,
            LinkTarget::Section(s) => Some(s),
        }
    }
}

/// An entry or a label that was refused, with the reason in words (EXT-240).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkRefusal {
    /// The label of the entry, else its id, else "link <n>".
    pub name: String,
    pub reason: String,
}

/// What a manifest's (or an index entry's) `links` came to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Links {
    /// The entries that passed, in the order of the manifest.
    pub accepted: Vec<LinkDecl>,
    /// The entries that were refused; the add-on still loads (EXT-240).
    pub refused: Vec<LinkRefusal>,
    /// The labels of `labels` that were dropped alone; their link stays.
    pub dropped_labels: Vec<LinkRefusal>,
}

/// The `links` of a manifest as the raw entries: a value that is not a list is kept as one entry, which is refused with its reason, so that the
/// manifest still parses (EXT-240).
pub fn link_entries<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Value>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(list) => list,
        other => vec![other],
    })
}

/// Whether `tag` is a language code: 2 or 3 letters `a-z`, optionally `-` and two letters `A-Z` (EXT-238).
fn language_code(tag: &str) -> bool {
    let (language, region) = tag.split_once('-').map_or((tag, None), |(l, r)| (l, Some(r)));
    (2..=3).contains(&language.len()) && language.bytes().all(|b| b.is_ascii_lowercase()) && region.is_none_or(|r| r.len() == 2 && r.bytes().all(|b| b.is_ascii_uppercase()))
}

/// Plain text of one line: controls become blanks and runs of blanks one.
fn plain(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A label of `labels`: plain, not empty, at most [`MAX_LINKS_LABEL`] characters (it is dropped, not cut).
fn language_label(tag: &str, value: &Value) -> Result<String, String> {
    if !language_code(tag) {
        return Err(format!("{tag:?} is not a language code"));
    }
    let text = plain(value.as_str().ok_or("is not text")?);
    if text.is_empty() {
        return Err("is empty".to_string());
    }
    if text.chars().count() > MAX_LINKS_LABEL {
        return Err(format!("is longer than {MAX_LINKS_LABEL} characters"));
    }
    Ok(text)
}

/// The target of an entry: `section = "<id>"` (target `section` implied), or `target = "page"` (the default), or `target = "section"` with a `section`.
fn target(entry: &Map<String, Value>, sections: Option<&[String]>) -> Result<LinkTarget, String> {
    let kind = match entry.get("target") {
        None => None,
        Some(Value::String(k)) if k == "page" || k == "section" => Some(k.as_str()),
        Some(_) => return Err("has a target that is not \"page\" or \"section\"".to_string()),
    };
    let section = match entry.get("section") {
        None => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(_) => return Err("has a section that is not text".to_string()),
    };
    match (kind, section) {
        (Some("page") | None, None) => Ok(LinkTarget::Page),
        (Some("page"), Some(_)) => Err("names a section but its target is the page".to_string()),
        (_, None) => Err("has the target \"section\" and no section".to_string()),
        (_, Some(s)) => {
            let shape = !s.is_empty() && s.len() <= MAX_SECTION && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.'));
            if !shape || sections.is_some_and(|known| !known.iter().any(|k| k == s)) {
                return Err(format!("the page has no section {s:?}"));
            }
            Ok(LinkTarget::Section(s.to_string()))
        }
    }
}

/// The `labels` of an entry: the values that pass, the others go into `dropped` with the reason and leave the link as it is.
fn language_labels(entry: &Map<String, Value>, label: &str, dropped: &mut Vec<LinkRefusal>) -> BTreeMap<String, String> {
    let mut labels = BTreeMap::new();
    match entry.get("labels") {
        None => {}
        Some(Value::Object(table)) => {
            for (tag, text) in table {
                match language_label(tag, text) {
                    Ok(text) => {
                        labels.insert(tag.clone(), text);
                    }
                    Err(reason) => dropped.push(LinkRefusal { name: format!("{label} ({tag})"), reason }),
                }
            }
        }
        Some(_) => dropped.push(LinkRefusal { name: label.to_string(), reason: "labels is not a table".to_string() }),
    }
    labels
}

/// One entry, checked: the label is cut at [`MAX_LINKS_LABEL`] characters.
fn read_entry(value: &Value, n: usize, sections: Option<&[String]>, dropped: &mut Vec<LinkRefusal>) -> Result<LinkDecl, String> {
    let entry = value.as_object().ok_or("is not a table")?;
    let place = entry.get("place").and_then(Value::as_str).ok_or("has no place, or one that is not text")?;
    let place = Place::parse(place).ok_or_else(|| format!("the place {place:?} is not one this Shale has"))?;
    let label = plain(entry.get("label").and_then(Value::as_str).ok_or("has no label, or one that is not text")?);
    if label.is_empty() {
        return Err("has an empty label".to_string());
    }
    let label: String = label.chars().take(MAX_LINKS_LABEL).collect();
    let id = match entry.get("id") {
        None => format!("link-{}", n + 1),
        Some(Value::String(id)) => {
            plain_part("link.id", id).map_err(|e| e.reason)?;
            id.clone()
        }
        Some(_) => return Err("has an id that is not text".to_string()),
    };
    let target = target(entry, sections)?;
    let labels = language_labels(entry, &label, dropped);
    Ok(LinkDecl { id, place, label, labels, target })
}

/// What an entry is called in a refusal: its label, else its id, else its number.
fn name_of(value: &Value, n: usize) -> String {
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(plain).filter(|t| !t.is_empty());
    text("label").or_else(|| text("id")).map(|t| t.chars().take(MAX_LINKS_LABEL).collect()).unwrap_or_else(|| format!("link {}", n + 1))
}

/// The entries of a manifest or an index checked, in order (EXT-238 to EXT-240). `sections` are the ids of the sections the add-on's page has
/// ([`super::Manifest::section_ids`]); none for an add-on that is not installed (the index), where only the shape of a section id is checked.
pub fn read_links(raw: &[Value], sections: Option<&[String]>) -> Links {
    let mut out = Links::default();
    for (n, value) in raw.iter().enumerate() {
        let refuse = |out: &mut Links, reason: String| out.refused.push(LinkRefusal { name: name_of(value, n), reason });
        if n >= MAX_LINKS {
            refuse(&mut out, "too many".to_string());
            continue;
        }
        match read_entry(value, n, sections, &mut out.dropped_labels) {
            Err(reason) => refuse(&mut out, reason),
            Ok(link) if out.accepted.iter().any(|l| l.id == link.id) => refuse(&mut out, format!("the id {:?} is used twice", link.id)),
            Ok(link) if out.accepted.iter().filter(|l| l.place == link.place).count() >= MAX_LINKS_PER_PLACE => refuse(&mut out, "too many".to_string()),
            Ok(link) => out.accepted.push(link),
        }
    }
    out
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod tests;
