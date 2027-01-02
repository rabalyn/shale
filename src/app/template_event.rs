//! The calendar event of a template in the window (TPL-081 to TPL-086, PAL-042, CAL-046, CAL-047, #1215): the step that asks for the event, the values
//! of the one chosen, the notes that calendar views link to, and "Update from event". Templates and the palette may not use the calendar (ADR-0066), so
//! this is where its occurrences become plain data: `palette::EventRow` for the step, `templates::event::EventValues` for the placeholders.

use super::template_event_people::{apply, line_exists, Decisions, Edits, Q};
use super::{ShaleApp, View};
use crate::calendar::join;
use crate::calendar::meeting::{self, Attachment, MeetingEvent, Person, Reply};
use crate::event_link;
use crate::i18n::{tr, tr_args};
use crate::import::people::Contacts;
use crate::palette::event::SEARCH_DAYS;
use crate::palette::{Answer, EventList, EventPick, EventRow, Step};
use crate::templates::event::{self, EventValues, Invitee};
use crate::templates::event_details::{self, More};
use crate::templates::merge::{self, Plan};
use crate::templates::{plain_name, Flow, Stamp};
use crate::time as t;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The word for a reply, from the i18n tables (TPL-082).
fn reply_word(reply: Reply) -> String {
    match reply {
        Reply::Accepted => tr("tpl-event-reply-accepted"),
        Reply::Declined => tr("tpl-event-reply-declined"),
        Reply::Tentative => tr("tpl-event-reply-tentative"),
        Reply::NoAnswer => tr("tpl-event-reply-none"),
    }
}

/// The code of a reply in the snapshot of a note (TPL-088).
fn reply_code(reply: Reply) -> &'static str {
    match reply {
        Reply::Accepted => "accepted",
        Reply::Declined => "declined",
        Reply::Tentative => "tentative",
        Reply::NoAnswer => "none",
    }
}

/// The word for a reply code in the language of the window.
pub(super) fn code_word(code: &str) -> String {
    match code {
        "accepted" => tr("tpl-event-reply-accepted"),
        "declined" => tr("tpl-event-reply-declined"),
        "tentative" => tr("tpl-event-reply-tentative"),
        _ => tr("tpl-event-reply-none"),
    }
}

/// The words a reply code may have been written with, in any language (a note keeps the language it was made in).
pub(super) fn code_words(code: &str) -> Vec<String> {
    match code {
        "accepted" => crate::i18n::tr_all("tpl-event-reply-accepted"),
        "declined" => crate::i18n::tr_all("tpl-event-reply-declined"),
        "tentative" => crate::i18n::tr_all("tpl-event-reply-tentative"),
        _ => crate::i18n::tr_all("tpl-event-reply-none"),
    }
}

/// What `{{event:details}}` says of the occurrence `m` beyond the single values (TPL-108, TPL-109).
fn event_more(m: &MeetingEvent) -> More {
    let e = &m.event;
    let join = join::link(e).and_then(event_link::written_address).unwrap_or_default();
    let url = event_link::written_address(&e.url).filter(|u| *u != join);
    let date = m.recurring.then(|| t::civil_from_days(m.day));
    More {
        when: crate::calendar::ui::span_text(m.start, m.end, m.all_day),
        zone: zone_span(m),
        address: event_link::address(&e.uid, date).unwrap_or_default(),
        links: url.into_iter().collect(),
        join,
        organizer_name: meeting::organizer(e).map(|p| p.shown().to_string()).unwrap_or_default(),
        repeats: e.rrule.as_deref().map(crate::calendar::ui::rrule_text).unwrap_or_default(),
        status: Some(e.status.trim().to_ascii_lowercase()).filter(|s| matches!(s.as_str(), "tentative" | "cancelled" | "confirmed")).unwrap_or_default(),
        categories: e.categories.iter().map(|c| event_link::one_line(c)).filter(|c| !c.is_empty()).collect(),
        attachments: meeting::attachments(e).into_iter().filter_map(|a| written_attachment(&a)).collect(),
    }
}

/// An attachment as a note writes it: a web address, or the name of a file; nothing else.
fn written_attachment(a: &Attachment) -> Option<String> {
    match a {
        Attachment::Address(address) => event_link::written_address(address).map(|a| format!("<{a}>")),
        Attachment::Name(name) => Some(event_link::inert(name)).filter(|n| !n.is_empty()),
    }
}

/// The times of a timed event on the clock of its own zone, when that reads otherwise than the person's.
fn zone_span(m: &MeetingEvent) -> String {
    let e = &m.event;
    let Some(zone) = e.tzid.as_deref().filter(|z| !m.all_day && !e.floating && t::zone_known(z)) else { return String::new() };
    let ((day, from), (end_day, to)) = (t::utc_to_zoned(zone, m.start), t::utc_to_zoned(zone, m.end));
    if (day, from) == t::utc_to_local(m.start) && (end_day, to) == t::utc_to_local(m.end) {
        return String::new();
    }
    let zone = event_link::one_line(zone);
    if (day, end_day) == (t::utc_to_local(m.start).0, day) {
        format!("{zone}: {} – {}", t::hhmm(from), t::hhmm(to))
    } else if day == end_day {
        format!("{zone}: {} · {} – {}", t::long_date(day), t::hhmm(from), t::hhmm(to))
    } else {
        format!("{zone}: {} {} – {} {}", t::long_date(day), t::hhmm(from), t::long_date(end_day), t::hhmm(to))
    }
}

/// A local time of a calendar value: all-day values are days, the others UTC seconds.
fn stamp_at(utc: i64, all_day: bool) -> Stamp {
    if all_day {
        let (year, month, day) = t::civil_from_days(utc.div_euclid(86_400));
        Stamp { year, month, day, hour: 0, minute: 0, second: 0 }
    } else {
        Stamp::from_utc(utc)
    }
}

impl ShaleApp {
    /// The `event:` of the note `note`, none when it has none (TPL-083).
    pub(crate) fn note_event_key(&self, note: &Path) -> Option<String> {
        self.notes.get(note).and_then(|d| event::key_of(&d.text))
    }

    /// Tell the calendar store the notes that were made from an event, for "Meeting note" (CAL-046); read again only when the index of the vault changed.
    pub(crate) fn refresh_meeting_notes(&mut self) {
        let Some(vault) = self.vault.as_ref() else { return };
        let key = (vault.uid, vault.index_epoch());
        if self.calendar.meeting_notes_key == key {
            return;
        }
        let mut found: HashMap<String, PathBuf> = HashMap::new();
        let mut rels: Vec<&PathBuf> = vault.notes.keys().collect();
        rels.sort();
        for rel in rels {
            let text = &vault.notes[rel].text;
            // the front matter is looked at first: most notes have no such key
            if crate::markdown::front_matter_head(text).contains("event:") {
                if let Some(k) = event::key_of(text) {
                    found.entry(k).or_insert_with(|| rel.clone());
                }
            }
        }
        self.calendar.meeting_notes = found;
        self.calendar.meeting_notes_key = key;
    }

    /// The settings the calendar store reads for the own addresses (CAL-047).
    pub(super) fn sync_own_addresses(&mut self) {
        self.calendar.own_extra = self.cfg.calendar.calendar_own_addresses.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    }

    /// A person of the event as the note writes them: a link when an address book has the address or the name (PPL-002), else the name as plain text (TPL-082).
    fn event_person(&self, contacts: Option<&Contacts>, p: &Person) -> String {
        let found = contacts.and_then(|c| c.find(p.name.trim(), &p.address.to_lowercase()));
        match found.zip(self.vault.as_ref()).and_then(|(rel, v)| crate::file_drag::links::link_for(v, &rel, None)) {
            Some(link) => link,
            None => plain_name(p.shown()),
        }
    }

    /// What `{{event:…}}` is filled from for the occurrence `m` (TPL-081, TPL-082).
    pub(crate) fn event_values(&self, m: &MeetingEvent) -> EventValues {
        let books = self.vdata.settings.book_folders();
        let contacts = self.vault.as_ref().map(|v| Contacts::index(v, &books));
        let line = |p: &Person| self.event_person(contacts.as_ref(), p);
        let e = &m.event;
        // the end of an all-day event is the day after its last day
        let end = if m.all_day { m.end - 86_400 } else { m.end };
        EventValues {
            key: m.key(),
            stamp: meeting::stamp(e),
            title: e.summary.clone(),
            start: Some(stamp_at(m.start, m.all_day)),
            end: Some(stamp_at(end.max(m.start), m.all_day)),
            all_day: m.all_day,
            location: e.location.clone(),
            organizer: meeting::organizer(e).map(|p| line(&p)).unwrap_or_default(),
            attendees: m.attendees.iter().map(|p| format!("{} ({})", line(p), reply_word(p.reply))).collect(),
            people: Self::invitees(m, &line),
            description: e.description.clone(),
            url: e.url.clone(),
            calendar: m.calendar.clone(),
            more: event_more(m),
        }
    }

    /// The people invited, each once; the own addresses of the person are one person (CAL-047, TPL-088).
    fn invitees(m: &MeetingEvent, line: &dyn Fn(&Person) -> String) -> Vec<Invitee> {
        let mut people: Vec<Invitee> = Vec::new();
        for p in &m.attendees {
            let own = !p.address.is_empty() && m.own.iter().any(|o| o.address.eq_ignore_ascii_case(&p.address));
            let key = if own {
                "own".to_string()
            } else if p.address.is_empty() {
                format!("name:{}", p.name.to_lowercase())
            } else {
                p.address.to_lowercase()
            };
            if !people.iter().any(|q| q.key == key) {
                people.push(Invitee { key, who: line(p), name: p.shown().to_string(), reply: reply_code(p.reply).to_string() });
            }
        }
        people
    }

    fn event_row(m: &MeetingEvent) -> EventRow {
        let own = if m.own.len() > 1 { m.own.iter().map(|p| format!("{} ({})", p.address, reply_word(p.reply))).collect::<Vec<_>>().join(", ") } else { String::new() };
        EventRow {
            key: m.key(),
            title: m.event.summary.clone(),
            location: m.event.location.clone(),
            calendar: m.calendar.clone(),
            color: m.color.clone(),
            start: m.start,
            end: m.end,
            all_day: m.all_day,
            day: m.day,
            recurring: m.recurring,
            declined: m.declined,
            people: m.attendees.iter().map(|p| format!("{} {}", p.name, p.address)).collect::<Vec<_>>().join(" "),
            own,
        }
    }

    /// The rows of the event step from the calendars as Shale has them; no request is made (TPL-084).
    fn event_list(&mut self) -> EventList {
        self.sync_own_addresses();
        let today = t::today();
        let events = self.calendar.meeting_events(today - SEARCH_DAYS, today + SEARCH_DAYS);
        EventList { rows: events.iter().map(Self::event_row).collect(), today, now: t::now(), week_monday: self.cfg.calendar.week_starts_monday, as_of: self.calendar.stale_as_of(), generation: self.calendar.generation }
    }

    /// The step that asks for the event (TPL-081).
    pub(super) fn template_event_step(&mut self) -> Step {
        Step::Event { label: tr("palette-event-label"), list: self.event_list() }
    }

    /// Called every frame while the box is open (TPL-084): "Refresh the calendars" starts the normal load, and when the calendars changed since the
    /// open event step was made (a load finished) its rows and its "as of" line are made again; the selection stays on the same event.
    pub(crate) fn refresh_event_step(&mut self) {
        if self.palette.take_refresh() {
            self.calendar.refresh_remote();
        }
        let Some((generation, as_of)) = self.palette.event_state() else { return };
        if generation != self.calendar.generation || as_of != self.calendar.stale_as_of() {
            let list = self.event_list();
            self.palette.replace_event_list(list);
        }
    }

    /// The answer of the step for the event (PAL-042): the event is looked up by its key and the template goes on; "No event" goes on with nothing.
    pub(super) fn answer_event_question(&mut self, flow: &mut Flow, last: &Answer) {
        let pick = match last {
            Answer::Event(p) => p.clone(),
            _ => EventPick::None,
        };
        match pick {
            EventPick::None => {
                flow.ctx.event = None;
                flow.answer(String::new());
            }
            EventPick::Row(key) => {
                let (uid, day) = meeting::split_key(&key);
                flow.ctx.event = self.calendar.find_meeting(&uid, day).map(|m| self.event_values(&m));
                flow.answer(if flow.ctx.event.is_some() { key } else { String::new() });
            }
        }
    }

    /// "Update from event" (TPL-086, TPL-088): find the event of the note by its key; with the same stamp say that nothing changed; else ask about each key
    /// of the note whose value the template took from the event and that the event says differently now, as the merge of #1211 does, then about each
    /// person invited since and each person dropped, in one flow. The stamp and the snapshot are refreshed when the flow is done. Nothing changes by itself.
    pub(crate) fn update_from_event(&mut self, note: &Path) {
        let Some(text) = self.notes.get(note).map(|d| d.text.clone()) else { return };
        let Some(key) = event::key_of(&text) else { return self.toast(tr("tpl-event-update-no-key")) };
        self.sync_own_addresses();
        let (uid, day) = meeting::split_key(&key);
        let Some(m) = self.calendar.find_meeting(&uid, day) else { return self.toast(tr("tpl-event-update-missing")) };
        let current = self.event_values(&m);
        if !current.stamp.is_empty() && event::value_of(&text, event::STAMP).as_deref() == Some(current.stamp.as_str()) {
            return self.toast(tr("tpl-event-update-same"));
        }
        let front = event::front_of(&event::changes(&text, &current));
        let plan = merge::plan(&text, &front, &self.merge_owned());
        let mut people = event::people_changes(&text, &current);
        // a dropped person whose line is not in the note (edited, struck through already, gone) is named under the questions, not asked about
        let (found, missing): (Vec<Invitee>, Vec<Invitee>) = std::mem::take(&mut people.removed).into_iter().partition(|p| line_exists(&text, &p.who));
        people.removed = found;
        let mut summary = plan.summary();
        if !missing.is_empty() {
            let names = missing.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ");
            let gone = tr_args("tpl-event-person-missing", &[("names", names.as_str())]);
            summary = if summary.is_empty() { gone } else { format!("{summary} · {gone}") };
        }
        let mut qs: Vec<Q> = plan.questions().into_iter().map(Q::Key).collect();
        qs.extend(people.added.iter().cloned().map(Q::Added));
        qs.extend(people.removed.iter().cloned().map(Q::Removed));
        let details = event::detail_changes(&text, &current);
        qs.extend(details.iter().cloned().map(Q::Detail));
        if qs.is_empty() {
            self.toast(tr("tpl-event-update-nothing"));
        }
        let title = tr_args("tpl-event-update-title", &[("title", m.event.summary.as_str())]);
        let note = note.to_path_buf();
        self.ask_update(title, qs, summary, Box::new(move |app, decisions| app.put_event_update(&note, &plan, &decisions, (&people, &details), &current)));
    }

    /// The questions of "Update from event" are answered: the keys that were overwritten, the lines of the people, and the new stamp and snapshot, as one
    /// undo step (TPL-080). The reply of a person who is still invited is written into their line without a question (TPL-088).
    fn put_event_update(&mut self, note: &Path, plan: &Plan, decisions: &Decisions, changes: (&event::PeopleChange, &[event_details::Change]), current: &EventValues) {
        let (people, details) = changes;
        let Some(text) = self.notes.get(note).map(|d| d.text.clone()) else { return };
        let line_of = |p: &Invitee| format!("{} ({})", p.who, code_word(&p.reply));
        let edits = Edits {
            added: people.added.iter().zip(&decisions.added).filter(|(_, add)| **add).map(|(p, _)| line_of(p)).collect(),
            removed: people.removed.iter().zip(&decisions.removed).map(|(p, how)| (p.who.clone(), *how)).collect(),
            replied: people.replied.iter().map(|(old, new)| (old.who.clone(), code_words(&old.reply), code_word(&new.reply))).collect(),
        };
        let merged = merge::apply(&text, plan, &decisions.keys);
        let edited = apply(&merged, &edits, &tr("tpl-event-removed"));
        let edited = event_details::apply(&edited, details, &decisions.details, &event::read_snapshot(&text).details);
        let new = event::refreshed(&edited, current);
        if new == text {
            return;
        }
        // the part of the note that differs is replaced in one step: the front matter and the lines of the body together
        let old_front = merge::front_len(&text);
        let new_front = merge::split(&new).0.to_string();
        let (old_body, new_body) = (&text[old_front..], &new[new_front.len()..]);
        let same_start = old_body.bytes().zip(new_body.bytes()).take_while(|(a, b)| a == b).count();
        let start = (0..=same_start).rev().find(|n| old_body.is_char_boundary(*n) && new_body.is_char_boundary(*n)).unwrap_or(0);
        let rest = (old_body.len() - start).min(new_body.len() - start);
        let same_end = old_body.bytes().rev().zip(new_body.bytes().rev()).take(rest).take_while(|(a, b)| a == b).count();
        let end = (0..=same_end).rev().find(|n| old_body.is_char_boundary(old_body.len() - n) && new_body.is_char_boundary(new_body.len() - n)).unwrap_or(0);
        let inserted = new_body[start..new_body.len() - end].to_string();
        let replace = old_front + start..old_front + old_body.len() - end;
        let Some(tab) = self.tabbar.tabs.iter_mut().find(|t| t.view == View::Note(note.to_path_buf()) && !t.reading) else { return self.toast_note(tr("tpl-merge-closed"), note.to_path_buf()) };
        let cursor = inserted.len();
        tab.editor.insert_template_merged((note, text.as_str()), replace, inserted, cursor, (old_front, new_front));
        if let Some(c) = &self.ctx {
            c.request_repaint();
        }
    }
}
