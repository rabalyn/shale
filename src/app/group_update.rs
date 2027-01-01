//! The update of the group blocks in the window (PPL-044 to PPL-046, #1314). A save of a note of an address book is looked at: the
//! note as it was on disk before the save and as saved say whether a group's members or a person really changed (PPL-044). The
//! notes that hold a block of an affected group are found by the vault's backlinks (never a scan). A note that is open gets the change in
//! its buffer as one undo step and is saved as usual; the closed ones are read, changed and written once each by a background job
//! (JOB-*), and the vault's index and the file history are told of each write. The decisions are `people::groups`; this is the window's part.

use super::ShaleApp;
use crate::busy::{self, Key};
use crate::git::TreeGuard;
use crate::git::TreeLock;
use crate::people::groups::markers::Words;
use crate::people::groups::{model, seen, update, Change};
use crate::scheduler;
use crate::vault::rel_to_string;
use eframe::egui;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The update of the closed notes as a task (JOB-025): housekeeping that is over in a moment, so the indicator lists it only after 2 seconds.
pub(crate) const GROUP_UPDATE: Key = Key::new("group-update");

/// How long the job waits for the tree lock of a sync before it gives up and says so.
const TREE_WAIT: Duration = Duration::from_secs(30);

/// A save waiting to be looked at.
struct Saved {
    rel: PathBuf,
    /// the note as it was on disk before the save
    before: String,
    /// the note as saved
    after: String,
}

/// How long a group note must rest before its members are compared while it is still the note in front (PPL-073).
pub(crate) const GROUP_QUIET: Duration = Duration::from_secs(10);

/// A group note that is being typed in (PPL-073): the note as it was before the first of these saves, and when the last one was.
struct Typing {
    /// the vault the note is in: an entry of another vault is dropped
    uid: u64,
    rel: PathBuf,
    before: String,
    at: Instant,
}

/// The closed notes of one change, to be updated by the job.
#[derive(Clone)]
struct Batch {
    /// the vault the notes are in, set when the batch is made: the job uses only this folder, so a batch never writes into another vault (#1431)
    root: PathBuf,
    /// the texts of that vault that Shale's reading failed on, shared with it: a note that holds one is not written over, whoever runs the batch (DATA-034)
    failed: crate::vault::FailedTexts,
    plans: Vec<update::NotePlan>,
    date: String,
    words: Words,
    /// the run in `groups-seen.json` that ends when this batch does (PPL-050)
    run: u64,
}

/// A note that is to get the markers of a group, as told when it was not done: where, which note and the groups whose blocks it holds (#1431).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Left {
    pub(crate) root: PathBuf,
    pub(crate) rel: PathBuf,
    pub(crate) groups: Vec<PathBuf>,
}

impl Batch {
    /// Every note of the batch, as [`Left`] for the case that it is not done.
    fn left(&self) -> Vec<Left> {
        self.plans.iter().map(|p| Left { root: self.root.clone(), rel: p.rel.clone(), groups: p.changes.iter().map(|c| c.group.clone()).collect() }).collect()
    }
}

/// What a job and the window that may stop it share (#1431). The job writes a note only while it holds this lock and `stopped` is false; the window
/// sets `stopped` under the same lock. So a write that began is over before `stop` returns, and none begins after: whoever leaves the vault (and lets go of
/// its lock, ADR-0003) is sure that the job writes nothing more. A write is one replace of one note, so the wait for the lock is short.
#[derive(Default)]
pub(crate) struct Gate(Mutex<GateState>);

#[derive(Default)]
struct GateState {
    stopped: bool,
    /// the notes the job has written
    written: Vec<PathBuf>,
}

impl Gate {
    fn state(&self) -> MutexGuard<'_, GateState> {
        // flags and a list that are only ever pushed to: a poisoned lock still holds a true answer
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// No write begins from now on. The notes written until now.
    fn stop(&self) -> Vec<PathBuf> {
        let mut state = self.state();
        state.stopped = true;
        state.written.clone()
    }
}

/// The job that runs: what the window needs to take its result in, or to stop it.
struct Running {
    job: busy::Job<Result<update::Done, String>>,
    /// what the job was given: what it has not done is planned again after a move (VAULT-077)
    batch: Batch,
    root: PathBuf,
    notes: Vec<Left>,
    gate: Arc<Gate>,
    run: u64,
}

/// Why a note was not written when the job was stopped.
const STOPPED: &str = "the vault was being left";

/// How many notes the jobs read and wrote, for the tests that count work (DEV-130).
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Totals {
    pub read: usize,
    pub written: usize,
}

/// The state of the group updates of the window: a small sub-state instead of more fields on `ShaleApp`.
#[derive(Default)]
pub struct GroupWatch {
    pub(crate) seen: super::group_seen::Watch,
    saved: Vec<Saved>,
    typing: Vec<Typing>,
    /// the update changes a buffer itself: that save is no change of a person or a group
    quiet: bool,
    waiting: VecDeque<Batch>,
    job: Option<Running>,
    #[cfg(test)]
    pub(crate) totals: Totals,
}

impl GroupWatch {
    /// The save of `rel` is done: `before` (from [`ShaleApp::groups_before_save`]) and the text as saved wait for [`ShaleApp::groups_saved`].
    pub(super) fn note_saved(&mut self, rel: &Path, before: String, after: String) {
        self.saved.push(Saved { rel: rel.to_path_buf(), before, after });
    }

    /// Whether `rel` is a group note that is still being typed in: nothing is compared with it yet (PPL-073).
    pub(super) fn typing(&self, rel: &Path) -> bool {
        self.typing.iter().any(|t| t.rel == rel)
    }

    /// The saves and the batches that wait name the notes they write: they follow a move.
    pub(super) fn moved(&mut self, remap: &dyn Fn(&Path) -> Option<PathBuf>) {
        let saved = self.saved.iter_mut().map(|s| &mut s.rel);
        let typing = self.typing.iter_mut().map(|t| &mut t.rel);
        for rel in saved.chain(typing).chain(self.waiting.iter_mut().flat_map(|b| b.plans.iter_mut().map(|p| &mut p.rel))) {
            if let Some(to) = remap(rel) {
                *rel = to;
            }
        }
    }

    /// A job runs or a batch waits for one: the tests wait for it (DEV-041), and leaving the vault waits for it (#1431).
    pub fn running(&self) -> bool {
        self.job.is_some() || !self.waiting.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn job_started(&self) -> bool {
        self.job.is_some()
    }

    /// The update runs, or notes are still to be looked at (DEV-041).
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.running() || self.seen.looking()
    }
}

#[cfg(test)]
thread_local! {
    static LAST_BATCH_TREE_WAIT: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
}

/// The job: every note of the batch read, changed and written once, while the tree lock keeps a sync out. A note is replaced only if it still holds
/// the bytes that were read (`vault::replace_note_file`): another program that saved it in between is kept, and the note is read again (#1430).
/// It works in the batch's own vault (#1431) and waits at most `wait` for the tree lock. A note is written only while `gate` allows it, and when `until`
/// is given, none is begun after that moment; a note it does not write is reported as failed, so the caller knows which are left.
fn run_batch(tree: &TreeLock, wait: Duration, batch: &Batch, gate: &Gate, until: Option<Instant>) -> Result<update::Done, String> {
    let root = batch.root.as_path();
    #[cfg(test)]
    LAST_BATCH_TREE_WAIT.set(Some(wait));
    let Some(held) = tree.hold_for(wait) else { return Err("the sync was still changing files".to_string()) };
    // a note in another encoding is read and written back in it, as everywhere (EDIT-315); the bytes that were read are what the write checks against
    let reads = std::cell::RefCell::new(std::collections::HashMap::new());
    let mut read = |rel: &Path| {
        // looked at before each read, so a large batch on the window's thread does not go on reading after the bound
        if until.is_some_and(|end| scheduler::now() >= end) {
            return Err(STOPPED.to_string());
        }
        let note = crate::vault::read_note_bytes(&root.join(rel)).map_err(|e| e.to_string())?;
        // a note that Shale's reading failed on is not written over (DATA-034): it is told as failed, and the other notes of the batch go on
        batch.failed.refuse(&rel_to_string(rel), &note.text)?;
        reads.borrow_mut().insert(rel.to_path_buf(), (note.bytes, note.form));
        Ok(note.text)
    };
    let mut write = |rel: &Path, text: &str| {
        let reads = reads.borrow();
        let (bytes, set) = reads.get(rel).ok_or_else(|| "the note was not read".to_string())?;
        // the check and the write happen under the lock of the gate: `Gate::stop` waits for a write that began and keeps every later one out
        let mut state = gate.state();
        if state.stopped {
            return Err(STOPPED.to_string());
        }
        match crate::vault::replace_note_file(&held, root, rel, bytes, text, *set).map_err(|e| e.to_string())? {
            crate::vault::NoteWrite::Written => {
                state.written.push(rel.to_path_buf());
                Ok(update::Wrote::Done)
            }
            crate::vault::NoteWrite::Changed => Ok(update::Wrote::Changed),
        }
    };
    Ok(update::run(&batch.plans, &batch.date, &batch.words, &mut read, &mut write))
}

/// The first notes named in a message, and how many more there are (#1431): `“A.md”, “B.md” and 3 more`.
/// How many notes a message names.
const SHOWN: usize = 5;

fn names(left: &[Left]) -> String {
    let mut list: Vec<String> = left.iter().take(SHOWN).map(|l| format!("“{}”", rel_to_string(&l.rel))).collect();
    if left.len() > SHOWN {
        list.push(crate::i18n::tr_args("group-update-more", &[("n", (left.len() - SHOWN).to_string().as_str())]));
    }
    list.join(", ")
}

/// The notes of `all` whose path is one of `rels`.
fn pick(all: &[Left], rels: impl Iterator<Item = PathBuf>) -> Vec<Left> {
    let rels: Vec<PathBuf> = rels.collect();
    all.iter().filter(|l| rels.contains(&l.rel)).cloned().collect()
}

impl ShaleApp {
    /// Before a save of the buffer of `rel`: what the note holds on disk now, when the save may change a person or a group (PPL-044): a
    /// dirty note of an address book. Nothing for a save that the update itself makes, and for a note that is new (no change of anything).
    pub(super) fn groups_before_save(&self, rel: &Path) -> Option<String> {
        let v = self.vault.as_ref().filter(|_| !self.history.groups.quiet)?;
        self.notes.get(rel).filter(|d| d.dirty && d.unreadable.is_none())?;
        crate::people::books::in_books(rel, &self.vdata.settings.book_folders()).then_some(())?;
        crate::vault::read_note_file(&v.abs(rel)).ok().map(|(text, _)| text)
    }

    /// Look at the saves since the last time (PPL-044): what really changed starts the update of the blocks. The comparison is the one of
    /// a change from elsewhere (PPL-047), so a save and the scan that finds it mark once.
    pub(super) fn groups_saved(&mut self, tree: &TreeGuard) {
        if self.history.groups.saved.is_empty() {
            return;
        }
        // one look per note: the note before the first save, and as the last one left it
        let mut saved: Vec<Saved> = vec![];
        for s in std::mem::take(&mut self.history.groups.saved) {
            match saved.iter_mut().find(|o| o.rel == s.rel) {
                Some(o) => o.after = s.after,
                None => saved.push(s),
            }
        }
        saved.retain(|s| s.before != s.after);
        let saved = saved.into_iter().filter_map(|s| self.groups_hold_typed(s)).map(|s| (s.rel, s.before, s.after)).collect();
        self.groups_look_saved(tree, saved);
    }

    /// The save of a group note that is in front waits until the typing is over (PPL-073): none then. The record of the note is the old one
    /// until it is compared, so nothing is lost when Shale ends in between (PPL-048); without a record to write to, it is compared at once.
    fn groups_hold_typed(&mut self, saved: Saved) -> Option<Saved> {
        let uid = self.vault.as_ref()?.uid;
        if let Some(t) = self.history.groups.typing.iter_mut().find(|t| t.uid == uid && t.rel == saved.rel) {
            t.at = scheduler::now();
            return None;
        }
        let group = [&saved.before, &saved.after].into_iter().any(|text| seen::state_of(text).members.is_some());
        if !group || self.current_path().as_ref() != Some(&saved.rel) || !self.groups_recording() {
            return Some(saved);
        }
        self.history.groups.typing.push(Typing { uid, rel: saved.rel, before: saved.before, at: scheduler::now() });
        None
    }

    /// Compare the group notes whose typing is over (PPL-073): the note was left, or it rests since [`GROUP_QUIET`] with every new member
    /// a person that there is; `all` of them when the vault is left.
    pub(crate) fn groups_typing_over(&mut self, tree: &TreeGuard, all: bool) {
        let Some(uid) = self.vault.as_ref().map(|v| v.uid) else { return };
        self.history.groups.typing.retain(|t| t.uid == uid);
        let now = scheduler::now();
        // (a buffer that could not be saved is not what is on disk: it stays held, also when all are asked for)
        let unsaved = |rel: &Path| self.notes.get(rel).is_some_and(|d| d.dirty);
        let over: Vec<bool> = self.history.groups.typing.iter().map(|t| !unsaved(&t.rel) && (all || self.typing_is_over(t, now))).collect();
        if !over.contains(&true) {
            return;
        }
        let mut over = over.into_iter();
        let (done, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.history.groups.typing).into_iter().partition(|_| over.next() == Some(true));
        self.history.groups.typing = kept;
        let Some(v) = self.vault.as_ref() else { return };
        // (a note that is gone is seen by the look for gone notes)
        let saved = done.into_iter().filter_map(|t| v.notes.get(&t.rel).map(|n| (t.rel, t.before, n.text.clone()))).collect();
        self.groups_look_saved(tree, saved);
    }

    fn typing_is_over(&self, t: &Typing, now: Instant) -> bool {
        if self.current_path().as_ref() != Some(&t.rel) {
            return true;
        }
        now.saturating_duration_since(t.at) >= GROUP_QUIET && self.members_are_whole(t)
    }

    /// Every member that was not written before is a person that there is: a half-typed name is not.
    fn members_are_whole(&self, t: &Typing) -> bool {
        let Some(v) = self.vault.as_ref() else { return false };
        let Some(note) = v.notes.get(&t.rel) else { return true };
        let books = self.vdata.settings.book_folders();
        let had = seen::state_of(&t.before).members.unwrap_or_default();
        seen::state_of(&note.text).members.unwrap_or_default().iter().filter(|m| !had.contains(m)).all(|m| model::member_person(v, &books, &t.rel, m).is_some())
    }

    /// Something happens to the files of the vault (a leave, a switch): the group notes that are still held are compared first (PPL-073).
    /// The lock is not waited for: without it the record keeps the old state (PPL-048).
    pub(crate) fn groups_compare_held(&mut self) {
        if self.history.groups.typing.is_empty() {
            return;
        }
        if let Some(tree) = self.sync.tree.try_hold() {
            self.groups_typing_over(&tree, true);
        }
    }

    /// Ask for the frame at which a resting group note is compared, and compare the ones whose typing is over.
    fn groups_typing_tick(&mut self, ctx: &egui::Context) {
        if self.history.groups.typing.is_empty() || self.sync.running() {
            return;
        }
        let now = scheduler::now();
        if let Some(wait) = self.history.groups.typing.iter().filter_map(|t| GROUP_QUIET.checked_sub(now.saturating_duration_since(t.at))).min() {
            ctx.request_repaint_after(wait);
        }
        let Some(tree) = self.try_hold_sync_tree_or_wake(Some(ctx.clone())) else { return };
        self.groups_typing_over(&tree, false);
    }

    /// Update the blocks for `changes` (PPL-045, PPL-046): the open notes now, in their buffers, the closed ones by the job.
    pub(super) fn groups_update(&mut self, tree: &TreeGuard, changes: &[Change], run: u64) {
        let Some(v) = self.vault.as_ref() else { return };
        // a note that Shale could not read (an error in Shale) is not written by the update of the lists: its file is not changed (DATA-034)
        let plans: Vec<_> = update::plan(v, &self.vdata.settings.book_folders(), changes).into_iter().filter(|p| !v.read_failed(&p.rel)).collect();
        if plans.is_empty() {
            self.groups_commit(run);
            return;
        }
        let (root, failed) = (v.root.clone(), v.failed_texts());
        let (date, words) = (crate::today::today_string(), Words::current());
        let (open, closed): (Vec<_>, Vec<_>) = plans.into_iter().partition(|p| self.notes.contains_key(&p.rel));
        for plan in &open {
            self.groups_edit_buffer(tree, plan, &date, &words);
        }
        if closed.is_empty() {
            self.groups_commit(run);
        } else {
            self.history.groups.waiting.push_back(Batch { root, failed, plans: closed, date, words, run });
        }
    }

    /// The change in the buffer of an open note as one undo step; the note is saved as usual (PPL-046). A buffer with nothing to change is left alone.
    /// This runs inside the save of a person or group note, which may be the flush of the buffers or the autosave: both hold the tree lock, which is not
    /// re-entrant, so the buffer is saved here by `save_note` under the lock of the save that called, and never by `change_note`, which would wait for the
    /// lock it is under until the wait is over and change nothing (#1431).
    fn groups_edit_buffer(&mut self, tree: &TreeGuard, plan: &update::NotePlan, date: &str, words: &Words) {
        let rel = plan.rel.clone();
        let Some(before) = self.notes.get(&rel).filter(|d| d.unreadable.is_none()).map(|d| d.text.to_string()) else { return };
        let Some(new) = plan.apply(&before, date, words) else { return };
        self.undo.of(&rel).checkpoint(&before);
        if let Some(doc) = self.notes.get_mut(&rel) {
            doc.text = new.clone().into();
            doc.dirty = true;
            doc.last_edit = crate::scheduler::now();
        }
        if let Some(v) = self.vault.as_mut() {
            v.set_note_text(&rel, &new);
        }
        self.history.groups.quiet = true;
        self.save_note(tree, &rel);
        self.history.groups.quiet = false;
        if let Some(after) = self.notes.get(&rel).map(|d| d.text.to_string()) {
            self.undo.of(&rel).checkpoint(&after);
        }
    }

    /// Every frame: tell the views the address books, take a finished job, start the next batch.
    pub(crate) fn groups_tick(&mut self, ctx: &egui::Context) {
        // the card of a person is drawn far from the settings: it learns the address books here (PPL-040)
        model::set_books(&self.vdata.settings.book_folders());
        self.groups_typing_tick(ctx);
        self.groups_seen_tick(ctx);
        // a calendar that has loaded writes its replies into the meeting notes (TPL-097)
        self.replies_tick(ctx);
        // a link to a calendar event that waited for its calendar, and the words of its tooltip (CAL-056)
        self.event_links_tick(ctx);
        // (after a move that ended without the lock the waiting batches still name the old paths: VAULT-077)
        self.settle_retry();
        // (nor while the source folders move: the job would wait for the lock with paths that are old by the time it has it)
        if !self.groups_collect(ctx) || self.moves_unfollowed() || self.addons_move.running() {
            return;
        }
        let Some(open) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        // while a move holds the files a batch would name notes that are on their way (VAULT-072)
        if self.move_job.holds_tree() {
            return;
        }
        let Some(batch) = self.history.groups.waiting.pop_front() else { return };
        if batch.root != open {
            // a batch is made for the vault it was made in and is never run in another (#1431)
            self.groups_tell_left(&batch.left());
            ctx.request_repaint();
            return;
        }
        let (tree, repaint, job_batch, gate) = (self.sync.tree.clone(), ctx.clone(), batch.clone(), Arc::new(Gate::default()));
        let job_gate = gate.clone();
        let job = self.busy.spawn_quiet(GROUP_UPDATE, "Updating the group lists in the notes…", move || run_batch(&tree, TREE_WAIT, &job_batch, &job_gate, None), move || repaint.request_repaint());
        match job {
            Some(job) => self.history.groups.job = Some(Running { job, root: batch.root.clone(), notes: batch.left(), gate, run: batch.run, batch }),
            None => self.history.groups.waiting.push_front(batch), // the task is still listed: the next frame tries again
        }
    }

    /// Take in the job's result when it has ended; false while it runs. The result goes into the index, the history and the buffers only when the job
    /// worked in the open vault (#1431); a failure of the whole batch names its notes.
    fn groups_collect(&mut self, ctx: &egui::Context) -> bool {
        let Some(running) = &self.history.groups.job else { return true };
        let r = match running.job.try_recv() {
            Ok(r) => r.and_then(|inner| inner),
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(200));
                return false;
            }
            Err(TryRecvError::Disconnected) => Err("the update of the group lists stopped unexpectedly".to_string()),
        };
        let Some(running) = self.history.groups.job.take() else { return true };
        match r {
            Ok(done) if self.vault.as_ref().is_some_and(|v| v.root == running.root) => self.groups_finish(done),
            Ok(_) => {}
            // told, so not tried again (PPL-050)
            Err(e) => {
                let text = crate::i18n::tr_args("group-update-failed", &[("why", e.as_str()), ("notes", names(&running.notes).as_str())]);
                self.say_left(text, &running.notes);
            }
        }
        if self.vault.as_ref().is_some_and(|v| v.root == running.root) {
            self.groups_commit(running.run);
        }
        true
    }

    /// What the job wrote goes into the vault's index and the file history; a buffer opened meanwhile takes the new text.
    fn groups_finish(&mut self, done: update::Done) {
        for (rel, why) in self.groups_apply(done) {
            self.toast_note(crate::i18n::tr_args("group-update-note-failed", &[("name", rel_to_string(&rel).as_str()), ("why", why.as_str())]), rel.to_path_buf());
        }
    }

    /// [`Self::groups_finish`] without the messages: the notes that failed, with the reason. A buffer that is the only copy of its text is held by
    /// [`ShaleApp::hold_on_to_only_copy`].
    pub(super) fn groups_apply(&mut self, done: update::Done) -> Vec<(PathBuf, String)> {
        #[cfg(test)]
        {
            self.history.groups.totals.read += done.read;
            self.history.groups.totals.written += done.written.len();
        }
        for (rel, text) in &done.written {
            if let Some(v) = self.vault.as_mut() {
                v.index_written(rel, text);
            }
            self.history.note_saved(rel);
            self.hold_on_to_only_copy(rel);
            if let Some(doc) = self.notes.get_mut(rel).filter(|d| !d.dirty) {
                doc.reload_dropping_edits(text.clone(), None);
            }
        }
        done.failed
    }

    /// Say `text`, which names the notes of `left`: each name is a link when they are notes of the open vault.
    fn say_left(&mut self, text: String, left: &[Left]) {
        let mut message = crate::messages::Message::new(text);
        let here = self.vault.as_ref().map(|v| v.root.as_path());
        for l in left.iter().take(SHOWN).filter(|l| here == Some(l.root.as_path())) {
            message = message.link(rel_to_string(&l.rel), crate::messages::Target::Note(l.rel.clone()));
        }
        self.say(message);
    }

    /// Tell that these notes did not get their markers (the vault name, the first notes, and what to do).
    pub(crate) fn groups_tell_left(&mut self, left: &[Left]) {
        let Some(first) = left.first() else { return };
        let vault = self.cfg.vaults.label_of(&first.root);
        let text = crate::i18n::tr_args("group-update-left", &[("vault", vault.as_str()), ("notes", names(left).as_str())]);
        self.say_left(text, left);
    }

    /// Whether the vault may not be left yet: a job runs or a batch waits (#1431).
    pub(crate) fn groups_pending(&self) -> bool {
        self.history.groups.running()
    }

    /// Before a move (VAULT-077), under the hold of a move of the window or before the job of the source folders takes the lock: a running job is stopped, what it has written is taken in while the paths still hold, and what it has not done waits
    /// again, for [`Self::groups_moved`].
    pub(crate) fn groups_before_move(&mut self) {
        let open = self.vault.as_ref().map(|v| v.root.clone());
        // (a job of another vault is not stopped: a move here changes none of its paths)
        let Some(running) = self.history.groups.job.take_if(|r| open.as_ref() == Some(&r.root)) else { return };
        let written = running.gate.stop();
        let mut batch = running.batch;
        let texts = written.iter().filter_map(|rel| crate::vault::read_note_bytes(&batch.root.join(rel)).ok().map(|n| (rel.clone(), n.text))).collect();
        self.groups_apply(update::Done { written: texts, ..update::Done::default() });
        batch.plans.retain(|p| !written.contains(&p.rel));
        if batch.plans.is_empty() {
            self.groups_commit(batch.run);
        } else {
            self.history.groups.waiting.push_front(batch);
        }
    }

    /// After a move, under its hold (VAULT-077): the updates that wait are planned again from their changes with the new paths, so that they reach the notes where
    /// they are now and the groups and people under their new names.
    pub(crate) fn groups_moved(&mut self, tree: &TreeGuard, remap: &dyn Fn(&Path) -> Option<PathBuf>) {
        let open = self.vault.as_ref().map(|v| v.root.clone());
        for batch in std::mem::take(&mut self.history.groups.waiting) {
            if open.as_ref() != Some(&batch.root) {
                self.history.groups.waiting.push_back(batch);
                continue;
            }
            let mut changes: Vec<Change> = Vec::new();
            for change in batch.plans.into_iter().flat_map(|p| p.changes) {
                if !changes.contains(&change) {
                    changes.push(change);
                }
            }
            for change in &mut changes {
                change.moved(remap);
            }
            self.groups_update(tree, &changes, batch.run);
        }
    }

    /// Finish the updates that are left, here and now, before the vault is let go of: a running job is waited for, the batches that wait are run on this
    /// thread, all within ONE bound, the wait for the tree lock (`sync.tree_wait`, else `tree_wait`; the caller must not hold the tree lock, which is not
    /// re-entrant, and git is not run). What is not done by then is returned: the job is stopped (`Gate::stop`), so it writes nothing after this returns, and
    /// the batches that did not start are dropped. The window is held for at most that bound; the leaves wait for the updates without freezing first, so
    /// this is a last net (#1431).
    pub(crate) fn groups_finish_now(&mut self) -> Vec<Left> {
        let end = scheduler::now() + self.sync.tree_wait.unwrap_or(self.tree_wait);
        // a move of the source folders that the window has not followed yet (the program ends while it runs) is waited for first (VAULT-077)
        self.addons_move_follow_within(end.saturating_duration_since(scheduler::now()));
        // a move that ended without the lock is followed first, so that the batches find their notes (VAULT-077)
        if self.moves_unfollowed() {
            if let Some(tree) = self.sync.tree.hold_for(end.saturating_duration_since(scheduler::now())) {
                self.settle_waiting(Some(&tree));
            }
        }
        // a group note that is still being typed in is compared now (PPL-073); without the lock the record still holds the old state
        if !self.history.groups.typing.is_empty() {
            if let Some(tree) = self.sync.tree.hold_for(end.saturating_duration_since(scheduler::now())) {
                self.groups_typing_over(&tree, true);
            }
        }
        let open = self.vault.as_ref().map(|v| v.root.clone());
        let mut left = Vec::new();
        if let Some(running) = self.history.groups.job.take() {
            let run = running.run;
            left.extend(self.groups_finish_job(running, open.as_deref(), end));
            // what is left is told, and not applied again (PPL-057)
            self.groups_commit(run);
        }
        while let Some(batch) = self.history.groups.waiting.pop_front() {
            let run = batch.run;
            left.extend(self.groups_run_here(batch, open.as_deref(), end));
            self.groups_commit(run);
        }
        // nothing waits any more: a move that could not be followed must not be applied to the updates of the vault opened next
        self.move_job.forget_unfollowed();
        left
    }

    /// The running job: its result when it ends before `end`, else it is stopped. The notes that are not done.
    fn groups_finish_job(&mut self, running: Running, open: Option<&Path>, end: Instant) -> Vec<Left> {
        let outcome = running.job.recv_timeout(end.saturating_duration_since(scheduler::now()));
        match outcome {
            Ok(Ok(Ok(done))) => {
                let failed = if open == Some(running.root.as_path()) { self.groups_apply(done) } else { done.failed };
                pick(&running.notes, failed.into_iter().map(|(rel, _)| rel))
            }
            Err(RecvTimeoutError::Timeout) => {
                // nothing is written after this: the notes it wrote are in the file history, the others are named
                let written = running.gate.stop();
                for rel in &written {
                    self.history.note_saved(rel);
                }
                running.notes.into_iter().filter(|l| !written.contains(&l.rel)).collect()
            }
            _ => running.notes,
        }
    }

    /// A batch that waits, run on this thread before `end`, in the open vault only. The notes that are not done.
    fn groups_run_here(&mut self, batch: Batch, open: Option<&Path>, end: Instant) -> Vec<Left> {
        let left = batch.left();
        let wait = end.saturating_duration_since(scheduler::now());
        if open != Some(batch.root.as_path()) || wait.is_zero() {
            return left;
        }
        match run_batch(&self.sync.tree, wait, &batch, &Gate::default(), Some(end)) {
            Ok(done) => {
                let failed = self.groups_apply(done);
                pick(&left, failed.into_iter().map(|(rel, _)| rel))
            }
            Err(_) => left,
        }
    }

    /// The end of the program (`program_end.rs`, `end_saves`), after everything else is saved and before the history snapshot (#1431): the updates that are left are finished as
    /// [`Self::groups_finish_now`] does, within the same bound. Nobody sees a message then, so what could not be done is written as plain text into the
    /// recovery folder (the next start tells about it). It is not done again at the next start on purpose: a change that is applied late could be wrong
    /// (owner to confirm).
    pub(crate) fn groups_finish_at_exit(&mut self) {
        let left = self.groups_finish_now();
        if left.is_empty() {
            return;
        }
        let text = self.groups_left_text(&left);
        match crate::recovery::rescue(&self.recovery.root, &crate::today::today_string(), Path::new("group-updates.txt"), text.as_bytes()) {
            Ok(_) => eprintln!("the group lists of {} notes were not updated; what to do is in the recovery folder", left.len()),
            Err(e) => eprintln!("the group lists of {} notes were not updated and this could not be written to the recovery folder either: {e}", left.len()),
        }
    }

    /// The text for the recovery folder: the vault, the day, each note with its groups, and what to do.
    fn groups_left_text(&self, left: &[Left]) -> String {
        let mut text = format!("Shale closed before it had added the markers (removed, added, changed) to these notes.\nDay: {}\n", crate::today::today_string());
        let mut roots: Vec<&PathBuf> = Vec::new();
        for l in left {
            if !roots.contains(&&l.root) {
                roots.push(&l.root);
            }
        }
        for root in roots {
            text.push_str(&format!("\nVault: {}\n", root.display()));
            for l in left.iter().filter(|l| &l.root == root) {
                let groups: Vec<String> = l.groups.iter().map(|g| g.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()).collect();
                text.push_str(&format!("- {} (group: {})\n", rel_to_string(&l.rel), groups.join(", ")));
            }
        }
        text.push_str("\nThe lists in these notes are out of date. Change the group or the person again (the markers are added when a save really changes it), or add the markers by hand.\n");
        text
    }
}

#[cfg(test)]
mod leave_tests;
#[cfg(test)]
mod race_tests;
#[cfg(test)]
mod batch_tests {
    use super::*;

    // spec: DATA-034, PPL-046
    #[test]
    fn data_034_the_job_refuses_a_note_whose_text_failed_to_read_and_goes_on_with_the_others() {
        let dir = test_dir::TestDir::new("group-batch-read-failed");
        let bad = format!("{}\n", crate::vault::PANIC_MARKER);
        std::fs::write(dir.join("Bad.md"), &bad).unwrap();
        std::fs::write(dir.join("Good.md"), "good\n").unwrap();
        let mut vault = crate::vault::Vault::open(&dir).unwrap();
        assert!(vault.read_failed(Path::new("Bad.md")));
        let plans = ["Bad.md", "Good.md"].map(|rel| update::NotePlan { rel: PathBuf::from(rel), ..update::NotePlan::default() }).to_vec();
        let batch = Batch { root: dir.to_path_buf(), failed: vault.failed_texts(), plans, date: "2026-01-01".into(), words: Words::current(), run: 0 };
        let done = run_batch(&TreeLock::default(), TREE_WAIT, &batch, &Gate::default(), None).unwrap();
        assert_eq!(done.read, 1, "the good note was read, the bad one was not");
        assert_eq!(done.failed.len(), 1);
        assert_eq!(done.failed[0].0, PathBuf::from("Bad.md"));
        assert!(done.failed[0].1.contains("error in Shale"), "{:?}", done.failed);
        assert_eq!(std::fs::read_to_string(dir.join("Bad.md")).unwrap(), bad);
        // a text that reads is read again
        std::fs::write(dir.join("Bad.md"), "fixed\n").unwrap();
        vault.rescan();
        let done = run_batch(&TreeLock::default(), TREE_WAIT, &batch, &Gate::default(), None).unwrap();
        assert_eq!((done.read, done.failed.len()), (2, 0));
    }
}
