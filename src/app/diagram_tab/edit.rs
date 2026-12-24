//! The edits of one open diagram (EXT-349, EXT-353, EXT-355, EXT-356, EXT-367): what was changed since the bytes the diagram was opened with (or last written), the undo and redo steps, and
//! the file the add-on makes of it, which the host has checked. The ops go to the add-on one after the other; **nothing here writes a file**, the window does that with the checked bytes
//! (`src/app/diagram_save.rs`). A save asks for the file once, not at each step.

use super::tab::{DiagramTab, Why};
use crate::extension::diagram::{Built, DiagramError, Edited, Reply, Session};
use crate::scheduler::Retry;
use crate::vault::Stamp;
use serde_json::json;
use shale_source_protocol::EditOp;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The most undo steps (EXT-353).
const MAX_UNDO: usize = 200;

/// How long a save that the window waits for (a close, a switch of the vault, the end of the program) waits for one answer; each call to the add-on has its own limit, which is shorter.
const WAIT_FOR_ADDON: Duration = Duration::from_secs(60);

/// Ops of one page.
#[derive(Clone)]
pub(crate) struct Step {
    pub page: String,
    pub ops: Vec<EditOp>,
}

#[derive(Clone, Copy)]
enum Kind {
    New,
    Undo,
    Redo,
}

pub(crate) struct Doc {
    /// The bytes the file had when it was opened or last written: what a write is checked against.
    pub base: Arc<[u8]>,
    /// The fingerprint of what Shale itself wrote last: any other file is copied to the trash before it is replaced (EXT-357).
    ours: Option<Stamp>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    queue: VecDeque<(Step, Kind)>,
    flight: Option<(Reply<Edited>, Step, Kind)>,
    /// What was applied since `base`, in order.
    log: Vec<Step>,
    building: Option<(Reply<Built>, usize)>,
    built: Option<Built>,
    /// Why the last save or edit did not work, in words.
    pub error: Option<String>,
    pub retry: Retry,
    pub last_edit: Instant,
    /// The item the person selected, and a drag of it that is under way (its start in page units).
    pub selected: Option<String>,
    pub drag: Option<eframe::egui::Pos2>,
}

impl Doc {
    pub(super) fn new(base: Arc<[u8]>) -> Doc {
        Doc {
            base,
            ours: None,
            undo: Vec::new(),
            redo: Vec::new(),
            queue: VecDeque::new(),
            flight: None,
            log: Vec::new(),
            building: None,
            built: None,
            error: None,
            retry: Retry::default(),
            last_edit: crate::scheduler::now(),
            selected: None,
            drag: None,
        }
    }

    pub(crate) fn dirty(&self) -> bool {
        self.flight.is_some() || !self.queue.is_empty() || !self.log.is_empty()
    }

    /// How many changes are not in the file.
    pub(crate) fn unsaved(&self) -> usize {
        self.log.len() + self.queue.len() + usize::from(self.flight.is_some())
    }

    /// No op is on its way.
    fn idle(&self) -> bool {
        self.flight.is_none() && self.queue.is_empty()
    }

    /// A save is on its way or nothing needs one now: the autosave has nothing to do.
    pub(crate) fn waits(&self) -> bool {
        !self.idle() || self.building.is_some()
    }

    /// The checked file that holds every change.
    pub(crate) fn built(&self) -> Option<&Built> {
        self.built.as_ref().filter(|b| self.idle() && b.covered == self.log.len())
    }

    pub(crate) fn base_stamp(&self) -> Stamp {
        Stamp::of_bytes(&self.base)
    }

    /// The file on disk is not one Shale wrote.
    pub(crate) fn foreign_base(&self) -> bool {
        self.ours != Some(self.base_stamp())
    }

    pub(crate) fn can_undo(&self) -> bool {
        self.idle() && !self.undo.is_empty()
    }

    pub(crate) fn can_redo(&self) -> bool {
        self.idle() && !self.redo.is_empty()
    }

    fn push(&mut self, step: Step, kind: Kind) {
        self.queue.push_back((step, kind));
        self.built = None;
        self.last_edit = crate::scheduler::now();
    }

    /// The written file is what the diagram starts from now.
    pub(crate) fn written(&mut self, built: &Built, stamp: Stamp) {
        self.base = Arc::clone(&built.bytes);
        self.ours = Some(stamp);
        self.log.drain(..built.covered.min(self.log.len()));
        self.built = None;
        self.error = None;
        self.retry.clear();
    }

    pub(crate) fn failed(&mut self, why: String) -> bool {
        let new = self.error.as_deref() != Some(why.as_str());
        self.error = Some(why);
        self.retry.failed(self.last_edit, crate::scheduler::now());
        new
    }

    fn send(&mut self, session: &Session) {
        if self.flight.is_some() {
            return;
        }
        if let Some((step, kind)) = self.queue.pop_front() {
            self.flight = Some((session.edit(&step.page, step.ops.clone()), step, kind));
        }
    }

    /// The answer to the op on its way; the page to show again when it changed.
    fn answered(&mut self, result: Result<Edited, DiagramError>) -> Option<String> {
        let (_, step, kind) = self.flight.take()?;
        match result {
            Ok(edited) => {
                self.error = None;
                let back = Step { page: step.page.clone(), ops: edited.inverse };
                match kind {
                    Kind::New => {
                        self.redo.clear();
                        self.undo.push(back);
                    }
                    Kind::Redo => self.undo.push(back),
                    Kind::Undo => self.redo.push(back),
                }
                if self.undo.len() > MAX_UNDO {
                    self.undo.remove(0);
                }
                let page = step.page.clone();
                self.log.push(step);
                Some(page)
            }
            Err(e) => {
                // (the op did not happen: an undo or redo step stays where it was, and what waited behind it is based on it)
                match kind {
                    Kind::Undo => self.undo.push(step),
                    Kind::Redo => self.redo.push(step),
                    Kind::New => {}
                }
                self.queue.clear();
                self.error = Some(e.to_string());
                None
            }
        }
    }

    fn built_answered(&mut self, result: Result<Built, DiagramError>) {
        let Some((_, asked)) = self.building.take() else { return };
        match result {
            Ok(built) if self.idle() && asked == self.log.len() => self.built = Some(built),
            // (changed meanwhile: the next save asks again)
            Ok(_) => {}
            Err(e) => {
                self.failed(e.to_string());
            }
        }
    }

    /// Asks for the file when there is something to save and nothing on its way.
    pub(crate) fn start_build(&mut self, session: &Session) {
        if self.dirty() && self.idle() && self.building.is_none() && self.built().is_none() {
            self.building = Some((session.build(utc_stamp(crate::time::now()), self.foreign_base()), self.log.len()));
        }
    }

    /// Takes in the replies and sends the next op; the pages to show again.
    fn pump(&mut self, session: &Session) -> Option<String> {
        let mut page = None;
        if let Some(result) = self.flight.as_mut().and_then(|f| f.0.poll()) {
            page = self.answered(result);
        }
        self.send(session);
        if let Some(result) = self.building.as_mut().and_then(|b| b.0.poll()) {
            self.built_answered(result);
        }
        page
    }

    /// Waits until the checked file holds every change, or it cannot be made.
    fn settle(&mut self, session: &Session) -> Option<String> {
        let mut page = None;
        loop {
            self.send(session);
            if let Some(flight) = self.flight.as_mut() {
                let result = flight.0.wait(&|| false, WAIT_FOR_ADDON);
                page = self.answered(result).or(page);
                continue;
            }
            if !self.dirty() || self.built().is_some() {
                return page;
            }
            self.start_build(session);
            let Some(building) = self.building.as_mut() else { return page };
            let result = building.0.wait(&|| false, WAIT_FOR_ADDON);
            let failed = result.is_err();
            self.built_answered(result);
            if failed {
                return page;
            }
        }
    }

    /// What goes to the recovery folder (DATA-011, EXT-367): the checked file when it holds every change, else the bytes the edits are based on and the edits.
    pub(crate) fn rescue(&self) -> Vec<(&'static str, Vec<u8>)> {
        if let Some(built) = self.built() {
            return vec![("", built.bytes.to_vec())];
        }
        let waiting = self.flight.iter().map(|f| &f.1).chain(self.queue.iter().map(|q| &q.0));
        let edits: Vec<_> = self.log.iter().chain(waiting).map(|s| json!({"page": s.page, "ops": s.ops})).collect();
        let text = json!({"version": 1, "edits": edits}).to_string();
        vec![("", self.base.to_vec()), (".unsaved-edits.json", text.into_bytes())]
    }
}

/// `modified` of the file (EXT-350): the host's time, as draw.io writes it.
fn utc_stamp(secs: i64) -> String {
    let (y, m, d) = crate::time::civil_from_days(secs.div_euclid(86_400));
    let s = secs.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z", s / 3600, s / 60 % 60, s % 60)
}

impl DiagramTab {
    pub(crate) fn dirty(&self) -> bool {
        self.doc.as_ref().is_some_and(Doc::dirty)
    }

    /// The person's change of the page shown.
    pub(super) fn apply(&mut self, ops: Vec<EditOp>) {
        let (Some(page), Some(doc)) = (self.current.clone(), self.doc.as_mut()) else { return };
        doc.push(Step { page, ops }, Kind::New);
        self.pump_edits();
    }

    pub(super) fn undo(&mut self) {
        let Some(doc) = self.doc.as_mut().filter(|d| d.can_undo()) else { return };
        if let Some(step) = doc.undo.pop() {
            doc.push(step, Kind::Undo);
        }
        self.pump_edits();
    }

    pub(super) fn redo(&mut self) {
        let Some(doc) = self.doc.as_mut().filter(|d| d.can_redo()) else { return };
        if let Some(step) = doc.redo.pop() {
            doc.push(step, Kind::Redo);
        }
        self.pump_edits();
    }

    /// Takes in what the add-on answered about the edits; a page that changed is read again.
    pub(crate) fn pump_edits(&mut self) {
        let (Some(doc), Some(session)) = (self.doc.as_mut(), self.session.as_ref()) else { return };
        if let Some(page) = doc.pump(session) {
            self.page_changed(page);
        }
    }

    /// [`DiagramTab::pump_edits`] until the file is there, for a save that cannot go on without it.
    pub(crate) fn settle_edits(&mut self) {
        let (Some(doc), Some(session)) = (self.doc.as_mut(), self.session.as_ref()) else { return };
        if let Some(page) = doc.settle(session) {
            self.page_changed(page);
        }
    }

    fn page_changed(&mut self, page: String) {
        self.mark_stale(&page);
        if self.current.as_deref() == Some(page.as_str()) {
            self.request_page(page, Why::Reload);
        }
    }
}
