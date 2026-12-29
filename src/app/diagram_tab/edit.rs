//! The edits of one open diagram (EXT-349, EXT-353, EXT-355, EXT-356, EXT-367): what was changed since the bytes the diagram was opened with (or last written), the undo and redo steps, and
//! the file the add-on makes of it, which the host has checked. The ops go to the add-on one after the other; **nothing here writes a file**, the window does that with the checked bytes
//! (`src/app/diagram_save.rs`). A save asks for the file once, not at each step.

use super::tab::{DiagramTab, Why};
use crate::extension::diagram::{Built, DiagramError, Edited, Reply, Session};
use crate::i18n::{tr, tr_args};
use crate::scheduler::Retry;
use crate::vault::Stamp;
use shale_source_protocol::validate::Validate;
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
    /// Why the add-on did not take it: it stays in the field until the person changes, applies or drops it.
    pub refused: Option<String>,
}

impl Typing {
    fn changed(&self) -> bool {
        self.original.as_ref() != Some(&self.text)
    }

    fn copy(&self) -> Typing {
        Typing { page: self.page.clone(), id: self.id.clone(), original: self.original.clone(), text: self.text.clone(), refused: self.refused.clone() }
    }

    fn step(&self) -> Step {
        Step { page: self.page.clone(), ops: vec![EditOp::SetText { id: self.id.clone(), text: self.text.clone() }] }
    }
}

/// A step the add-on refuses to apply again, after so many that it took.
pub(crate) type Stopped = Option<(usize, String)>;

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
    Running(Reply<Stopped>),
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
    /// The file is not to be marked as done after a write: it holds something that no other file does, or it may belong to a diagram that is only out of reach.
    pub keep_recovered: bool,
    /// The steps from the recovery folder that could not be applied: they are kept with every later rescue.
    left: Vec<Step>,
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
    /// Texts that were not taken while the field held another one: each comes into the field when it is free.
    aside: VecDeque<Typing>,
    /// The log was taken from the recovery folder and the add-on has not applied it yet.
    restoring: bool,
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
            keep_recovered: false,
            left: Vec::new(),
            error: None,
            retry: Retry::default(),
            last_edit: crate::scheduler::now(),
            selected: None,
            drag: None,
            resizing: None,
            connecting: None,
            typing: None,
            aside: VecDeque::new(),
            restoring: false,
            given: 0,
        }
    }

    /// Something is not in the file: a change, or text in the field that differs from what was there. Such a text never holds back the save of the changes.
    pub(crate) fn dirty(&self) -> bool {
        self.changed() || self.typed().is_some() || !self.aside.is_empty()
    }

    /// Changes that were given to the add-on or wait for it.
    pub(in crate::app) fn changed(&self) -> bool {
        self.flight.is_some() || !self.queue.is_empty() || !self.log.is_empty()
    }

    /// The text in the field, when it differs: the tab is not let go while there is one.
    pub(crate) fn typed(&self) -> Option<&Typing> {
        self.typing.as_ref().filter(|t| t.changed())
    }

    /// How many changes are not in the file.
    pub(crate) fn unsaved(&self) -> usize {
        self.log.len() + self.queue.len() + usize::from(self.flight.is_some()) + usize::from(self.typed().is_some()) + self.aside.len()
    }

    /// Why a text of the person was not taken, while there is one.
    pub(crate) fn refusal(&self) -> Option<&str> {
        self.typing.iter().chain(&self.aside).find_map(|t| t.refused.as_deref())
    }

    /// The texts that are in no change: the field's when it differs, and those that wait for the field.
    fn held_texts(&self) -> impl Iterator<Item = &Typing> {
        self.typed().into_iter().chain(&self.aside)
    }

    /// The same as plain text, for the recovery folder; none when there is no such text.
    pub(crate) fn held_text(&self) -> Option<Vec<u8>> {
        let texts: Vec<&str> = self.held_texts().map(|t| t.text.as_str()).collect();
        (!texts.is_empty()).then(|| texts.join("\n\n").into_bytes())
    }

    /// Into the field when it is free, else behind it.
    fn hold_back(&mut self, text: Typing) {
        self.aside.push_back(text);
        self.next_held();
    }

    fn next_held(&mut self) {
        if self.typing.is_none() {
            self.typing = self.aside.pop_front();
        }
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
        self.flight.is_some() || queued || self.building.is_some() || matches!(self.step, InStep::Due | InStep::Running(_))
    }

    /// The checked file that holds every change.
    pub(crate) fn built(&self) -> Option<&Built> {
        self.built.as_ref().filter(|b| self.idle() && b.covered == self.log.len())
    }

    /// The changes are not yet in a checked file, and one is being made.
    pub(crate) fn checking(&self) -> bool {
        self.building.is_some() || !self.idle()
    }

    /// A save that was asked for is on its way.
    pub(crate) fn saving(&self) -> bool {
        self.want_save && self.changed()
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

    /// The checked file is in another file of the vault: its changes are not written again. The diagram counts as starting from it, so a later change is checked against what is on disk and
    /// becomes another copy, never a write over another version.
    pub(crate) fn copied(&mut self, built: &Built) {
        self.written(built, Stamp::of_bytes(&built.bytes));
        self.ours = None;
    }

    /// Something of the recovery folder is in neither the file nor a change: steps that could not be applied, or a text.
    pub(crate) fn holds_rest(&self) -> bool {
        !self.left.is_empty() || self.held_texts().next().is_some()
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
                let why = e.to_string();
                // (what the step and those behind it would have typed, for the field)
                let new = std::iter::once((&step, kind)).chain(self.queue.iter().map(|(s, k)| (s, *k))).filter(|(_, k)| matches!(k, Kind::New));
                let texts: Vec<Typing> = new.filter_map(|(s, _)| typed_in(s, &why)).collect();
                // (whether the add-on made the op is not known: the session is brought back to `log`. An undo or redo step stays where it was, and what waited behind it is based on it)
                match kind {
                    Kind::Undo => self.undo.push(step),
                    Kind::Redo => self.redo.push(step),
                    Kind::New => {}
                }
                self.notices.push(Notice::Dropped(1 + self.queue.len(), why.clone()));
                texts.into_iter().for_each(|t| self.hold_back(t));
                self.queue.clear();
                self.error = Some(why);
                self.step = InStep::Due;
                Some(page)
            }
        }
    }

    /// The steps from the recovery folder that are not applied, and why: the texts they would have set are shown, and the file that keeps them all is named.
    fn leave_out(&mut self, rest: &[Step], why: &str) {
        if rest.is_empty() {
            return;
        }
        rest.iter().filter_map(|s| typed_in(s, why)).for_each(|t| self.hold_back(t));
        // (before what is left already: a step the add-on refuses comes before one that was never valid)
        self.left.splice(0..0, rest.iter().map(|s| Step { page: s.page.clone(), ops: s.ops.clone() }));
        let file = self.recovered.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
        self.notices.push(Notice::Told(tr_args("diagram-recovered-part", &[("count", rest.len().to_string().as_str()), ("file", file.as_str()), ("why", why)])));
    }

    /// The add-on holds the log, or refuses a step of it.
    fn rebased(&mut self, result: Result<Stopped, DiagramError>) {
        let restoring = std::mem::take(&mut self.restoring);
        let why = match result {
            Ok(None) => {
                self.step = InStep::Yes;
                return;
            }
            // (kept edits: what the add-on took is what there is, and the file in the recovery folder keeps the rest)
            Ok(Some((applied, why))) if restoring => {
                let rest = self.log.split_off(applied.min(self.log.len()));
                self.step = InStep::Yes;
                self.leave_out(&rest, &why);
                return;
            }
            Ok(Some((_, why))) => why,
            Err(e) => {
                self.restoring = restoring;
                e.to_string()
            }
        };
        self.step = InStep::Failed;
        self.lost(why);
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
        self.next_held();
        if let Some(result) = self.flight.as_mut().and_then(|f| f.0.poll()) {
            page = self.answered(result);
        }
        if let InStep::Running(reply) = &mut self.step {
            if let Some(result) = reply.poll() {
                self.rebased(result);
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
    /// beside them when the first file is not them. A change the add-on cannot take, and a text that is in no change, are kept apart from the edits, so that they spoil none.
    pub(crate) fn rescue(&self, abs: &std::path::Path) -> Vec<(&'static str, Vec<u8>)> {
        let waiting = self.flight.iter().map(|f| &f.1).chain(self.queue.iter().map(|q| &q.0));
        let (good, bad): (Vec<&Step>, Vec<&Step>) = waiting.partition(|s| s.ops.iter().all(|o| o.validate().is_ok()));
        let why = tr("diagram-text-not-sent");
        let mut texts: Vec<Typing> = bad.iter().filter_map(|s| typed_in(s, &why)).collect();
        texts.extend(self.held_texts().map(Typing::copy));
        let (long, texts): (Vec<Typing>, Vec<Typing>) = texts.into_iter().partition(|t| t.text.len() > super::recover::MAX_HELD_TEXT);
        let edits = super::recover::text(abs, &self.base, self.log.iter().chain(good).chain(&self.left), &texts, long.len());
        let mut out = vec![("", self.built().map_or_else(|| self.base.to_vec(), |b| b.bytes.to_vec()))];
        if self.built().is_some() {
            out.push((super::recover::BASE, self.base.to_vec()));
        }
        if !long.is_empty() {
            out.push((super::recover::LONG_TEXT, long.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join("\n\n").into_bytes()));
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
        // (long texts are beside that file only, and the original of a diagram that is away may come back)
        self.keep_recovered = offer.away || offer.long_texts > 0;
        self.left.clear();
        self.undo.clear();
        self.redo.clear();
        self.built = None;
        self.step = InStep::Due;
        self.restoring = true;
        self.want_save = true;
        self.last_edit = crate::scheduler::now();
        offer.texts.into_iter().for_each(|t| self.hold_back(t));
        if offer.long_texts > 0 {
            let file = self.recovered.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
            self.notices.push(Notice::Told(tr_args("diagram-recovered-long", &[("file", file.as_str())])));
        }
        self.leave_out(&offer.rest, &offer.why);
    }
}

/// The text a step that is not made would have set, to be shown in the field again.
fn typed_in(step: &Step, why: &str) -> Option<Typing> {
    step.ops.iter().find_map(|op| match op {
        EditOp::SetText { id, text } => Some(Typing { page: step.page.clone(), id: id.clone(), original: None, text: text.clone(), refused: Some(why.to_string()) }),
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
    /// [`Doc::copied`]; the file on disk is looked at again once nothing is held.
    pub(crate) fn copied(&mut self, built: &Built) {
        if let Some(doc) = self.doc.as_mut() {
            doc.copied(built);
        }
        if let Some(session) = &self.session {
            session.written(built);
        }
        (self.watch.opened, self.watch.seen) = (None, None);
    }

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
        let Some(doc) = self.doc.as_mut().filter(|d| takes && d.typing.as_ref().is_some_and(|t| t.refused.is_none())) else { return };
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
