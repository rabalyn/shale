//! What was typed for a new note or folder stays while the vault's files are busy (SYNC-164): the new-folder dialog stays open, and a new note whose
//! name (and template answers) are only in a flow of the command palette is kept in a dialog of its own until it can be made.

use super::{Modal, ShaleApp};
use crate::git::TreeGuard;
use crate::templates as tpl;
use eframe::egui::{self, Key};
use std::path::{Path, PathBuf};

/// A new note that could not be made because the vault's files were busy.
pub struct KeptNote {
    /// The vault it was asked in.
    pub(crate) root: PathBuf,
    pub(crate) folder: PathBuf,
    pub(crate) what: KeptWhat,
}

/// What the note is made of.
pub enum KeptWhat {
    /// The name typed in "New note" (empty: "Untitled").
    Single { name: String },
    /// The note of a template, everything answered (the name is the template's `filename` or the typed title).
    Template { own_filename: bool, made: tpl::Expanded },
}

impl KeptNote {
    /// The name the dialog shows, and what would be lost with it: the name and the text.
    pub(crate) fn texts(&self) -> (&str, &str) {
        match &self.what {
            KeptWhat::Single { name } => (name, ""),
            KeptWhat::Template { made, .. } => (&made.file_name, &made.text),
        }
    }
}

/// Where, in characters, the place `cursor` (a byte of `made`) is in `written`, the note that was made of `made`. The stamps of
/// VAULT-045 change lines of the front matter only: a place in it is found again by its line, a place behind it counted from the end.
fn cursor_in(made: &str, cursor: usize, written: &str) -> usize {
    let bare = |l: &str| l.trim_end_matches(['\n', '\r']).to_string();
    let start = made[..cursor].rfind('\n').map_or(0, |i| i + 1);
    if made[..start].matches('\n').count() < crate::markdown::front_matter_lines(made) {
        let line = bare(made[start..].split_inclusive('\n').next().unwrap_or_default());
        let mut same_before = made[..start].split_inclusive('\n').filter(|l| bare(l) == line).count();
        let mut at = 0;
        for l in written.split_inclusive('\n') {
            if bare(l) == line {
                if same_before == 0 {
                    return at + made[start..cursor].chars().count();
                }
                same_before -= 1;
            }
            at += l.chars().count();
        }
    }
    written.chars().count().saturating_sub(made[cursor..].chars().count())
}

impl ShaleApp {
    /// Makes the new note `what` in `folder`, or keeps it in the dialog when the files are busy (the window only tries the lock, SYNC-160).
    pub(super) fn make_or_keep_note(&mut self, folder: &Path, what: KeptWhat) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        let note = KeptNote { root, folder: folder.to_path_buf(), what };
        match self.try_hold_sync_tree() {
            Some(tree) => self.make_kept_note(tree, &note),
            None => self.open_modal(Modal::NewNoteKept(Box::new(note))),
        }
    }

    /// Writes the note under `tree`, lets it go and opens the note.
    fn make_kept_note(&mut self, tree: TreeGuard, note: &KeptNote) {
        match &note.what {
            KeptWhat::Single { name } => {
                let rel = self.make_single_note_held(&tree, &note.folder, name);
                drop(tree);
                if let Some(rel) = rel {
                    self.open_new_note(&rel, false);
                }
            }
            KeptWhat::Template { own_filename, made } => {
                let named = if *own_filename { made.file_name.trim().to_string() } else { self.with_date_prefix_in(&note.folder, &made.file_name) };
                let rel = self.make_note_held(&tree, &note.folder, &made.file_name, &named, Some(&made.text));
                drop(tree);
                let Some(rel) = rel else { return };
                self.open(&rel, false);
                if let (Some(doc), Some(tab)) = (self.notes.get(&rel), self.tabbar.tabs.get_mut(self.tabbar.active)) {
                    tab.editor.request_focus = true;
                    tab.editor.pending_cursor = Some(cursor_in(&made.text, made.cursor, &doc.text));
                }
            }
        }
    }

    /// The dialog of a kept note, one frame; false: close it.
    pub(crate) fn kept_note_dialog(&mut self, ctx: &egui::Context, note: &KeptNote) -> bool {
        if self.vault.as_ref().is_none_or(|v| v.root != note.root) {
            return false;
        }
        let mut answer = None;
        let resp = crate::dialog::Dialog::new("new-note-kept", crate::i18n::tr("new-note-kept-title")).width(420.0).show(ctx, |ui| {
            let name = note.texts().0;
            let name = if name.is_empty() { "Untitled" } else { name };
            crate::theme::paragraph(ui, crate::i18n::tr_args("new-note-kept-text", &[("name", name)]));
            ui.horizontal(|ui| {
                if ui.button(crate::i18n::tr("new-note-kept-create")).clicked() {
                    answer = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(false);
                }
            });
        });
        match answer {
            Some(true) => match self.try_hold_sync_tree() {
                Some(tree) => {
                    self.make_kept_note(tree, note);
                    false
                }
                None => {
                    self.toast(crate::i18n::tr("templates-tree-busy"));
                    true
                }
            },
            Some(false) => false,
            None => !resp.should_close(),
        }
    }

    /// The "New folder" dialog, one frame; false: close it. Busy, it stays with the typed name.
    pub(crate) fn new_folder_dialog(&mut self, ctx: &egui::Context, parent: &Path, name: &mut String) -> bool {
        let mut keep = true;
        let resp = crate::dialog::Dialog::new("new-folder", "New folder").width(380.0).show(ctx, |ui| {
            let r = ui.add(egui::TextEdit::singleline(name).hint_text("Folder name").desired_width(f32::INFINITY));
            r.request_focus();
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            ui.horizontal(|ui| {
                if (ui.button("Create").clicked() || enter) && !name.trim().is_empty() {
                    match self.create_folder(parent, name) {
                        Ok(rel) => {
                            let mut p = Some(rel.as_path());
                            while let Some(dir) = p.filter(|d| !d.as_os_str().is_empty()) {
                                self.tree.expanded.insert(dir.to_path_buf());
                                p = dir.parent();
                            }
                            keep = false;
                        }
                        Err(e) => {
                            keep = e == crate::i18n::tr("templates-tree-busy");
                            self.toast(format!("Could not create folder: {e}"));
                        }
                    }
                }
                if ui.button("Cancel").clicked() {
                    keep = false;
                }
            });
        });
        keep && !resp.should_close()
    }
}
