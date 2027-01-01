//! The question before a shared file is changed or deleted (VAULT-063 to VAULT-066, ADR-0063 §5,
//! #999): the state of the open question, the check every edit Shale writes itself goes through
//! ([`ShaleApp::guard_shared_edit`], today the drawing editor's save), and what happens after the
//! answer. The decisions are pure and in [`crate::media::shared_edit`].

use super::{ShaleApp, View};
use crate::git::TreeGuard;
use crate::media::shared_edit::{self, Batch, Question, Reply, Verdict};
use crate::vault::rel_to_string;
use eframe::egui;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// What the window keeps of the question: the one being asked, the files the person answered
/// "change it for all" for while they are open, the batch (VAULT-066) and an answer to carry out.
#[derive(Default)]
pub struct SharedEdit {
    /// The question on screen; the edit that asked it writes nothing until it is answered.
    pub asking: Option<Question>,
    /// Open files answered with "Change it for all these notes": their next saves do not ask again.
    approved: HashSet<PathBuf>,
    /// The batch edit that is running, if one is: its files ask per file (VAULT-066).
    pub batch: Option<Batch>,
    /// An answer (or what a batch remembered) that is carried out outside the save that asked.
    todo: Option<(PathBuf, Reply)>,
}

impl ShaleApp {
    /// Whether the edit of the open file `rel` may be written now (VAULT-063): true when at most one
    /// note links to it or the person answered "change it for all". Otherwise false and nothing is
    /// written: the question is put (one at a time), or a batch's remembered answer is queued.
    pub(crate) fn guard_shared_edit(&mut self, rel: &Path) -> bool {
        self.shared_edit.approved.retain(|r| self.drawings.contains_key(r));
        if self.shared_edit.approved.contains(rel) {
            return true;
        }
        let Some(v) = self.vault.as_ref() else { return true };
        let linkers = shared_edit::linkers_of(&self.vault_cache.backlinks(v, rel));
        let verdict = match &self.shared_edit.batch {
            Some(b) => b.verdict(&linkers),
            None if shared_edit::edit_needs_question(&linkers) => Verdict::Ask,
            None => Verdict::Write,
        };
        match verdict {
            Verdict::Write => true,
            Verdict::Stop => {
                self.shared_edit.todo = Some((rel.to_path_buf(), Reply::Cancel));
                false
            }
            Verdict::CopyFor(note) => {
                self.shared_edit.todo = Some((rel.to_path_buf(), Reply::Copy(note)));
                false
            }
            Verdict::Ask => {
                if self.shared_edit.asking.is_none() && self.shared_edit.todo.is_none() {
                    let context = shared_edit::context_note(&linkers, self.came_from(rel).as_deref());
                    let in_batch = self.shared_edit.batch.is_some();
                    self.shared_edit.asking = Some(Question { file: rel.to_path_buf(), linkers, context, in_batch, remember: false });
                }
                false
            }
        }
    }

    /// The note whose link led to the drawing `rel` in the tab that shows it: the previous view of
    /// that tab, when it is a note.
    fn came_from(&self, rel: &Path) -> Option<PathBuf> {
        let tab = self.all_tabs().find(|t| matches!(&t.view, View::Drawing(p) if p == rel))?;
        match tab.back.last()? {
            View::Note(n) => Some(n.clone()),
            _ => None,
        }
    }

    /// Once a frame: carry out an answer, and show the question that is open (VAULT-063, VAULT-066).
    pub(crate) fn shared_edit_dialog(&mut self, ctx: &egui::Context) {
        if let Some((file, reply)) = self.shared_edit.todo.take() {
            self.finish_shared_edit(&file, reply);
        }
        let Some(q) = self.shared_edit.asking.as_mut() else { return };
        let Some(reply) = shared_edit::show(ctx, q) else { return };
        let Some(q) = self.shared_edit.asking.take() else { return };
        if let Some(b) = self.shared_edit.batch.as_mut() {
            b.answer(&reply, q.remember);
        }
        self.finish_shared_edit(&q.file, reply);
    }

    /// Do what the answer says for the open drawing `file`.
    pub(crate) fn finish_shared_edit(&mut self, file: &Path, reply: Reply) {
        match reply {
            Reply::All => {
                self.shared_edit.approved.insert(file.to_path_buf());
                // the window never waits here: busy, the drawing stays dirty and the autosave saves it, with the answer remembered (SYNC-160)
                if let Some(tree) = self.try_hold_sync_tree() {
                    self.save_drawing(&tree, file);
                }
            }
            Reply::Copy(note) => self.save_copy_for_note(file, &note),
            Reply::Cancel => {
                // the file stays as it was (VAULT-063): the buffer takes what is on disk
                self.reload_drawing_from_outside(file);
                self.toast_note(format!("“{}” is shared by several notes and was not changed", rel_to_string(file)), file.to_path_buf());
            }
        }
    }

    /// "Make a copy for this note" (VAULT-064): the edited drawing goes into a new file, only the link
    /// of `note` follows it, and the shared file keeps its bytes; the copy opens.
    pub(in crate::app) fn save_copy_for_note(&mut self, file: &Path, note: &Path) {
        let text = match self.drawings.get_mut(file).map(|d| d.text_to_save()) {
            Some(Ok(t)) => t,
            Some(Err(e)) => return self.toast_note(format!("Could not make a copy of “{}”: {e}", rel_to_string(file)), file.to_path_buf()),
            None => return,
        };
        // one hold for the save of the note, the copy and the link (SYNC-160): busy, nothing is made, the drawing stays dirty and the question comes again
        let Some(tree) = self.hold_sync_tree() else { return self.toast_note(format!("Could not make a copy of “{}”: the sync is still changing files", rel_to_string(file)), file.to_path_buf()) };
        // the note's own unsaved edits are written first, so its link is rewritten in what the person sees
        self.save_note(&tree, note);
        let dest = match self.write_copy(&tree, &text, note, file) {
            Ok(d) => d,
            Err(e) => return self.toast_note(format!("Could not make a copy of “{}”: {e}", rel_to_string(file)), file.to_path_buf()),
        };
        let rewrite = self.vault.as_ref().and_then(|v| v.retargeted_note_text(note, file, &dest));
        let linked = match rewrite {
            Some((old, new)) => self.change_note_held(&tree, note, &|t| {
                if *t == old {
                    t.clone_from(&new);
                    true
                } else {
                    false
                }
            }),
            None => false,
        };
        self.reload_drawing_from_outside(file);
        self.open(&dest, false);
        if linked {
            let text = format!("Saved a copy for “{}” as “{}”; the other notes keep “{}”", rel_to_string(note), rel_to_string(&dest), rel_to_string(file));
            let message = crate::messages::Message::new(text).link(rel_to_string(note), crate::messages::Target::Note(note.to_path_buf()));
            self.say(message.link(rel_to_string(&dest), crate::messages::Target::Note(dest.clone())).link(rel_to_string(file), crate::messages::Target::Note(file.to_path_buf())));
        } else {
            self.toast_note(format!("Saved the copy as “{}”, but the link in “{}” could not be changed", rel_to_string(&dest), rel_to_string(note)), note.to_path_buf());
        }
    }

    /// Write the copy of the drawing `file` for `note` as a new file (never over one) and index it.
    fn write_copy(&mut self, tree: &TreeGuard, text: &str, note: &Path, file: &Path) -> Result<PathBuf, String> {
        let sources: Vec<PathBuf> = crate::source_folders::source_folders(&self.vdata, &self.cfg).into_iter().map(|f| f.folder.split('/').collect()).collect();
        let v = self.vault.as_mut().ok_or("no vault is open")?;
        tree.covers(&v.root).map_err(|e| e.to_string())?;
        let dest = shared_edit::copy_path(&v.root, note, file, &sources);
        let abs = v.abs_checked(&dest).map_err(|e| e.to_string())?;
        if let Some(dir) = abs.parent() {
            crate::fsutil::make_dirs_in(&v.root, dir).map_err(|e| e.to_string())?;
        }
        crate::fsutil::create_new(&abs, text.as_bytes()).map_err(|e| e.to_string())?;
        v.rescan();
        Ok(dest)
    }

    /// The notes that link to the file `rel`, when deleting it must name them first (VAULT-065);
    /// empty for a file no note links to (it is trashed as before) and for a note.
    pub(crate) fn trash_linkers(&mut self, rel: &Path) -> Vec<PathBuf> {
        let Some(v) = self.vault.as_ref() else { return Vec::new() };
        let linkers = shared_edit::linkers_of(&self.vault_cache.backlinks(v, rel));
        if shared_edit::delete_needs_question(rel, &linkers) {
            linkers
        } else {
            Vec::new()
        }
    }

    /// Start a batch edit: every shared file of it is asked about (VAULT-066). No editor makes one yet.
    #[cfg(test)]
    pub(crate) fn begin_shared_batch(&mut self) {
        self.shared_edit.batch = Some(Batch::default());
    }
}
