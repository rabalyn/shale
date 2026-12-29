//! "Copy into the vault" in the window (MEDIA-021, MEDIA-031): the files that the outside links of a
//! note, or the outside pictures of a drawing, name are copied to `z_media/…` in a background job (the files may be big and on a slow disk,
//! JOB-001), and when the job has ended the note's links point at the copies.

use super::{ShaleApp, View};
use crate::busy::{Key, Task};
use crate::media::copy_in::{self, Copied};
use crate::vault::rel_to_string;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

/// The task of the copy of outside media into the vault (MEDIA-021, JOB-023): it can stop between two files.
pub const OUTSIDE_COPY: Key = Key::new("outside-copy");

/// The copy that runs: the note whose links it is for.
pub struct OutsideCopy {
    rel: PathBuf,
    job: Receiver<Result<Copied, String>>,
    // held while the copy runs: listed with the other busy tasks, and gone with the vault's state (VAULT-037)
    _task: Task,
}

impl ShaleApp {
    /// Copy the files of the outside links of the note `rel` into the vault: of the one link with
    /// this target (`only`), or of all of them. One copy runs at a time.
    pub fn copy_outside(&mut self, rel: &Path, only: Option<String>) {
        if self.busy.is_running(&OUTSIDE_COPY) {
            self.toast("Files are being copied into the vault already");
            return;
        }
        let Some(v) = self.vault.as_ref() else { return };
        let drawing = self.drawings.get(rel);
        let mut targets = match (self.notes.get(rel), drawing) {
            (Some(doc), _) => {
                if doc.unreadable.is_some() {
                    self.toast_note(format!("“{}” could not be read, so it is not changed", rel_to_string(rel)), rel.to_path_buf());
                    return;
                }
                v.outside_targets(&doc.text, rel)
            }
            (None, Some(d)) if d.error.is_some() || d.read_only.is_some() => {
                self.toast_note(format!("“{}” could not be read or is read-only, so it is not changed", rel_to_string(rel)), rel.to_path_buf());
                return;
            }
            (None, Some(d)) => crate::drawing::pictures::outside_targets(&d.scene, v, rel),
            (None, None) => return,
        };
        targets.retain(|t| only.as_ref().is_none_or(|o| o == t));
        if targets.is_empty() {
            self.toast(if drawing.is_some() { "This drawing has no picture from outside the vault" } else { "This note links no media from outside the vault" });
            return;
        }
        let (root, libraries, date) = (v.root.clone(), v.libraries().to_vec(), crate::media::local_date());
        let ctx = self.ctx.clone();
        let Some(mut task) = self.busy.begin(OUTSIDE_COPY, "Copying media into the vault…") else { return };
        let cancel = task.cancellable();
        self.outside_copy = Some(OutsideCopy {
            rel: rel.to_path_buf(),
            job: crate::jobs::spawn(
                move || copy_in::copy_into(&root, &libraries, &targets, date, &cancel),
                move || {
                    if let Some(c) = ctx {
                        c.request_repaint();
                    }
                },
            ),
            _task: task,
        });
    }

    /// Every frame: collect a finished copy.
    pub(crate) fn outside_copy_tick(&mut self) {
        let Some(c) = &self.outside_copy else { return };
        let result = match c.job.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("the copy stopped unexpectedly".into()),
        };
        let Some(OutsideCopy { rel, .. }) = self.outside_copy.take() else { return };
        match result {
            Ok(copied) => self.copied_into_vault(&rel, copied),
            Err(e) => self.toast(format!("Could not copy into the vault: {e}")),
        }
    }

    /// The files are in the vault: the new files are indexed, and the note's links point at them.
    /// A note that is open for editing gets them in its next frame, as one step of its undo (the
    /// editor knows the cursor); in the reading view, or when no editor shows the note, the text
    /// is changed and saved here.
    fn copied_into_vault(&mut self, rel: &Path, copied: Copied) {
        let mut message = copied.message();
        if !copied.done.is_empty() {
            self.rescan();
            let mut editing = false;
            for t in self.all_tabs_mut().filter(|t| matches!(&t.view, View::Note(p) if p == rel) && !t.reading) {
                t.editor.pending_relink = Some((rel.to_path_buf(), copied.done.clone()));
                editing = true;
            }
            if self.drawings.contains_key(rel) && !self.notes.contains_key(rel) {
                self.relink_drawing(rel, &copied.done);
            } else if !editing && self.notes.contains_key(rel) {
                self.relink_note(rel, &copied.done);
            } else if !editing {
                message.push_str(&format!(". “{}” is not open, so its links were left as they are", rel_to_string(rel)));
            }
        }
        self.say(crate::messages::Message::new(message).open(crate::messages::Target::Note(rel.to_path_buf())));
    }

    /// Point the links of the note `rel` at the copies, without an editor: the open buffer is changed and saved
    /// like a ticked task (EDIT-007).
    fn relink_note(&mut self, rel: &Path, done: &[(String, PathBuf)]) {
        let Some(tree) = self.hold_sync_tree() else { return };
        let Some(doc) = self.notes.get_mut(rel) else { return };
        let Some(r) = copy_in::relink(&doc.text, done) else { return };
        doc.text = (r.text).into();
        doc.dirty = true;
        doc.last_edit = crate::scheduler::now();
        let text = doc.text.clone();
        if let Some(v) = self.vault.as_mut() {
            v.set_note_text(rel, &text);
        }
        self.save_note(&tree, rel);
    }

    /// Point the pictures of the drawing `rel` at the copies and save it: one save, so one step of
    /// its history (MEDIA-031).
    fn relink_drawing(&mut self, rel: &Path, done: &[(String, PathBuf)]) {
        let Some(tree) = self.hold_sync_tree() else { return };
        if self.drawings.get_mut(rel).is_some_and(|d| d.relink_pictures(done)) {
            self.save_drawing(&tree, rel);
        }
    }
}
