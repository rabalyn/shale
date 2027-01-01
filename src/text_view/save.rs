//! Saving the text files that are open for editing (EDIT-315): the same safe write, conflict rule, autosave timing and
//! exit rescue as a note, and none of a note's own steps (no front matter, no stamps, no rules). What is written is the buffer.

use crate::app::history::Original;
use crate::app::{conflict_message, ShaleApp};
use crate::git::TreeGuard;
use crate::vault::{rel_to_string, Saved};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

impl ShaleApp {
    /// Save the buffer of the text file `rel` now: the bytes the person typed through the vault's safe write. A file changed by
    /// another program is a conflict as for a note: the buffer is saved as a copy and takes the other version; a failure keeps
    /// the buffer dirty and is shown once. After a `.bib` the bibliography is read again (its modified time moved, JOB-039). **The caller holds the tree
    /// lock** (SYNC-013): the save writes the file and, the first time, a snapshot of the original is made under it (`history_keep_original`); the lock is
    /// not re-entrant, so it is not taken here. `flush_all` and the autosave hold it; Save as UTF-8 takes it if it is free.
    pub fn save_text(&mut self, tree: &TreeGuard, rel: &Path) {
        self.keep_original_of(tree, rel);
        let (Some(v), Some(doc)) = (self.vault.as_mut(), self.text_tabs.get_mut(rel).and_then(|t| t.doc.as_mut())) else { return };
        if !doc.dirty {
            return;
        }
        let name = rel_to_string(rel);
        let (mut reload, mut snapshot, mut kept) = (None, false, None);
        let rendered = match doc.render() {
            Ok(r) => r,
            Err((c, line)) => {
                // the character set cannot hold it: nothing is written, and the tab offers UTF-8 (EDIT-315)
                let m = format!("“{name}” was not saved: “{c}” on line {line} is not in {}. {} to keep it.", doc.charset.name(), crate::i18n::tr("text-save-utf8-button"));
                let first = doc.blocked.is_none();
                (doc.blocked, doc.save_error) = (Some((c, line)), Some(m.clone()));
                doc.retry.failed(doc.last_edit, crate::scheduler::now());
                if first {
                    self.toast_note(m, rel.to_path_buf());
                }
                return;
            }
        };
        // a file that Save as UTF-8 or Convert to UTF-8 changes: what is on disk goes to the trash first, as a note's does (DATA-008)
        let keep = doc.was.map(|set| format!("original, {}", set.name()));
        let msg = match v.save_bytes_keeping(tree, rel, &rendered.bytes, doc.base, keep.as_deref()) {
            Ok((Saved::Written(stamp), in_trash)) => {
                kept = in_trash;
                doc.settle(&rendered, stamp);
                // a saved text file is kept in the history like a note, up to the size limit (SYNC-033, EDIT-315)
                snapshot = rendered.bytes.len() <= crate::limits::MAX_TEXT_FILE_BYTES;
                None
            }
            Ok((Saved::Conflict { copy, .. }, _)) => {
                reload = Some(v.abs(rel));
                Some(conflict_message(&name, &rel_to_string(&copy)))
            }
            Err(e) => {
                let m = format!("Could not save “{name}”: {e}. Your changes are kept in the open file.");
                let first = doc.save_error.as_deref() != Some(m.as_str());
                doc.save_error = Some(m.clone());
                doc.retry.failed(doc.last_edit, crate::scheduler::now());
                (first && !crate::vault::place::is_gone(&e)).then_some(m).map(crate::messages::Message::new)
            }
        };
        if let Some(abs) = reload {
            // the conflict copy holds the edits (it was written before the save answered): the buffer takes the other version
            if let Some(tab) = self.text_tabs.get_mut(rel) {
                tab.take_disk_dropping_edits(&abs);
            }
        }
        if snapshot {
            self.history.note_saved(rel);
        }
        if let Some(m) = msg {
            self.say(m);
        }
        self.tell_outside_copies();
        if let Some(original) = kept {
            self.toast_note(format!("“{name}” is saved as UTF-8. The original is kept as “{}” in the trash", rel_to_string(&original)), rel.to_path_buf());
        }
    }

    /// The first write of a text file: what is on disk now is its first version, kept before it is written over (EDIT-315, SYNC-034). It goes into
    /// the history; when the history cannot hold it (busy, an error, or it leaves the file out, #1403) the bytes go to the trash instead, and when that
    /// fails too the person is told and the save goes on: what was typed is never held back. Settled once, so that it does not come back at every autosave.
    fn keep_original_of(&mut self, tree: &crate::git::TreeGuard, rel: &Path) {
        // a version from another program is kept the other way, and once: the original is that version
        if self.keep_outside_of_text(tree, rel) {
            return;
        }
        if !self.text_tabs.get(rel).and_then(|t| t.doc.as_ref()).is_some_and(|d| d.dirty && !d.original_kept) {
            return;
        }
        if let Err(why) = self.keep_original(tree, rel, true) {
            self.toast_note(format!("{why}; it is saved all the same"), rel.to_path_buf());
        }
        if let Some(doc) = self.text_tabs.get_mut(rel).and_then(|t| t.doc.as_mut()) {
            doc.original_kept = true;
        }
    }

    /// Keep the file on disk as it is before Shale writes over it, the caller holding the tree lock: in the history when that holds these very bytes, else in
    /// the vault's trash (and the person is told). `trash_when_failed`: the trash also takes it when the history was busy or failed (the first save); without it
    /// that is an error (a restore, which replaces nothing when it cannot keep the file). `Err` says in words why it is kept nowhere, with no full stop; a file
    /// that is not on disk has nothing to keep.
    pub(crate) fn keep_original(&mut self, tree: &TreeGuard, rel: &Path, trash_when_failed: bool) -> Result<(), String> {
        let name = rel_to_string(rel);
        let why = match self.history_keep_original(tree, rel) {
            Original::Kept => return Ok(()),
            Original::Failed if !trash_when_failed => return Err(format!("“{name}” could not be kept in the history as it is now")),
            Original::Failed => "The history could not keep",
            Original::NotHeld => "The history does not keep",
        };
        let Some(v) = self.vault.as_ref() else { return Ok(()) };
        let bytes = match crate::fsutil::read(v.abs(rel)) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("“{name}” as it was could not be kept in the history or in the trash ({e})")),
        };
        match v.trash_bytes(tree, rel, "original", &bytes) {
            Ok(kept) => {
                self.toast_note(format!("{why} “{name}” as it was, so the file is in the trash as “{}”", rel_to_string(&kept)), rel.to_path_buf());
                Ok(())
            }
            Err(e) => Err(format!("“{name}” as it was could not be kept in the history or in the trash ({e})")),
        }
    }

    /// Autosave: the text files whose edit has rested for `wait`, or whose first edit that is not saved is `limit` ago, are saved.
    pub(crate) fn autosave_texts(&mut self, tree: &TreeGuard, now: Instant, wait: Duration, limit: Duration) {
        let due: Vec<PathBuf> = self.text_tabs.iter().filter(|(_, t)| t.doc.as_ref().is_some_and(|d| d.dirty && now >= d.retry.due(d.last_edit, wait, limit))).map(|(r, _)| r.clone()).collect();
        for rel in due {
            self.save_text(tree, &rel);
        }
    }

    /// Every open text file says since when it has unsaved edits (see [`crate::scheduler::Retry::look`]).
    pub(crate) fn look_at_texts(&mut self) {
        for d in self.text_tabs.values_mut().filter_map(|t| t.doc.as_mut()) {
            d.retry.look(d.dirty, d.last_edit);
        }
    }

    /// When the first text file that is not saved is due (PERF-021).
    pub(crate) fn texts_due(&self, wait: Duration, limit: Duration) -> Option<Instant> {
        self.text_tabs.values().filter_map(|t| t.doc.as_ref()).filter(|d| d.dirty).map(|d| d.retry.due(d.last_edit, wait, limit)).min()
    }
}
