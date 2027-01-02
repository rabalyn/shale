//! Every kind of open buffer, in one place (#1369, DATA-009, VAULT-037): the notes, the drawings and the text files that the window holds in memory
//! while they are edited. What the window does with all of them (save them, refuse to go on while one could not be saved, drop them with a vault
//! or a trash, move them with a rename, save them at exit) is asked of this module, which has one `match` without a `_` arm for each question:
//! a new kind does not compile until every question has an answer, and it cannot be left out of [`BufferKind::ALL`], which is made from the same
//! list as the enum. What belongs to one kind only (a drawing's `rel`, the scenes, the undo files, the folds, the reload of a note) stays where it is.

use super::ShaleApp;
use crate::drawing::DrawingDoc;
use crate::git::TreeGuard;
use crate::vault::rel_to_string;
use std::path::{Path, PathBuf};

/// The open texts to rescue (as bytes, by path) and the ones that could not be (by path, with the reason).
pub(crate) type Rescue = (Vec<(PathBuf, Vec<u8>)>, Vec<(PathBuf, String)>);

/// What [`ShaleApp::flush_all`] could not save: these buffers hold text that is only in memory (DATA-039).
#[derive(Debug)]
pub(crate) struct Unsaved {
    /// The lock of the vault's files was not free within the wait limit, so nothing was saved.
    pub busy: bool,
    /// The buffers that are still unsaved, at least one.
    pub files: Vec<PathBuf>,
}

impl Unsaved {
    /// What the person is told by the action that did not run.
    pub fn message(&self) -> String {
        match self.files.first() {
            Some(first) if !self.busy => crate::i18n::tr_args("flush-failed", &[("name", &rel_to_string(first))]),
            _ => crate::i18n::tr("flush-busy"),
        }
    }
}

/// The enum of the kinds and the list of all of them, from one list of names.
macro_rules! buffer_kinds {
    ($($kind:ident),+ $(,)?) => {
        /// A kind of open buffer.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum BufferKind {
            $($kind),+
        }

        impl BufferKind {
            /// Every kind, in the order they are saved and asked about (notes first).
            pub(crate) const ALL: &'static [BufferKind] = &[$(BufferKind::$kind),+];
        }
    };
}

buffer_kinds!(Note, Drawing, Text, Diagram);

#[cfg(test)]
thread_local! {
    /// Tests only: the files that [`ShaleApp::hold_on_to_only_copy`] read on this thread.
    pub(crate) static ONLY_COPY_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Where a path goes when a file or a folder moves: `None` for a path that stays.
pub(crate) type Remap<'a> = &'a dyn Fn(&Path) -> Option<PathBuf>;

impl ShaleApp {
    /// The open buffers of `kind` with unsaved text ([`ShaleApp::unsaved`]).
    pub(crate) fn dirty_of(&self, kind: BufferKind) -> Vec<PathBuf> {
        let paths: Vec<&PathBuf> = match kind {
            BufferKind::Note => self.notes.keys().collect(),
            BufferKind::Drawing => self.drawings.keys().collect(),
            BufferKind::Text => self.text_tabs.keys().collect(),
            BufferKind::Diagram => self.diagram_tabs.paths().collect(),
        };
        paths.into_iter().filter(|p| self.unsaved(kind, p)).cloned().collect()
    }

    /// The one place that decides whether the open buffer of `kind` at `p` has unsaved text: it was edited, or it is the only copy of its text (DATA-044).
    pub(crate) fn unsaved(&self, kind: BufferKind, p: &Path) -> bool {
        match kind {
            // (a buffer of a file that could not be read holds nothing)
            BufferKind::Note => self.notes.get(p).is_some_and(|d| d.dirty || (d.unreadable.is_none() && self.no_file_for(p))),
            // (a canvas is only shown: it holds no text that a file would have to keep)
            BufferKind::Drawing => self.drawings.get(p).is_some_and(|d| d.dirty || (d.error.is_none() && d.read_only.is_none() && self.no_file_for(p))),
            BufferKind::Text => self.text_tabs.get(p).and_then(|t| t.doc.as_ref()).is_some_and(|d| d.dirty || self.no_file_for(p)),
            BufferKind::Diagram => self.diagram_tabs.get(p).is_some_and(|t| t.dirty() || (t.doc.is_some() && self.no_file_for(p))),
        }
    }

    /// Whether `p` is unplaced (VAULT-072) and no file is there, so that no save can make one.
    fn no_file_for(&self, p: &Path) -> bool {
        self.vault.as_ref().is_some_and(|v| v.unplaced.contains(p) && v.abs(p).symlink_metadata().is_err())
    }

    /// [`Self::hold_on_to_only_copy`] for every unplaced path: before a scan or a swapped index is taken in.
    pub(super) fn hold_on_to_only_copies(&mut self) {
        let paths: Vec<PathBuf> = self.vault.as_ref().map(|v| v.unplaced.iter().cloned().collect()).unwrap_or_default();
        for rel in paths {
            self.hold_on_to_only_copy(&rel);
        }
    }

    /// Whatever may put the file's text over the open buffer of `rel` calls this first. When a file is at an unplaced path again, a buffer without edits
    /// whose file holds other text was the only copy of its own: it counts as edited from here on, so that nothing reads over it and its save keeps
    /// both (DATA-044, DATA-003). A file that is there and cannot be read counts as other text. Nothing is read for any other path, nor for a
    /// buffer that has edits already. A diagram tab watches its file itself.
    pub(crate) fn hold_on_to_only_copy(&mut self, rel: &Path) {
        let Some(v) = self.vault.as_ref().filter(|v| v.unplaced.contains(rel)) else { return };
        let mut note = self.notes.get_mut(rel).filter(|d| !d.dirty && d.unreadable.is_none());
        let mut drawing = self.drawings.get_mut(rel).filter(|d| !d.dirty && d.error.is_none() && d.read_only.is_none());
        let mut text = self.text_tabs.get_mut(rel).and_then(|t| t.doc.as_mut()).filter(|d| !d.dirty);
        if note.is_none() && drawing.is_none() && text.is_none() {
            return;
        }
        #[cfg(test)]
        ONLY_COPY_READS.with(|n| n.set(n.get() + 1));
        let there = match crate::fsutil::read(v.abs(rel)) {
            Ok(bytes) => Some(crate::vault::Stamp::of_bytes(&bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => None,
        };
        if let Some(d) = note.as_mut().filter(|d| Some(d.base) != there) {
            d.dirty = true;
        }
        if let Some(d) = drawing.as_mut().filter(|d| Some(d.base) != there) {
            d.dirty = true;
        }
        if let Some(d) = text.as_mut().filter(|d| Some(d.base) != there) {
            d.dirty = true;
        }
    }

    /// Every open buffer with unsaved edits, whatever its kind.
    pub(crate) fn dirty_buffers(&self) -> Vec<PathBuf> {
        BufferKind::ALL.iter().flat_map(|k| self.dirty_of(*k)).collect()
    }

    /// Every path an open buffer of any kind has.
    pub(super) fn buffer_paths(&self) -> Vec<PathBuf> {
        let notes = self.notes.keys().chain(self.drawings.keys()).chain(self.text_tabs.keys());
        notes.chain(self.diagram_tabs.paths()).cloned().collect()
    }

    /// The first unsaved buffer at or below `below` (the whole vault for the empty path), notes before drawings before text files.
    pub(crate) fn first_dirty_buffer(&self, below: &Path) -> Option<PathBuf> {
        BufferKind::ALL.iter().find_map(|k| self.dirty_of(*k).into_iter().find(|p| p.starts_with(below)))
    }

    /// Has a buffer of any kind at `p` unsaved text?
    pub(crate) fn is_dirty_at(&self, p: &Path) -> bool {
        BufferKind::ALL.iter().any(|k| self.unsaved(*k, p))
    }

    /// Did the last save of a buffer at `p` fail (the tab shows a red mark, DATA-009)?
    pub(crate) fn save_failed_at(&self, p: &Path) -> bool {
        BufferKind::ALL.iter().any(|k| match k {
            BufferKind::Note => self.notes.get(p).is_some_and(|d| d.save_error.is_some()),
            BufferKind::Drawing => self.drawings.get(p).is_some_and(|d| d.save_error.is_some()),
            BufferKind::Text => self.text_tabs.get(p).and_then(|t| t.doc.as_ref()).is_some_and(|d| d.save_error.is_some()),
            BufferKind::Diagram => self.diagram_tabs.get(p).and_then(|t| t.doc.as_ref()).is_some_and(|d| d.dirty() && d.error.is_some()),
        })
    }

    /// Save the buffer of `kind` at `rel` now.
    fn save_buffer(&mut self, tree: &TreeGuard, kind: BufferKind, rel: &Path) {
        match kind {
            BufferKind::Note => self.save_note(tree, rel),
            BufferKind::Drawing => self.save_drawing(tree, rel),
            BufferKind::Text => self.save_text(tree, rel),
            BufferKind::Diagram => self.save_diagram(tree, rel),
        }
    }

    /// Save every buffer with unsaved edits, under the caller's lock of the vault's files (SYNC-160).
    pub(crate) fn flush_buffers(&mut self, tree: &TreeGuard) {
        for kind in BufferKind::ALL {
            for rel in self.dirty_of(*kind) {
                self.save_buffer(tree, *kind, &rel);
            }
        }
    }

    /// The file at `rel` was changed on disk by Shale itself (the links in it were rewritten by a rename, a move, an import or "Fix link"): every open
    /// buffer of it takes the file as it is now, except one with unsaved edits. That one keeps its text and its old base, so that its next save finds the
    /// file changed and writes the edits to a conflict copy, and the file stays as Shale wrote it (#1372, DATA-003, DATA-009). One `match` without a `_` arm.
    /// A buffer that is the only copy of its text is held by [`Self::hold_on_to_only_copy`].
    pub(crate) fn reload_buffer(&mut self, rel: &Path) {
        self.hold_on_to_only_copy(rel);
        for kind in BufferKind::ALL {
            match kind {
                BufferKind::Note => {
                    if let (Some(doc), Some(n)) = (self.notes.get_mut(rel), self.vault.as_ref().and_then(|v| v.notes.get(rel))) {
                        if !doc.holds_failed_text(n) {
                            doc.reload_clean(n.text.clone(), n.unreadable.clone());
                        }
                    }
                }
                BufferKind::Drawing => {
                    self.reload_drawing_unless_dirty(rel);
                }
                BufferKind::Text => {
                    if let (Some(tab), Some(v)) = (self.text_tabs.get_mut(rel), self.vault.as_ref()) {
                        tab.take_own_write(&v.abs(rel));
                    }
                }
                // (the diagram tab watches its file itself: it reads a changed one again, or keeps its edits, whose write then keeps both)
                BufferKind::Diagram => {}
            }
        }
    }

    /// Take the open drawing `rel` from disk again, unless it has unsaved edits: then nothing changes and the answer is false.
    pub(crate) fn reload_drawing_unless_dirty(&mut self, rel: &Path) -> bool {
        if self.drawings.get(rel).is_none_or(|d| d.dirty) {
            return false;
        }
        self.reload_drawing_dropping_edits(rel);
        true
    }

    /// The open drawing `rel` as it is on disk, its unsaved edits dropped: only for a caller that has put them somewhere else (a copy that was written,
    /// the answer "Cancel" to the question of a shared drawing). A file that cannot be read gives an unreadable drawing, never an empty one.
    pub(crate) fn reload_drawing_dropping_edits(&mut self, rel: &Path) {
        let Some(v) = self.vault.as_ref() else { return };
        let doc = match crate::fsutil::read_to_string(v.abs(rel)) {
            Ok(t) => DrawingDoc::new(rel.to_path_buf(), &t),
            Err(e) => DrawingDoc::unreadable(rel.to_path_buf(), &e.to_string()),
        };
        self.scenes.put(rel, doc.scene.clone());
        self.drawings.insert(rel.to_path_buf(), doc);
    }

    /// [`Self::reload_drawing_dropping_edits`] for a file that another program, or a sync, may have changed: it is marked when the buffer
    /// takes another version than it had (DATA-047).
    pub(crate) fn reload_drawing_from_outside(&mut self, rel: &Path) {
        let was = self.drawings.get(rel).map(|d| d.base);
        self.reload_drawing_dropping_edits(rel);
        if let (Some(was), Some(d), Some(v)) = (was, self.drawings.get(rel), self.vault.as_ref()) {
            v.outside.taken(rel, was, d.base);
        }
    }

    /// Drop the buffers at or below `rel`: the file or the folder went to the trash.
    pub(crate) fn drop_buffers_below(&mut self, rel: &Path) {
        for kind in BufferKind::ALL {
            match kind {
                BufferKind::Note => self.notes.retain(|k, _| !k.starts_with(rel)),
                BufferKind::Drawing => self.drawings.retain(|k, _| !k.starts_with(rel)),
                BufferKind::Text => self.text_tabs.retain(|k, _| !k.starts_with(rel)),
                BufferKind::Diagram => self.diagram_tabs.drop_below(rel),
            }
        }
    }

    /// Drop every buffer: the vault is left.
    pub(crate) fn clear_buffers(&mut self) {
        for kind in BufferKind::ALL {
            match kind {
                BufferKind::Note => self.notes.clear(),
                BufferKind::Drawing => self.drawings.clear(),
                BufferKind::Text => self.text_tabs.clear(),
                BufferKind::Diagram => self.diagram_tabs.clear(),
            }
        }
    }

    /// Move the buffers to their new paths after a rename or a move: an unsaved edit goes with its file. For a text file the choices kept for it in
    /// the vault's state (its encoding, the kept line ends and the kept encoding) go too.
    pub(crate) fn move_buffers(&mut self, remap: Remap) {
        for kind in BufferKind::ALL {
            match kind {
                BufferKind::Note => rekey(&mut self.notes, remap, |_, _| {}),
                BufferKind::Drawing => rekey(&mut self.drawings, remap, |to, d| d.rel = to.to_path_buf()),
                BufferKind::Text => {
                    rekey(&mut self.text_tabs, remap, |_, _| {});
                    self.move_text_choices(remap);
                }
                // (the session, the page, the view and the edits go with the file)
                BufferKind::Diagram => self.diagram_tabs.moved(remap),
            }
        }
        rekey(&mut self.move_job.copies, remap, |_, _| {});
        if let Some(v) = self.vault.as_ref() {
            v.outside.moved(remap);
        }
    }

    /// The choices the vault's state keeps for text files follow a move (EDIT-315).
    fn move_text_choices(&mut self, remap: Remap) {
        let state = &mut self.vdata.state;
        let new_key = |k: &str| remap(Path::new(k)).map(|to| rel_to_string(&to));
        for k in state.text_charsets.keys().cloned().collect::<Vec<_>>() {
            // asked first: the choice of a file that does not move stays where it is
            let Some(to) = new_key(&k) else { continue };
            if let Some(v) = state.text_charsets.remove(&k) {
                state.text_charsets.insert(to, v);
            }
        }
        for list in [&mut state.keep_encoding, &mut state.keep_line_ends] {
            for k in list.iter_mut() {
                if let Some(to) = new_key(k) {
                    *k = to;
                }
            }
        }
    }

    /// What of the unsaved buffers goes to the recovery folder at exit (DATA-011): the bytes of each, by path, and what could not even be turned
    /// into bytes (a drawing that cannot be written: its path and the message), which is reported, held in the list of the texts that are kept nowhere
    /// (DATA-037) and never dropped silently. A buffer of a note that could not be read holds nothing that was typed (it is not editable, and its `text` is empty), so it is
    /// left out; a text of the person that Shale's reading fails on is in a buffer like any other (`unreadable` is none there) and goes along (DATA-034).
    pub(crate) fn buffers_to_rescue(&self) -> Rescue {
        let (mut out, mut problems) = (Vec::new(), Vec::new());
        for kind in BufferKind::ALL {
            match kind {
                BufferKind::Note => out.extend(self.notes.iter().filter(|(r, d)| d.unreadable.is_none() && self.unsaved(BufferKind::Note, r)).map(|(r, d)| (r.clone(), d.text.clone().into_bytes()))),
                BufferKind::Drawing => {
                    for (r, d) in self.drawings.iter().filter(|(r, _)| self.unsaved(BufferKind::Drawing, r)) {
                        match d.file_text() {
                            Ok(t) => out.push((r.clone(), t.into_bytes())),
                            Err(e) => problems.push((r.clone(), format!("could not save “{}” and could not rescue it either: {e}", rel_to_string(r)))),
                        }
                    }
                }
                BufferKind::Text => out.extend(self.text_tabs.iter().filter_map(|(r, t)| t.doc.as_ref().filter(|_| self.unsaved(BufferKind::Text, r)).map(|d| (r.clone(), d.rescue_bytes())))),
                BufferKind::Diagram => {
                    for r in &self.dirty_of(BufferKind::Diagram) {
                        let Some(tab) = self.diagram_tabs.get(r) else { continue };
                        let abs = self.vault.as_ref().map(|v| v.abs(r)).unwrap_or_default();
                        // (without edits there is nothing but the bytes of the file: no file of edits is made)
                        for (end, bytes) in tab.doc.iter().flat_map(|d| d.rescue(&abs)).filter(|(end, _)| tab.dirty() || end.is_empty()) {
                            let mut name = r.as_os_str().to_os_string();
                            name.push(end);
                            out.push((PathBuf::from(name), bytes));
                        }
                    }
                }
            }
        }
        (out, problems)
    }
}

/// The map `buffers` with its keys moved by `remap`; `moved` tells the buffer its new path.
fn rekey<T>(buffers: &mut std::collections::HashMap<PathBuf, T>, remap: Remap, moved: impl Fn(&Path, &mut T)) {
    for k in buffers.keys().cloned().collect::<Vec<_>>() {
        if let Some(to) = remap(&k) {
            if let Some(mut buffer) = buffers.remove(&k) {
                moved(&to, &mut buffer);
                buffers.insert(to, buffer);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: DATA-009
    #[test]
    fn data_009_the_list_of_kinds_has_every_kind_once() {
        // (the list is made from the enum's own list of names; a kind that a question does not answer does not compile)
        let all = BufferKind::ALL;
        assert_eq!(all, [BufferKind::Note, BufferKind::Drawing, BufferKind::Text, BufferKind::Diagram]);
        let index = |k: &BufferKind| match k {
            BufferKind::Note => 0,
            BufferKind::Drawing => 1,
            BufferKind::Text => 2,
            BufferKind::Diagram => 3,
        };
        assert_eq!(all.iter().map(index).collect::<Vec<_>>(), [0, 1, 2, 3]);
    }
}
