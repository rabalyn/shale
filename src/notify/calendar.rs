//! The source "calendar reminders" (NOTIF-081 to NOTIF-086): every occurrence with an alarm posts
//! at its start minus the alarm's `before`, whether or not the Calendar view is open.
//!
//! The reminders are worked out from the current store, so a moved or deleted occurrence has no
//! reminder at its old time (NOTIF-085). They are looked for again when the events change, when the
//! minute changes and when the next reminder is due, not in every frame.

use super::{Incoming, Place, Source, Target};
use crate::app::ShaleApp;
use crate::calendar::store::{CalendarStore, Occ};
use crate::time;
use std::time::Duration;

/// A reminder that is due less than this long ago still posts (NOTIF-082).
pub const LATE_SECS: i64 = 600;
/// How far ahead the next reminder is looked for, in local days (alarms up to 7 days before the start).
const AHEAD_DAYS: i64 = 8;
/// How far back occurrences are looked for, in local days (alarms up to 2 days after the start).
const BACK_DAYS: i64 = 2;
/// The longest sleep of the source, in seconds: it looks again at least this often.
pub(super) const LOOK_AGAIN_SECS: i64 = 3600;

/// What the source worked out last, and for which state of the store and minute.
#[derive(Default)]
pub struct CalendarSeen {
    generation: Option<u64>,
    minute: i64,
    /// UTC seconds of the next reminder that is not due yet.
    next: Option<i64>,
}

/// The reminders that are due at `now`, and when the next one will be.
pub struct Reminders {
    pub due: Vec<Incoming>,
    pub next: Option<i64>,
}

/// The dedup key of a reminder (NOTIF-083): the calendar, the event, the occurrence's start and the alarm; no text.
fn key(source_id: &str, uid: &str, start: i64, before: i64) -> String {
    format!("cal:{source_id}:{uid}:{start}:{before}")
}

/// The moment an occurrence starts, in UTC seconds (an all-day one at its local midnight).
fn instant(o: &Occ) -> i64 {
    if o.all_day {
        time::local_to_utc(o.start.div_euclid(86_400), 0)
    } else {
        o.start
    }
}

/// The reminders of `store` due at `now` (UTC seconds) that `is_new` lets through, oldest first.
pub fn reminders(store: &CalendarStore, now: i64, is_new: impl Fn(&str) -> bool) -> Reminders {
    let from = time::utc_to_local(now - LATE_SECS).0 - BACK_DAYS;
    let to = time::utc_to_local(now).0 + AHEAD_DAYS;
    let mut due: Vec<(i64, Incoming)> = Vec::new();
    let mut next: Option<i64> = None;
    for occ in store.occurrences(from, to) {
        let (Some(event), Some(source)) = (store.event(&occ), store.sources.get(occ.source)) else { continue };
        if event.status.eq_ignore_ascii_case("CANCELLED") {
            continue;
        }
        for before in event.alarms.iter().filter_map(|a| a.before) {
            let at = instant(&occ) - before;
            if at > now {
                next = Some(next.map_or(at, |n| n.min(at)));
                continue;
            }
            let k = key(&source.id, &event.uid, occ.start, before);
            if at <= now - LATE_SECS || !is_new(&k) {
                continue;
            }
            let title = (!event.summary.trim().is_empty()).then(|| event.summary.clone());
            let target = Target::CalendarEvent { source: source.id.clone(), uid: event.uid.clone(), start: occ.start };
            due.push((at, Incoming { source: Source::CALENDAR, place: Place { account: None, name: source.name.clone() }, who: None, title, count: 1, target, keys: vec![k] }));
        }
    }
    due.sort_by_key(|(at, _)| *at);
    Reminders { due: due.into_iter().map(|(_, i)| i).collect(), next }
}

impl ShaleApp {
    /// Looks for reminders at `now` when the events, the minute or the next due time say so, and
    /// posts them. Returns how long the caller may sleep before looking again.
    pub(crate) fn calendar_notify_check(&mut self, now: i64) -> Option<Duration> {
        if !Source::CALENDAR.policy(&self.notify.policy).enabled {
            // switched on again later: look again at once
            self.notify.calendar_seen = CalendarSeen::default();
            return None;
        }
        let (generation, minute) = (self.calendar.generation, now.div_euclid(60));
        let seen = &self.notify.calendar_seen;
        let stale = seen.generation != Some(generation) || seen.minute != minute || seen.next.is_some_and(|n| n <= now);
        if stale {
            let found = reminders(&self.calendar, now, |k| self.notify.is_new(k));
            self.notify.calendar_seen = CalendarSeen { generation: Some(generation), minute, next: found.next };
            for inc in found.due {
                self.notify_post(inc);
            }
        }
        let wake = self.notify.calendar_seen.next.map_or(LOOK_AGAIN_SECS, |n| (n - now + 1).clamp(1, LOOK_AGAIN_SECS));
        Some(Duration::from_secs(wake as u64))
    }

    /// The occurrence a reminder was made for, found again in the current store by its calendar,
    /// event and start (NOTIF-045); None when it moved or is gone.
    pub(crate) fn calendar_occurrence(&self, source: &str, uid: &str, start: i64) -> Option<Occ> {
        let days = [time::utc_to_local(start).0, start.div_euclid(86_400)];
        let (from, to) = (days[0].min(days[1]) - 1, days[0].max(days[1]) + 1);
        self.calendar.occurrences(from, to).into_iter().find(|o| o.start == start && self.calendar.sources.get(o.source).is_some_and(|s| s.id == source) && self.calendar.event(o).is_some_and(|e| e.uid == uid))
    }
}
