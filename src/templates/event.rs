//! The calendar event of a template (TPL-081 to TPL-083, TPL-086, #1215): the values `{{event:…}}` is filled from, the keys a made note keeps
//! (`event`, `event-stamp`, `event-data`) and what "Update from event" works out from them. Templates may not use the calendar (ADR-0066), so
//! the window turns the event into [`EventValues`], plain data, and this is a pure function of it; nothing here reads a calendar.

use super::expand::{format_date, Stamp};
use crate::markdown;
use crate::properties::{self, Value};

/// The front matter key that holds the uid of the event, and for a repeating event the date of the occurrence (TPL-083).
pub const KEY: &str = "event";
/// The key that holds the stamp of the event's version, `SEQUENCE/LAST-MODIFIED` (TPL-086).
pub const STAMP: &str = "event-stamp";
/// The key that holds the snapshot: the values of the event that the template wrote into the front matter, as one line of JSON (TPL-086).
pub const DATA: &str = "event-data";
/// The label of the one question a template asks for its event (TPL-081); the step shows it as the palette's own message.
pub const LABEL: &str = "event";

/// What `{{event:…}}` is filled from: the chosen occurrence, as text, made by the window from the calendar (TPL-081).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventValues {
    /// the uid, and for a repeating event `#` and the date of the occurrence (TPL-083)
    pub key: String,
    /// `SEQUENCE/LAST-MODIFIED` as the event says them, empty when it has neither (TPL-086)
    pub stamp: String,
    pub title: String,
    pub start: Option<Stamp>,
    pub end: Option<Stamp>,
    pub all_day: bool,
    pub location: String,
    /// the organizer as a line: a link to the person note, else the name (TPL-082)
    pub organizer: String,
    /// one line per attendee: the link or the name, and the reply in parentheses (TPL-082)
    pub attendees: Vec<String>,
    pub description: String,
    pub url: String,
    pub calendar: String,
}

/// A name after `event:` (TPL-081).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Field {
    Title,
    /// with an optional `:FORMAT` of the letters of `{{date:…}}`
    Start(Option<String>),
    End(Option<String>),
    Date,
    Time,
    Location,
    Organizer,
    Attendees,
    Description,
    Url,
    Calendar,
}

impl Field {
    /// The field of what follows `event:` in a placeholder; none for any other name (it stays as written, TPL-081).
    pub fn parse(rest: &str) -> Option<Field> {
        let (name, format) = match rest.split_once(':') {
            Some((n, f)) => (n, Some(f.to_string())),
            None => (rest, None),
        };
        match (name, format) {
            ("start", f) => Some(Field::Start(f.filter(|f| !f.is_empty()))),
            ("end", f) => Some(Field::End(f.filter(|f| !f.is_empty()))),
            ("title", None) => Some(Field::Title),
            ("date", None) => Some(Field::Date),
            ("time", None) => Some(Field::Time),
            ("location", None) => Some(Field::Location),
            ("organizer", None) => Some(Field::Organizer),
            ("attendees", None) => Some(Field::Attendees),
            ("description", None) => Some(Field::Description),
            ("url", None) => Some(Field::Url),
            ("calendar", None) => Some(Field::Calendar),
            _ => None,
        }
    }

    /// Can the value have several lines?
    pub fn multi_line(&self) -> bool {
        matches!(self, Field::Attendees | Field::Description)
    }
}

impl EventValues {
    fn stamped(&self, at: Option<Stamp>, format: Option<&str>) -> String {
        let Some(at) = at else { return String::new() };
        format_date(format.unwrap_or(if self.all_day { "YYYY-MM-DD" } else { "YYYY-MM-DD HH:mm" }), &at)
    }

    /// The value of `field`, as text; the lines of the attendees are separated by a line break (TPL-081).
    pub fn value(&self, field: &Field) -> String {
        match field {
            Field::Title => self.title.clone(),
            Field::Start(f) => self.stamped(self.start, f.as_deref()),
            Field::End(f) => self.stamped(self.end, f.as_deref()),
            Field::Date => self.stamped(self.start, Some("YYYY-MM-DD")),
            Field::Time if self.all_day => String::new(),
            Field::Time => self.stamped(self.start, Some("HH:mm")),
            Field::Location => self.location.clone(),
            Field::Organizer => self.organizer.clone(),
            Field::Attendees => self.attendees.join("\n"),
            Field::Description => self.description.clone(),
            Field::Url => self.url.clone(),
            Field::Calendar => self.calendar.clone(),
        }
    }

    /// The value on one line, as the snapshot keeps it and as a front matter value is written.
    pub fn flat(&self, field: &Field) -> String {
        self.value(field).lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(", ")
    }
}

/// What the template wrote into one front matter key from the event (TPL-086): the key, the `event:` part of the placeholder and the value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: String,
    /// what follows `event:` in the placeholder, for example `location` or `start:HH:mm`
    pub field: String,
    pub value: String,
}

/// The snapshot as the line of JSON that `event-data` holds: `{"key": ["field", "value"], …}`.
pub fn snapshot_text(entries: &[Entry]) -> String {
    let map: serde_json::Map<String, serde_json::Value> = entries.iter().map(|e| (e.key.clone(), serde_json::json!([e.field, e.value]))).collect();
    serde_json::Value::Object(map).to_string()
}

/// The snapshot of a note: what `event-data` holds; empty when the note has none or it is not what [`snapshot_text`] writes.
pub fn read_snapshot(note: &str) -> Vec<Entry> {
    let Some(json) = value_of(note, DATA) else { return vec![] };
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(&json) else { return vec![] };
    map.into_iter()
        .filter_map(|(key, v)| {
            let pair = v.as_array()?;
            Some(Entry { key, field: pair.first()?.as_str()?.to_string(), value: pair.get(1)?.as_str()?.to_string() })
        })
        .collect()
}

/// The first value of the front matter key `key` of `note` (case ignored).
pub fn value_of(note: &str, key: &str) -> Option<String> {
    markdown::front_matter_values(note).into_iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).and_then(|(_, v)| v.into_iter().next()).filter(|v| !v.trim().is_empty())
}

/// The `event:` of a note, none when it has none.
pub fn key_of(note: &str) -> Option<String> {
    value_of(note, KEY)
}

/// `text` (a made note's or template's text) with the keys that tie it to the event: `event` and `event-stamp` when there is a stamp, and the
/// snapshot when the template wrote values of the event into its front matter (TPL-083, TPL-086).
pub fn with_keys(text: &str, event: &EventValues, snapshot: &[Entry]) -> String {
    let mut out = properties::write(text, KEY, &Value::Text(event.key.clone()));
    if !event.stamp.is_empty() {
        out = properties::write(&out, STAMP, &Value::Text(event.stamp.clone()));
    }
    if !snapshot.is_empty() {
        out = properties::write(&out, DATA, &Value::Text(snapshot_text(snapshot)));
    }
    out
}

/// One key of the note whose value the event says differently now (TPL-086): the key and the value of the event now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub key: String,
    pub new: String,
}

/// The values of the snapshot of `note` that the event `current` says differently now, for the keys the note still has (TPL-086): a key the person
/// removed is not brought back, and a value that is the same in the event is no change, however the note's own value reads.
pub fn changes(note: &str, current: &EventValues) -> Vec<Change> {
    let has = |k: &str| markdown::front_matter_values(note).iter().any(|(n, _)| n.eq_ignore_ascii_case(k));
    read_snapshot(note)
        .into_iter()
        .filter(|e| has(&e.key))
        .filter_map(|e| {
            let new = current.flat(&Field::parse(&e.field)?);
            (new != e.value).then(|| Change { key: e.key, new })
        })
        .collect()
}

/// The front matter, `---` lines and all, that holds the new values of `changes`: what the merge of #1211 compares the note with (TPL-086).
pub fn front_of(changes: &[Change]) -> String {
    let mut out = String::from("---\n");
    for c in changes {
        out.push_str(&format!("{}: {}\n", c.key, super::escape::yaml_value(&c.new)));
    }
    out.push_str("---\n");
    out
}

/// `note` with the stamp and the snapshot of the event as `current` says them now: what is done after the questions, whatever was answered (TPL-086).
pub fn refreshed(note: &str, current: &EventValues) -> String {
    let snapshot: Vec<Entry> = read_snapshot(note).into_iter().filter_map(|e| Some(Entry { value: current.flat(&Field::parse(&e.field)?), ..e })).collect();
    let mut out = note.to_string();
    if !current.stamp.is_empty() {
        out = properties::write(&out, STAMP, &Value::Text(current.stamp.clone()));
    }
    if !snapshot.is_empty() {
        out = properties::write(&out, DATA, &Value::Text(snapshot_text(&snapshot)));
    }
    out
}
