//! A job in the background that failed because of an error in Shale (CRASH-012, JOB-002, #1451).
//!
//! A job that panics does not end Shale (`jobs`): its thread catches the panic and the job ends with an error. What this module adds is what the person is told and what is
//! kept for a bug report:
//!
//! * **The name of the job** is the enum [`Job`], one value for each kind of job that reports its failure here, with a translated sentence ("The search failed because of an
//!   error in Shale."). A place in the code names its job with a value, never with a text of its own.
//! * **One report for each place in the source and each run.** A worker that fails on every request writes one report for its place, then only counts. The report is written in
//!   the folder of crash reports (CRASH-003, the same format, limits and cleaning as the report of a crash, CRASH-004), as the report of a job: its file starts with `job-`
//!   and its first line says so, so it is no crash (CRASH-008, CRASH-009 and CRASH-010 never see it), it is kept apart from the 10 newest reports of crashes
//!   (`crash_report::JOB_KEEP`) and an older Shale does not read it.
//! * **One notice for each job** that does not say its failure itself: [`Failures::changes`] gives the window the notes it has not seen, with the number of times and the
//!   report. A job whose feature shows an error of its own ([`Job::tells_itself`]) only gets the report, so the same failure is not said twice.
//! * **Only the normal window** takes part (CRASH-011): [`enable`] is called by `crash::install`. Without it nothing is written and nothing is queued; the error still goes to the
//!   caller as before and to the log.
//!
//! The place of a panic is noted by the panic hook in the thread that panics ([`note_place`]); the failing job takes it right after the panic was caught ([`failed`]). Nothing
//! here blocks the thread that failed for long, and nothing touches the window's own note of its place (`crash`).

use crate::crash_report::{self, Parts, Report};
use crate::i18n::{tr, tr_args};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};

/// The most places in the source that get a report in one run: a failure at any other place is only counted.
pub const MAX_PLACES: usize = 50;

/// The kinds of job that tell their failure here. The sentence of each is translated (`i18n/*.ftl`, `job-failed-*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Job {
    /// the worker of the search (the picker, the sidebar, the lanes of a board, the query blocks)
    Search,
    /// a command of the accounts of the chat (sign in, restore, sign out, forget, clear media)
    ChatAccounts,
    /// a file of the chat that is loaded or sent
    ChatFiles,
    /// the thread that writes the mail index
    MailIndex,
    /// fetching the mail of an account
    MailSync,
    /// the list of fonts reads a face
    Fonts,
    /// the thread that follows the layout of the keyboard
    KeyboardLayout,
    /// a request of an add-on for the network
    AddonNetwork,
    /// reading the text of one note for the index (its links, tasks, tags, front matter), when the vault loads or a note changes (DATA-034, #1506)
    ReadNote,
}

impl Job {
    /// Every job, for the tests.
    #[cfg(test)]
    pub const ALL: [Job; 9] = [Job::Search, Job::ChatAccounts, Job::ChatFiles, Job::MailIndex, Job::MailSync, Job::Fonts, Job::KeyboardLayout, Job::AddonNetwork, Job::ReadNote];

    /// The plain word of the job in the report (letters and `-`).
    pub fn code(self) -> &'static str {
        match self {
            Job::Search => "search",
            Job::ChatAccounts => "chat-accounts",
            Job::ChatFiles => "chat-files",
            Job::MailIndex => "mail-index",
            Job::MailSync => "mail-sync",
            Job::Fonts => "fonts",
            Job::KeyboardLayout => "keyboard-layout",
            Job::AddonNetwork => "addon-network",
            Job::ReadNote => "read-note",
        }
    }

    /// What the person is told: which job failed, in the language of the window.
    pub fn sentence(self) -> String {
        match self {
            Job::Search => tr("job-failed-search"),
            Job::ChatAccounts => tr("job-failed-chat-accounts"),
            Job::ChatFiles => tr("job-failed-chat-files"),
            Job::MailIndex => tr("job-failed-mail-index"),
            Job::MailSync => tr("job-failed-mail-sync"),
            Job::Fonts => tr("job-failed-fonts"),
            Job::KeyboardLayout => tr("job-failed-keyboard-layout"),
            Job::AddonNetwork => tr("job-failed-addon-network"),
            Job::ReadNote => tr("job-failed-read-note"),
        }
    }

    /// Does the feature of the job show an error of its own when the job fails (the settings of the chat accounts, the lists of the mail, a chat file that cannot be loaded, a note that cannot be read: the window names it itself)?
    /// Then there is only the report, and no notice that says it a second time.
    pub fn tells_itself(self) -> bool {
        matches!(self, Job::ChatAccounts | Job::ChatFiles | Job::MailIndex | Job::MailSync | Job::ReadNote)
    }

    /// The line of the notice that says how often it happened, for `times` of two or more.
    pub fn times_line(times: u32) -> String {
        tr_args("job-failed-times", &[("count", &times.to_string())])
    }
}

/// What the window is told about one kind of job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub job: Job,
    /// how often it failed in this run
    pub times: u32,
    /// at how many places in the source (each of them has a report of its own)
    pub places: u32,
    /// the first report that could be written
    pub report: Option<PathBuf>,
}

/// What a run needs to write a report: set once by the window ([`enable`]).
pub struct Setup {
    /// the folder of crash reports (CRASH-003)
    pub dir: PathBuf,
    pub version: &'static str,
    pub build: String,
    /// when this run started, seconds since 1970
    pub started: u64,
    /// the home folder of the person, which a message shows as `~`
    pub home: Option<PathBuf>,
    /// the kind of the open view and the line of facts as the window last noted them; it must not block
    pub facts: fn() -> (String, String),
}

struct State {
    places: HashSet<(Job, String)>,
    notes: Vec<Note>,
    /// grows with every change of `notes`
    generation: u64,
}

/// The failures of one run (the process has one, [`enable`]; a test makes its own).
pub struct Failures {
    setup: Setup,
    state: Mutex<State>,
}

impl Failures {
    pub fn new(setup: Setup) -> Failures {
        Failures { setup, state: Mutex::new(State { places: HashSet::new(), notes: Vec::new(), generation: 0 }) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A job failed at `place` (file and line in Shale's source, as `crash_report::clean_place` gives it; none: unknown) with `message`, `now` seconds since 1970. The first
    /// failure of a job at a place writes its report; later ones only count. Returns whether this one wrote a report (the first at its place).
    pub fn record(&self, job: Job, place: Option<&str>, message: &str, now: u64) -> bool {
        let place = place.unwrap_or("unknown");
        let new = {
            let mut state = self.lock();
            let new = state.places.len() < MAX_PLACES && state.places.insert((job, place.to_string()));
            let at = match state.notes.iter().position(|n| n.job == job) {
                Some(at) => at,
                None => {
                    state.notes.push(Note { job, times: 0, places: 0, report: None });
                    state.notes.len() - 1
                }
            };
            let note = &mut state.notes[at];
            note.times = note.times.saturating_add(1);
            note.places += u32::from(new);
            state.generation += 1;
            new
        };
        if new {
            let report = self.write(job, place, message, now);
            let mut state = self.lock();
            if let Some(note) = state.notes.iter_mut().find(|n| n.job == job).filter(|n| n.report.is_none()) {
                note.report = report;
            }
            state.generation += 1;
        }
        new
    }

    /// Write the report of `job` and tell where it is; a report that cannot be written is told on stderr and is none.
    fn write(&self, job: Job, place: &str, message: &str, now: u64) -> Option<PathBuf> {
        let (view, facts) = (self.setup.facts)();
        let parts = Parts { version: self.setup.version, build: &self.setup.build, started: self.setup.started, crashed: now, place, view: &view, facts: &facts, message };
        let report = Report::for_job(&parts, job.code(), self.setup.home.as_deref());
        match crash_report::write_job(&self.setup.dir, &report) {
            Ok(path) => Some(path),
            Err(e) => {
                eprintln!("shale: the report of a failed job could not be written ({e}). It would have said:\n{}", report.render(false));
                None
            }
        }
    }

    /// What changed since the window last looked (`seen` is the number it got the last time, 0 at first): all notes, or none when nothing changed.
    pub fn changes(&self, seen: &mut u64) -> Option<Vec<Note>> {
        let state = self.lock();
        if state.generation == *seen {
            return None;
        }
        *seen = state.generation;
        Some(state.notes.clone())
    }
}

thread_local! {
    /// The place of the last panic of this thread, noted by the panic hook.
    static PLACE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The panic hook calls this in the thread that panics: note `place`. Nothing here blocks or panics.
pub fn note_place(place: String) {
    let _ = PLACE.try_with(|slot| {
        if let Ok(mut slot) = slot.try_borrow_mut() {
            *slot = Some(place);
        }
    });
}

/// The place that [`note_place`] noted for this thread, once.
fn take_place() -> Option<String> {
    PLACE.try_with(|slot| slot.try_borrow_mut().ok().and_then(|mut slot| slot.take())).ok().flatten()
}

static RUN: OnceLock<Failures> = OnceLock::new();

/// The normal window turns the reports on for this run (CRASH-011); once per process.
pub fn enable(setup: Setup) {
    let _ = RUN.set(Failures::new(setup));
}

/// A job of this thread failed with `message`, a panic that was caught (call it right after the panic): write the report of its place, and queue the note for the window.
pub fn failed(job: Job, message: &str) {
    let place = take_place();
    tracing::warn!("{}: {message}", job.code());
    if let Some(run) = RUN.get() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        run.record(job, place.as_deref(), message, now);
    }
}

/// The notes of the run that changed since the window last looked at `seen` (the window keeps the number); none without [`enable`].
pub fn changes(seen: &mut u64) -> Option<Vec<Note>> {
    RUN.get()?.changes(seen)
}

#[cfg(test)]
mod tests;
