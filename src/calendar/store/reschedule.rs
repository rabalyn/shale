//! Moving and resizing an event by dragging it (CAL-036 to CAL-040): what is written back, and the
//! steps that can be undone.

use super::{run_job, write_to, CalendarStore, Job, Pending};
use crate::calendar::ics::Event;
use crate::calendar::store::Occ;
use std::sync::Arc;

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
        let job = self.save_event(source_id, event, Some((source_id.to_string(), original)), ctx)?;
        self.pending.push((job.clone(), Pending::Step(UndoStep { source: source_id.to_string(), uid: ev.uid, before, title })));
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
    /// what is stored now (with the version tag it has now, so a change made by someone else
    /// meanwhile is refused, CAL-004). Returns the job and the id of the calendar to load again.
    pub fn undo_last(&mut self, ctx: Option<eframe::egui::Context>) -> Result<(Job, String), String> {
        let step = self.undo.pop().ok_or("There is nothing to undo")?;
        let started = (|| {
            let (target, name) = self.target(&step.source)?;
            if self.read_only.contains(&step.source) {
                return Err(format!("“{name}” is read-only, so the move cannot be undone"));
            }
            let now = self.series(&step.source, &step.uid);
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

/// How far `new` is from `old` on the clock of `ev`.
fn wall_delta(ev: &Event, old: i64, new: i64) -> i64 {
    let (a, b) = (ev.wall(old), ev.wall(new));
    (b.0 * 86_400 + b.1) - (a.0 * 86_400 + a.1)
}
