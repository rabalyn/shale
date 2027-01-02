//! Texts of add-ons (feature `texts`, #1230, ADR-0092, EXT-577 to EXT-582): a text for the person is a key of the add-on with values, a common word of the core, content from
//! outside or plain text. The core makes the sentence. Also the manifest's keys and `languages`.
//!
//! A text comes from an untrusted helper: [`check_text_of`] holds the limits of EXT-579, and no error quotes content.

use super::forge::check_forge_time;
use crate::validate::{check_len, fail, ValidationError};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The longest key and name of a value, in bytes (EXT-579).
pub const MAX_TEXT_NAME: usize = 64;
/// The most values of one text (EXT-579).
pub const MAX_TEXT_VALUES: usize = 8;
/// The most characters of content in a value (EXT-579).
pub const MAX_CONTENT_VALUE: usize = 500;
/// The most languages a manifest names.
pub const MAX_LANGUAGES: usize = 64;
/// The longest language tag, in bytes.
const MAX_TAG: usize = 35;

/// The members of a manifest that hold a text for the person, so that `{ key = "…" }` may stand there (EXT-581). `title` and `description` are those of a JSON schema.
pub const MANIFEST_TEXT_MEMBERS: [&str; 8] = ["name", "label", "help", "title", "description", "menu_label", "push_label", "group"];

open_enum!(
    /// The fixed set of units of an amount (LANG-024).
    Unit {
        Mg = "mg",
        G = "g",
        Kg = "kg",
        Ml = "ml",
        L = "l",
        Piece = "piece",
    }
);

/// A text for the person (EXT-577). On the wire: `"plain"`, `{"key": …, "values": {…}}`, `{"common": "save", "en": "Save"}` or `{"content": …}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Text {
    /// Shown as it is.
    Plain(String),
    /// A key of the add-on's own language files with its values.
    Key { key: String, values: BTreeMap<String, TextValue> },
    /// A common word of the core; `en` is what a host that does not know the word shows (EXT-582).
    Common { common: String, en: String },
    /// Text that came from outside; never translated.
    Content(String),
}

impl From<&str> for Text {
    fn from(text: &str) -> Text {
        Text::Plain(text.to_string())
    }
}

impl From<String> for Text {
    fn from(text: String) -> Text {
        Text::Plain(text)
    }
}

/// A value of a key, with its sort (EXT-580, LANG-023). On the wire an object with one member, whose name is the sort: `{"count": 7}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextValue {
    Count(u64),
    /// A decimal number with a point.
    Number(String),
    /// A decimal number with a point and a unit, or none.
    Amount {
        number: String,
        unit: Option<Unit>,
    },
    /// A decimal number and a currency of three letters.
    Money {
        number: String,
        currency: String,
    },
    /// `YYYY-MM-DD`.
    Day(String),
    /// An RFC 3339 moment.
    Time(String),
    Minutes(u32),
    Bytes(u64),
    Content(String),
    /// A word of the add-on that picks a branch of the message and is never shown.
    Choice(String),
    /// A sort this version does not know; only its name is kept.
    Unknown(String),
}

#[derive(Serialize, Deserialize)]
struct AmountWire {
    number: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unit: Option<Unit>,
}

#[derive(Serialize, Deserialize)]
struct MoneyWire {
    number: String,
    currency: String,
}

fn bad<E: serde::de::Error>(why: &str) -> E {
    E::custom(why)
}

impl Serialize for TextValue {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(1))?;
        match self {
            TextValue::Count(v) => map.serialize_entry("count", v)?,
            TextValue::Number(v) => map.serialize_entry("number", v)?,
            TextValue::Amount { number, unit } => map.serialize_entry("amount", &AmountWire { number: number.clone(), unit: unit.clone() })?,
            TextValue::Money { number, currency } => map.serialize_entry("money", &MoneyWire { number: number.clone(), currency: currency.clone() })?,
            TextValue::Day(v) => map.serialize_entry("day", v)?,
            TextValue::Time(v) => map.serialize_entry("time", v)?,
            TextValue::Minutes(v) => map.serialize_entry("minutes", v)?,
            TextValue::Bytes(v) => map.serialize_entry("bytes", v)?,
            TextValue::Content(v) => map.serialize_entry("content", v)?,
            TextValue::Choice(v) => map.serialize_entry("choice", v)?,
            TextValue::Unknown(sort) => map.serialize_entry(sort.as_str(), &())?,
        }
        map.end()
    }
}

/// The value of a sort; `Unknown` keeps the name only.
fn value_of(sort: String, raw: Value) -> Result<TextValue, serde_json::Error> {
    Ok(match sort.as_str() {
        "count" => TextValue::Count(serde_json::from_value(raw)?),
        "number" => TextValue::Number(serde_json::from_value(raw)?),
        "amount" => {
            let a: AmountWire = serde_json::from_value(raw)?;
            TextValue::Amount { number: a.number, unit: a.unit }
        }
        "money" => {
            let m: MoneyWire = serde_json::from_value(raw)?;
            TextValue::Money { number: m.number, currency: m.currency }
        }
        "day" => TextValue::Day(serde_json::from_value(raw)?),
        "time" => TextValue::Time(serde_json::from_value(raw)?),
        "minutes" => TextValue::Minutes(serde_json::from_value(raw)?),
        "bytes" => TextValue::Bytes(serde_json::from_value(raw)?),
        "content" => TextValue::Content(serde_json::from_value(raw)?),
        "choice" => TextValue::Choice(serde_json::from_value(raw)?),
        _ => TextValue::Unknown(sort),
    })
}

impl<'de> Deserialize<'de> for TextValue {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Value::Object(map) = Value::deserialize(d)? else {
            return Err(bad("a value of a text is an object that names its sort"));
        };
        let mut members = map.into_iter();
        let (Some((sort, raw)), None) = (members.next(), members.next()) else {
            return Err(bad("a value of a text has exactly one sort"));
        };
        // the error of serde would quote content, so it is replaced
        value_of(sort, raw).map_err(|_| bad("a value of a text does not have the form of its sort"))
    }
}

impl Serialize for Text {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Text::Plain(text) => s.serialize_str(text),
            Text::Key { key, values } => {
                let mut map = s.serialize_map(None)?;
                map.serialize_entry("key", key)?;
                if !values.is_empty() {
                    map.serialize_entry("values", values)?;
                }
                map.end()
            }
            Text::Common { common, en } => {
                let mut map = s.serialize_map(Some(2))?;
                map.serialize_entry("common", common)?;
                map.serialize_entry("en", en)?;
                map.end()
            }
            Text::Content(content) => {
                let mut map = s.serialize_map(Some(1))?;
                map.serialize_entry("content", content)?;
                map.end()
            }
        }
    }
}

#[derive(Deserialize)]
struct TextObject {
    key: Option<String>,
    values: Option<BTreeMap<String, TextValue>>,
    common: Option<String>,
    en: Option<String>,
    content: Option<String>,
}

/// The text an object stands for: exactly one of `key`, `common` and `content`.
fn object_text(o: TextObject) -> Option<Text> {
    match (o.key, o.common, o.content) {
        (Some(key), None, None) => Some(Text::Key { key, values: o.values.unwrap_or_default() }),
        (None, Some(common), None) => Some(Text::Common { common, en: o.en? }),
        (None, None, Some(content)) => Some(Text::Content(content)),
        _ => None,
    }
}

impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let why = "a text is a string, or an object with one of key, common and content";
        match Value::deserialize(d)? {
            Value::String(s) => Ok(Text::Plain(s)),
            object @ Value::Object(_) => serde_json::from_value(object).ok().and_then(object_text).ok_or_else(|| bad(why)),
            _ => Err(bad(why)),
        }
    }
}

/// A common word of the core (EXT-582).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommonWord {
    pub id: &'static str,
    pub en: &'static str,
    pub de: &'static str,
}

const fn word(id: &'static str, en: &'static str, de: &'static str) -> CommonWord {
    CommonWord { id, en, de }
}

/// The common words of this major version (ADR-0092). New ones come with a minor version, none is renamed or removed.
pub const COMMON_WORDS: &[CommonWord] = &[
    word("add", "Add", "Hinzufügen"),
    word("all", "All", "Alle"),
    word("back", "Back", "Zurück"),
    word("cancel", "Cancel", "Abbrechen"),
    word("clear", "Clear", "Leeren"),
    word("close", "Close", "Schließen"),
    word("copy", "Copy", "Kopieren"),
    word("delete", "Delete", "Löschen"),
    word("details", "Details", "Details"),
    word("done", "Done", "Erledigt"),
    word("edit", "Edit", "Bearbeiten"),
    word("error", "Error", "Fehler"),
    word("loading", "Loading", "Wird geladen"),
    word("more", "More", "Mehr"),
    word("name", "Name", "Name"),
    word("new", "New", "Neu"),
    word("next", "Next", "Weiter"),
    word("no", "No", "Nein"),
    word("none", "None", "Keine"),
    word("open", "Open", "Öffnen"),
    word("open-in-the-browser", "Open in the browser", "Im Browser öffnen"),
    word("refresh", "Refresh", "Aktualisieren"),
    word("remove", "Remove", "Entfernen"),
    word("save", "Save", "Speichern"),
    word("search", "Search", "Suchen"),
    word("settings", "Settings", "Einstellungen"),
    word("today", "Today", "Heute"),
    word("try-again", "Try again", "Erneut versuchen"),
    word("undo", "Undo", "Rückgängig"),
    word("unknown", "Unknown", "Unbekannt"),
    word("yes", "Yes", "Ja"),
];

/// The common word of an id; none for one of a newer version.
pub fn common_word(id: &str) -> Option<&'static CommonWord> {
    COMMON_WORDS.iter().find(|w| w.id == id)
}

/// A key or the name of a value (EXT-579): 1 to [`MAX_TEXT_NAME`] of a-z, 0-9 and `-`, beginning with a letter.
fn is_name(name: &str) -> bool {
    name.len() <= MAX_TEXT_NAME && name.starts_with(|c: char| c.is_ascii_lowercase()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn check_name(field: &str, name: &str) -> Result<(), ValidationError> {
    if is_name(name) {
        Ok(())
    } else {
        Err(fail(field, format!("is not 1 to {MAX_TEXT_NAME} of a-z, 0-9 and - beginning with a letter")))
    }
}

pub(super) fn check_length(field: &str, text: &str, max: usize) -> Result<(), ValidationError> {
    if text.chars().count() > max {
        return Err(fail(field, format!("is longer than {max} characters")));
    }
    Ok(())
}

/// A decimal number as text with a point: `12`, `-0.5`.
pub(super) fn check_decimal(field: &str, number: &str) -> Result<(), ValidationError> {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let plain = number.strip_prefix('-').unwrap_or(number);
    let (whole, part) = match plain.split_once('.') {
        Some((whole, part)) => (whole, Some(part)),
        None => (plain, None),
    };
    if number.len() > MAX_TEXT_NAME || !digits(whole) || !part.is_none_or(digits) {
        return Err(fail(field, "is not a decimal number with a point"));
    }
    Ok(())
}

pub(super) fn check_unit(field: &str, unit: Option<&Unit>) -> Result<(), ValidationError> {
    unit.map_or(Ok(()), |u| check_len(field, u.as_str().len(), MAX_TEXT_NAME))
}

fn check_day(field: &str, day: &str) -> Result<(), ValidationError> {
    let shape = day.len() == 10 && day.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() });
    if shape {
        Ok(())
    } else {
        Err(fail(field, "is not a day as YYYY-MM-DD"))
    }
}

fn check_value(field: &str, value: &TextValue) -> Result<(), ValidationError> {
    match value {
        TextValue::Count(_) | TextValue::Minutes(_) | TextValue::Bytes(_) => Ok(()),
        TextValue::Number(n) => check_decimal(field, n),
        TextValue::Amount { number, unit } => {
            check_decimal(field, number)?;
            check_unit(field, unit.as_ref())
        }
        TextValue::Money { number, currency } => {
            check_decimal(field, number)?;
            if currency.len() == 3 && currency.bytes().all(|b| b.is_ascii_uppercase()) {
                Ok(())
            } else {
                Err(fail(field, "has a currency that is not three capital letters"))
            }
        }
        TextValue::Day(day) => check_day(field, day),
        TextValue::Time(time) if time.is_empty() => Err(fail(field, "is an empty time")),
        TextValue::Time(time) => check_forge_time(field, time),
        TextValue::Content(content) => check_length(field, content, MAX_CONTENT_VALUE),
        TextValue::Choice(word) => check_length(field, word, MAX_TEXT_NAME),
        TextValue::Unknown(sort) => check_len(field, sort.len(), MAX_TEXT_NAME),
    }
}

/// The limits of EXT-579 for one text of a field that holds at most `max_chars` characters of plain text or content.
pub fn check_text_of(field: &str, text: &Text, max_chars: usize) -> Result<(), ValidationError> {
    match text {
        Text::Plain(s) | Text::Content(s) => check_length(field, s, max_chars),
        Text::Common { common, en } => {
            check_name(&format!("{field}.common"), common)?;
            check_length(&format!("{field}.en"), en, max_chars)
        }
        Text::Key { key, values } => {
            check_name(&format!("{field}.key"), key)?;
            let at = format!("{field}.values");
            check_len(&at, values.len(), MAX_TEXT_VALUES)?;
            values.iter().try_for_each(|(name, value)| {
                check_name(&at, name)?;
                check_value(&at, value)
            })
        }
    }
}

/// A language tag: a language of two or three letters and parts of letters and digits (`de`, `pt-BR`). It becomes a file name.
fn is_tag(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let language = parts.next().unwrap_or_default();
    tag.len() <= MAX_TAG && (2..=3).contains(&language.len()) && language.bytes().all(|b| b.is_ascii_alphabetic()) && parts.all(|p| (2..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// The `languages` of a manifest (EXT-581): plain tags, none twice, and `en` among them when there are any.
pub(super) fn check_languages(languages: &[String]) -> Result<(), ValidationError> {
    let field = "manifest.languages";
    check_len(field, languages.len(), MAX_LANGUAGES)?;
    for (i, tag) in languages.iter().enumerate() {
        if !is_tag(tag) {
            return Err(fail(field, "has an entry that is not a language tag"));
        }
        if languages[..i].iter().any(|o| o.eq_ignore_ascii_case(tag)) {
            return Err(fail(field, "names a language twice"));
        }
    }
    if !languages.is_empty() && !languages.iter().any(|t| t == "en") {
        return Err(fail(field, "does not name en"));
    }
    Ok(())
}

/// The key of a `{ "key": "…" }` object with nothing else in it.
fn key_of(value: &Value) -> Option<&str> {
    let object = value.as_object().filter(|o| o.len() == 1)?;
    object.get("key")?.as_str()
}

fn collect_keys(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(object) => {
            for (name, child) in object {
                match key_of(child).filter(|_| MANIFEST_TEXT_MEMBERS.contains(&name.as_str())) {
                    Some(key) => {
                        out.insert(key.to_string());
                    }
                    None => collect_keys(child, out),
                }
            }
        }
        Value::Array(entries) => entries.iter().for_each(|e| collect_keys(e, out)),
        _ => {}
    }
}

/// Every key a manifest names in a place of a text (EXT-581), each once, sorted.
pub fn manifest_keys(manifest: &Value) -> Vec<String> {
    let mut out = BTreeSet::new();
    collect_keys(manifest, &mut out);
    out.into_iter().collect()
}

fn put_texts(value: &mut Value, lookup: &dyn Fn(&str) -> Option<String>, missing: &mut BTreeSet<String>) {
    match value {
        Value::Object(object) => {
            for (name, child) in object.iter_mut() {
                let key = key_of(child).filter(|_| MANIFEST_TEXT_MEMBERS.contains(&name.as_str())).map(str::to_string);
                match key {
                    Some(key) => match lookup(&key) {
                        Some(text) => *child = Value::String(text),
                        None => {
                            missing.insert(key);
                        }
                    },
                    None => put_texts(child, lookup, missing),
                }
            }
        }
        Value::Array(entries) => entries.iter_mut().for_each(|e| put_texts(e, lookup, missing)),
        _ => {}
    }
}

/// The manifest with each key replaced by its text, to read it as a [`Manifest`](super::Manifest); or the keys that `lookup` does not have.
pub fn with_manifest_texts(mut manifest: Value, lookup: &dyn Fn(&str) -> Option<String>) -> Result<Value, Vec<String>> {
    let mut missing = BTreeSet::new();
    put_texts(&mut manifest, lookup, &mut missing);
    if missing.is_empty() {
        Ok(manifest)
    } else {
        Err(missing.into_iter().collect())
    }
}

#[cfg(test)]
#[path = "texts_tests.rs"]
mod tests;
