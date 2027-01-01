//! The values that wait for an answer (#1499, PPL-060 to PPL-069) in the window: the list made in the background and told to the views,
//! the answers written into the notes (PPL-064), their undo (PPL-068) and the moves of notes (PPL-067).

use crate::app::{Action, ShaleApp, View};
use crate::busy::{Job, Key};
use crate::git::TreeGuard;
use crate::people::waiting::answer::{self, unstamped, Answer, Notes, Refused, Undo};
use crate::people::waiting::{self, store, Entry, Listing};
use crate::unlinked::approve::Act;
use crate::unlinked::Mode;
use crate::vault::rel_to_string;
use eframe::egui::{self, Key as Pressed, Modifiers};
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

const WAITING: Key = Key::new("waiting-values");
/// The notes change with every save: the list is made again at most this often.
const PAUSE: Duration = Duration::from_secs(1);

/// What a listing was made from: the vault, its state and the count of the window's own changes.
type State = ((u64, u64, u64), u64);

#[derive(Default)]
pub struct Waiting {
    /// raised when waiting files or notes changed in a way the vault's state does not show
    bump: u64,
    made: Option<State>,
    made_at: Option<std::time::Instant>,
    job: Option<(Job<Listing>, State, PathBuf)>,
    /// the answers given, the newest last, each step the notes it wrote
    done: Vec<Vec<Undo>>,
    /// the message that follows an answer or a sync
    pub notice: Option<String>,
}

#[cfg(test)]
impl Waiting {
    /// No reading runs and none was started yet.
    pub(crate) fn idle(&self) -> bool {
        self.job.is_none() && self.made_at.is_none()
    }
}

impl Notes for ShaleApp {
    /// PPL-064: an open note through its buffer as one undo step, a closed one by the checked replace. An error when the change is not
    /// on disk afterwards, so that the waiting file stays.
    fn change(&mut self, tree: &TreeGuard, rel: &Path, change: &dyn Fn(&str) -> Option<String>) -> Result<Option<(String, String)>, String> {
        let name = rel_to_string(rel);
        if self.notes.contains_key(rel) {
            self.save_note(tree, rel);
            let doc = self.notes.get(rel).ok_or("the note is gone")?;
            if doc.dirty || doc.unreadable.is_some() {
                return Err(format!("“{name}” has changes that could not be saved"));
            }
            let before = doc.text.to_string();
            let Some(new) = change(&before) else { return Ok(None) };
            self.undo.of(rel).checkpoint(&before);
            if let Some(doc) = self.notes.get_mut(rel) {
                doc.text = new.clone().into();
                doc.dirty = true;
                doc.last_edit = crate::scheduler::now();
            }
            if let Some(v) = self.vault.as_mut() {
                v.set_note_text(rel, &new);
            }
            self.save_note(tree, rel);
            let doc = self.notes.get(rel).ok_or("the note is gone")?;
            let after = doc.text.to_string();
            // (a save that met a change by another program took that version into the buffer: it is clean and it is not ours)
            if doc.dirty || !unstamped(&after).eq(unstamped(&new)) {
                return Err(format!("“{name}” was not saved with the answer"));
            }
            self.undo.of(rel).checkpoint(&after);
            return Ok(Some((before, after)));
        }
        let v = self.vault.as_mut().ok_or("no vault")?;
        let seen = v.notes.get(rel).map(|n| n.text.clone());
        let mut wrote = None;
        let changed = v
            .edit_note(tree, rel, |disk| {
                if Some(disk) != seen.as_deref() {
                    return None;
                }
                let new = change(disk)?;
                wrote = Some((disk.to_string(), new.clone()));
                Some(new)
            })
            .map_err(|e| format!("“{name}” could not be written: {e}"))?;
        if !changed {
            return Ok(None);
        }
        self.history.note_saved(rel);
        Ok(wrote)
    }
}

/// The words for an entry that was not answered.
fn said(why: &Refused) -> String {
    match why {
        Refused::Changed => "Not answered: the note or the waiting value changed since the list was made.".into(),
        Refused::Form => "Not answered: the note holds this value in a form that Shale does not edit.".into(),
        Refused::NotOffered => "Not answered: this answer is not offered here.".into(),
        Refused::Another => "Not answered: another checked row writes the same field.".into(),
        Refused::Write(e) => format!("Not answered: {e}"),
    }
}

impl ShaleApp {
    fn waiting_state(&self) -> Option<State> {
        Some((self.vault.as_ref()?.tree_state(), self.history.waiting.bump))
    }

    /// The waiting files or the notes changed: read them again.
    pub(crate) fn waiting_changed(&mut self) {
        self.history.waiting.bump += 1;
        self.history.waiting.made_at = None;
    }

    /// The reading of the books and notes as a job's work, on copies of the notes.
    fn waiting_job(&self) -> Option<(PathBuf, impl FnOnce() -> Listing + Send + 'static)> {
        let v = self.vault.as_ref()?;
        let (root, books, notes) = (v.root.clone(), self.vdata.settings.book_folders(), waiting::notes_of(v));
        Some((root.clone(), move || waiting::list(&root, &books, &notes)))
    }

    fn waiting_possible(&self) -> bool {
        self.vault.as_ref().is_some_and(|v| waiting::anything(&v.root, &self.vdata.settings.book_folders(), v.notes.values().map(|n| n.text.as_str())))
    }

    /// Read now, on this thread (tests, and a moment that needs the answer).
    #[cfg(test)]
    pub(crate) fn waiting_read(&mut self) {
        let Some((root, job)) = self.waiting_job() else { return };
        let listing = job();
        self.history.waiting.made = self.waiting_state();
        self.waiting_take(&root, listing);
    }

    /// Every frame: take a finished reading, start the next, draw the message.
    pub(crate) fn waiting_tick(&mut self, ctx: &egui::Context) {
        if let Some((job, state, root)) = self.history.waiting.job.take() {
            match job.try_recv() {
                Ok(Ok(listing)) if self.vault.as_ref().is_some_and(|v| v.root == root) => {
                    self.history.waiting.made = Some(state);
                    if self.waiting_take(&root, listing) {
                        ctx.request_repaint();
                    }
                }
                Ok(_) => {}
                Err(TryRecvError::Empty) => self.history.waiting.job = Some((job, state, root)),
                Err(TryRecvError::Disconnected) => {}
            }
        }
        crate::properties_ui::waiting::publish(ctx, self.unlinked.approve.entries.clone());
        self.waiting_notice(ctx);
        let Some(state) = self.waiting_state() else {
            self.unlinked.approve = Default::default();
            return;
        };
        let now = crate::scheduler::now();
        if self.history.waiting.job.is_some() || self.history.waiting.made == Some(state) {
            return;
        }
        // nothing to read and nothing shown: no job and no frame of its own
        if self.unlinked.approve.entries.is_empty() && self.unlinked.approve.problems.is_empty() && !self.waiting_possible() {
            self.history.waiting.made = Some(state);
            return;
        }
        if let Some(at) = self.history.waiting.made_at.filter(|at| now.saturating_duration_since(*at) < PAUSE) {
            ctx.request_repaint_after(PAUSE - now.saturating_duration_since(at));
            return;
        }
        let Some((root, work)) = self.waiting_job() else { return };
        let repaint = ctx.clone();
        if let Some(job) = self.busy.spawn_quiet(WAITING, "Looking for values that wait…", work, move || repaint.request_repaint()) {
            self.history.waiting.made_at = Some(now);
            self.history.waiting.job = Some((job, state, root));
        }
    }

    /// A reading of the vault at `root`: kept for the views, and the files that ask nothing any more are removed (PPL-064, PPL-065).
    fn waiting_take(&mut self, root: &Path, mut listing: Listing) -> bool {
        let stale = std::mem::take(&mut listing.stale);
        if !stale.is_empty() {
            // (never waited for on the window's thread: the next reading finds them again)
            if let Some(tree) = self.try_hold_sync_tree() {
                for s in stale.iter().filter(|s| waiting::still_stale(root, s)) {
                    if let Err(e) = store::remove(&tree, root, &s.stored.file, &s.stored.bytes) {
                        tracing::warn!(error = %e, "a waiting file that asks nothing was not removed");
                    }
                }
            }
        }
        let changed = self.unlinked.approve.take(listing);
        self.search_worker.waiting = self.unlinked.approve.entries.clone();
        changed
    }

    fn waiting_notice(&mut self, ctx: &egui::Context) {
        let Some(text) = self.history.waiting.notice.clone() else { return };
        let undoable = !self.history.waiting.done.is_empty();
        let (mut show, mut take_back, mut close) = (false, false, false);
        crate::notice_stack::notice(ctx, "waiting", crate::notice_stack::Look::Plain, |ui| {
            ui.label(&text);
            ui.horizontal(|ui| {
                show = ui.button("Show").clicked();
                take_back = undoable && ui.button("Undo").clicked();
                close = ui.button("Close").clicked();
            });
        });
        if show {
            self.unlinked.mode = Mode::ToApprove;
            self.show_view(View::Unlinked, false);
        }
        if take_back {
            self.actions.push(Action::Waiting(Box::new(Act::Undo)));
        }
        if show || take_back || close {
            self.history.waiting.notice = None;
        }
    }

    /// A sync brought values that wait: say so, with the way to the list.
    pub(crate) fn waiting_after_sync(&mut self, notes: usize) {
        if notes > 0 {
            self.history.waiting.notice = Some(if notes == 1 { "A note has values that wait for your answer.".into() } else { format!("{notes} notes have values that wait for your answer.") });
        }
        self.waiting_changed();
    }

    /// Ctrl+Z in the view takes the answers given last back (PPL-068).
    pub(crate) fn waiting_keys(&mut self, ui: &egui::Ui) {
        if self.unlinked.mode == Mode::ToApprove && !self.history.waiting.done.is_empty() && self.pane_has_keys() && !ui.ctx().text_edit_focused() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Pressed::Z)) {
            self.actions.push(Action::Waiting(Box::new(Act::Undo)));
        }
    }

    pub(crate) fn waiting_act(&mut self, act: Act) {
        match act {
            Act::Answer(entries, answer) => self.waiting_answer(&entries, answer),
            Act::Undo => self.waiting_undo(),
        }
    }

    /// PPL-064, NAV-084: the answer for each entry, on what the files say now.
    pub(crate) fn waiting_answer(&mut self, entries: &[Entry], answer: Answer) {
        let Some(tree) = self.hold_sync_tree() else { return };
        self.flush_dirty(&tree);
        let books = self.vdata.settings.book_folders();
        let only = entries.iter().map(|e| e.note.as_path()).collect();
        let Some((root, listed)) = self.vault.as_ref().map(|v| (v.root.clone(), waiting::list_for(&v.root, &books, &waiting::notes_of(v), &only))) else { return };
        let out = answer::answer_all(&tree, &root, &books, &listed, entries, answer, self);
        let answered = entries.len() - out.refused.len();
        if !out.done.is_empty() {
            self.history.waiting.done.push(out.done);
            self.history.waiting.notice = Some(if answered == 1 { "1 value answered.".into() } else { format!("{answered} values answered.") });
        }
        if let Some((_, why)) = out.refused.first() {
            self.toast(said(why));
        }
        self.unlinked.approve.checked.clear();
        self.unlinked.approve.reasons = out.refused.into_iter().map(|(e, why)| (e, said(&why))).collect();
        self.waiting_changed();
    }

    /// PPL-068: the notes and waiting files as before the answers given last.
    pub(crate) fn waiting_undo(&mut self) {
        let Some(tree) = self.hold_sync_tree() else { return };
        let Some(batch) = self.history.waiting.done.pop() else { return };
        self.flush_dirty(&tree);
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        let (mut problems, mut failed) = (vec![], vec![]);
        for undo in batch.iter().rev() {
            match answer::undo(&tree, &root, undo, self) {
                Ok(true) => {}
                Ok(false) => problems.push(format!("“{}” changed after the answer and is left as it is; a value it does not hold waits again", rel_to_string(&undo.note))),
                Err(e) => {
                    problems.push(format!("Could not undo in “{}”: {} Undo again to try once more.", rel_to_string(&undo.note), said(&e)));
                    failed.push(undo.clone());
                }
            }
        }
        // PPL-068: what could not be taken back is kept, in its order, for another Ctrl+Z
        if !failed.is_empty() {
            failed.reverse();
            self.history.waiting.done.push(failed);
        }
        for p in problems {
            self.toast(p);
        }
        self.history.waiting.notice = None;
        self.waiting_changed();
    }

    /// Forget what was answered: the answers of one vault are never undone in another.
    pub(crate) fn waiting_vault_changed(&mut self) {
        self.history.waiting = Default::default();
        self.unlinked.approve = Default::default();
        self.search_worker.waiting = Default::default();
    }

    /// PPL-067: the waiting files follow a note, folder or book that was renamed or moved.
    pub(crate) fn waiting_moved(&mut self, tree: &TreeGuard, from: &Path, to: &Path) {
        let books = self.vdata.settings.book_folders();
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        if let Err(e) = waiting::moved(tree, &root, &books, from, to) {
            self.toast_note(format!("The values that wait for “{}” could not follow it: {e}", rel_to_string(from)), to.to_path_buf());
        }
        self.waiting_changed();
    }

    /// PPL-067: the values that wait for the note `rel`, or for the notes below the folder `rel`, as the question before a deletion names them.
    pub(crate) fn waiting_of(&self, rel: &Path) -> Vec<Entry> {
        self.unlinked.approve.entries.iter().filter(|e| e.note.starts_with(rel)).cloned().collect()
    }

    /// PPL-067: the person confirmed a deletion whose question named `named`: once the file is gone, their waiting files go too.
    pub(crate) fn waiting_deleted(&mut self, tree: &TreeGuard, rel: &Path, named: &[Entry]) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        if named.is_empty() || std::fs::symlink_metadata(root.join(rel)).is_ok() {
            return;
        }
        let failed = remove_waiting(tree, &root, rel, named);
        self.waiting_removed(rel, failed);
    }

    /// The waiting files of a deletion are removed, but for those that `failed` tells about.
    pub(crate) fn waiting_removed(&mut self, rel: &Path, failed: Vec<String>) {
        for why in failed {
            self.toast_note(why, rel.to_path_buf());
        }
        self.waiting_changed();
    }
}

/// Remove the waiting files of `named`, each only while it holds what the question saw. Returns what to tell of those that were not.
pub(crate) fn remove_waiting(tree: &TreeGuard, root: &Path, rel: &Path, named: &[Entry]) -> Vec<String> {
    let remove = |e: &Entry| match &e.what {
        waiting::What::Stored { stored, .. } => store::remove(tree, root, &stored.file, &stored.bytes).err(),
        _ => None,
    };
    named.iter().filter_map(remove).map(|err| format!("A waiting value of “{}” was not removed: {err}", rel_to_string(rel))).collect()
}
