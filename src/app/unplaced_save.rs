//! "Save as…" for an open note whose file is at neither place after a failed move (VAULT-078, #1735): the text goes into a new file that the person picks,
//! never over one that is there and readable by the owner alone, and the note is from then on a note like any other.

use crate::app::ShaleApp;
use crate::git::TreeGuard;
use crate::i18n::{tr, tr_args};
use crate::vault::{kind_of, rel_to_string, FileKind, Stamp};
use eframe::egui::{self, RichText, Ui};
use std::path::{Path, PathBuf};

/// The key under which the dialog is asked: one per note, so that an answer is never given to another one.
fn pick_key(rel: &Path) -> String {
    format!("unplaced-save-as:{}", rel_to_string(rel))
}

impl ShaleApp {
    /// Whether the note `rel` is open with a text and has no file that a save may go to.
    fn is_unplaced_note(&self, rel: &Path) -> bool {
        self.notes.get(rel).is_some_and(|d| d.unreadable.is_none()) && self.vault.as_ref().is_some_and(|v| v.unplaced.contains(rel) && v.abs(rel).symlink_metadata().is_err())
    }

    /// The offer above an unplaced note; with the reason when no save has failed yet to give it.
    pub(crate) fn unplaced_bar(&mut self, ui: &mut Ui, rel: &Path) {
        if !self.is_unplaced_note(rel) {
            return;
        }
        if self.notes.get(rel).is_some_and(|d| d.save_error.is_none()) {
            let why = tr_args("move-job-unplaced", &[("name", rel_to_string(rel).as_str())]);
            ui.label(RichText::new(why).small().color(crate::theme::palette().link_missing));
        }
        if ui.button(tr("unplaced-save-as-button")).clicked() {
            self.ask_save_unplaced(ui.ctx(), rel);
        }
    }

    /// Ask for the folder and the name of the new file.
    pub(crate) fn ask_save_unplaced(&mut self, ctx: &egui::Context, rel: &Path) {
        let Some(v) = self.vault.as_ref() else { return };
        let root = v.root.clone();
        let folder = rel.parent().map(|p| v.abs(p)).filter(|d| d.is_dir()).unwrap_or_else(|| root.clone());
        let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let key = pick_key(rel);
        // an answer to an earlier ask that nobody took is not an answer to this one
        let _ = self.pick.take(&key);
        let request = crate::file_picker::Request::save(&tr("unplaced-save-as-title"), &name).filter(crate::file_picker::Filter::new("Markdown", &["md"])).start(folder);
        self.pick.ask(&key, request);
        self.move_job.save_as = Some((root, rel.to_path_buf()));
        ctx.request_repaint();
    }

    /// The answer of the dialog, taken as soon as it is there. Asked in every frame.
    pub(super) fn unplaced_save_answer(&mut self) {
        let Some((root, rel)) = &self.move_job.save_as else { return };
        let Some(picked) = self.pick.take(&pick_key(rel)) else { return };
        let same_vault = self.vault.as_ref().is_some_and(|v| v.root == *root);
        let rel = rel.clone();
        self.move_job.save_as = None;
        if let Some(dest) = picked.first().filter(|_| same_vault) {
            self.save_unplaced_as(&rel, dest);
        }
    }

    /// Write the text of the unplaced note `rel` into the new file `dest`. Refused or failed, nothing changes and the person is told why.
    pub(crate) fn save_unplaced_as(&mut self, rel: &Path, dest: &Path) {
        let Some(tree) = self.hold_for_new_note() else { return };
        // (asked after the hold: taking it may have followed a move)
        if !self.is_unplaced_note(rel) {
            return;
        }
        match self.write_unplaced(&tree, rel, dest) {
            Ok(new) => self.toast_note(tr_args("unplaced-save-as-done", &[("name", rel_to_string(&new).as_str())]), new),
            Err(why) => self.toast_note(tr_args("unplaced-save-as-failed", &[("name", rel_to_string(rel).as_str()), ("why", why.as_str())]), rel.to_path_buf()),
        }
    }

    fn write_unplaced(&mut self, tree: &TreeGuard, rel: &Path, dest: &Path) -> Result<PathBuf, String> {
        let taken = || tr("unplaced-save-as-taken");
        let root = self.vault.as_ref().map(|v| v.root.clone()).ok_or_else(taken)?;
        let new = new_place(&root, dest)?;
        // another buffer may stand at a path that has no file: it keeps it
        if self.buffer_paths().contains(&new) || self.vault.as_ref().is_some_and(|v| v.unplaced.contains(&new)) {
            return Err(taken());
        }
        let text = self.notes.get(rel).map(|d| d.text.to_string()).ok_or_else(taken)?;
        let v = self.vault.as_mut().ok_or_else(taken)?;
        v.create_file_as_is(tree, &new, &text).map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { taken() } else { e.to_string() })?;
        v.unplaced.remove(rel);
        self.after_move(rel, &new, false, &[]);
        if let Some(doc) = self.notes.get_mut(&new) {
            (doc.base, doc.dirty, doc.save_error) = (Stamp::of(&text), false, None);
            doc.retry.clear();
        }
        self.history.note_saved(&new);
        // the new file holds the text now: a recovery file of the old name with that very text is not offered at the next start (DATA-044); any other stays
        for file in self.close_hold.placed.take_rescued(&crate::app::keep_texts::buffer_id(rel)) {
            if crate::fsutil::read(&file).is_ok_and(|bytes| bytes == text.as_bytes()) {
                self.remove_safety_copy(&file);
            }
        }
        Ok(new)
    }
}

/// Where `dest` lies in the vault at `root`, if a note may be made there: inside the vault, in no hidden folder, with a name that every system takes. A
/// name without the ending of a note gets `.md`.
fn new_place(root: &Path, dest: &Path) -> Result<PathBuf, String> {
    let (Some(folder), Some(name)) = (dest.parent(), dest.file_name().and_then(|n| n.to_str())) else { return Err(tr("unplaced-save-as-not-note")) };
    let name = name.trim();
    let problems = crate::fsutil::portable_problems(name, crate::fsutil::TYPED_NAME_MAX);
    if !problems.is_empty() {
        return Err(problems.join("; "));
    }
    let name = if crate::markdown::strip_md_ext(name) == name { format!("{name}.md") } else { name.to_string() };
    let (root, folder) = (crate::known_vaults::canonical(root), crate::known_vaults::canonical(folder));
    let Ok(folder) = folder.strip_prefix(&root) else { return Err(tr("unplaced-save-as-outside")) };
    let new = folder.join(name);
    let hidden = |part: std::path::Component| {
        let part = part.as_os_str().to_string_lossy();
        part.starts_with('.') || crate::git::names::is_git_folder_name(&part)
    };
    if new.components().any(hidden) {
        return Err(tr("unplaced-save-as-hidden"));
    }
    if kind_of(&new) != FileKind::Note || crate::drawing::excalidraw_md::is_drawing_path(&new) {
        return Err(tr("unplaced-save-as-not-note"));
    }
    Ok(new)
}
