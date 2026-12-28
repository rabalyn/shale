//! The lines of `{{event:details}}` (TPL-108, #1725) and what "Update from event" works out for them (TPL-110): one line
//! `**Name:** value` for each thing the event has. The window hands the values over ([`More`]); nothing here reads a calendar.

use super::event::EventValues;
use crate::event_link::{inert, label, written_address};
use crate::i18n::{tr, tr_all};

/// What the event has beyond the single placeholders of TPL-081, made by the window; every address in it is safe to write.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct More {
    /// the date and time as the card of the calendar says it, and the event's own zone when it is not the person's
    pub when: String,
    pub zone: String,
    /// `shale://event/…` (CAL-056), empty when the event has no address
    pub address: String,
    /// the join link (CAL-055) as [`written_address`] writes it
    pub join: String,
    /// the organizer's name as the calendar has it
    pub organizer_name: String,
    pub repeats: String,
    /// `tentative`, `cancelled`, `confirmed` or empty
    pub status: String,
    pub categories: Vec<String>,
    /// web addresses that are not the join link, as written
    pub links: Vec<String>,
    /// each as it stands in the note: an address, or the name of a file
    pub attachments: Vec<String>,
}

/// The kind of a detail line, in the order the lines are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    When,
    Join,
    Location,
    Organizer,
    Calendar,
    Repeats,
    Status,
    Categories,
    Links,
    Attachments,
}

impl Kind {
    pub const ALL: [Kind; 10] = [Kind::When, Kind::Join, Kind::Location, Kind::Organizer, Kind::Calendar, Kind::Repeats, Kind::Status, Kind::Categories, Kind::Links, Kind::Attachments];

    /// The word `event-data` keeps for the kind.
    pub fn code(self) -> &'static str {
        match self {
            Kind::When => "when",
            Kind::Join => "join",
            Kind::Location => "location",
            Kind::Organizer => "organizer",
            Kind::Calendar => "calendar",
            Kind::Repeats => "repeats",
            Kind::Status => "status",
            Kind::Categories => "categories",
            Kind::Links => "links",
            Kind::Attachments => "attachments",
        }
    }

    pub fn from_code(code: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.code() == code)
    }

    /// The name of the line in the language of the window.
    fn name(self) -> String {
        match self {
            Kind::When => tr("tpl-event-detail-when"),
            Kind::Join => tr("tpl-event-detail-join"),
            Kind::Location => tr("tpl-event-detail-location"),
            Kind::Organizer => tr("tpl-event-detail-organizer"),
            Kind::Calendar => tr("tpl-event-detail-calendar"),
            Kind::Repeats => tr("tpl-event-detail-repeats"),
            Kind::Status => tr("tpl-event-detail-status"),
            Kind::Categories => tr("tpl-event-detail-categories"),
            Kind::Links => tr("tpl-event-detail-links"),
            Kind::Attachments => tr("tpl-event-detail-attachments"),
        }
    }

    /// The name of the line in every language: a note keeps the language it was made in.
    fn names(self) -> Vec<String> {
        match self {
            Kind::When => tr_all("tpl-event-detail-when"),
            Kind::Join => tr_all("tpl-event-detail-join"),
            Kind::Location => tr_all("tpl-event-detail-location"),
            Kind::Organizer => tr_all("tpl-event-detail-organizer"),
            Kind::Calendar => tr_all("tpl-event-detail-calendar"),
            Kind::Repeats => tr_all("tpl-event-detail-repeats"),
            Kind::Status => tr_all("tpl-event-detail-status"),
            Kind::Categories => tr_all("tpl-event-detail-categories"),
            Kind::Links => tr_all("tpl-event-detail-links"),
            Kind::Attachments => tr_all("tpl-event-detail-attachments"),
        }
    }
}

/// The word for a status of an event, empty for none.
pub fn status_word(code: &str) -> String {
    match code {
        "tentative" => tr("tpl-event-status-tentative"),
        "cancelled" => tr("tpl-event-status-cancelled"),
        "confirmed" => tr("tpl-event-status-confirmed"),
        _ => String::new(),
    }
}

/// The value of the line `kind`, empty when the event has nothing to say there.
fn value(ev: &EventValues, kind: Kind) -> String {
    let more = &ev.more;
    let list = |items: &[String]| items.iter().filter(|i| !i.is_empty()).cloned().collect::<Vec<_>>().join(", ");
    match kind {
        Kind::When if more.when.is_empty() => String::new(),
        Kind::When => {
            let when = if more.address.is_empty() { inert(&more.when) } else { format!("[{}]({})", label(&more.when), more.address) };
            format!("{when}{}", if more.zone.is_empty() { String::new() } else { format!(" ({})", inert(&more.zone)) })
        }
        Kind::Join if more.join.is_empty() => String::new(),
        Kind::Join => format!("<{}>", more.join),
        Kind::Location => match written_address(&ev.location) {
            // the place that is the join link is not said twice
            Some(address) if address == more.join => String::new(),
            Some(address) => format!("<{address}>"),
            None => inert(&ev.location),
        },
        // a link to the person note stays a link; a name is written as words
        Kind::Organizer if ev.organizer.starts_with('[') && ev.organizer != super::plain_name(&more.organizer_name) => ev.organizer.clone(),
        Kind::Organizer => inert(&more.organizer_name),
        Kind::Calendar => inert(&ev.calendar),
        Kind::Repeats => inert(&more.repeats),
        Kind::Status if more.status == "confirmed" => String::new(),
        Kind::Status => status_word(&more.status),
        Kind::Categories => list(&more.categories.iter().map(|c| inert(c)).collect::<Vec<_>>()),
        Kind::Links => list(&more.links.iter().map(|l| format!("<{l}>")).collect::<Vec<_>>()),
        Kind::Attachments => list(&more.attachments),
    }
}

/// The lines of the event, in order, each with its kind (TPL-108); a thing the event does not have has no line.
pub fn lines(ev: &EventValues) -> Vec<(Kind, String)> {
    Kind::ALL.into_iter().filter_map(|kind| Some((kind, value(ev, kind))).filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k, format!("**{}:** {v}", k.name())))).collect()
}

/// What a line says, without the name of its kind in whatever language, and with a status as its code.
fn said(kind: Kind, line: &str) -> String {
    let value = kind.names().iter().find_map(|n| line.strip_prefix(&format!("**{n}:** "))).unwrap_or(line);
    if kind == Kind::Status {
        let words = |key: Vec<String>, code: &str| key.iter().any(|w| w == value).then(|| code.to_string());
        if let Some(code) = words(tr_all("tpl-event-status-tentative"), "tentative").or_else(|| words(tr_all("tpl-event-status-cancelled"), "cancelled")) {
            return code;
        }
    }
    value.to_string()
}

/// `now`, with the line as `old` has it where both say the same: a note keeps the language it was made in.
pub fn carried(old: &[(Kind, String)], now: Vec<(Kind, String)>) -> Vec<(Kind, String)> {
    now.into_iter()
        .map(|(kind, line)| match old.iter().find(|(k, l)| *k == kind && said(kind, l) == said(kind, &line)) {
            Some((_, old)) => (kind, old.clone()),
            None => (kind, line),
        })
        .collect()
}

/// A line of the note that the event says differently now (TPL-110).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub kind: Kind,
    /// the line as the note has it; empty for a thing that is new
    pub old: String,
    /// the line as the event says it now; empty for a thing that is gone
    pub new: String,
}

/// Where the line `line` of `lines` stands, as written behind nothing but the marks of its place (a quote, a list, an indent).
fn position(lines: &[&str], line: &str) -> Option<usize> {
    lines.iter().position(|l| l.trim_end_matches('\r').strip_suffix(line).is_some_and(|before| before.chars().all(|c| " \t>-*+.0123456789".contains(c))))
}

/// What to ask about the detail lines of `note` (TPL-110): `old` is what the note was given, `now` what the event says. A line that no
/// longer reads as written is the person's and is not asked about. A new thing is asked only while a detail line is there to add it
/// below.
pub fn changes(note: &str, old: &[(Kind, String)], now: &[(Kind, String)]) -> Vec<Change> {
    let body: Vec<&str> = note.split('\n').collect();
    let mut out = Vec::new();
    for (kind, line) in old {
        let new = now.iter().find(|(k, _)| k == kind).map(|(_, l)| l.clone()).unwrap_or_default();
        if (new.is_empty() || said(*kind, &new) != said(*kind, line)) && position(&body, line).is_some() {
            out.push(Change { kind: *kind, old: line.clone(), new });
        }
    }
    let anchored = old.iter().any(|(_, l)| position(&body, l).is_some());
    for (kind, line) in now.iter().filter(|(k, l)| anchored && !old.iter().any(|(o, _)| o == k) && position(&body, l).is_none()) {
        out.push(Change { kind: *kind, old: String::new(), new: line.clone() });
    }
    out
}

/// `text` with the changes that were agreed to (`yes`, one for each of `changes`); `old` are the lines the note was given, below the last
/// of which a new line goes.
pub fn apply(text: &str, changes: &[Change], yes: &[bool], old: &[(Kind, String)]) -> String {
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let agreed = || changes.iter().zip(yes).filter(|(_, yes)| **yes).map(|(c, _)| c);
    // the lines that are there now, before any is replaced: a new one goes below the last of them
    let mut ours: Vec<String> = old.iter().map(|(_, l)| l.clone()).collect();
    for c in agreed().filter(|c| !c.old.is_empty()) {
        let Some(at) = position(&lines.iter().map(String::as_str).collect::<Vec<_>>(), &c.old) else { continue };
        let line = lines[at].trim_end_matches('\r').to_string();
        let cr = lines[at][line.len()..].to_string();
        if c.new.is_empty() {
            lines.remove(at);
        } else {
            lines[at] = format!("{}{}{cr}", &line[..line.len() - c.old.len()], c.new);
            ours.push(c.new.clone());
        }
    }
    for c in agreed().filter(|c| c.old.is_empty()) {
        let body: Vec<&str> = lines.iter().map(String::as_str).collect();
        let Some(at) = ours.iter().filter_map(|l| position(&body, l).map(|at| (at, l.len()))).max_by_key(|p| p.0) else { continue };
        let line = lines[at.0].trim_end_matches('\r').to_string();
        let cr = lines[at.0][line.len()..].to_string();
        lines.insert(at.0 + 1, format!("{}{}{cr}", &line[..line.len() - at.1], c.new));
        ours.push(c.new.clone());
    }
    lines.join("\n")
}

#[cfg(test)]
#[path = "event_details_tests.rs"]
mod tests;
