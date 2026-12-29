//! The one list of the `type:` values Shale knows (EDIT-460): which type of the graph a value is, whether it holds private data
//! (SITE-056) and whether a person may change a note to it, with the keys that type adds and the folder it lives in. The graph, the
//! publishing rules, the data usage page, the boards and the person notes read it; nothing else keeps a list of its own.

use super::{BOARD, CHAT, CLIPPING, EVENT, MAIL, NOTE, PERSON};
use crate::i18n::tr;
use crate::markdown;
use crate::properties::{self, Value};
use crate::property_doc::{Holds, Property};

pub const NOTE_VALUE: &str = "note";
pub const PERSON_VALUE: &str = "person";
pub const BOARD_VALUE: &str = "board";

/// The keys of a person note that the contact card shows (PPL-024), each with the other names under which a note may hold the
/// same thing already; a key the note has under any of them is not added.
pub const PERSON_KEYS: &[(&str, &[&str])] = &[("email", &["e-mail", "mail", "emails"]), ("phone", &["tel", "telephone", "mobile"]), ("organization", &["org", "company"]), ("role", &[])];

/// The folder notes of a type live in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folder {
    Any,
    /// an own address book (PPL-001); which one the person says
    AddressBook,
}

/// What a person can change a note to.
#[derive(Debug)]
pub struct Change {
    /// the key of its name in the language of the window
    pub label: fn() -> String,
    /// the keys it adds, empty, when the note has none of them or of their other names
    pub adds: &'static [(&'static str, &'static [&'static str])],
    pub folder: Folder,
}

/// One `type:` value.
#[derive(Debug)]
pub struct Known {
    pub value: &'static str,
    /// the type of the graph it counts as; none: a type of its own, named like the value (LINK-067)
    pub graph: Option<&'static str>,
    /// holds private data: "all notes" leaves it out (SITE-056)
    pub private: bool,
    /// a person may change a note to it; none: it is written by an import or a feature of its own
    pub change: Option<Change>,
}

const fn imported(value: &'static str, graph: Option<&'static str>, private: bool) -> Known {
    Known { value, graph, private, change: None }
}

const fn offered(value: &'static str, graph: Option<&'static str>, private: bool, change: Change) -> Known {
    Known { value, graph, private, change: Some(change) }
}

/// The list; the offered ones in the order of the menu.
pub const KNOWN: &[Known] = &[
    offered(NOTE_VALUE, Some(NOTE), false, Change { label: || tr("change-type-note"), adds: &[], folder: Folder::Any }),
    offered(PERSON_VALUE, Some(PERSON), true, Change { label: || tr("change-type-person"), adds: PERSON_KEYS, folder: Folder::AddressBook }),
    offered("meeting", None, false, Change { label: || tr("change-type-meeting"), adds: &[("date", &[]), ("location", &[])], folder: Folder::Any }),
    offered("journal", None, false, Change { label: || tr("change-type-journal"), adds: &[("date", &[])], folder: Folder::Any }),
    offered(BOARD_VALUE, Some(BOARD), false, Change { label: || tr("change-type-board"), adds: &[], folder: Folder::Any }),
    imported("contact", Some(PERSON), false),
    imported("email", Some(MAIL), true),
    imported("event", Some(EVENT), true),
    imported("web-clip", Some(CLIPPING), false),
    imported("social-post", Some(CLIPPING), true),
    imported("post", None, true),
    imported("chat-archive", Some(CHAT), true),
    imported("chat-messages", Some(CHAT), true),
    imported("chat-thread", Some(CHAT), true),
    imported("zammad-ticket", None, true),
];

pub fn get(value: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|k| k.value == value)
}

/// Whether notes of the type `value` (as [`super::type_value`] gives it) hold private data.
pub fn is_private(value: &str) -> bool {
    get(value).is_some_and(|k| k.private)
}

/// The types a person can change a note to, in the order of the menu.
pub fn offered_types() -> impl Iterator<Item = (&'static str, &'static Change)> {
    KNOWN.iter().filter_map(|k| k.change.as_ref().map(|c| (k.value, c)))
}

/// The type a note with `text` is to the menu: its `type:` (a contact is a person), a note without one is a note.
pub fn current(text: &str) -> String {
    match super::type_value(text).as_deref() {
        None => NOTE_VALUE.to_string(),
        Some("contact") => PERSON_VALUE.to_string(),
        Some(v) => v.to_string(),
    }
}

/// Why the type of a note cannot be changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// the front matter is not closed, is no list of properties or has `type:` twice or as a list: it is left alone
    Damaged,
    /// the note was written by an import or an add-on, its type says where it came from
    Imported,
}

/// The properties of `text` as YAML: none without front matter; an error when it is damaged.
fn properties_of(text: &str) -> Result<Vec<(String, serde_yaml::Value)>, Refused> {
    if text.split('\n').next().map(str::trim) != Some("---") {
        return Ok(Vec::new());
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let n = markdown::front_matter_lines(text);
    if n < 2 {
        return Err(Refused::Damaged);
    }
    let block = lines[1..n - 1].iter().map(|l| l.trim_end_matches('\r')).collect::<Vec<_>>().join("\n");
    // `{…}`: a key cannot be added to it line by line
    if block.trim_start().starts_with('{') {
        return Err(Refused::Damaged);
    }
    match serde_yaml::from_str::<serde_yaml::Value>(&block) {
        Ok(serde_yaml::Value::Null) => Ok(Vec::new()),
        Ok(serde_yaml::Value::Mapping(m)) => Ok(m.into_iter().map(|(k, v)| (k.as_str().map_or_else(|| format!("{k:?}"), str::to_string), v.clone())).collect()),
        _ => Err(Refused::Damaged),
    }
}

/// Whether the type of the note `text` may be changed (EDIT-462).
pub fn may_change(text: &str) -> Result<(), Refused> {
    let props = properties_of(crate::vault::without_mark(text))?;
    let types: Vec<_> = props.iter().filter(|(k, _)| k.eq_ignore_ascii_case("type")).collect();
    let plain = |v: &serde_yaml::Value| matches!(v, serde_yaml::Value::Null | serde_yaml::Value::String(_));
    if types.len() > 1 || types.iter().any(|(_, v)| !plain(v)) || !properties::editable(crate::vault::without_mark(text), "type") {
        return Err(Refused::Damaged);
    }
    if get(&current(text)).is_some_and(|k| k.change.is_none()) {
        return Err(Refused::Imported);
    }
    Ok(())
}

/// `text` as a note of the type `value` (EDIT-461): `type:` is set, the keys the type adds that the note does not have are
/// added empty, and every other line stays as it is. A note that is of that type already only gets the keys it lacks.
pub fn retype(text: &str, value: &str) -> Result<String, Refused> {
    may_change(text)?;
    let Some(change) = get(value).and_then(|k| k.change.as_ref()) else { return Err(Refused::Imported) };
    let body = crate::vault::without_mark(text);
    let mark = &text[..text.len() - body.len()];
    let before = properties_of(body)?;
    // no `type:` is a note already: none is written for it
    let has_type = before.iter().any(|(k, _)| k.eq_ignore_ascii_case("type"));
    let same = current(body) == value;
    let mut out = if same && (has_type || value == NOTE_VALUE) { body.to_string() } else { properties::write(body, "type", &Value::Text(value.to_string())) };
    out = add_keys(&out, change.adds);
    // what was there is there still: a front matter written in a shape that the lines added do not fit is left alone
    let after = properties_of(&out)?;
    if before.iter().any(|(k, v)| !k.eq_ignore_ascii_case("type") && !after.iter().any(|(k2, v2)| k2 == k && v2 == v)) {
        return Err(Refused::Damaged);
    }
    Ok(format!("{mark}{out}"))
}

/// `text` with the keys of `adds` it has under none of their names, empty.
pub fn add_keys(text: &str, adds: &[(&str, &[&str])]) -> String {
    let have: Vec<String> = markdown::front_matter_values(text).into_iter().map(|(k, _)| k.trim().to_lowercase()).collect();
    let mut out = text.to_string();
    for (key, others) in adds {
        if !have.iter().any(|h| h == key || others.contains(&h.as_str())) {
            out = properties::write(&out, key, &Value::Raw(String::new()));
        }
    }
    out
}

/// The properties of a note read here (EDIT-485).
pub const PROPERTIES: &[Property] = &[
    Property::new("type", || tr("property-type")).words(&[
        ("note", Some(|| tr("change-type-note"))),
        ("person", Some(|| tr("change-type-person"))),
        ("group", Some(|| tr("property-type-group"))),
        ("meeting", Some(|| tr("change-type-meeting"))),
        ("journal", Some(|| tr("change-type-journal"))),
        ("board", Some(|| tr("change-type-board"))),
        ("event", Some(|| tr("property-type-event"))),
    ]),
    Property::new("email", || tr("property-email")).fits(&["person"]).private(),
    Property::new("phone", || tr("property-phone")).fits(&["person"]).private(),
    Property::new("organization", || tr("property-organization")).fits(&["person"]),
    Property::new("role", || tr("property-role")).fits(&["person"]),
    Property::new("birthday", || tr("property-birthday")).holds(Holds::Date).fits(&["person"]).private(),
];

#[cfg(test)]
mod tests;
