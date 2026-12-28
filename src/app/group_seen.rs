//! The window's part of the changes that do not come from a save in this window (PPL-047 to PPL-056, #1442): a sync, another program, an add-on.
//! The vault says which notes a scan or a write touched; the notes of the address books among them are hashed by a background job (never a
//! file is read for it: the texts are the index's), and compared with what `groups-seen.json` last knew ([`crate::people::groups::seen`]).
//! The blocks are then updated by the same path as after a save. Nothing is looked at while a sync runs, so that the marks go into the notes
//! after the merge.

use super::ShaleApp;
use crate::busy::{self, Key};
use crate::git::TreeGuard;
use crate::people::books::in_books;
use crate::people::groups::seen::{self, File, Found, Item, Note, State};
use crate::people::groups::{model, Change};
use crate::vault::{rel_to_string, NoteIndex, Vault};
use eframe::egui;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;
use std::sync::Arc;
use std::time::Duration;

/// The hashing of the notes to look at (JOB-025): over in a moment.
const GROUP_LOOK: Key = Key::new("group-look");

/// The record of one vault, read once.
struct Record {
    uid: u64,
    books: Vec<String>,
    root: PathBuf,
    path: PathBuf,
    file: File,
    /// false for a file of a newer Shale or one that could not be read: then only saves in this window are looked at
    writable: bool,
}

/// One note as the job got it, and what it says (None: the note is not in the index).
type Looked = (PathBuf, Option<(Arc<NoteIndex>, State)>);

/// What [`super::group_update::GroupWatch`] keeps for this.
#[derive(Default)]
pub(crate) struct Watch {
    record: Option<Record>,
    /// notes to look at
    queue: BTreeSet<PathBuf>,
    /// notes with unsaved edits: looked at once they are saved
    held: BTreeSet<PathBuf>,
    /// the days of the changes that a sync brought (PPL-051)
    days: HashMap<PathBuf, String>,
    job: Option<busy::Job<Vec<Looked>>>,
    arrived: Option<Vec<Looked>>,
    /// runs of an earlier session that did not end (PPL-050)
    replay: bool,
    /// how many notes were looked at, for the tests that count work (DEV-130)
    #[cfg(test)]
    pub(crate) looked: usize,
}

impl Watch {
    /// A sync brought these changes, with the days their commits record.
    pub(crate) fn incoming(&mut self, days: &BTreeMap<PathBuf, String>) {
        self.days.extend(days.iter().map(|(p, d)| (p.clone(), d.clone())));
    }

    /// Notes are still to be looked at (DEV-041).
    #[cfg(test)]
    pub(crate) fn looking(&self) -> bool {
        !self.queue.is_empty() || self.job.is_some() || self.arrived.is_some() || self.replay
    }
}

/// What `state` says, with the person notes its members resolve to.
fn note_of(v: &Vault, books: &[String], rel: &Path, state: State) -> Note {
    let people = state.members.iter().flatten().map(|t| model::member_person(v, books, rel, t)).collect();
    Note { state, people }
}

/// A change of a contact of a source counts for the own note it is linked to (PPL-056, ZAM-065).
fn linked_own(v: &Vault, books: &[String], file: &File, found: &mut Found) {
    let mut more = vec![];
    for c in &found.changed {
        let Some(target) = &c.own else { continue };
        let Some(own) = model::member_person(v, books, &c.person, target) else { continue };
        if found.changed.iter().chain(&more).any(|o| o.person == own) {
            continue;
        }
        let looked = c.looked.as_ref().map(|_| {
            let r = file.known(&rel_to_string(&own));
            crate::people::groups::change::Looked { since: r.map(|r| r.day.clone()).unwrap_or_default(), marked: r.and_then(|r| r.marked.clone()) }
        });
        // without a record there is no span in which another device may have marked it
        let looked = looked.filter(|l| !l.since.is_empty());
        more.push(seen::Changed { person: own, own: None, looked });
    }
    found.changed.extend(more);
}

impl ShaleApp {
    /// Whether there is a record that can be written, so that a change may wait to be compared (PPL-073).
    pub(super) fn groups_recording(&mut self) -> bool {
        self.groups_open_record();
        self.history.groups.seen.record.as_ref().is_some_and(|r| r.writable)
    }

    /// Read the record of the open vault if that is not done, and queue every note of the address books for a look: what changed while Shale
    /// was closed is found by the hashes, no file is read for it.
    fn groups_open_record(&mut self) {
        let Some(v) = self.vault.as_ref() else {
            self.history.groups.seen = Watch::default();
            return;
        };
        let books = self.vdata.settings.book_folders();
        if self.history.groups.seen.record.as_ref().is_some_and(|r| r.uid == v.uid && r.books == books) {
            return;
        }
        if self.history.groups.seen.record.as_ref().is_some_and(|r| r.uid != v.uid) {
            self.history.groups.seen = Watch::default();
        }
        let path = crate::device_local::local_dir(&v.root).join(seen::FILE);
        let loaded = crate::vault_state::load::<File>(&path);
        let mut file = loaded.value;
        file.version = <File as crate::vault_state::Versioned>::CURRENT;
        let watch = &mut self.history.groups.seen;
        watch.queue = v.notes.keys().filter(|rel| in_books(rel, &books)).cloned().collect();
        watch.queue.extend(file.keys().into_iter().map(PathBuf::from).filter(|rel| in_books(rel, &books)));
        watch.replay = loaded.writable && !file.pending.is_empty();
        watch.record = Some(Record { uid: v.uid, books, root: v.root.clone(), path, file, writable: loaded.writable });
        if let Some(problem) = loaded.problem {
            self.toast(problem);
        }
    }

    /// Write the record. Nothing is made for a vault that has nothing to record.
    fn groups_save_record(&mut self) -> bool {
        let Some(r) = self.history.groups.seen.record.as_ref() else { return false };
        if r.file.notes.is_empty() && r.file.pending.is_empty() && !r.path.exists() {
            return true;
        }
        match crate::vault_state::save_private(&r.root, &r.path, &r.file, r.writable) {
            Ok(_) => true,
            Err(e) => {
                let why = e.to_string();
                tracing::warn!("the record of the contact groups was not saved: {why}");
                self.toast(crate::i18n::tr_args("group-seen-not-saved", &[("why", why.as_str())]));
                false
            }
        }
    }

    /// The notes of the run `id` are written, or what was not is told: its records count now (PPL-050).
    pub(super) fn groups_commit(&mut self, id: u64) {
        let root = self.vault.as_ref().map(|v| v.root.clone());
        let Some(r) = self.history.groups.seen.record.as_mut().filter(|r| Some(&r.root) == root.as_ref()) else { return };
        if r.file.pending.iter().any(|p| p.id == id) {
            r.file.commit(id);
            self.groups_save_record();
        }
    }

    /// What `found` says is recorded as waiting, and then the blocks are updated (PPL-050): when the record cannot be written, no note is.
    fn groups_apply_found(&mut self, tree: &TreeGuard, mut found: Found, day_of: &dyn Fn(&Path) -> String) {
        let Some(v) = self.vault.as_ref() else { return };
        let books = self.vdata.settings.book_folders();
        let empty = File::default();
        let record = self.history.groups.seen.record.as_ref();
        let file = record.map_or(&empty, |r| &r.file);
        linked_own(v, &books, file, &mut found);
        let index = std::cell::OnceCell::new();
        let groups_of = |person: &Path| index.get_or_init(|| model::of_vault(v)).groups_of(person).to_vec();
        let changes: Vec<Change> = found.changes(file, &groups_of, day_of);
        let records = std::mem::take(&mut found.records);
        if changes.is_empty() && records.is_empty() {
            return;
        }
        let Some(r) = self.history.groups.seen.record.as_mut().filter(|r| r.writable) else {
            // without a record a save in this window still updates the blocks
            self.groups_update(tree, &changes, 0);
            return;
        };
        let id = r.file.wait(changes.clone(), records);
        if changes.is_empty() {
            r.file.commit(id);
            self.groups_save_record();
        } else if self.groups_save_record() {
            self.groups_update(tree, &changes, id);
        } else if let Some(r) = self.history.groups.seen.record.as_mut() {
            r.file.pending.retain(|p| p.id != id);
        }
    }

    /// The saves of this window: `(note, on disk before, as saved)`.
    pub(super) fn groups_look_saved(&mut self, tree: &TreeGuard, saved: Vec<(PathBuf, String, String)>) {
        self.groups_open_record();
        let Some(v) = self.vault.as_ref() else { return };
        let books = self.vdata.settings.book_folders();
        model::set_books(&books);
        let items: Vec<Item> = saved.into_iter().map(|(rel, before, after)| Item { now: Some(note_of(v, &books, &rel, seen::state_of(&after))), before: Some(note_of(v, &books, &rel, seen::state_of(&before))), rel }).collect();
        for i in &items {
            self.history.groups.seen.days.remove(&i.rel);
        }
        let today = crate::today::today_string();
        let day_of = |_: &Path| today.clone();
        let empty = File::default();
        let file = self.history.groups.seen.record.as_ref().map_or(&empty, |r| &r.file);
        let found = seen::look(file, &items, &day_of);
        self.groups_apply_found(tree, found, &day_of);
    }

    /// Every frame: queue what the vault touched, start and take in the look of the queued notes.
    pub(super) fn groups_seen_tick(&mut self, ctx: &egui::Context) {
        self.groups_open_record();
        let books = self.vdata.settings.book_folders();
        let Some(v) = self.vault.as_ref() else { return };
        // (borrowed to change it only when there is something: every mutable borrow of the index is counted, VAULT-072)
        let taken = if v.has_touched() { self.vault.as_mut().map(|v| v.take_touched()).unwrap_or_default() } else { Default::default() };
        let touched = taken.into_iter().filter(|rel| in_books(rel, &books));
        self.history.groups.seen.queue.extend(touched);
        let (notes, groups) = (&self.notes, &self.history.groups);
        let waits = |rel: &Path| notes.get(rel).is_some_and(|d| d.dirty) || groups.typing(rel);
        let saved: Vec<PathBuf> = groups.seen.held.iter().filter(|rel| !waits(rel)).cloned().collect();
        let watch = &mut self.history.groups.seen;
        for rel in saved {
            watch.held.remove(&rel);
            watch.queue.insert(rel);
        }
        if !watch.record.as_ref().is_some_and(|r| r.writable) {
            watch.queue.clear();
            return;
        }
        // marks go into the notes after a merge, never into what a sync is about to merge (PPL-052)
        if self.sync.running() {
            return;
        }
        if watch.replay {
            let Some(tree) = self.try_hold_sync_tree_or_wake(Some(ctx.clone())) else { return };
            self.history.groups.seen.replay = false;
            let runs: Vec<(u64, Vec<Change>)> = self.history.groups.seen.record.iter().flat_map(|r| r.file.pending.iter().map(|p| (p.id, p.changes.clone()))).collect();
            for (id, changes) in runs {
                self.groups_update(&tree, &changes, id);
            }
        }
        if !self.groups_look_arrived(ctx) {
            return;
        }
        self.groups_look_start(ctx);
    }

    /// Hash the queued notes on a worker thread.
    fn groups_look_start(&mut self, ctx: &egui::Context) {
        let Some(v) = self.vault.as_ref() else { return };
        let typed: Vec<PathBuf> = self.history.groups.seen.queue.iter().filter(|rel| self.history.groups.typing(rel)).cloned().collect();
        let watch = &mut self.history.groups.seen;
        for rel in typed {
            watch.queue.remove(&rel);
            watch.held.insert(rel);
        }
        if watch.queue.is_empty() {
            watch.days.retain(|rel, _| watch.held.contains(rel));
            return;
        }
        let mut input: Vec<(PathBuf, Option<Arc<NoteIndex>>)> = vec![];
        for rel in std::mem::take(&mut watch.queue) {
            if self.notes.get(&rel).is_some_and(|d| d.dirty) {
                watch.held.insert(rel);
                continue;
            }
            let note = v.notes.get(&rel);
            // a note that may not be what the person wrote says nothing about them
            if v.conflict_of(&rel).is_some() || v.read_failed(&rel) || note.is_some_and(|n| n.unreadable.is_some()) {
                continue;
            }
            input.push((rel, note.cloned()));
        }
        let repaint = ctx.clone();
        let work = input.clone();
        let job = self.busy.spawn_quiet(
            GROUP_LOOK,
            "Comparing the contacts with the group lists…",
            move || -> Vec<Looked> { work.into_iter().map(|(rel, note)| (rel, note.map(|n| (n.clone(), seen::state_of(&n.text))))).collect() },
            move || repaint.request_repaint(),
        );
        match job {
            Some(job) => watch.job = Some(job),
            None => watch.queue.extend(input.into_iter().map(|(rel, _)| rel)),
        }
    }

    /// Take in the look that ended; false while it runs or cannot be applied yet.
    fn groups_look_arrived(&mut self, ctx: &egui::Context) -> bool {
        if let Some(job) = &self.history.groups.seen.job {
            match job.try_recv() {
                Ok(Ok(looked)) => self.history.groups.seen.arrived = Some(looked),
                Ok(Err(why)) => tracing::warn!("the look at the contacts failed: {why}"),
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(200));
                    return false;
                }
                Err(TryRecvError::Disconnected) => tracing::warn!("the look at the contacts stopped unexpectedly"),
            }
            self.history.groups.seen.job = None;
        }
        if self.history.groups.seen.arrived.is_none() {
            return true;
        }
        let Some(tree) = self.try_hold_sync_tree_or_wake(Some(ctx.clone())) else { return false };
        let looked = self.history.groups.seen.arrived.take().unwrap_or_default();
        self.groups_take_look(&tree, looked);
        true
    }

    /// Compare what the job found with the record. When a note changed while it was looked at, all are looked at again, so that the two
    /// paths of a rename stay together.
    fn groups_take_look(&mut self, tree: &TreeGuard, looked: Vec<Looked>) {
        let Some(v) = self.vault.as_ref() else { return };
        let stale = |rel: &Path, seen: &Option<(Arc<NoteIndex>, State)>| match (v.notes.get(rel), seen) {
            (Some(now), Some((then, _))) => !Arc::ptr_eq(now, then),
            (None, None) => false,
            _ => true,
        };
        if looked.iter().any(|(rel, seen)| stale(rel, seen) || self.notes.get(rel).is_some_and(|d| d.dirty) || self.history.groups.typing(rel)) {
            self.history.groups.seen.queue.extend(looked.into_iter().map(|(rel, _)| rel));
            return;
        }
        let books = self.vdata.settings.book_folders();
        model::set_books(&books);
        #[cfg(test)]
        {
            self.history.groups.seen.looked += looked.len();
        }
        let items: Vec<Item> = looked
            .into_iter()
            // a note that the index does not have but the disk does is not gone
            .filter(|(rel, seen)| seen.is_some() || !v.abs(rel).exists())
            .map(|(rel, seen)| Item { now: seen.map(|(_, state)| note_of(v, &books, &rel, state)), before: None, rel })
            .collect();
        let watch = &mut self.history.groups.seen;
        let Some(file) = watch.record.as_ref().map(|r| &r.file) else { return };
        let today = crate::today::today_string();
        let days = std::mem::take(&mut watch.days);
        let day_of = |rel: &Path| days.get(rel).cloned().unwrap_or_else(|| today.clone());
        let found = seen::look(file, &items, &day_of);
        // a note that is new may be the one a group names and could not be found
        if items.iter().any(|i| i.now.is_some() && file.known(&rel_to_string(&i.rel)).is_none()) {
            let waiting = |k: &str| file.known(k).and_then(|r| r.members.as_ref()).is_some_and(|m| m.iter().any(|m| m.person.is_none()));
            watch.queue.extend(file.keys().into_iter().filter(|k| waiting(k)).map(PathBuf::from));
        }
        self.groups_apply_found(tree, found, &day_of);
        // the days of notes that are still to be looked at stay
        let watch = &mut self.history.groups.seen;
        watch.days.extend(days.into_iter().filter(|(rel, _)| watch.queue.contains(rel) || watch.held.contains(rel)));
    }
}
