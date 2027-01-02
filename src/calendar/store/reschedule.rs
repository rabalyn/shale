//! Moving and resizing an event by dragging it (CAL-036 to CAL-040): what is written back, and the
//! steps that can be undone.

use super::{run_job, write_to, CalendarStore, Job, Pending};
use crate::calendar::ics::{self, Alarm, Event};
use crate::calendar::store::Occ;
use std::sync::{Arc, OnceLock};

/// What a move or resize of one date of a repeating event changes (CAL-038).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    /// only this date: it becomes an event of its own beside the series (RECURRENCE-ID)
    This,
    /// the whole series
    All,
}

/// How many steps are kept to undo.
pub const UNDO_STEPS: usize = 20;

/// One move or resize that can be undone: the event as it was before, with all its dates.
pub struct UndoStep {
    pub(super) source: String,
    pub(super) uid: String,
    pub(super) before: Vec<Event>,
    /// The event as the move leaves it, as [`content`] keys: undone only while it still is this (CAL-040).
    pub(super) after: Vec<String>,
    /// The same without what is not shown ([`seen_content`]).
    seen: Vec<String>,
    /// The version tag the server answered the move with; only the job of the move fills it.
    version: Arc<OnceLock<String>>,
    /// the title of the event, for the messages and the tooltip
    pub title: String,
}

impl CalendarStore {
    /// Does the dragged occurrence ask what it applies to (a plain date of a repeating event)?
    pub fn asks_scope(&self, o: &Occ) -> bool {
        self.event(o).is_some_and(|e| e.rrule.is_some() && e.recurrence_id.is_none())
    }

    /// Why this occurrence cannot be moved: the calendar cannot be written (CAL-039).
    pub fn why_not_movable(&self, o: &Occ) -> Option<String> {
        let s = self.sources.get(o.source)?;
        self.read_only.contains(&s.id).then(|| format!("“{}” is read-only, so its events cannot be moved", s.name))
    }

    /// Write the occurrence `o` at `start` .. `end` (UTC; all-day: days × 86 400). A date of a
    /// repeating event that was changed before is changed alone; a plain date is changed alone
    /// (as its own copy) or with the series, as `scope` says. Written like an edit of the event
    /// dialog (`save_event`: version tag, check against the server, nothing read is lost); the step
    /// can be undone when the job has ended well (`job_done`).
    pub fn reschedule(&mut self, source_id: &str, o: &Occ, start: i64, end: i64, scope: Scope, ctx: Option<eframe::egui::Context>) -> Result<Job, String> {
        let ev = self.event(o).cloned().ok_or("the event is no longer there")?;
        if let Some(why) = self.why_not_movable(o) {
            return Err(why);
        }
        let before = self.series(source_id, &ev.uid);
        let (event, original) = if ev.recurrence_id.is_some() || ev.rrule.is_none() {
            (Event { start, end, ..ev.clone() }, ev.clone())
        } else if scope == Scope::This {
            let own = ev.override_at(o.start, o.end);
            (Event { start, end, ..own.clone() }, own)
        } else {
            // the series moves by the distance of the dragged date on its own clock
            let (d_start, d_end) = (wall_delta(&ev, o.start, start), wall_delta(&ev, o.end, end));
            let mut series = Event { start: ev.shift(ev.start, d_start), end: ev.shift(ev.end, d_end), ..ev.clone() };
            if d_start != 0 {
                series.exdates = ev.exdates.iter().map(|x| ev.shift(*x, d_start)).collect();
            }
            (series, ev.clone())
        };
        let title = ev.summary.clone();
        let original = (source_id.to_string(), original);
        let parts = self.parts_to_write(&event, Some(&original), true);
        let (after, seen) = (content(&parts), seen_content(&parts));
        // a server may keep the move before this one with lines of its own: its step is brought up to date, so it can still be undone after this one
        if let Some(step) = self.undo.iter_mut().rev().find(|s| s.source == source_id && s.uid == ev.uid) {
            step.take_written(&before);
        }
        let version = Arc::new(OnceLock::new());
        let job = self.save_noting(source_id, event, Some(original), ctx, Arc::clone(&version))?;
        self.pending.push((job.clone(), Pending::Step(UndoStep { source: source_id.to_string(), uid: ev.uid, before, after, seen, version, title })));
        Ok(job)
    }

    /// A job of `reschedule` or `undo_last` has ended: a good move can be undone, a failed undo can be tried again.
    pub fn job_done(&mut self, job: &Job, ok: bool) {
        let Some(i) = self.pending.iter().position(|(j, _)| Arc::ptr_eq(j, job)) else { return };
        match (self.pending.remove(i).1, ok) {
            (Pending::Step(s), true) | (Pending::Undone(s), false) => {
                self.undo.push(s);
                if self.undo.len() > UNDO_STEPS {
                    self.undo.remove(0);
                }
            }
            _ => {}
        }
    }

    /// The title of the event the next undo is for.
    pub fn undo_title(&self) -> Option<&str> {
        self.undo.last().map(|s| s.title.as_str())
    }

    /// Undo the last move or resize: the event with all its dates is written as it was before, over
    /// what is stored now, but only while that is still what the move left. When someone else changed
    /// the event since (a sync loaded their version, or another program changed the file), the undo is
    /// refused and nothing is written: it would take their change away without a copy (CAL-040). The
    /// version tag it has now is sent, so a change the window has not seen yet is refused by the server (CAL-004). Returns the job and the id of the calendar to load again.
    pub fn undo_last(&mut self, ctx: Option<eframe::egui::Context>) -> Result<(Job, String), String> {
        let mut step = self.undo.pop().ok_or("There is nothing to undo")?;
        step.take_written(&self.series(&step.source, &step.uid));
        let started = (|| {
            let (target, name) = self.target(&step.source)?;
            if self.read_only.contains(&step.source) {
                return Err(format!("“{name}” is read-only, so the move cannot be undone"));
            }
            let now = self.series(&step.source, &step.uid);
            if content(&now) != step.after {
                return Err(format!("“{}” was changed since the move (or the calendar has not loaded the move yet), so the move is not undone; refresh the calendar and try again", step.title));
            }
            // a CalDAV event is one file on the server: what is stored now gives its address and version tag
            let (href, etag) = now.first().map(|e| (e.href.clone(), e.etag.clone())).unwrap_or_default();
            let parts: Vec<Event> = step.before.iter().map(|p| Event { href: href.clone(), etag: etag.clone(), ..p.clone() }).collect();
            let in_place = !now.is_empty();
            let (fixes, source, uid, title) = (self.fixes.clone(), step.source.clone(), step.uid.clone(), step.title.clone());
            Ok(run_job(
                move || {
                    let written = write_to(&target, &parts, in_place, &now).map_err(|e| format!("Could not undo the move of “{title}” in “{name}”: {e}"))?;
                    if let Some((href, etag)) = written {
                        fixes.lock().unwrap().push((source, uid, href, etag));
                    }
                    Ok(format!("Undone: “{title}” is back as it was"))
                },
                ctx,
            ))
        })();
        match started {
            Ok(job) => {
                let source = step.source.clone();
                self.pending.push((job.clone(), Pending::Undone(step)));
                Ok((job, source))
            }
            Err(e) => {
                self.undo.push(step);
                Err(e)
            }
        }
    }
}

impl UndoStep {
    /// A server may add lines of its own to what the move wrote. When `now` still has the version the move got as its answer in every part, and shows what the move
    /// left, it is what the move left. Without such a version the full comparison of [`content`] decides (CAL-063).
    fn take_written(&mut self, now: &[Event]) {
        let Some(version) = self.version.get() else { return };
        if !now.is_empty() && now.iter().all(|e| e.etag.as_ref() == Some(version)) && seen_content(now) == self.seen {
            self.after = content(now);
        }
    }
}

/// What two copies of an event are compared by, one line for each part and in a fixed order (CAL-063). Each part is first brought to the form it is written in, so an
/// event that was edited and the same event read back compare alike. What counts: what a person sees ([`seen`]), the time zone and whether the time is floating, the
/// reminders, every other line, and the parameters of the lines of the fields. What does not: the order and spelling of lines, the stamps and the counter a write
/// renews, the version tag and the address, and parameters that only say the default. Time zone definitions (`zones`) are not compared: the definition that another
/// event of the same file brought would make a good save look changed.
pub(in crate::calendar::store) fn content(parts: &[Event]) -> Vec<String> {
    let mut v: Vec<String> = parts
        .iter()
        .map(|e| {
            let e = as_written(e);
            format!("{:?}", (seen(&e), &e.tzid, e.floating, unseen(&e)))
        })
        .collect();
    v.sort();
    v
}

/// [`content`] without the time zone, the reminders, the parameters and the other lines.
fn seen_content(parts: &[Event]) -> Vec<String> {
    let mut v: Vec<String> = parts.iter().map(|e| seen(&as_written(e))).collect();
    v.sort();
    v
}

/// The event as it is read back after it was written.
fn as_written(e: &Event) -> Event {
    ics::parse_ics(&ics::to_ics("", std::slice::from_ref(e))).into_iter().next().unwrap_or_else(|| e.clone())
}

/// What a person sees of one part.
fn seen(e: &Event) -> String {
    let mut exdates = e.exdates.clone();
    exdates.sort_unstable();
    // the people are compared by their words, in any order and case: how a writer spells `Name <address>` is not a change of the event
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let mut attendees: Vec<String> = e.attendees.iter().map(|a| words(a)).collect();
    attendees.sort();
    format!("{:?}", ((&e.uid, e.recurrence_id, &e.summary, &e.description, &e.location, &e.url, words(&e.organizer), attendees), (&e.status, e.start, e.end, e.all_day, &e.rrule, exdates, &e.categories, e.transparent)))
}

/// The reminders and what the lines of a part hold beyond its fields, in a fixed order.
fn unseen(e: &Event) -> Vec<String> {
    let mut out: Vec<String> = e.alarms.iter().map(reminder_key).collect();
    let mut i = 0;
    while i < e.src.len() {
        let (name, _, value) = ics::split_line(&e.src[i]);
        if name == "BEGIN" {
            let end = ics::block_end(&e.src, i);
            // the reminders are taken from the event above
            if !value.trim().eq_ignore_ascii_case("VALARM") {
                out.push(format!("{:?}", line_keys(&e.src[i..end])));
            }
            i = end;
            continue;
        }
        out.extend(property_key(e, &e.src[i]));
        i += 1;
    }
    out.sort();
    out
}

/// One line as it is compared: the name, the parameters in a fixed order and the value.
fn line_key(line: &str) -> String {
    let (name, mut params, value) = ics::split_line(line);
    params.sort();
    format!("{:?}", (name, params, value.trim_end()))
}

fn line_keys<'a>(lines: impl IntoIterator<Item = &'a String>) -> Vec<String> {
    let mut keys: Vec<String> = lines.into_iter().map(|l| line_key(l)).collect();
    keys.sort();
    keys
}

/// A reminder; how its time before the start is spelled does not count.
fn reminder_key(a: &Alarm) -> String {
    let lines = line_keys(a.raw.iter().filter(|l| a.before.is_none() || ics::split_line(l).0 != "TRIGGER"));
    format!("{:?}", ("VALARM", a.before, lines))
}

/// What one line of a part adds to the comparison, if anything. The value of a line of a field is in [`seen`] already, so only parameters that say something
/// count there (and for a person the address they belong to).
fn property_key(e: &Event, line: &str) -> Option<String> {
    let (name, params, value) = ics::split_line(line);
    if matches!(name.as_str(), "DTSTAMP" | "LAST-MODIFIED" | "SEQUENCE" | "CREATED" | "END") {
        return None;
    }
    if ics::field_of(&name).is_none() {
        return Some(line_key(line));
    }
    let mut left: Vec<(String, String)> = params.into_iter().filter(|(key, value)| !says_nothing(e, &name, key, value)).collect();
    if left.is_empty() {
        return None;
    }
    left.sort();
    let mut who = String::new();
    if matches!(name.as_str(), "ATTENDEE" | "ORGANIZER") {
        let address = value.trim().to_lowercase();
        who = address.strip_prefix("mailto:").unwrap_or(&address).to_string();
    }
    Some(format!("{:?}", (name, who, left)))
}

/// A parameter of the line `name` of a field that is no change: it is compared elsewhere, or it says the default of RFC 5545 that a server may add.
fn says_nothing(e: &Event, name: &str, key: &str, value: &str) -> bool {
    let says = |d: &str| value.eq_ignore_ascii_case(d);
    match key {
        "CN" | "VALUE" | "SCHEDULE-STATUS" => true,
        // the zone of the start is compared on its own; an end in another zone is not
        "TZID" => name != "DTEND" || e.tzid.as_deref() == Some(value),
        "PARTSTAT" => says("NEEDS-ACTION"),
        "ROLE" => says("REQ-PARTICIPANT"),
        "RSVP" => says("FALSE"),
        "CUTYPE" => says("INDIVIDUAL"),
        _ => false,
    }
}

/// How far `new` is from `old` on the clock of `ev`.
fn wall_delta(ev: &Event, old: i64, new: i64) -> i64 {
    let (a, b) = (ev.wall(old), ev.wall(new));
    (b.0 * 86_400 + b.1) - (a.0 * 86_400 + a.1)
}
