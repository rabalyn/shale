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
        self.keep_original_of(rel);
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
        // a file that Save as UTF-8 or Convert to UTF-8 changes: what is on disk goes to the trash first, as a note's does (DATA-008)
        let keep = doc.was.map(|set| format!("original, {}", set.name()));
        let msg = match v.save_bytes_keeping(rel, &rendered.bytes, doc.base, keep.as_deref()) {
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
        if let Some(original) = kept {
            self.toast(format!("“{name}” is saved as UTF-8. The original is kept as “{}” in the trash", rel_to_string(&original)));
        }
    }

    /// The first write of a text file: what is on disk now is its first version, kept before it is written over (EDIT-315, SYNC-034). It goes into
    /// the history; when the history cannot hold it (busy, an error) the bytes go to the trash instead, and when that fails too the person is told and
    /// the save goes on: what was typed is never held back. Settled once, so that it does not come back at every autosave.
    fn keep_original_of(&mut self, rel: &Path) {
        if !self.text_tabs.get(rel).and_then(|t| t.doc.as_ref()).is_some_and(|d| d.dirty && !d.original_kept) {
            return;
        }
        if !self.history_keep_original(rel) {
            self.keep_original_in_trash(rel);
        }
        if let Some(doc) = self.text_tabs.get_mut(rel).and_then(|t| t.doc.as_mut()) {
            doc.original_kept = true;
        }
    }

    /// The file on disk, before the first save writes over it, into the vault's trash (the history could not keep it).
    fn keep_original_in_trash(&mut self, rel: &Path) {
        let Some(v) = self.vault.as_ref() else { return };
        let Ok(bytes) = crate::fsutil::read(v.abs(rel)) else { return };
        let name = rel_to_string(rel);
        let told = match v.trash_bytes(rel, "original", &bytes) {
            Ok(kept) => format!("The history could not keep “{name}” as it was, so the file is in the trash as “{}”", rel_to_string(&kept)),
            Err(e) => format!("“{name}” as it was could not be kept in the history or in the trash ({e}); it is saved all the same"),
        };
        self.toast(told);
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
}
