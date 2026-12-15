//! Saving the text files that are open for editing (EDIT-315): the same safe write, conflict rule, autosave timing and
//! exit rescue as a note, and none of a note's own steps (no front matter, no stamps, no rules). What is written is the buffer.

use crate::app::{conflict_message, ShaleApp};
use crate::vault::{rel_to_string, Saved};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

impl ShaleApp {
    /// Save the buffer of the text file `rel` now: the bytes the person typed through the vault's safe write. A file changed by
    /// another program is a conflict as for a note: the buffer is saved as a copy and takes the other version; a failure keeps
    /// the buffer dirty and is shown once. After a `.bib` the bibliography is read again (its modified time moved, JOB-039). **The caller holds the tree
    /// lock** (SYNC-013): the save writes the file and, the first time, a snapshot of the original is made under it (`history_keep_original`); the lock is
    /// not re-entrant, so it is not taken here. `flush_all` and the autosave hold it; Save as UTF-8 takes it if it is free.
    pub fn save_text(&mut self, rel: &Path) {
        // the first write of a file: what is on disk now is its first version, kept before it is written over (EDIT-315, SYNC-034)
        if let Some(doc) = self.text_tabs.get_mut(rel).and_then(|t| t.doc.as_mut()).filter(|d| d.dirty && !d.original_kept) {
            doc.original_kept = true;
            self.history_keep_original(rel);
        }
        let (Some(v), Some(doc)) = (self.vault.as_mut(), self.text_tabs.get_mut(rel).and_then(|t| t.doc.as_mut())) else { return };
        if !doc.dirty {
            return;
        }
        let name = rel_to_string(rel);
        let (mut reload, mut snapshot) = (None, false);
        let rendered = match doc.render() {
            Ok(r) => r,
            Err((c, line)) => {
                // the character set cannot hold it: nothing is written, and the tab offers UTF-8 (EDIT-315)
                let m = format!("“{name}” was not saved: “{c}” on line {line} is not in {}. Save as UTF-8 to keep it.", doc.charset.name());
                let first = doc.blocked.is_none();
                (doc.blocked, doc.save_error) = (Some((c, line)), Some(m.clone()));
                doc.retry.failed(doc.last_edit, crate::scheduler::now());
                if first {
                    self.toast(m);
                }
                return;
            }
        };
        let msg = match v.save_bytes_checked(rel, &rendered.bytes, doc.base) {
            Ok(Saved::Written(stamp)) => {
                doc.settle(&rendered, stamp);
                // a saved text file is kept in the history like a note, up to the size limit (SYNC-033, EDIT-315)
                snapshot = rendered.bytes.len() <= crate::limits::MAX_TEXT_FILE_BYTES;
                None
            }
            Ok(Saved::Conflict { copy, .. }) => {
                reload = Some(v.abs(rel));
                Some(conflict_message(&name, &rel_to_string(&copy)))
            }
            Err(e) => {
                let m = format!("Could not save “{name}”: {e}. Your changes are kept in the open file.");
                let first = doc.save_error.as_deref() != Some(m.as_str());
                doc.save_error = Some(m.clone());
                doc.retry.failed(doc.last_edit, crate::scheduler::now());
                first.then_some(m)
            }
        };
        if let Some(abs) = reload {
            if let Some(tab) = self.text_tabs.get_mut(rel) {
                tab.take_disk(&abs);
            }
        }
        if snapshot {
            self.history.note_saved(rel);
        }
        if let Some(m) = msg {
            self.toast(m);
        }
    }

    /// The open text files with unsaved edits.
    pub(crate) fn dirty_texts(&self) -> Vec<PathBuf> {
        self.text_tabs.iter().filter(|(_, t)| t.doc.as_ref().is_some_and(|d| d.dirty)).map(|(r, _)| r.clone()).collect()
    }

    /// Save every text file with unsaved edits (the save key, the end of a sync, the exit); the caller holds the tree lock.
    pub(crate) fn flush_texts(&mut self) {
        for rel in self.dirty_texts() {
            self.save_text(&rel);
        }
    }

    /// Autosave: the text files whose edit has rested for `wait` are saved.
    pub(crate) fn autosave_texts(&mut self, now: Instant, wait: Duration) {
        let due: Vec<PathBuf> = self.text_tabs.iter().filter(|(_, t)| t.doc.as_ref().is_some_and(|d| d.dirty && now >= d.retry.due(d.last_edit, d.last_edit + wait))).map(|(r, _)| r.clone()).collect();
        for rel in due {
            self.save_text(&rel);
        }
    }

    /// When the first text file that is not saved has rested long enough to be (PERF-021).
    pub(crate) fn texts_due(&self, wait: Duration) -> Option<Instant> {
        self.text_tabs.values().filter_map(|t| t.doc.as_ref()).filter(|d| d.dirty).map(|d| d.retry.due(d.last_edit, d.last_edit + wait)).min()
    }

    /// At exit: what still could not be saved of the text files, to go to the recovery folder (DATA-011).
    pub(crate) fn texts_to_rescue(&self) -> Vec<(PathBuf, Vec<u8>)> {
        self.text_tabs.iter().filter_map(|(r, t)| t.doc.as_ref().filter(|d| d.dirty).and_then(|d| d.render().ok()).map(|rendered| (r.clone(), rendered.bytes))).collect()
    }
}
