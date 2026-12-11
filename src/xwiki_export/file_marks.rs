//! The push marks of the file list (XWIKI-094, XWIKI-098), worked out from the status file, the rules and a light hash of each chosen note
//! ([`super::status::Light`]) with **nothing heavy on the UI thread**. The window only gathers: the layout of the pages (once per change), the
//! fingerprint of each note's text, and an owned copy of the text of the notes whose fingerprint is not in the cache (after the first run, the edited
//! note). The conversion runs as a quiet task on its own thread with that owned data and a table of the vault's answers to links; when it ends it
//! asks for a repaint once, and the window asks the vault what the table did not know (cheap lookups) and runs the notes that asked once more.
//! Nothing loops on repaints while the task runs. It starts again only when what it came from changed: the vault (a saved edit changes its
//! `generation`), the XWiki settings, or a push or dry run that wrote the status file; at most once a second, and not while a push runs.

use super::plan::{self, Layout};
use super::status::{self, Light, Outcome};
use crate::app::ShaleApp;
use crate::busy::{self, Key};
use crate::push_status::Marks;
use crate::vault_state::XwikiSettings;
use std::sync::Arc;

/// The conversion as a task; housekeeping, so the indicator lists it only when it takes long (JOB-022).
pub(crate) const XWIKI_MARKS: Key = Key::new("xwiki-marks");

/// The fewest seconds between the starts of two runs: a stream of saves makes one run a second, not one per save. Counted on the clock of the
/// window (`ctx.input(|i| i.time)`), which a test sets itself (DEV-130: no test waits for a real second).
const AT_MOST_EVERY: f64 = 1.0;

/// What the marks were worked out from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Basis {
    /// the vault: its id, its scans and its generation
    vault: (u64, u64, u64),
    xwiki: XwikiSettings,
    book_folders: Vec<String>,
    /// bumps when a run wrote the status file
    status: u64,
}

/// A run in progress: its layout and the task that converts.
struct Work {
    basis: Basis,
    layout: Layout,
    job: busy::Job<Outcome>,
    /// how many tasks ran so far for this basis
    round: usize,
}

/// The state of the work, in [`super::job::XwikiState`].
#[derive(Default)]
pub struct MarksState {
    work: Option<Work>,
    /// what the marks in the file list were worked out from
    done: Option<Basis>,
    /// the hash of each note, kept between runs
    light: Light,
    status: u64,
    /// the time of the window when the last run started
    started: Option<f64>,
    epoch: u64,
    /// a test's own clock: while it is set, it is the time, whatever the window says
    #[cfg(test)]
    pub(crate) clock: Option<f64>,
    /// how many runs started (a test counts them)
    #[cfg(test)]
    pub(crate) starts: usize,
}

impl MarksState {
    /// A push or dry run ended: the status file may have changed.
    pub(crate) fn status_changed(&mut self) {
        self.status += 1;
    }

    /// The time now, in seconds, on the clock of the window.
    fn now(&self, ctx: &eframe::egui::Context) -> f64 {
        #[cfg(test)]
        if let Some(t) = self.clock {
            return t;
        }
        ctx.input(|i| i.time)
    }
}

impl ShaleApp {
    /// Every frame (cheap when nothing changed): take what the task made, or start the work again when what it came from changed.
    pub(crate) fn xwiki_marks_tick(&mut self, ctx: &eframe::egui::Context) {
        let Some(want) = self.vault.as_ref().filter(|_| self.vdata.settings.xwiki.enabled).map(|v| Basis {
            vault: v.tree_state(),
            xwiki: self.vdata.settings.xwiki.clone(),
            book_folders: self.vdata.settings.book_folders(),
            status: self.xwiki.marks.status,
        }) else {
            // no vault, or the export is off: nothing to show
            self.xwiki.marks.work = None;
            self.xwiki.marks.done = None;
            if !self.tree.marks.is_empty() {
                self.set_push_marks(Marks::default());
            }
            return;
        };
        if let Some(work) = self.xwiki.marks.work.take() {
            match work.job.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    // the task asks for a repaint when it ends
                    self.xwiki.marks.work = Some(work);
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
                Ok(Err(_)) => {
                    // the task panicked: no marks for this state, and not again until it changes
                    self.xwiki.marks.done = Some(work.basis);
                    self.set_push_marks(Marks::default());
                    return;
                }
                Ok(Ok(outcome)) => {
                    let Some(vault) = self.vault.as_ref() else { return };
                    let more = self.xwiki.marks.light.finish(vault, &work.layout, outcome, work.round);
                    if work.basis == want {
                        match more.and_then(|job| self.spawn_marks_job(ctx, job)) {
                            Some(job) => self.xwiki.marks.work = Some(Work { job, round: work.round + 1, ..work }),
                            None => self.finish_marks(&work.layout, work.basis),
                        }
                        return;
                    }
                    // the vault changed meanwhile: what the task made is in the cache, and the work starts again below
                }
            }
        }
        // a push runs and will say when it is done
        if self.xwiki.marks.done.as_ref() == Some(&want) || self.xwiki.running() {
            return;
        }
        let now = self.xwiki.marks.now(ctx);
        if let Some(wait) = self.xwiki.marks.started.map(|t| AT_MOST_EVERY - (now - t)).filter(|w| *w > 0.0) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
            return;
        }
        self.xwiki.marks.started = Some(now);
        #[cfg(test)]
        {
            self.xwiki.marks.starts += 1;
        }
        let chosen = self.xwiki_choice().chosen.clone();
        let Some(vault) = self.vault.as_ref() else { return };
        let layout = match plan::layout(vault, &want.xwiki, &chosen) {
            Ok(layout) => layout,
            Err(_) => {
                // a target or home folder that cannot be used is said by the settings page: no marks
                self.xwiki.marks.done = Some(want);
                self.set_push_marks(Marks::default());
                return;
            }
        };
        match self.xwiki.marks.light.start(vault, &layout).and_then(|job| self.spawn_marks_job(ctx, job)) {
            Some(job) => self.xwiki.marks.work = Some(Work { basis: want, layout, job, round: 0 }),
            None => self.finish_marks(&layout, want),
        }
    }

    /// Run `job` as a quiet task; the window repaints once when it ends.
    fn spawn_marks_job(&mut self, ctx: &eframe::egui::Context, job: status::Job) -> Option<busy::Job<Outcome>> {
        let notify = ctx.clone();
        self.busy.spawn_quiet(XWIKI_MARKS, "Working out which notes changed since the last push…", move || job.run(), move || notify.request_repaint())
    }

    /// Every note has its hash: work out the marks and show them.
    fn finish_marks(&mut self, layout: &Layout, basis: Basis) {
        let marks = self.vault.as_ref().map(|v| status::marks_from(v, layout, &self.xwiki.marks.light.hashes(layout)).unwrap_or_default());
        self.xwiki.marks.done = Some(basis);
        self.set_push_marks(marks.unwrap_or_default());
    }

    /// Put `marks` into the file list; the rows are made again only when they differ from the ones shown.
    fn set_push_marks(&mut self, mut marks: Marks) {
        marks.epoch = self.tree.marks.epoch;
        if *self.tree.marks != marks {
            self.xwiki.marks.epoch += 1;
            marks.epoch = self.xwiki.marks.epoch;
            self.tree.marks = Arc::new(marks);
        }
    }
}
