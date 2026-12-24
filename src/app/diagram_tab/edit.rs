//! The edits of one open diagram (EXT-349, EXT-353, EXT-355, EXT-356, EXT-367): what was changed since the bytes the diagram was opened with (or last written), the undo and redo steps, and
//! the file the add-on makes of it, which the host has checked. The ops go to the add-on one after the other; **nothing here writes a file**, the window does that with the checked bytes
//! (`src/app/diagram_save.rs`). A save asks for the file once, not at each step.

use super::tab::{DiagramTab, Why};
use crate::extension::diagram::{Built, DiagramError, Edited, Reply, Session};
use crate::i18n::tr;
use crate::scheduler::Retry;
use crate::vault::Stamp;
use shale_source_protocol::EditOp;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Instant;

/// The most undo steps (EXT-353).
const MAX_UNDO: usize = 200;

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

/// The text of an item while it is in the field.
pub(crate) struct Typing {
    pub page: String,
    pub id: String,
    /// The text the field began with; none for one that was refused, which is a change whatever it says.
    pub original: Option<String>,
    pub text: String,
    /// The add-on did not take it: it stays in the field until the person changes, applies or drops it.
    pub refused: bool,
}

impl Typing {
    fn changed(&self) -> bool {
        self.original.as_ref() != Some(&self.text)
    }

    fn step(&self) -> Step {
        Step { page: self.page.clone(), ops: vec![EditOp::SetText { id: self.id.clone(), text: self.text.clone() }] }
    }
}

/// Something that happened to the edits, for a message.
pub(crate) enum Notice {
    /// Why something the person asked for is not done, as it is shown.
    Told(String),
    Failed(String),
    /// An edit was refused; it and what waited behind it, so many changes in all, were not made.
    Dropped(usize, String),
}

/// An edit whose outcome is not known to be the same on both sides is mended by opening the session again on `base` and applying `log`: the logs cannot drift.
enum InStep {
    Yes,
    Due,
    Running(Reply<()>),
    Failed,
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
    /// Whether the add-on's session holds what `log` holds.
    step: InStep,
    /// The session was opened again because a built file did not cover the log: a second time is a failure, not a loop.
    resynced: bool,
    /// A save was asked for: the file is built without waiting and written when it is there.
    want_save: bool,
    /// What the window has to tell the person.
    pub notices: Vec<Notice>,
    built: Option<Built>,
    /// Pages to read again once the session holds edits taken from the recovery folder, and the file they came from.
    reread: Vec<String>,
    pub recovered: Option<std::path::PathBuf>,
    /// Why the last save or edit did not work, in words.
    pub error: Option<String>,
    pub retry: Retry,
    pub last_edit: Instant,
    /// The item the person selected, and a drag of it that is under way (its start in page units).
    pub selected: Option<String>,
    pub drag: Option<eframe::egui::Pos2>,
    /// A corner of the selected item that is dragged (in the order of `resize_corners`) and where the drag started.
    pub resizing: Option<(usize, eframe::egui::Pos2)>,
    /// The item a connection starts at, while the other end is not picked.
    pub connecting: Option<String>,
    /// The item whose text is being typed, and the text so far.
    pub typing: Option<Typing>,
    /// How many ids were given.
    given: u64,
}

impl Doc {
    pub(super) fn next_number(&mut self) -> u64 {
        self.given += 1;
        self.given
    }

    pub(super) fn new(base: Arc<[u8]>, ours: Option<Stamp>) -> Doc {
        Doc {
            base,
            ours,
            undo: Vec::new(),
            redo: Vec::new(),
            queue: VecDeque::new(),
            flight: None,
            log: Vec::new(),
            building: None,
            step: InStep::Yes,
            resynced: false,
            want_save: false,
            notices: Vec::new(),
            built: None,
            reread: Vec::new(),
            recovered: None,
            error: None,
            retry: Retry::default(),
            last_edit: crate::scheduler::now(),
            selected: None,
            drag: None,
            resizing: None,
            connecting: None,
            typing: None,
            given: 0,
        }
    }

    /// Something is not in the file: a change, or text in the field that differs from what was there.
    pub(crate) fn dirty(&self) -> bool {
        self.changed() || self.typed().is_some()
    }

    /// Changes that were given to the add-on or wait for it.
    fn changed(&self) -> bool {
        self.flight.is_some() || !self.queue.is_empty() || !self.log.is_empty()
    }

    /// The text in the field, when it differs: a file is not written and the tab not let go while there is one.
    pub(crate) fn typed(&self) -> Option<&Typing> {
        self.typing.as_ref().filter(|t| t.changed())
    }

    /// How many changes are not in the file.
    pub(crate) fn unsaved(&self) -> usize {
        self.log.len() + self.queue.len() + usize::from(self.flight.is_some()) + usize::from(self.typed().is_some())
    }

    /// No op is on its way, and the session holds what the window holds.
    fn idle(&self) -> bool {
        self.flight.is_none() && self.queue.is_empty() && self.in_step()
    }

    pub(crate) fn in_step(&self) -> bool {
        matches!(self.step, InStep::Yes)
    }

    /// A save is on its way or nothing needs one now: the autosave has nothing to do. After a session that could not be brought back the queue waits for the autosave, which tries again
    /// at the times of the retry.
    pub(crate) fn waits(&self) -> bool {
        let queued = !self.queue.is_empty() && !matches!(self.step, InStep::Failed);
        self.flight.is_some() || queued || self.building.is_some() || matches!(self.step, InStep::Due | InStep::Running(_)) || self.typed().is_some()
    }

    /// The checked file that holds every change.
    pub(crate) fn built(&self) -> Option<&Built> {
        self.built.as_ref().filter(|b| self.idle() && self.typed().is_none() && b.covered == self.log.len())
    }

    /// A save that was asked for is on its way.
    pub(crate) fn saving(&self) -> bool {
        self.want_save && self.changed() && self.typed().is_none()
    }

    pub(crate) fn save_wanted(&self) -> bool {
        self.want_save
    }

    pub(crate) fn want_save(&mut self) {
        self.want_save = self.changed();
    }

    pub(crate) fn base_stamp(&self) -> Stamp {
        Stamp::of_bytes(&self.base)
    }

    /// The file on disk is not one Shale wrote.
    pub(crate) fn foreign_base(&self) -> bool {
        self.ours != Some(self.base_stamp())
    }

    #[cfg(test)]
    pub(super) fn failed_to_come_back(&self) -> bool {
        matches!(self.step, InStep::Failed)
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
        self.want_save = false;
        self.error = None;
        self.retry.clear();
    }

    fn lost(&mut self, why: String) {
        if self.failed(why.clone()) {
            self.notices.push(Notice::Failed(why));
        }
    }

    pub(crate) fn failed(&mut self, why: String) -> bool {
        self.want_save = false;
        let new = self.error.as_deref() != Some(why.as_str());
        self.error = Some(why);
        self.retry.failed(self.last_edit, crate::scheduler::now());
        new
    }

    fn send(&mut self, session: &Session) {
        if self.flight.is_some() || !self.in_step() {
            return;
        }
        if let Some((step, kind)) = self.queue.pop_front() {
            self.flight = Some((session.edit(&step.page, step.ops.clone()), step, kind));
        }
    }

    /// The answer to the op on its way; the page to show again when it changed.
    fn answered(&mut self, result: Result<Edited, DiagramError>) -> Option<String> {
        let (_, step, kind) = self.flight.take()?;
        // (what the step would have typed, for the field, should the add-on not take it)
        let would_type = typed_in(&step).filter(|_| matches!(kind, Kind::New));
        match result {
            Ok(edited) => {
                self.error = None;
                // (nothing changed: no step to take back, and what could be done again still can)
                if edited.inverse.is_empty() {
                    return None;
                }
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
                let page = step.page.clone();
                // (whether the add-on made the op is not known: the session is brought back to `log`. An undo or redo step stays where it was, and what waited behind it is based on it)
                match kind {
                    Kind::Undo => self.undo.push(step),
                    Kind::Redo => self.redo.push(step),
                    Kind::New => {}
                }
                self.notices.push(Notice::Dropped(1 + self.queue.len(), e.to_string()));
                if self.typing.is_none() {
                    let waiting = self.queue.iter().filter(|(_, k)| matches!(k, Kind::New)).find_map(|(s, _)| typed_in(s));
                    self.typing = would_type.or(waiting);
                }
                self.queue.clear();
                self.error = Some(e.to_string());
                self.step = InStep::Due;
                Some(page)
            }
        }
    }

    fn built_answered(&mut self, result: Result<Built, DiagramError>) {
        let Some((_, asked)) = self.building.take() else { return };
        match result {
            Ok(built) if self.idle() && asked == self.log.len() => {
                if built.covered == self.log.len() {
                    self.resynced = false;
                    self.built = Some(built);
                } else if std::mem::replace(&mut self.resynced, true) {
                    self.lost(tr("diagram-out-of-step"));
                } else {
                    self.step = InStep::Due;
                }
            }
            // (changed meanwhile: the next save asks again)
            Ok(_) => {}
            Err(e) => self.lost(e.to_string()),
        }
    }

    /// Sends the session what it has to hold, when the two may differ.
    fn resync(&mut self, session: &Session) {
        if matches!(self.step, InStep::Due) && self.flight.is_none() {
            let steps = self.log.iter().map(|s| (s.page.clone(), s.ops.clone())).collect();
            self.step = InStep::Running(session.rebase(Arc::clone(&self.base), steps));
        }
    }

    /// Asks for the file when there is something to save and nothing on its way. A session that could not be brought back is tried again first.
    pub(crate) fn start_build(&mut self, session: &Session) {
        if matches!(self.step, InStep::Failed) {
            self.step = InStep::Due;
            self.resync(session);
        }
        if self.changed() && self.idle() && self.building.is_none() && self.built().is_none() {
            self.building = Some((session.build(utc_stamp(crate::time::now()), self.foreign_base()), self.log.len()));
        }
    }

    /// Takes in the replies and sends the next op; the pages to show again.
    fn pump(&mut self, session: &Session) -> Option<String> {
        let mut page = None;
        if let Some(result) = self.flight.as_mut().and_then(|f| f.0.poll()) {
            page = self.answered(result);
        }
        if let InStep::Running(reply) = &mut self.step {
            match reply.poll() {
                None => {}
                Some(Ok(())) => self.step = InStep::Yes,
                Some(Err(e)) => {
                    self.step = InStep::Failed;
                    self.lost(e.to_string());
                }
            }
        }
        self.resync(session);
        self.send(session);
        if let Some(result) = self.building.as_mut().and_then(|b| b.0.poll()) {
            self.built_answered(result);
        }
        page
    }

    /// What goes to the recovery folder (DATA-011, EXT-367): the checked file when it holds every change, else the bytes the edits are based on; and the edits, with those bytes
    /// beside them when the first file is not them.
    pub(crate) fn rescue(&self, abs: &std::path::Path) -> Vec<(&'static str, Vec<u8>)> {
        let typed = self.typed().map(Typing::step);
        let waiting = self.flight.iter().map(|f| &f.1).chain(self.queue.iter().map(|q| &q.0)).chain(typed.iter());
        let edits = super::recover::text(abs, &self.base, self.log.iter().chain(waiting));
        let mut out = vec![("", self.built().map_or_else(|| self.base.to_vec(), |b| b.bytes.to_vec()))];
        if self.built().is_some() {
            out.push((super::recover::BASE, self.base.to_vec()));
        }
        out.push((super::recover::EDITS, edits));
        out
    }

    /// Takes the edits found in the recovery folder: the session is opened on the bytes they start from and they are applied again, then the diagram is saved. When the file
    /// holds other bytes by now, the save makes a conflict copy (EXT-356).
    pub(super) fn restore(&mut self, offer: super::recover::Offer) {
        self.base = offer.base;
        self.reread = offer.steps.iter().map(|s| s.page.clone()).collect();
        self.log = offer.steps;
        self.recovered = Some(offer.json);
        self.undo.clear();
        self.redo.clear();
        self.built = None;
        self.step = InStep::Due;
        self.want_save = true;
        self.last_edit = crate::scheduler::now();
    }
}

/// The text a dropped step would have set, to be shown in the field again.
fn typed_in(step: &Step) -> Option<Typing> {
    step.ops.iter().find_map(|op| match op {
        EditOp::SetText { id, text } => Some(Typing { page: step.page.clone(), id: id.clone(), original: None, text: text.clone(), refused: true }),
        _ => None,
    })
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

    /// The file is not to be opened again: there are edits, or the session is being brought back.
    pub(super) fn holds_edits(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.dirty() || !d.in_step() || d.typing.is_some())
    }

    /// An edit is accepted: not while the file is on its way to being opened again.
    pub(super) fn takes_edits(&self) -> bool {
        self.watch.reopen.is_none() && self.watch.reading.is_none()
    }

    /// The text in the field becomes a change: before the page is left, the tab closed or anything saved. A text the add-on refused waits for the person.
    pub(crate) fn apply_typed(&mut self) {
        let takes = self.takes_edits();
        let Some(doc) = self.doc.as_mut().filter(|d| takes && d.typing.as_ref().is_some_and(|t| !t.refused)) else { return };
        let Some(typing) = doc.typing.take() else { return };
        if typing.changed() {
            doc.push(typing.step(), Kind::New);
            self.pump_edits();
        }
    }

    /// Before another page is shown: the text is applied to its own page, and what names an item of the page left is let go (ids are unique on a page only).
    pub(super) fn leave_page(&mut self) {
        self.apply_typed();
        if let Some(doc) = self.doc.as_mut() {
            doc.selected = None;
            doc.drag = None;
            doc.resizing = None;
            doc.connecting = None;
        }
    }

    /// The person's change of the page shown.
    pub(super) fn apply(&mut self, ops: Vec<EditOp>) {
        if !self.takes_edits() {
            return;
        }
        let (Some(page), Some(doc)) = (self.current.clone(), self.doc.as_mut()) else { return };
        doc.push(Step { page, ops }, Kind::New);
        self.pump_edits();
    }

    pub(super) fn undo(&mut self) {
        let takes = self.takes_edits();
        let Some(doc) = self.doc.as_mut().filter(|d| takes && d.can_undo()) else { return };
        if let Some(step) = doc.undo.pop() {
            doc.push(step, Kind::Undo);
        }
        self.pump_edits();
    }

    pub(super) fn redo(&mut self) {
        let takes = self.takes_edits();
        let Some(doc) = self.doc.as_mut().filter(|d| takes && d.can_redo()) else { return };
        if let Some(step) = doc.redo.pop() {
            doc.push(step, Kind::Redo);
        }
        self.pump_edits();
    }

    /// Takes in what the add-on answered about the edits; a page that changed is read again.
    pub(crate) fn pump_edits(&mut self) {
        let (Some(doc), Some(session)) = (self.doc.as_mut(), self.session.as_ref()) else { return };
        let changed = doc.pump(session);
        let mut pages = if doc.in_step() { std::mem::take(&mut doc.reread) } else { Vec::new() };
        pages.extend(changed);
        pages.dedup();
        for page in pages {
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
