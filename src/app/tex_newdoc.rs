//! "New document from a template…" in the window (TEX-071, TEX-074): opening the wizard from the file
//! list, its dialog, and making the note and the files next to it in the vault. The note is made as
//! a new note is (named, put in the folder, opened in the editor, with the date prefix of the vault
//! when it has one).

use super::{Modal, ShaleApp};
use crate::pdf::tex::newdoc::{Starter, Wizard};
use crate::pdf::tex::newdoc_ui::{self, Act};
use crate::pdf::tex::setup::{Return, Step};
use eframe::egui;
use std::path::{Path, PathBuf};

impl ShaleApp {
    /// Open the wizard for a new document in `folder` (the vault's top when empty).
    pub fn open_new_tex_document(&mut self, folder: &Path) {
        let Some(v) = self.vault.as_ref() else { return };
        self.open_modal(Modal::NewTexDocument(Box::new(Wizard::new(&v.root, folder.to_path_buf()))));
    }

    /// The dialog of the wizard, one frame. Returns whether it stays open.
    pub(crate) fn new_tex_document_dialog(&mut self, ctx: &egui::Context, w: &mut Wizard) -> bool {
        w.addon = self.tex.latex.as_ref().err().cloned();
        match newdoc_ui::show(ctx, w) {
            Some(Act::Create) => {
                if let Some(starter) = w.starter() {
                    let name = w.current_kind().map(|k| k.name.clone()).unwrap_or_default();
                    // the window only tries the lock (SYNC-149): busy, or the folder is gone, the dialog stays open with its choices and says why
                    let Some(tree) = self.try_hold_sync_tree() else {
                        self.toast(crate::i18n::tr("tex-tree-busy"));
                        return true;
                    };
                    if !self.vault.as_ref().is_some_and(|v| w.folder.as_os_str().is_empty() || v.root.join(&w.folder).is_dir()) {
                        self.toast(crate::i18n::tr("tex-folder-gone"));
                        return true;
                    }
                    self.create_tex_document(tree, &w.folder, &name, &starter);
                }
                false
            }
            Some(Act::SetUp) => {
                self.open_tex_setup(Some(Step::Templates), Return::Nothing);
                false
            }
            Some(Act::OpenAddon) => {
                if let Some(note) = w.addon.take() {
                    self.open_addon_page(&note.addon, None);
                }
                false
            }
            Some(Act::Cancel) => false,
            None => true,
        }
    }

    /// Make the note called `name` from the starter in `folder`, and the files it names next to it
    /// (a file that is there already stays as it is: the note's `bibliography:` may be that one).
    /// Returns the note's path.
    ///
    /// `tree` is the lock on the vault's files: the files of the starter are written under it, and it is let go before the note is made,
    /// which takes the lock for itself.
    pub fn create_tex_document(&mut self, tree: crate::git::TreeGuard, folder: &Path, name: &str, starter: &Starter) -> Option<PathBuf> {
        let v = self.vault.as_mut()?;
        let mut kept = vec![];
        for (file, bytes) in &starter.files {
            let rel = folder.join(file);
            let made = v.abs_checked(&rel).and_then(|abs| {
                if let Some(dir) = abs.parent() {
                    // a folder that cannot be made is a failure, never "the file is there already":
                    // below a file Windows answers AlreadyExists (os error 183) for that file
                    crate::fsutil::make_dirs_in(&v.root, dir).map_err(|e| std::io::Error::other(e.to_string()))?;
                }
                crate::fsutil::create_new(&abs, bytes)
            });
            match made {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => kept.push(file.clone()),
                Err(e) => {
                    self.toast(format!("Could not create {file}: {e}"));
                    return None;
                }
            }
        }
        drop(tree);
        let rel = self.create_note_with(folder, name, false, Some(&starter.text));
        if rel.is_some() && !kept.is_empty() {
            self.toast_note(format!("Kept the {} that is in the folder already", kept.join(", ")), folder.to_path_buf());
        }
        rel
    }
}
