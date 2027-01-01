//! Busy states (JOB-003…JOB-010, #397; JOB-041): what runs in the background right now, so that every
//! view can say what is happening, a button or key cannot start the same action twice, and the
//! corner indicator can list the work and offer Cancel.
//!
//! A [`Busy`] is a cheap handle on one shared registry (the window owns it; clone it into anything
//! that starts work, also before the window exists). An action starts a [`Task`] with a [`Key`]
//! (its identity: "git sync", "vault check") and a text ("Syncing with git…"). While the task
//! lives, the registry refuses a second one with the same key, the views of the action ask
//! [`Busy::info`] for its text, and the indicator lists it. A task ends when its value is dropped:
//! [`Busy::spawn`] and [`Task::run`] start the job through [`crate::jobs`] and drop the task
//! before the result can be received (also after a panic), so a result that has arrived always
//! finds the action idle.

use crate::jobs;
use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

mod demo;
pub mod ui;

#[cfg(test)]
mod tests;

/// What a task is: the action that runs. Two running tasks never share a key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key(Cow<'static, str>);

impl Key {
    /// The key of an action, as a constant of the module that owns the action.
    pub const fn new(kind: &'static str) -> Key {
        Key(Cow::Borrowed(kind))
    }

    /// The key of this action for one subject (an account, a calendar): tasks of the same action
    /// with different subjects run side by side, two with the same subject never do.
    pub fn with(&self, subject: &str) -> Key {
        Key(Cow::Owned(format!("{}\u{1f}{subject}", self.0)))
    }
}

/// How long housekeeping that is usually over in a moment (a snapshot of the file history, a look
/// for git or TeX, a check for updates) runs before the indicator lists it (JOB-022, JOB-024).
pub const LISTED_AFTER: Duration = Duration::from_secs(2);

/// The request to stop, shared by the window, the indicator and the job, which looks at it between
/// two steps of its work.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl From<Arc<AtomicBool>> for Cancel {
    /// A flag that code of its own already looks at (the handle of an install, the flag of the
    /// update) becomes the token of a task, so that Cancel in a view or in the indicator sets it.
    fn from(flag: Arc<AtomicBool>) -> Cancel {
        Cancel(flag)
    }
}

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// The same request as the plain flag that the older jobs (pandoc, LuaLaTeX) look at.
    pub fn flag(&self) -> Arc<AtomicBool> {
        self.0.clone()
    }
}

/// What the registry knows of a running task.
#[derive(Clone, Debug)]
pub struct TaskInfo {
    pub id: u64,
    /// What is happening, as a short phrase that ends in "…".
    pub label: String,
    pub started: Instant,
    /// Cancel can stop the work.
    pub cancellable: bool,
    /// Cancel was asked for and the work has not ended yet.
    pub cancelling: bool,
}

struct Entry {
    id: u64,
    key: Key,
    label: String,
    started: Instant,
    cancel: Option<Cancel>,
    /// the indicator lists the task only when it has run this long (JOB-022)
    listed_after: Duration,
    /// the job wakes the window itself when the task comes into the list: see [`Task::wakes_when_listed`]
    wakes: bool,
}

#[derive(Default)]
struct Tasks {
    next: u64,
    list: Vec<Entry>,
}

/// The registry of running tasks (a handle: clones share it).
#[derive(Clone, Default)]
pub struct Busy(Arc<Mutex<Tasks>>);

impl Busy {
    fn tasks(&self) -> MutexGuard<'_, Tasks> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Register a task. `None`: a task with this key already runs, and the action must not start
    /// a second time. Whoever holds the [`Task`] keeps it listed.
    pub fn begin(&self, key: Key, label: impl Into<String>) -> Option<Task> {
        self.begin_listed_after(key, label, Duration::ZERO)
    }

    /// Like [`Busy::begin`] for work that is usually quick and happens on its own (the rescan of
    /// the vault folder, the learning of tag words): the indicator lists the task only when it has
    /// run for `listed_after` (JOB-022). It counts as running at once: the key is taken, and
    /// [`Busy::info`] finds it.
    pub fn begin_listed_after(&self, key: Key, label: impl Into<String>, listed_after: Duration) -> Option<Task> {
        let mut tasks = self.tasks();
        if tasks.list.iter().any(|e| e.key == key) {
            return None;
        }
        let id = tasks.next;
        tasks.next += 1;
        tasks.list.push(Entry { id, key, label: label.into(), started: Instant::now(), cancel: None, listed_after, wakes: false });
        Some(Task { busy: self.clone(), id, cancel: None })
    }

    /// Run `f` as a task that cannot be stopped. `None`: the action already runs. `notify` is
    /// called when the job has ended (to repaint the window).
    pub fn spawn<T: Send + 'static>(&self, key: Key, label: impl Into<String>, f: impl FnOnce() -> T + Send + 'static, notify: impl FnOnce() + Send + 'static) -> Option<Job<T>> {
        Some(self.begin(key, label)?.run(f, notify))
    }

    /// Run `f` as a task that Cancel can stop: `f` looks at the token between two steps and ends early.
    pub fn spawn_cancellable<T: Send + 'static>(&self, key: Key, label: impl Into<String>, f: impl FnOnce(&Cancel) -> T + Send + 'static, notify: impl FnOnce() + Send + 'static) -> Option<Job<T>> {
        let mut task = self.begin(key, label)?;
        let cancel = task.cancellable();
        Some(task.run(move || f(&cancel), notify))
    }

    /// [`Busy::spawn`] for housekeeping: the task is listed in the indicator only when it has run for
    /// [`LISTED_AFTER`] (JOB-022, JOB-024); the views of the action see it at once.
    pub fn spawn_quiet<T: Send + 'static>(&self, key: Key, label: impl Into<String>, f: impl FnOnce() -> T + Send + 'static, notify: impl FnOnce() + Send + 'static) -> Option<Job<T>> {
        Some(self.begin_listed_after(key, label, LISTED_AFTER)?.run(f, notify))
    }

    /// [`Busy::spawn_cancellable`] for housekeeping, as [`Busy::spawn_quiet`].
    pub fn spawn_cancellable_quiet<T: Send + 'static>(&self, key: Key, label: impl Into<String>, f: impl FnOnce(&Cancel) -> T + Send + 'static, notify: impl FnOnce() + Send + 'static) -> Option<Job<T>> {
        let mut task = self.begin_listed_after(key, label, LISTED_AFTER)?;
        let cancel = task.cancellable();
        Some(task.run(move || f(&cancel), notify))
    }

    /// The running tasks as number and kind: the action that runs, as the constant of the module that owns it, without a subject
    /// (an account or a calendar's name is not in it). What the event log may say of a task (DEV-134).
    pub fn kinds(&self) -> Vec<(u64, String)> {
        self.tasks().list.iter().map(|e| (e.id, e.key.0.split('\u{1f}').next().unwrap_or_default().to_string())).collect()
    }

    /// The task of this action, if it runs.
    pub fn info(&self, key: &Key) -> Option<TaskInfo> {
        self.tasks().list.iter().find(|e| e.key == *key).map(Entry::info)
    }

    pub fn is_running(&self, key: &Key) -> bool {
        self.tasks().list.iter().any(|e| e.key == *key)
    }

    /// Every running task that is to be listed, the oldest first.
    #[cfg(test)]
    pub fn list(&self) -> Vec<TaskInfo> {
        self.list_at(Instant::now())
    }

    /// [`Busy::list`] at the time `now`: a task that waits to be listed (JOB-022) is left out
    /// until it has run for its time.
    pub fn list_at(&self, now: Instant) -> Vec<TaskInfo> {
        self.tasks().list.iter().filter(|e| e.listed(now)).map(Entry::info).collect()
    }

    /// How long until the next task that waits to be listed comes into the list at `now`: the
    /// indicator repaints then. A task whose job wakes the window itself ([`Task::wakes_when_listed`]) is not asked for.
    pub fn next_listing(&self, now: Instant) -> Option<Duration> {
        self.tasks().list.iter().filter(|e| !e.listed(now) && !e.wakes).map(|e| (e.started + e.listed_after).saturating_duration_since(now)).min()
    }

    /// Ask the task to stop; true when it can be stopped. It stays listed until its job has ended.
    pub fn cancel(&self, id: u64) -> bool {
        let tasks = self.tasks();
        let Some(cancel) = tasks.list.iter().find(|e| e.id == id).and_then(|e| e.cancel.as_ref()) else { return false };
        cancel.cancel();
        true
    }
}

impl Entry {
    fn listed(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) >= self.listed_after
    }

    fn info(&self) -> TaskInfo {
        TaskInfo { id: self.id, label: self.label.clone(), started: self.started, cancellable: self.cancel.is_some(), cancelling: self.cancel.as_ref().is_some_and(Cancel::is_cancelled) }
    }
}

/// A registered task: listed as long as this value lives.
#[must_use = "a task is listed only while it is held"]
pub struct Task {
    busy: Busy,
    id: u64,
    cancel: Option<Cancel>,
}

impl Task {
    /// Make the task one that Cancel can stop, and hand out the token its work looks at.
    pub fn cancellable(&mut self) -> Cancel {
        let cancel = self.cancel.get_or_insert_with(Cancel::default).clone();
        self.cancellable_with(cancel.clone());
        cancel
    }

    /// The same with a token that the work already has (see `From<Arc<AtomicBool>>`).
    pub fn cancellable_with(&mut self, cancel: Cancel) {
        self.cancel = Some(cancel.clone());
        if let Some(e) = self.busy.tasks().list.iter_mut().find(|e| e.id == self.id) {
            e.cancel = Some(cancel);
        }
    }

    /// Whoever runs the work wakes the window when the task has run long enough to be listed, so the indicator asks for no frame then: a frame
    /// that is asked for cannot be taken back, and nearly always the work is over long before (the net scan of an idle window, PERF-024).
    pub fn wakes_when_listed(&self) {
        if let Some(e) = self.busy.tasks().list.iter_mut().find(|e| e.id == self.id) {
            e.wakes = true;
        }
    }

    /// Replace the whole label of the task, for work that reports its own progress ("Writing the notes of Zammad: 40 of 134", EXT-118).
    pub fn relabel(&self, label: impl Into<String>) {
        if let Some(e) = self.busy.tasks().list.iter_mut().find(|e| e.id == self.id) {
            e.label = label.into();
        }
    }

    /// The handle with which the job relabels this task as it goes (see [`Labeller`]).
    pub fn labeller(&self) -> Labeller {
        let label = self.busy.tasks().list.iter().find(|e| e.id == self.id).map(|e| e.label.clone()).unwrap_or_default();
        Labeller { busy: self.busy.clone(), id: self.id, base: label.trim_end_matches('…').to_string() }
    }

    /// Run `f` on a new thread under this task: the task ends before the job's result can be
    /// received, also when `f` panics (the result is then an error message). `notify` is called
    /// after the result is sent.
    pub fn run<T: Send + 'static>(self, f: impl FnOnce() -> T + Send + 'static, notify: impl FnOnce() + Send + 'static) -> Job<T> {
        self.run_slowed(crate::script_live::job_delay(), f, notify)
    }

    /// [`Task::run`] that first waits `delay` (none: not at all), for a script run that slows the jobs down so that a check
    /// can look at a running one or cancel it (DEV-117). Only a task that the indicator lists at once waits: the
    /// housekeeping of [`Busy::spawn_quiet`] never does. Cancel ends the wait, and the job then runs and sees the request.
    fn run_slowed<T: Send + 'static>(self, delay: Option<Duration>, f: impl FnOnce() -> T + Send + 'static, notify: impl FnOnce() + Send + 'static) -> Job<T> {
        let (tx, rx) = channel();
        let cancel = self.cancel.clone();
        let wait = delay.filter(|_| self.busy.tasks().list.iter().any(|e| e.id == self.id && e.listed_after.is_zero()));
        let waiting_cancel = cancel.clone();
        let work = move || {
            if let Some(delay) = wait {
                crate::script_live::wait_unless_cancelled(delay, || waiting_cancel.as_ref().is_some_and(Cancel::is_cancelled));
            }
            f()
        };
        jobs::run(work, move |r| {
            drop(self);
            let _ = tx.send(r);
            notify();
        });
        Job { rx, cancel }
    }
}

/// The way for a running job to say which step it is at (JOB-041, #660): it relabels the task it
/// runs under, "Exporting “Thesis” to PDF with LaTeX (biber)…". A clone of it can go into the job
/// (the [`Task`] itself goes into [`Task::run`]); after the task has ended it does nothing.
#[derive(Clone)]
pub struct Labeller {
    busy: Busy,
    id: u64,
    /// the label the task started with, without its "…"
    base: String,
}

impl std::fmt::Debug for Labeller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Labeller").field("id", &self.id).field("base", &self.base).finish()
    }
}

impl Labeller {
    /// The task's label becomes its starting label with `step` in parentheses before the "…":
    /// "Exporting “Thesis” to PDF with LaTeX (LuaLaTeX run 2 of up to 4)…".
    pub fn step(&self, step: &str) {
        if let Some(e) = self.busy.tasks().list.iter_mut().find(|e| e.id == self.id) {
            e.label = format!("{} ({step})…", self.base);
        }
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        self.busy.tasks().list.retain(|e| e.id != self.id);
    }
}

/// A job that runs under a task: where its result arrives, and how to stop it.
pub struct Job<T> {
    rx: Receiver<Result<T, String>>,
    cancel: Option<Cancel>,
}

impl<T> Job<T> {
    /// A job that ended and left no answer.
    #[cfg(test)]
    pub fn without_an_answer() -> Job<T> {
        Job { rx: std::sync::mpsc::channel().1, cancel: None }
    }

    /// The result if the job has ended: its value, or the message of a panic. `Empty` while it runs.
    pub fn try_recv(&self) -> Result<Result<T, String>, TryRecvError> {
        self.rx.try_recv()
    }

    /// Wait for the result for at most `limit` (the window that closes waits for the last job a moment).
    pub fn recv_timeout(&self, limit: Duration) -> Result<Result<T, String>, RecvTimeoutError> {
        self.rx.recv_timeout(limit)
    }

    /// Ask the job to stop (nothing happens for a task that cannot be stopped).
    pub fn cancel(&self) {
        if let Some(c) = &self.cancel {
            c.cancel();
        }
    }

    /// Whether the job was asked to stop, also when it had ended already: whoever writes its result looks here first.
    pub fn is_cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(Cancel::is_cancelled)
    }
}
