//! The update of the group blocks in the window (PPL-044 to PPL-046, #1314). A save of a note of an address book is looked at: the
//! note as it was on disk before the save and as saved say whether a group's members or a person really changed (PPL-044). The
//! notes that hold a block of an affected group are found by the vault's backlinks (never a scan). A note that is open gets the change in
//! its buffer as one undo step and is saved as usual; the closed ones are read, changed and written once each by a background job
//! (JOB-*), and the vault's index and the file history are told of each write. The decisions are `people::groups`; this is the window's part.

use super::ShaleApp;
use crate::busy::{self, Key};
use crate::git::TreeLock;
use crate::people::groups::change::{self, Lookup};
use crate::people::groups::markers::Words;
use crate::people::groups::{model, update, Change};
use crate::vault::rel_to_string;
use eframe::egui;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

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

/// The closed notes of one change, to be updated by the job.
#[derive(Clone)]
struct Batch {
    plans: Vec<update::NotePlan>,
    date: String,
    words: Words,
}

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
    saved: Vec<Saved>,
    /// the update changes a buffer itself: that save is no change of a person or a group
    quiet: bool,
    waiting: VecDeque<Batch>,
    job: Option<busy::Job<Result<update::Done, String>>>,
    #[cfg(test)]
    pub(crate) totals: Totals,
}

impl GroupWatch {
    /// The save of `rel` is done: `before` (from [`ShaleApp::groups_before_save`]) and the text as saved wait for [`ShaleApp::groups_saved`].
    pub(super) fn note_saved(&mut self, rel: &Path, before: String, after: String) {
        self.saved.push(Saved { rel: rel.to_path_buf(), before, after });
    }

    /// A job runs or a batch waits for one (the tests wait for it, DEV-041).
    #[cfg(test)]
    pub fn running(&self) -> bool {
        self.job.is_some() || !self.waiting.is_empty()
    }
}

/// The job: every note of the batch read, changed and written once, while the tree lock keeps a sync out.
fn run_batch(root: &Path, tree: &TreeLock, batch: &Batch, failed: &crate::vault::FailedTexts) -> Result<update::Done, String> {
    let Some(_held) = tree.hold_for(TREE_WAIT) else { return Err("the sync was still changing files".to_string()) };
    // a note in another encoding is read and written back in it, as everywhere (EDIT-315)
    let sets = std::cell::RefCell::new(std::collections::HashMap::new());
    let mut read = |rel: &Path| {
        let (text, set) = crate::vault::read_note_file(&root.join(rel)).map_err(|e| e.to_string())?;
        // a note that Shale's reading failed on is not written over (DATA-034): it is told as failed, and the other notes of the batch go on
        failed.refuse(&rel_to_string(rel), &text)?;
        sets.borrow_mut().insert(rel.to_path_buf(), set);
        Ok(text)
    };
    let mut write = |rel: &Path, text: &str| {
        let set = sets.borrow().get(rel).copied().flatten();
        crate::vault::abs_checked_in(root, rel).and_then(|abs| crate::vault::write_note_file(root, &abs, text, set)).map_err(|e| e.to_string())
    };
    Ok(update::run(&batch.plans, &batch.date, &batch.words, &mut read, &mut write))
}

impl ShaleApp {
    /// Before a save of the buffer of `rel`: what the note holds on disk now, when the save may change a person or a group (PPL-044): a
    /// dirty note of an address book. Nothing for a save that the update itself makes, and for a note that is new (no change of anything).
    pub(super) fn groups_before_save(&self, rel: &Path) -> Option<String> {
        let v = self.vault.as_ref().filter(|_| !self.history.groups.quiet)?;
        self.notes.get(rel).filter(|d| d.dirty && d.unreadable.is_none())?;
        crate::people::books::in_books(rel, &self.vdata.settings.book_folders()).then_some(())?;
        crate::fsutil::read_to_string(v.abs(rel)).ok()
    }

    /// Look at the saves since the last time (PPL-044): what really changed starts the update of the blocks.
    pub(super) fn groups_saved(&mut self) {
        if self.history.groups.saved.is_empty() {
            return;
        }
        let saved = std::mem::take(&mut self.history.groups.saved);
        let books = self.vdata.settings.book_folders();
        let Some(v) = self.vault.as_ref() else { return };
        model::set_books(&books);
        let index = std::cell::OnceCell::new();
        let members = |group: &Path, text: &str| model::person_notes(v, &books, group, text);
        let groups_of = |person: &Path| index.get_or_init(|| model::of_vault(v)).groups_of(person).to_vec();
        let look = Lookup { members: &members, groups_of: &groups_of };
        let changes = change::merged(saved.iter().flat_map(|s| change::detect(&s.rel, &s.before, &s.after, &look)).collect());
        self.groups_update(&changes);
    }

    /// Update the blocks for `changes` (PPL-045, PPL-046): the open notes now, in their buffers, the closed ones by the job.
    pub(crate) fn groups_update(&mut self, changes: &[Change]) {
        let Some(v) = self.vault.as_ref() else { return };
        // a note that Shale could not read (an error in Shale) is not written by the update of the lists: its file is not changed (DATA-034)
        let plans: Vec<_> = update::plan(v, changes).into_iter().filter(|p| !v.read_failed(&p.rel)).collect();
        if plans.is_empty() {
            return;
        }
        let (date, words) = (crate::today::today_string(), Words::current());
        let (open, closed): (Vec<_>, Vec<_>) = plans.into_iter().partition(|p| self.notes.contains_key(&p.rel));
        for plan in &open {
            self.groups_edit_buffer(plan, &date, &words);
        }
        if !closed.is_empty() {
            self.history.groups.waiting.push_back(Batch { plans: closed, date, words });
        }
    }

    /// The change in the buffer of an open note as one undo step; the note is saved as usual (PPL-046). A buffer with nothing to change is left alone.
    fn groups_edit_buffer(&mut self, plan: &update::NotePlan, date: &str, words: &Words) {
        let rel = plan.rel.clone();
        let Some(before) = self.notes.get(&rel).filter(|d| d.unreadable.is_none()).map(|d| d.text.to_string()) else { return };
        if plan.apply(&before, date, words).is_none() {
            return;
        }
        self.undo.of(&rel).checkpoint(&before);
        self.history.groups.quiet = true;
        self.change_note(&rel, &|t| match plan.apply(t.as_str(), date, words) {
            Some(new) => {
                *t = new;
                true
            }
            None => false,
        });
        self.history.groups.quiet = false;
        if let Some(after) = self.notes.get(&rel).map(|d| d.text.to_string()) {
            self.undo.of(&rel).checkpoint(&after);
        }
    }

    /// Every frame: tell the views the address books, take a finished job, start the next batch.
    pub(crate) fn groups_tick(&mut self, ctx: &egui::Context) {
        // the card of a person is drawn far from the settings: it learns the address books here (PPL-040)
        model::set_books(&self.vdata.settings.book_folders());
        if let Some(job) = &self.history.groups.job {
            let r = match job.try_recv() {
                Ok(r) => r.and_then(|inner| inner),
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(200));
                    return;
                }
                Err(TryRecvError::Disconnected) => Err("the update of the group lists stopped unexpectedly".to_string()),
            };
            self.history.groups.job = None;
            match r {
                Ok(done) => self.groups_finish(done),
                Err(e) => self.toast(crate::i18n::tr_args("group-update-failed", &[("why", e.as_str())])),
            }
        }
        if self.history.groups.job.is_some() {
            return;
        }
        let (Some(root), Some(batch)) = (self.vault.as_ref().map(|v| v.root.clone()), self.history.groups.waiting.pop_front()) else { return };
        let (tree, repaint, job_batch) = (self.sync.tree.clone(), ctx.clone(), batch.clone());
        let failed = self.vault.as_ref().map(|v| v.failed_texts()).unwrap_or_default();
        let job = self.busy.spawn_quiet(GROUP_UPDATE, "Updating the group lists in the notes…", move || run_batch(&root, &tree, &job_batch, &failed), move || repaint.request_repaint());
        match job {
            Some(job) => self.history.groups.job = Some(job),
            None => self.history.groups.waiting.push_front(batch), // the task is still listed: the next frame tries again
        }
    }

    /// What the job wrote goes into the vault's index and the file history; a buffer opened meanwhile takes the new text.
    fn groups_finish(&mut self, done: update::Done) {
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
            if let Some(doc) = self.notes.get_mut(rel).filter(|d| !d.dirty) {
                doc.reload_dropping_edits(text.clone(), None);
            }
        }
        for (rel, why) in &done.failed {
            self.toast(crate::i18n::tr_args("group-update-note-failed", &[("name", rel_to_string(rel).as_str()), ("why", why.as_str())]));
        }
    }
}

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
        let batch = Batch { plans, date: "2026-01-01".into(), words: Words::current() };
        let done = run_batch(&dir, &TreeLock::default(), &batch, &vault.failed_texts()).unwrap();
        assert_eq!(done.read, 1, "the good note was read, the bad one was not");
        assert_eq!(done.failed.len(), 1);
        assert_eq!(done.failed[0].0, PathBuf::from("Bad.md"));
        assert!(done.failed[0].1.contains("error in Shale"), "{:?}", done.failed);
        assert_eq!(std::fs::read_to_string(dir.join("Bad.md")).unwrap(), bad);
        // a text that reads is read again
        std::fs::write(dir.join("Bad.md"), "fixed\n").unwrap();
        vault.rescan();
        let done = run_batch(&dir, &TreeLock::default(), &batch, &vault.failed_texts()).unwrap();
        assert_eq!((done.read, done.failed.len()), (2, 0));
    }
}
