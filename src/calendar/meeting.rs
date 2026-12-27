//! Events as the meeting notes use them (CAL-043 to CAL-047, #1215): the occurrences of a range with their people and reply status,
//! which of them the person declined, how old the loaded data is, and the key that links a note to an event. Everything here reads
//! the events the store has loaded; nothing makes a request or changes an event.

use super::ics::{self, Event};
use super::store::{account_key, CalendarSource, CalendarStore, Occ};
use crate::time as t;

/// What a person answered to the invitation (`PARTSTAT` of RFC 5545, CAL-044).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    Accepted,
    Declined,
    Tentative,
    /// no `PARTSTAT`, `NEEDS-ACTION` or a value that is none of the three
    NoAnswer,
}

impl Reply {
    pub fn from_partstat(v: &str) -> Reply {
        match v.trim().to_ascii_uppercase().as_str() {
            "ACCEPTED" => Reply::Accepted,
            "DECLINED" => Reply::Declined,
            "TENTATIVE" => Reply::Tentative,
            _ => Reply::NoAnswer,
        }
    }
}

/// The organizer or an attendee of an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub name: String,
    pub address: String,
    pub reply: Reply,
}

impl Person {
    /// The name, else the address: how the person is called when no address book knows them.
    pub fn shown(&self) -> &str {
        if self.name.trim().is_empty() {
            &self.address
        } else {
            &self.name
        }
    }
}

/// "Name <mail>" as the event reads its people, split into the name and the address; either may be empty.
pub fn split_person(who: &str) -> (String, String) {
    let who = who.trim();
    match (who.rfind('<'), who.ends_with('>')) {
        (Some(p), true) => (who[..p].trim().trim_matches('"').to_string(), who[p + 1..who.len() - 1].trim().to_string()),
        _ if who.contains('@') && !who.contains(' ') => (String::new(), who.to_string()),
        _ => (who.to_string(), String::new()),
    }
}

/// The address of an `ATTENDEE` value: without `mailto:`, in any case.
fn mail_of(value: &str) -> String {
    let v = value.trim();
    match v.get(..7) {
        Some(p) if p.eq_ignore_ascii_case("mailto:") => v[7..].trim().to_string(),
        _ => v.to_string(),
    }
}

/// The attendees of `e` with their reply (CAL-044). An event that was not read from a file (no source lines) has only the names it
/// holds, with no answer.
pub fn attendees(e: &Event) -> Vec<Person> {
    if e.src.is_empty() {
        return e.attendees.iter().map(|a| split_person(a)).map(|(name, address)| Person { name, address, reply: Reply::NoAnswer }).collect();
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < e.src.len() {
        let (name, params, value) = ics::split_line(&e.src[i]);
        if name == "BEGIN" {
            i = ics::block_end(&e.src, i);
            continue;
        }
        i += 1;
        if name == "ATTENDEE" {
            let reply = params.iter().find(|(k, _)| k == "PARTSTAT").map_or(Reply::NoAnswer, |(_, v)| Reply::from_partstat(v));
            let cn = params.iter().find(|(k, _)| k == "CN").map(|(_, v)| v.clone()).unwrap_or_default();
            out.push(Person { name: cn, address: mail_of(&value), reply });
        }
    }
    out
}

/// An `ATTACH` of an event (TPL-108).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Attachment {
    /// as written; the caller takes web addresses only
    Address(String),
    /// the file name of data held in the event, which is never decoded
    Name(String),
}

/// Most attachments of one event that are named.
const MAX_ATTACHMENTS: usize = 20;

/// The attachments of the event's own lines: an address, or the file name of inline data.
pub fn attachments(e: &Event) -> Vec<Attachment> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < e.src.len() && out.len() < MAX_ATTACHMENTS {
        let (name, params, value) = ics::split_line(&e.src[i]);
        if name == "BEGIN" {
            i = ics::block_end(&e.src, i);
            continue;
        }
        if name == "ATTACH" {
            let param = |key: &str| params.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
            if param("VALUE").is_some_and(|v| v.eq_ignore_ascii_case("BINARY")) || param("ENCODING").is_some_and(|v| v.eq_ignore_ascii_case("BASE64")) {
                out.extend(["FILENAME", "X-FILENAME", "X-APPLE-FILENAME"].iter().find_map(|k| param(k)).map(|n| Attachment::Name(n.to_string())));
            } else {
                out.push(Attachment::Address(value.to_string()));
            }
        }
        i += 1;
    }
    out
}

/// The organizer of `e`, none when it has none. The organizer has no reply of its own.
pub fn organizer(e: &Event) -> Option<Person> {
    let (name, address) = split_person(&e.organizer);
    (!name.is_empty() || !address.is_empty()).then_some(Person { name, address, reply: Reply::Accepted })
}

/// The stamp of the event's version, `SEQUENCE/LAST-MODIFIED` as the file says them; empty when it has neither (TPL-086).
pub fn stamp(e: &Event) -> String {
    let get = |wanted: &str| e.src.iter().map(|l| ics::split_line(l)).find(|(n, _, _)| n == wanted).map(|(_, _, v)| v.trim().to_string()).unwrap_or_default();
    let (seq, modified) = (get("SEQUENCE"), get("LAST-MODIFIED"));
    if seq.is_empty() && modified.is_empty() {
        String::new()
    } else {
        format!("{seq}/{modified}")
    }
}

/// The addresses that are the person's own for a calendar (CAL-047): the user name of its CalDAV account when it is an address, and the
/// extra addresses of the account from the settings; in lower case, each once.
pub fn own_addresses(store: &CalendarStore, source: &CalendarSource) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some((url, username)) = store.server_login(source) {
        if username.contains('@') {
            out.push(username.trim().to_lowercase());
        }
        for a in store.own_extra.get(&account_key(&url, &username)).into_iter().flatten() {
            let a = a.trim().to_lowercase();
            if !a.is_empty() && !out.contains(&a) {
                out.push(a);
            }
        }
    }
    out
}

/// The replies of the own addresses that are invited to the event (CAL-047).
pub fn own_replies(e: &Event, own: &[String]) -> Vec<Person> {
    attendees(e).into_iter().filter(|a| !a.address.is_empty() && own.contains(&a.address.to_lowercase())).collect()
}

/// Did the person decline? Only when every own address that is invited declined: a shared address that declined while the main one accepted
/// leaves the event standing (CAL-047).
pub fn declined(e: &Event, own: &[String]) -> bool {
    let mine = own_replies(e, own);
    !mine.is_empty() && mine.iter().all(|p| p.reply == Reply::Declined)
}

/// One occurrence of an event of a shown calendar, as the meeting notes need it (CAL-043).
#[derive(Clone, Debug, PartialEq)]
pub struct MeetingEvent {
    pub uid: String,
    /// UTC seconds (all-day: days × 86 400), as the occurrence has them
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    /// the local day the occurrence starts on
    pub day: i64,
    /// one occurrence of a repeating event, or an event that replaces one
    pub recurring: bool,
    /// the person declined (CAL-047)
    pub declined: bool,
    pub calendar: String,
    pub color: String,
    pub event: Event,
    pub attendees: Vec<Person>,
    /// the replies of the own addresses that are invited (CAL-047)
    pub own: Vec<Person>,
}

impl MeetingEvent {
    /// The key a note stores as `event:` (TPL-083): the uid, and for a repeating event `#` and the date of the occurrence.
    pub fn key(&self) -> String {
        event_key(&self.uid, self.recurring, self.day)
    }
}

/// The key of an event, or of one occurrence of a repeating one, that a note stores as `event:` (TPL-083).
pub fn event_key(uid: &str, recurring: bool, day: i64) -> String {
    if recurring {
        let (y, m, d) = t::civil_from_days(day);
        format!("{uid}#{y:04}-{m:02}-{d:02}")
    } else {
        uid.to_string()
    }
}

/// The uid and the day of an `event:` value (`uid` or `uid#YYYY-MM-DD`).
pub fn split_key(key: &str) -> (String, Option<i64>) {
    let key = key.trim();
    if let Some((uid, date)) = key.rsplit_once('#') {
        let parts: Vec<&str> = date.split('-').collect();
        if let [y, m, d] = parts.as_slice() {
            if let (Ok(y), Ok(m), Ok(d)) = (y.parse::<i32>(), m.parse::<u32>(), d.parse::<u32>()) {
                if (1..=12).contains(&m) && (1..=31).contains(&d) && y > 0 {
                    return (uid.to_string(), Some(t::days_from_civil(y, m, d)));
                }
            }
        }
    }
    (key.to_string(), None)
}

impl CalendarStore {
    fn meeting_of(&self, o: &Occ) -> Option<MeetingEvent> {
        let event = self.event(o)?;
        let source = self.sources.get(o.source)?;
        let own = own_addresses(self, source);
        let attendees = attendees(event);
        Some(MeetingEvent {
            uid: event.uid.clone(),
            start: o.start,
            end: o.end,
            all_day: o.all_day,
            day: o.start_day(),
            recurring: event.rrule.is_some() || event.recurrence_id.is_some(),
            declined: declined(event, &own),
            calendar: source.name.clone(),
            color: source.color.clone(),
            own: own_replies(event, &own),
            attendees,
            event: event.clone(),
        })
    }

    /// The occurrences that start on the local days `from_day` to `to_day` of every shown calendar, by start (CAL-043). A repeating event is
    /// one occurrence for each of its dates; a declined one is in the list and marked. No request is made.
    pub fn meeting_events(&self, from_day: i64, to_day: i64) -> Vec<MeetingEvent> {
        let mut out: Vec<MeetingEvent> = self.occurrences(from_day, to_day).iter().filter(|o| (from_day..=to_day).contains(&o.start_day())).filter_map(|o| self.meeting_of(o)).collect();
        out.sort_by_key(|m| (m.start, m.uid.clone()));
        out
    }

    /// The note that was made from the occurrence `occ` of `e`, else one made from the event as a whole (CAL-046).
    pub fn note_of(&self, e: &Event, occ: &Occ) -> Option<&std::path::PathBuf> {
        let recurring = e.rrule.is_some() || e.recurrence_id.is_some();
        self.meeting_notes.get(&event_key(&e.uid, recurring, occ.start_day())).or_else(|| self.meeting_notes.get(&e.uid))
    }

    /// The occurrence of the event `uid` on `day` (a repeating event), or the event itself (no day); none when no shown calendar has it.
    pub fn find_meeting(&self, uid: &str, day: Option<i64>) -> Option<MeetingEvent> {
        match day {
            Some(d) => self.meeting_events(d, d).into_iter().find(|m| m.uid == uid),
            None => {
                for (si, s) in self.sources.iter().enumerate().filter(|(_, s)| s.enabled) {
                    let Some(evs) = self.events.get(&s.id) else { continue };
                    if let Some(ei) = evs.iter().position(|e| e.uid == uid && e.recurrence_id.is_none()) {
                        let e = &evs[ei];
                        return self.meeting_of(&Occ { source: si, event: ei, start: e.start, end: e.end, all_day: e.all_day });
                    }
                }
                None
            }
        }
    }

    /// The time the shown data is from when it is older than it should be, UTC seconds (TPL-084): the stamp of the oldest load, which is the same until a load is done: a CalDAV calendar whose last load is more
    /// than its sync interval ago (an hour when it only loads by hand). The oldest such load.
    pub fn stale_as_of(&self) -> Option<i64> {
        let now = t::now();
        self.sources
            .iter()
            .filter(|s| s.enabled && !s.is_local())
            .filter_map(|s| {
                let loaded = *self.loaded.get(&s.id)?;
                let limit = (if s.sync_minutes == 0 { 60 } else { i64::from(s.sync_minutes) }) * 60;
                (now - loaded > limit).then_some(loaded)
            })
            .min()
    }
}
