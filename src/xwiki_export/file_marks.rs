//! The push marks of the file list as a background task (XWIKI-094, XWIKI-098): the states are worked out from the status file, the rules and
//! the current hash of each chosen note ([`super::status::marks_of`]), which converts the notes of the home folder. That runs on a thread of its
//! own, never in a frame, and again only when what it came from changed: the vault (an edit that was saved changes its `generation`), the XWiki
//! settings, or a push, dry run or check that wrote the status file. The window keeps the last answer and draws from it.

use crate::app::ShaleApp;
use crate::busy::{self, Key};
use crate::push_status::Marks;
use crate::vault_state::XwikiSettings;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The work of the marks as a task; housekeeping, so the indicator lists it only when it takes long (JOB-022).
pub(crate) const XWIKI_MARKS: Key = Key::new("xwiki-marks");

/// The fewest time between the start of two runs of the work: a stream of saves makes one run a second, not one per save.
const AT_MOST_EVERY: Duration = Duration::from_millis(1000);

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

/// The state of the work, in [`super::job::XwikiState`].
#[derive(Default)]
pub struct MarksState {
    job: Option<(Basis, busy::Job<Result<Marks, String>>)>,
    /// what the marks in the file list were worked out from
    done: Option<Basis>,
    status: u64,
    started: Option<Instant>,
    epoch: u64,
}

impl MarksState {
    /// A push, dry run or check ended: the status file may have changed.
    pub(crate) fn status_changed(&mut self) {
        self.status += 1;
    }
}

impl ShaleApp {
    /// Every frame (cheap): take the marks a finished task made, and start the task again when what it came from changed.
    pub(crate) fn xwiki_marks_tick(&mut self, ctx: &eframe::egui::Context) {
        let Some(want) = self.vault.as_ref().filter(|_| self.vdata.settings.xwiki.enabled).map(|v| Basis {
            vault: v.tree_state(),
            xwiki: self.vdata.settings.xwiki.clone(),
            book_folders: self.vdata.settings.book_folders(),
            status: self.xwiki.marks.status,
        }) else {
            // no vault, or the export is off: nothing to show
            self.xwiki.marks.job = None;
            self.xwiki.marks.done = None;
            if !self.tree.marks.is_empty() {
                self.set_push_marks(Marks::default());
            }
            return;
        };
        if let Some((from, job)) = &self.xwiki.marks.job {
            match job.try_recv() {
                Ok(answer) => {
                    let from = from.clone();
                    self.xwiki.marks.job = None;
                    self.xwiki.marks.done = Some(from.clone());
                    // a task for another vault that was left is dropped
                    if from.vault.0 == want.vault.0 {
                        self.set_push_marks(answer.unwrap_or_else(|_| Ok(Marks::default())).unwrap_or_default());
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(200)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.xwiki.marks.job = None,
            }
        }
        // a push runs and will say when it is done; the work waits for it
        if self.xwiki.marks.job.is_some() || self.xwiki.running() || self.xwiki.marks.done.as_ref() == Some(&want) {
            return;
        }
        if let Some(wait) = self.xwiki.marks.started.and_then(|t| AT_MOST_EVERY.checked_sub(t.elapsed())) {
            ctx.request_repaint_after(wait);
            return;
        }
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        let notify = ctx.clone();
        self.xwiki.marks.started = Some(Instant::now());
        self.xwiki.marks.job = self.busy.spawn_quiet(XWIKI_MARKS, "Working out which notes changed since the last push…", move || super::status::marks_of(&root), move || notify.request_repaint()).map(|j| (want, j));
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
