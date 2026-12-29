//! The calendar event of a template (TPL-081 to TPL-083, TPL-086, #1215): the values `{{event:…}}` is filled from, the keys a made note keeps
//! (`event`, `event-stamp`, `event-data`) and what "Update from event" works out from them. Templates may not use the calendar (ADR-0066), so
//! the window turns the event into [`EventValues`], plain data, and this is a pure function of it; nothing here reads a calendar.

use super::event_details::{self, Kind, More};
use super::expand::{format_date, Stamp};
use crate::markdown;
use crate::properties::{self, Value};

/// The front matter key that holds the uid of the event, and for a repeating event the date of the occurrence (TPL-083).
pub const KEY: &str = "event";
/// The key that holds the stamp of the event's version, `SEQUENCE/LAST-MODIFIED` (TPL-086).
pub const STAMP: &str = "event-stamp";
/// The key that holds the snapshot: the values of the event that the template wrote into the front matter, as one line of JSON (TPL-086).
pub const DATA: &str = "event-data";
/// The key that holds the stamp of the event whose replies were written last (TPL-097); `event-stamp` stays what "Update from event" compares.
pub const REPLY_STAMP: &str = "event-reply-stamp";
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
    /// who is invited, each person once (the own addresses of the person count as one, CAL-047): what "Update from event" compares (TPL-088)
    pub people: Vec<Invitee>,
    /// what `{{event:details}}`, `{{event:join}}` and their like are filled from (TPL-108, TPL-109)
    pub more: More,
}

/// One person invited to the event, as the snapshot keeps them (TPL-088).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Invitee {
    /// what identifies the person across a reload: the lower-case address (`own` for the person's own addresses, all as one), else the name
    pub key: String,
    /// how the note writes the person: a link to the person note, else the plain name
    pub who: String,
    /// the name for a question
    pub name: String,
    /// the reply: `accepted`, `declined`, `tentative` or `none`
    pub reply: String,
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
    Join,
    Categories,
    Status,
    Repeats,
    /// one line per thing the event has (TPL-108)
    Details,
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
            ("join", None) => Some(Field::Join),
            ("categories", None) => Some(Field::Categories),
            ("status", None) => Some(Field::Status),
            ("repeats", None) => Some(Field::Repeats),
            ("details", None) => Some(Field::Details),
            _ => None,
        }
    }

    /// Can the value have several lines?
    pub fn multi_line(&self) -> bool {
        matches!(self, Field::Attendees | Field::Description | Field::Details)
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
            Field::Join => self.more.join.clone(),
            Field::Categories => self.more.categories.join(", "),
            Field::Status => event_details::status_word(&self.more.status),
            Field::Repeats => self.more.repeats.clone(),
            Field::Details => event_details::lines(self).into_iter().map(|(_, l)| l).collect::<Vec<_>>().join("\n"),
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

/// What `event-data` holds: the values written into front matter keys, the people invited and the lines of `{{event:details}}`
/// (TPL-086, TPL-088, TPL-110).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub entries: Vec<Entry>,
    pub people: Vec<Invitee>,
    /// the detail lines as they were written; empty for a note that has none
    pub details: Vec<(Kind, String)>,
}

/// The snapshot as the line of JSON that `event-data` holds: `{"keys": {"key": ["field", "value"], …}, "people": [["key", "who", "name", "reply"], …], "details": [["kind", "line"], …]}`, the last only when there are lines.
pub fn snapshot_text(snapshot: &Snapshot) -> String {
    let keys: serde_json::Map<String, serde_json::Value> = snapshot.entries.iter().map(|e| (e.key.clone(), serde_json::json!([e.field, e.value]))).collect();
    let people: Vec<serde_json::Value> = snapshot.people.iter().map(|p| serde_json::json!([p.key, p.who, p.name, p.reply])).collect();
    let mut data = serde_json::json!({ "keys": keys, "people": people });
    if !snapshot.details.is_empty() {
        data["details"] = snapshot.details.iter().map(|(k, l)| serde_json::json!([k.code(), l])).collect();
    }
    data.to_string()
}

/// The snapshot of a note: what `event-data` holds; empty when the note has none or it is not what [`snapshot_text`] writes.
pub fn read_snapshot(note: &str) -> Snapshot {
    let Some(json) = value_of(note, DATA) else { return Snapshot::default() };
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(&json) else { return Snapshot::default() };
    let entries = map
        .get("keys")
        .and_then(|k| k.as_object())
        .map(|keys| {
            keys.iter()
                .filter_map(|(key, v)| {
                    let pair = v.as_array()?;
                    Some(Entry { key: key.clone(), field: pair.first()?.as_str()?.to_string(), value: pair.get(1)?.as_str()?.to_string() })
                })
                .collect()
        })
        .unwrap_or_default();
    let people = map
        .get("people")
        .and_then(|p| p.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|p| {
                    let p = p.as_array()?;
                    let text = |i: usize| p.get(i).and_then(|v| v.as_str()).map(str::to_string);
                    Some(Invitee { key: text(0)?, who: text(1)?, name: text(2)?, reply: text(3)? })
                })
                .collect()
        })
        .unwrap_or_default();
    let details = map.get("details").and_then(|d| d.as_array()).map(|list| list.iter().filter_map(|d| Some((Kind::from_code(d.get(0)?.as_str()?)?, d.get(1)?.as_str()?.to_string()))).collect()).unwrap_or_default();
    Snapshot { entries, people, details }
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
pub fn with_keys(text: &str, event: &EventValues, snapshot: &[Entry], details: &[(Kind, String)]) -> String {
    let mut out = properties::write(text, KEY, &Value::Text(event.key.clone()));
    if !event.stamp.is_empty() {
        out = properties::write(&out, STAMP, &Value::Text(event.stamp.clone()));
    }
    let snapshot = Snapshot { entries: snapshot.to_vec(), people: event.people.clone(), details: details.to_vec() };
    if !snapshot.entries.is_empty() || !snapshot.people.is_empty() || !snapshot.details.is_empty() {
        out = properties::write(&out, DATA, &Value::Text(snapshot_text(&snapshot)));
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
        .entries
        .into_iter()
        .filter(|e| has(&e.key))
        .filter_map(|e| {
            let new = current.flat(&Field::parse(&e.field)?);
            (new != e.value).then_some(Change { key: e.key, new })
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
    let before = read_snapshot(note);
    let entries: Vec<Entry> = before.entries.into_iter().filter_map(|e| Some(Entry { value: current.flat(&Field::parse(&e.field)?), ..e })).collect();
    let details = if before.details.is_empty() { Vec::new() } else { event_details::carried(&before.details, event_details::lines(current)) };
    let snapshot = Snapshot { entries, people: current.people.clone(), details };
    let mut out = note.to_string();
    if !current.stamp.is_empty() {
        out = properties::write(&out, STAMP, &Value::Text(current.stamp.clone()));
    }
    if !snapshot.entries.is_empty() || !snapshot.people.is_empty() || !snapshot.details.is_empty() {
        out = properties::write(&out, DATA, &Value::Text(snapshot_text(&snapshot)));
    }
    out
}

/// The changes of the detail lines of `note` (TPL-110); none for a note that was given none.
pub fn detail_changes(note: &str, current: &EventValues) -> Vec<event_details::Change> {
    let old = read_snapshot(note).details;
    if old.is_empty() {
        return Vec::new();
    }
    event_details::changes(note, &old, &event_details::lines(current))
}

/// What the event says about the people since the snapshot of the note (TPL-088): who was invited since, who is not any more, and who is still
/// invited with another reply. Compared with the snapshot, never with the text of the note, so what the person wrote does not show up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PeopleChange {
    pub added: Vec<Invitee>,
    pub removed: Vec<Invitee>,
    /// (the person as the snapshot has them, the person as the event says now)
    pub replied: Vec<(Invitee, Invitee)>,
}

/// The change of the people between the snapshot of `note` and the event `current` (TPL-088). A note with no list of people in its snapshot has no change.
pub fn people_changes(note: &str, current: &EventValues) -> PeopleChange {
    let before = read_snapshot(note).people;
    if before.is_empty() && !markdown::front_matter_values(note).iter().any(|(k, _)| k.eq_ignore_ascii_case(DATA)) {
        return PeopleChange::default();
    }
    let mut change = PeopleChange::default();
    for now in &current.people {
        match before.iter().find(|b| b.key == now.key) {
            None => change.added.push(now.clone()),
            Some(old) if old.reply != now.reply => change.replied.push((old.clone(), now.clone())),
            Some(_) => {}
        }
    }
    change.removed = before.into_iter().filter(|b| !current.people.iter().any(|n| n.key == b.key)).collect();
    change
}

/// What orders two stamps `SEQUENCE/LAST-MODIFIED` (TPL-097): the time first, then the number; none without a time of the form `YYYYMMDDTHHMMSSZ`
/// or with a number that does not read.
fn order_of(stamp: &str) -> Option<(&str, u64)> {
    let (seq, modified) = stamp.split_once('/')?;
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let well_formed = modified.len() == 16 && modified.get(..8).is_some_and(digits) && modified.get(8..9) == Some("T") && modified.get(9..15).is_some_and(digits) && modified.ends_with('Z');
    if !well_formed {
        return None;
    }
    Some((modified, if seq.is_empty() { 0 } else { seq.parse().ok()? }))
}

/// Is the stamp `event` later than the stamps the note was made or last answered with (the later of `event-stamp` and `event-reply-stamp`, TPL-097)?
/// Never when either side has no stamp that reads: a device with an old calendar never turns a reply back.
pub fn reply_stamp_is_later(note: &str, event: &str) -> bool {
    let (made, answered) = (value_of(note, STAMP), value_of(note, REPLY_STAMP));
    let known = [&made, &answered].into_iter().filter_map(|s| order_of(s.as_deref()?)).max();
    match (order_of(event), known) {
        (Some(new), Some(old)) => new > old,
        _ => false,
    }
}

/// `note` with the replies of `moved` (the person's key, the new reply code) in the snapshot and `stamp` as the reply stamp (TPL-097). Only those
/// replies change in `event-data`: `event-stamp`, the keys and who is invited stay, also what a newer Shale may have added to the JSON.
pub fn with_replies(note: &str, moved: &[(String, String)], stamp: &str) -> String {
    let Some(mut data) = value_of(note, DATA).and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok()) else { return note.to_string() };
    for person in data.get_mut("people").and_then(|p| p.as_array_mut()).into_iter().flatten() {
        let Some(fields) = person.as_array_mut() else { continue };
        let reply = fields.first().and_then(|k| k.as_str()).and_then(|k| moved.iter().find(|(key, _)| key == k)).map(|(_, r)| r.clone());
        if let (Some(reply), Some(slot)) = (reply, fields.get_mut(3)) {
            *slot = serde_json::Value::String(reply);
        }
    }
    let out = properties::write(note, DATA, &Value::Text(data.to_string()));
    properties::write(&out, REPLY_STAMP, &Value::Text(stamp.to_string()))
}
