//! The push marks of the file list (XWIKI-094, XWIKI-098): worked out from the status file, the rules and a light hash of each chosen note
//! ([`super::status::Light`]) **from the vault that is open**: no scan, no thread and no copy of the vault. The work is cheap by design: the
//! notes the rules choose are the window's cached choice (`xwiki_choice`), a note is converted only when its own text changed (or the layout of
//! the pages did), no attachment is read and no diagram is drawn. What is left is spread over frames with a time budget, so a first run over a
//! big vault never stalls one. It starts again only when what it came from changed: the vault (a saved edit changes its `generation`), the XWiki
//! settings, or a push or dry run that wrote the status file; and at most once a second.

use super::plan::{self, Layout};
use super::status::{self, Light};
use crate::app::ShaleApp;
use crate::push_status::Marks;
use crate::vault_state::XwikiSettings;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The fewest time between the starts of two runs: a stream of saves makes one run a second, not one per save.
const AT_MOST_EVERY: Duration = Duration::from_millis(1000);

/// How long one frame may work on the notes.
const BUDGET: Duration = Duration::from_millis(4);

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

/// A run in progress: the notes it has converted so far.
struct Work {
    basis: Basis,
    layout: Layout,
    next: usize,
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
    started: Option<Instant>,
    epoch: u64,
}

impl MarksState {
    /// A push or dry run ended: the status file may have changed.
    pub(crate) fn status_changed(&mut self) {
        self.status += 1;
    }
}

impl ShaleApp {
    /// Every frame (cheap when nothing changed): carry on with the marks, or start them again when what they came from changed.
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
        // a push runs and will say when it is done
        if self.xwiki.marks.done.as_ref() == Some(&want) || self.xwiki.running() {
            return;
        }
        if self.xwiki.marks.work.as_ref().is_none_or(|w| w.basis != want) {
            if let Some(wait) = self.xwiki.marks.started.and_then(|t| AT_MOST_EVERY.checked_sub(t.elapsed())) {
                ctx.request_repaint_after(wait);
                return;
            }
            self.xwiki.marks.started = Some(Instant::now());
            let chosen = self.xwiki_choice().chosen.clone();
            let Some(vault) = self.vault.as_ref() else { return };
            match plan::layout(vault, &want.xwiki, &chosen) {
                Ok(layout) => {
                    self.xwiki.marks.light.begin(&layout);
                    self.xwiki.marks.work = Some(Work { basis: want, layout, next: 0 });
                }
                Err(_) => {
                    // a target or home folder that cannot be used is said by the settings page: no marks
                    self.xwiki.marks.work = None;
                    self.xwiki.marks.done = Some(want);
                    self.set_push_marks(Marks::default());
                    return;
                }
            }
        }
        let marks = &mut self.xwiki.marks;
        let (Some(vault), Some(work)) = (self.vault.as_ref(), marks.work.as_mut()) else { return };
        let deadline = Instant::now() + BUDGET;
        if !marks.light.step(vault, &work.layout, &mut work.next, || Instant::now() >= deadline) {
            ctx.request_repaint();
            return;
        }
        let result = status::marks_from(vault, &work.layout, &marks.light.hashes(&work.layout));
        marks.done = marks.work.take().map(|w| w.basis);
        self.set_push_marks(result.unwrap_or_default());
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
