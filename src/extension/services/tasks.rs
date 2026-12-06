//! The long tasks of an extension in the busy list (EXT-015, EXT-058, JOB-001): a `progress` notification (a key, a
//! label, a step, whether it can be cancelled) is a busy task keyed by the extension and the task key, so every view,
//! the corner indicator and its Cancel treat it like any other background job. It is listed while progress arrives and
//! ends by [`Tasks::finish_all`] (the extension stopped or crashed) or after a silence
//! ([`Tasks::expire`]), the protocol has no marker that a task is done, so a finished task leaves the list after the silence. Cancel on a
//! cancellable task becomes a `tasks/cancel` request ([`Tasks::cancel_requests`]), which the caller sends.

use crate::busy::{Busy, Cancel, Key, Labeller, Task};
use crate::extension::check::Incoming;
use shale_source_protocol::{TaskCancel, TaskProgress};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long a task may go without progress before it is dropped from the list.
pub const SILENCE: Duration = Duration::from_secs(120);
/// The most tasks one extension may have in the list; more are ignored (a flood is not trusted).
pub const MAX_TASKS: usize = 100;

struct Live {
    /// Held: the task is listed as long as this lives.
    task: Task,
    labeller: Labeller,
    cancel: Option<Cancel>,
    cancel_sent: bool,
    seen: Instant,
}

/// The tasks of one extension.
pub struct Tasks {
    extension: String,
    busy: Busy,
    live: HashMap<String, Live>,
    /// the tasks whose run the host saw end: they leave the list at the next [`Tasks::settle`], after the progress that was still queued
    ended: Vec<String>,
}

/// "Syncing" and "Syncing…" are the same label; the list shows it with the ellipsis.
fn label_of(label: &str) -> String {
    format!("{}…", label.trim().trim_end_matches('…'))
}

impl Tasks {
    pub fn new(extension: &str, busy: Busy) -> Tasks {
        Tasks { extension: extension.to_string(), busy, live: HashMap::new(), ended: Vec::new() }
    }

    /// The busy key of one of this extension's tasks.
    pub fn key_of(&self, task_key: &str) -> Key {
        Key::new("extension task").with(&format!("{}\u{1f}{task_key}", self.extension))
    }

    /// How many tasks are listed.
    pub fn len(&self) -> usize {
        self.live.len()
    }

    /// Starts the task or updates it: the step becomes the label's "(step)", a task that says it can be cancelled from
    /// now on can.
    pub fn progress(&mut self, p: &TaskProgress, now: Instant) {
        if !self.live.contains_key(&p.key) {
            if self.live.len() >= MAX_TASKS {
                return;
            }
            let Some(mut task) = self.busy.begin(self.key_of(&p.key), label_of(&p.label)) else { return };
            let cancel = p.cancellable.then(|| task.cancellable());
            let labeller = task.labeller();
            self.live.insert(p.key.clone(), Live { task, labeller, cancel, cancel_sent: false, seen: now });
        }
        let Some(live) = self.live.get_mut(&p.key) else { return };
        live.seen = now;
        if p.cancellable && live.cancel.is_none() {
            live.cancel = Some(live.task.cancellable());
        }
        if let Some(step) = p.step.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            live.labeller.step(step);
        }
    }

    /// Applies the `progress` notifications among what the host drained.
    pub fn absorb(&mut self, incoming: &[Incoming], now: Instant) {
        for i in incoming {
            if let Incoming::Progress(p) = i {
                self.progress(p, now);
            }
        }
    }

    /// The host saw the run of task `task_key` end (its `sync` was answered): the task leaves the list at the next [`Tasks::settle`]
    /// instead of after the silence of [`SILENCE`], so a run that found nothing does not look as if it went on (EXT-058).
    pub fn end(&mut self, task_key: &str) {
        self.ended.push(task_key.to_string());
    }

    /// Drops the tasks that [`Tasks::end`] named. Called after [`Tasks::absorb`], so a `progress` that was queued before the end of the
    /// run does not bring the task back.
    pub fn settle(&mut self) {
        for key in std::mem::take(&mut self.ended) {
            self.live.remove(&key);
        }
    }

    /// The `tasks/cancel` requests to send: one for each task that Cancel was pressed on since the last call.
    pub fn cancel_requests(&mut self) -> Vec<TaskCancel> {
        let mut out: Vec<TaskCancel> = self
            .live
            .iter_mut()
            .filter(|(_, l)| !l.cancel_sent && l.cancel.as_ref().is_some_and(Cancel::is_cancelled))
            .map(|(k, l)| {
                l.cancel_sent = true;
                TaskCancel { key: k.clone() }
            })
            .collect();
        out.sort_by(|a, b| a.key.cmp(&b.key));
        out
    }

    /// The extension ended the task.
    /// Built for tests only: the protocol has no message that ends one task, so a task ends by silence or with the extension.
    #[cfg(test)]
    pub fn finish(&mut self, task_key: &str) -> bool {
        self.live.remove(task_key).is_some()
    }

    /// The extension stopped or crashed: none of its tasks runs any more.
    pub fn finish_all(&mut self) {
        self.live.clear();
    }

    /// Drops the tasks that have had no progress for [`SILENCE`]; returns how many.
    pub fn expire(&mut self, now: Instant) -> usize {
        let before = self.live.len();
        self.live.retain(|_, l| now.saturating_duration_since(l.seen) < SILENCE);
        before - self.live.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension::services::testkit::{host, invoke};
    use shale_source_protocol::framing::Message;
    use shale_source_protocol::methods;

    fn progress(key: &str, label: &str, step: Option<&str>, cancellable: bool) -> TaskProgress {
        TaskProgress { key: key.into(), label: label.into(), step: step.map(str::to_string), cancellable }
    }

    fn labels(busy: &Busy, now: Instant) -> Vec<String> {
        busy.list_at(now).into_iter().map(|t| t.label).collect()
    }

    // spec: EXT-058
    #[test]
    fn ext_058_a_task_whose_run_ended_leaves_at_the_settling_and_a_progress_queued_before_it_does_not_bring_it_back() {
        let busy = Busy::default();
        let mut tasks = Tasks::new("zammad", busy.clone());
        let t0 = Instant::now();
        let p = |step: &str| progress("sync:Work", "Syncing tickets", Some(step), true);
        tasks.progress(&p("1 of 2"), t0);
        tasks.progress(&progress("other", "Indexing", None, false), t0);
        // the run ended in the frame in which its last progress was drained: the progress comes first, then the settling
        tasks.end("sync:Work");
        tasks.absorb(&[Incoming::Progress(p("2 of 2"))], t0);
        tasks.settle();
        assert_eq!(labels(&busy, t0), ["Indexing…"], "only the task of the run is gone");
        // a later run of the account starts its task again
        tasks.absorb(&[Incoming::Progress(p("0 of 5"))], t0);
        tasks.settle();
        assert_eq!(labels(&busy, t0).len(), 2);
    }

    // spec: EXT-015, EXT-058
    #[test]
    fn ext_058_progress_is_a_busy_task_that_is_relabelled_with_its_step_and_ends() {
        let busy = Busy::default();
        let mut tasks = Tasks::new("zammad", busy.clone());
        let t0 = Instant::now();
        tasks.progress(&progress("sync-1", "Syncing tickets", None, false), t0);
        tasks.progress(&progress("other", "Indexing…", Some("3 of 10"), false), t0);
        assert_eq!(labels(&busy, t0), ["Syncing tickets…", "Indexing (3 of 10)…"]);
        assert_eq!(tasks.len(), 2);
        tasks.progress(&progress("sync-1", "Syncing tickets", Some("2 of 9"), false), t0);
        assert_eq!(labels(&busy, t0)[0], "Syncing tickets (2 of 9)…");
        assert_eq!(tasks.len(), 2, "the same key is one task");
        assert!(busy.is_running(&tasks.key_of("sync-1")) && !busy.is_running(&tasks.key_of("nope")));
        assert!(tasks.finish("sync-1") && !tasks.finish("sync-1"));
        assert_eq!(labels(&busy, t0), ["Indexing (3 of 10)…"]);
        tasks.finish_all();
        assert!(busy.list_at(t0).is_empty() && tasks.len() == 0, "an extension that stopped has no tasks");
    }

    // spec: EXT-015, EXT-058
    #[test]
    fn ext_058_cancel_on_a_cancellable_task_becomes_one_tasks_cancel_request() {
        let busy = Busy::default();
        let mut tasks = Tasks::new("zammad", busy.clone());
        let t0 = Instant::now();
        tasks.progress(&progress("a", "A", None, true), t0);
        tasks.progress(&progress("b", "B", None, false), t0);
        tasks.progress(&progress("c", "C", None, false), t0);
        // a task that says it can be cancelled later can from then on
        tasks.progress(&progress("c", "C", None, true), t0);
        assert!(tasks.cancel_requests().is_empty());
        let infos = busy.list_at(t0);
        let by = |l: &str| infos.iter().find(|i| i.label == l).unwrap().clone();
        assert!(by("A…").cancellable && !by("B…").cancellable && by("C…").cancellable);
        assert!(busy.cancel(by("A…").id) && busy.cancel(by("C…").id));
        assert!(!busy.cancel(by("B…").id), "a task that cannot be cancelled says so");
        assert_eq!(tasks.cancel_requests(), vec![TaskCancel { key: "a".into() }, TaskCancel { key: "c".into() }]);
        assert!(tasks.cancel_requests().is_empty(), "once each");
        assert!(busy.list_at(t0).iter().any(|i| i.cancelling), "it stays listed until the extension ends it");
    }

    // spec: EXT-058
    #[test]
    fn ext_058_a_task_with_no_progress_for_a_long_time_is_dropped_and_the_list_is_bounded() {
        let busy = Busy::default();
        let mut tasks = Tasks::new("zammad", busy.clone());
        let t0 = Instant::now();
        tasks.progress(&progress("old", "Old", None, false), t0);
        tasks.progress(&progress("new", "New", None, false), t0 + SILENCE);
        assert_eq!(tasks.expire(t0 + SILENCE), 1);
        assert_eq!(labels(&busy, t0 + SILENCE), ["New…"]);
        assert_eq!(tasks.expire(t0 + SILENCE), 0);
        for i in 0..MAX_TASKS + 5 {
            tasks.progress(&progress(&format!("k{i}"), "Many", None, false), t0);
        }
        assert_eq!(tasks.len(), MAX_TASKS);
        // another extension's task with the same key is another task
        let mut other = Tasks::new("paperless", busy.clone());
        other.progress(&progress("new", "Theirs", None, false), t0);
        assert!(busy.is_running(&other.key_of("new")) && busy.is_running(&tasks.key_of("new")));
    }

    // spec: EXT-015
    #[test]
    fn ext_015_what_the_host_drained_from_the_extension_starts_its_tasks() {
        let sent = vec![Message::notification(methods::PROGRESS, progress("sync-1", "Syncing", Some("1 of 2"), true))];
        let (h, _rx) = host("zammad", None, sent);
        invoke(&h);
        let busy = Busy::default();
        let mut tasks = Tasks::new("zammad", busy.clone());
        let now = Instant::now();
        tasks.absorb(&h.drain(), now);
        assert_eq!(labels(&busy, now), ["Syncing (1 of 2)…"]);
        assert!(busy.list_at(now)[0].cancellable);
    }
}
