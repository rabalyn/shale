//! The calendar event of a template in the window (TPL-081 to TPL-086, PAL-042, CAL-046, CAL-047, #1215): the step that asks for the event, the values
//! of the one chosen, the notes that calendar views link to, and "Update from event". Templates and the palette may not use the calendar (ADR-0066), so
//! this is where its occurrences become plain data: `palette::EventRow` for the step, `templates::event::EventValues` for the placeholders.

use super::{ShaleApp, View};
use crate::calendar::meeting::{self, MeetingEvent, Person, Reply};
use crate::i18n::{tr, tr_args};
use crate::import::people::Contacts;
use crate::palette::event::SEARCH_DAYS;
use crate::palette::{Answer, EventList, EventPick, EventRow, Step};
use crate::templates::event::{self, EventValues};
use crate::templates::merge::{self, Decision, Plan};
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
        let Some(vault) = &self.vault else { return };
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
    fn sync_own_addresses(&mut self) {
        self.calendar.own_extra = self.cfg.calendar_own_addresses.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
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
            description: e.description.clone(),
            url: e.url.clone(),
            calendar: m.calendar.clone(),
        }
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

    /// The "as of" text of the step: the time of the oldest load when a calendar is older than it should be (TPL-084).
    fn event_as_of(&self) -> Option<String> {
        self.calendar.stale_as_of().map(|at| {
            let (_, secs) = t::utc_to_local(at);
            format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60)
        })
    }

    /// The rows of the event step from the calendars as Shale has them; no request is made (TPL-084).
    fn event_list(&mut self) -> EventList {
        self.sync_own_addresses();
        let today = t::today();
        let events = self.calendar.meeting_events(today - SEARCH_DAYS, today + SEARCH_DAYS);
        EventList { rows: events.iter().map(Self::event_row).collect(), today, now: t::now(), week_monday: self.cfg.week_starts_monday, as_of: self.event_as_of(), generation: self.calendar.generation }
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
        if generation != self.calendar.generation || as_of != self.event_as_of() {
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

    /// "Update from event" (TPL-086): find the event of the note by its key; with the same stamp say that nothing changed; else ask about each key
    /// of the note whose value the template took from the event and that the event says differently now, as the merge of #1211 does, and refresh the
    /// stamp and the snapshot. Nothing changes by itself.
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
        let (questions, summary) = (plan.questions(), plan.summary());
        if questions.is_empty() {
            self.toast(tr("tpl-event-update-nothing"));
        }
        let title = tr_args("tpl-event-update-title", &[("title", m.event.summary.as_str())]);
        let note = note.to_path_buf();
        self.ask_differing_keys(title, questions, summary, Box::new(move |app, decisions| app.put_event_update(&note, &plan, &decisions, &current)));
    }

    /// The decisions of the questions of "Update from event" are in: the keys that were overwritten, and the new stamp and snapshot, as one undo step (TPL-080).
    fn put_event_update(&mut self, note: &Path, plan: &Plan, decisions: &[Decision], current: &EventValues) {
        let Some(text) = self.notes.get(note).map(|d| d.text.clone()) else { return };
        let new = event::refreshed(&merge::apply(&text, plan, decisions), current);
        let old = merge::front_len(&text);
        let new_front = merge::split(&new).0.to_string();
        if new_front.as_str() == &text[..old] {
            return;
        }
        let Some(tab) = self.tabbar.tabs.iter_mut().find(|t| t.view == View::Note(note.to_path_buf()) && !t.reading) else { return self.toast(tr("tpl-merge-closed")) };
        tab.editor.insert_template_merged(old..old, String::new(), 0, (old, new_front));
        if let Some(c) = &self.ctx {
            c.request_repaint();
        }
    }
}
