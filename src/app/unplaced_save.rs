//! "Save as…" for an open file that is at neither place after a failed move (VAULT-078, #1735, #1742): a note, a drawing, a text file or a diagram. The bytes
//! a normal save would write go into a new file that the person picks, never over one that is there and readable by the owner alone, and the buffer is from
//! then on a buffer like any other.

use super::buffers::BufferKind;
use super::diagram_save::DiagramCopy;
use crate::app::ShaleApp;
use crate::git::TreeGuard;
use crate::i18n::{tr, tr_args};
use crate::text_view::edit::Rendered;
use crate::vault::{kind_of, rel_to_string, Stamp};
use eframe::egui::{self, RichText, Ui};
use std::path::{Path, PathBuf};

/// The key under which the dialog is asked: one per file, so that an answer is never given to another one.
fn pick_key(rel: &Path) -> String {
    format!("unplaced-save-as:{}", rel_to_string(rel))
}

/// What goes into the new file, as the kind's own save would write it.
enum Content {
    /// A note or a drawing.
    Text(String),
    Encoded(Rendered),
    Diagram(DiagramCopy),
}

impl Content {
    fn bytes(&self) -> &[u8] {
        match self {
            Content::Text(text) => text.as_bytes(),
            Content::Encoded(rendered) => &rendered.bytes,
            Content::Diagram(copy) => &copy.bytes,
        }
    }
}

impl ShaleApp {
    /// Whether `rel` is unplaced (VAULT-072) and no file is there.
    fn is_gone(&self, rel: &Path) -> bool {
        self.vault.as_ref().is_some_and(|v| v.unplaced.contains(rel) && v.abs(rel).symlink_metadata().is_err())
    }

    /// The kind of the open buffer at `rel` when it holds something and has no file that a save may go to.
    fn unplaced_kind(&self, rel: &Path) -> Option<BufferKind> {
        if !self.is_gone(rel) {
            return None;
        }
        if self.notes.get(rel).is_some_and(|d| d.unreadable.is_none()) {
            Some(BufferKind::Note)
        } else if self.drawings.get(rel).is_some_and(|d| d.error.is_none() && d.read_only.is_none()) {
            Some(BufferKind::Drawing)
        } else if self.text_tabs.get(rel).is_some_and(|t| t.doc.is_some()) {
            Some(BufferKind::Text)
        } else if self.diagram_tabs.get(rel).is_some_and(|t| t.doc.is_some()) {
            Some(BufferKind::Diagram)
        } else {
            None
        }
    }

    /// Why a move, a trash or a vault switch is refused because of `rel`, when it is such a buffer: the file and what to do.
    pub(super) fn unplaced_unsaved(&self, rel: &Path) -> Option<String> {
        self.unplaced_kind(rel).map(|_| tr_args("unplaced-unsaved", &[("name", rel_to_string(rel).as_str())]))
    }

    /// The offer above an unplaced file; with the reason when no save has failed yet to give it.
    pub(crate) fn unplaced_bar(&mut self, ui: &mut Ui, rel: &Path) {
        // a canvas is only shown: nothing to save, but the view does not show it as if its file were there
        if self.drawings.get(rel).is_some_and(|d| d.read_only.is_some()) && self.is_gone(rel) {
            ui.label(RichText::new(tr_args("unplaced-canvas-gone", &[("name", rel_to_string(rel).as_str())])).small().color(crate::theme::palette().link_missing));
            return;
        }
        let Some(kind) = self.unplaced_kind(rel) else { return };
        // (the bars of a note and of a text file show the error of their save themselves)
        let said = match kind {
            BufferKind::Note => self.notes.get(rel).is_some_and(|d| d.save_error.is_some()),
            BufferKind::Text => self.text_tabs.get(rel).and_then(|t| t.doc.as_ref()).is_some_and(|d| d.save_error.is_some()),
            BufferKind::Drawing | BufferKind::Diagram => false,
        };
        if !said {
            let why = tr_args("move-job-unplaced", &[("name", rel_to_string(rel).as_str())]);
            ui.label(RichText::new(why).small().color(crate::theme::palette().link_missing));
        }
        if ui.button(tr("unplaced-save-as-button")).clicked() {
            self.ask_save_unplaced(ui.ctx(), rel);
        }
    }

    /// The ending a new file of the buffer at `rel` gets: the one of its kind.
    fn ending_of(&self, rel: &Path, kind: BufferKind) -> String {
        match kind {
            BufferKind::Note => ".md".into(),
            BufferKind::Drawing => if crate::drawing::excalidraw_md::is_plugin_file(rel) { ".excalidraw.md" } else { ".excalidraw" }.into(),
            BufferKind::Text => rel.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default(),
            BufferKind::Diagram => self.diagram_tabs.get(rel).and_then(|t| t.ending()).unwrap_or_default(),
        }
    }

    /// Ask for the folder and the name of the new file.
    pub(crate) fn ask_save_unplaced(&mut self, ctx: &egui::Context, rel: &Path) {
        let Some(kind) = self.unplaced_kind(rel) else { return };
        // a diagram with changes needs a checked file: it is made while the person picks, so that the first answer is enough
        if kind == BufferKind::Diagram {
            let _ = self.diagram_copy(rel);
        }
        let ending = self.ending_of(rel, kind);
        let Some(v) = self.vault.as_ref() else { return };
        let root = v.root.clone();
        let folder = rel.parent().map(|p| v.abs(p)).filter(|d| d.is_dir()).unwrap_or_else(|| root.clone());
        let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let key = pick_key(rel);
        // an answer to an earlier ask that nobody took is not an answer to this one
        let _ = self.pick.take(&key);
        let mut request = crate::file_picker::Request::save(&tr("unplaced-save-as-title"), &name);
        if let Some(last) = ending.rsplit('.').next().filter(|e| !e.is_empty()) {
            request = request.filter(crate::file_picker::Filter::new(last, &[last]));
        }
        self.pick.ask(&key, request.start(folder));
        self.move_job.save_as = Some((root, rel.to_path_buf(), None));
        ctx.request_repaint();
    }

    /// The answer of the dialog, taken as soon as it is there. Asked in every frame. While a sync or a save has the vault's files, it is kept, so that
    /// the person picks only once.
    pub(super) fn unplaced_save_answer(&mut self) {
        let Some((root, rel, kept)) = &self.move_job.save_as else { return };
        let (root, rel, kept) = (root.clone(), rel.clone(), kept.clone());
        let dest = match kept {
            Some(dest) => dest,
            None => {
                let Some(picked) = self.pick.take(&pick_key(&rel)) else { return };
                let Some(dest) = picked.first().map(Path::to_path_buf) else {
                    self.move_job.save_as = None;
                    return;
                };
                dest
            }
        };
        if !self.vault.as_ref().is_some_and(|v| v.root == root) {
            self.move_job.save_as = None;
            return;
        }
        let Some(tree) = self.try_hold_sync_tree_or_wake(self.ctx.clone()) else {
            self.move_job.save_as = Some((root, rel, Some(dest)));
            return;
        };
        self.move_job.save_as = None;
        self.save_unplaced_held(&tree, &rel, &dest);
    }

    /// [`Self::save_unplaced_held`] under its own hold of the files, for the tests.
    #[cfg(test)]
    pub(crate) fn save_unplaced_as(&mut self, rel: &Path, dest: &Path) {
        let Some(tree) = self.hold_for_new_note() else { return };
        self.save_unplaced_held(&tree, rel, dest);
    }

    /// Write what the unplaced buffer at `rel` holds into the new file `dest`. Refused or failed, nothing changes and the person is told why.
    fn save_unplaced_held(&mut self, tree: &TreeGuard, rel: &Path, dest: &Path) {
        // (asked after the hold: taking it may have followed a move)
        let Some(kind) = self.unplaced_kind(rel) else { return };
        match self.write_unplaced(tree, rel, kind, dest) {
            Ok(new) => self.toast_note(tr_args("unplaced-save-as-done", &[("name", rel_to_string(&new).as_str())]), new),
            Err(why) => self.toast_note(tr_args("unplaced-save-as-failed", &[("name", rel_to_string(rel).as_str()), ("why", why.as_str())]), rel.to_path_buf()),
        }
    }

    /// What the save of the buffer's own kind would write; the reason when that cannot be done faithfully.
    fn unplaced_content(&mut self, rel: &Path, kind: BufferKind) -> Result<Content, String> {
        let gone = || tr("unplaced-save-as-taken");
        match kind {
            BufferKind::Note => self.notes.get(rel).map(|d| Content::Text(d.text.to_string())).ok_or_else(gone),
            BufferKind::Drawing => self.drawings.get(rel).ok_or_else(gone)?.file_text().map(Content::Text),
            BufferKind::Text => {
                let doc = self.text_tabs.get(rel).and_then(|t| t.doc.as_ref()).ok_or_else(gone)?;
                doc.render()
                    .map(Content::Encoded)
                    .map_err(|(c, line)| tr_args("unplaced-save-as-charset", &[("char", c.to_string().as_str()), ("line", line.to_string().as_str()), ("set", doc.charset.name()), ("button", tr("text-save-utf8-button").as_str())]))
            }
            BufferKind::Diagram => self.diagram_copy(rel).map(Content::Diagram),
        }
    }

    fn write_unplaced(&mut self, tree: &TreeGuard, rel: &Path, kind: BufferKind, dest: &Path) -> Result<PathBuf, String> {
        let taken = || tr("unplaced-save-as-taken");
        let root = self.vault.as_ref().map(|v| v.root.clone()).ok_or_else(taken)?;
        let new = new_place(&root, rel, dest, &self.ending_of(rel, kind))?;
        // another buffer may stand at a path that has no file: it keeps it
        if self.buffer_paths().contains(&new) || self.vault.as_ref().is_some_and(|v| v.unplaced.contains(&new)) {
            return Err(taken());
        }
        let content = self.unplaced_content(rel, kind)?;
        let v = self.vault.as_mut().ok_or_else(taken)?;
        let made = match &content {
            Content::Text(text) => v.create_file_as_is(tree, &new, text),
            other => v.create_bytes_private(tree, &new, other.bytes()),
        };
        made.map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { taken() } else { e.to_string() })?;
        v.unplaced.remove(rel);
        self.after_move(rel, &new, false, &[]);
        self.settle_unplaced(&new, kind, &content);
        self.history.note_saved(&new);
        // the new file holds the content now: a recovery file of the old name with those very bytes is not offered at the next start (DATA-044); any other stays
        for file in self.close_hold.placed.take_rescued(&crate::app::keep_texts::buffer_id(rel)) {
            if crate::fsutil::read(&file).is_ok_and(|bytes| bytes == content.bytes()) {
                self.remove_safety_copy(&file);
            }
        }
        Ok(new)
    }

    /// The buffer at `new` starts from the file that was just written.
    fn settle_unplaced(&mut self, new: &Path, kind: BufferKind, content: &Content) {
        match content {
            Content::Diagram(copy) => self.diagram_copy_written(new, copy),
            Content::Encoded(rendered) => {
                if let Some(doc) = self.text_tabs.get_mut(new).and_then(|t| t.doc.as_mut()) {
                    doc.settle(rendered, Stamp::of_bytes(&rendered.bytes));
                }
            }
            Content::Text(text) if kind == BufferKind::Drawing => {
                if let Some(d) = self.drawings.get_mut(new) {
                    (d.base, d.dirty, d.save_error) = (Stamp::of(text), false, None);
                    d.retry.clear();
                    self.scenes.put(new, d.scene_as_closed().into_owned());
                }
            }
            Content::Text(text) => {
                if let Some(doc) = self.notes.get_mut(new) {
                    (doc.base, doc.dirty, doc.save_error) = (Stamp::of(text), false, None);
                    doc.retry.clear();
                }
            }
        }
    }
}

/// `name` with `ending`: one that is missing or of another kind is added, so that the kind never changes.
fn with_ending(name: &str, ending: &str) -> String {
    let has = |suffix: &str| crate::drawing::excalidraw_md::strip_suffix_ci(name, suffix).is_some_and(|stem| !stem.is_empty());
    if ending.is_empty() || has(ending) {
        name.to_string()
    } else if ending == ".excalidraw.md" && has(".excalidraw") {
        format!("{name}.md")
    } else {
        format!("{name}{ending}")
    }
}

/// Where `dest` lies in the vault at `root`, if the file of the buffer at `rel` may be made there: inside the vault, in no hidden folder, with a name that
/// every system takes and that is of the same kind.
fn new_place(root: &Path, rel: &Path, dest: &Path, ending: &str) -> Result<PathBuf, String> {
    let (Some(folder), Some(name)) = (dest.parent(), dest.file_name().and_then(|n| n.to_str())) else { return Err(tr("unplaced-save-as-kind")) };
    let name = name.trim();
    let problems = crate::fsutil::portable_problems(name, crate::fsutil::TYPED_NAME_MAX);
    if !problems.is_empty() {
        return Err(problems.join("; "));
    }
    let name = with_ending(name, ending);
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
    let drawing = crate::drawing::excalidraw_md::is_drawing_path;
    if kind_of(&new) != kind_of(rel) || drawing(&new) != drawing(rel) {
        return Err(tr("unplaced-save-as-kind"));
    }
    Ok(new)
}

#[cfg(test)]
mod tests {
    // spec: VAULT-078
    #[test]
    fn vault_078_a_wrong_or_missing_ending_is_added_and_the_kind_never_changes() {
        // break: the `has(ending)` test and the `.excalidraw` arm in `with_ending`
        for (name, ending, want) in
            [("a", ".md", "a.md"), ("a.MD", ".md", "a.MD"), ("a.excalidraw", ".excalidraw.md", "a.excalidraw.md"), ("a.md", ".excalidraw", "a.md.excalidraw"), ("a.log", ".txt", "a.log.txt"), ("Makefile", "", "Makefile")]
        {
            assert_eq!(super::with_ending(name, ending), want, "{name} {ending}");
        }
    }
}
