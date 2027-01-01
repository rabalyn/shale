//! The write of an edited diagram (EXT-355, EXT-356, EXT-357, EXT-367): only a file that the add-on made and the host checked is written, through the vault's safe write against the bytes the
//! diagram was opened with. A file that another program changed stays, and the edits become a conflict copy; a file that is gone is not made again. Edits that could not be written stay in the
//! tab, and the person can put them into a new file next to the original.

use super::diagram_tab::Notice;
use super::{conflict_message, ShaleApp, View};
use crate::extension::diagram::Built;
use crate::git::TreeGuard;
use crate::i18n::{tr, tr_args};
use crate::vault::FileStamp;
use crate::vault::{rel_to_string, Saved, Stamp};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long leaving the vault or the program waits for the add-ons, for all diagrams together.
pub(super) const LEAVE_LIMIT: Duration = Duration::from_secs(10);
const SETTLE_STEP: Duration = Duration::from_millis(5);

/// What "Save as…" writes of a diagram (VAULT-078): the bytes, and the checked file they come from when there are edits.
pub(super) struct DiagramCopy {
    pub(super) bytes: Arc<[u8]>,
    built: Option<Built>,
}

impl ShaleApp {
    /// Asks for a save of the diagram `rel` without waiting for the add-on: written now when the checked file is there, else by [`ShaleApp::autosave_diagrams`] when it
    /// is (EXT-356). The caller holds the tree lock.
    pub(crate) fn save_diagram(&mut self, tree: &TreeGuard, rel: &Path) {
        if let Some(tab) = self.diagram_tabs.tab_mut(rel) {
            tab.apply_typed();
            if let (Some(doc), Some(session)) = (tab.doc.as_mut(), tab.session.as_ref()) {
                doc.want_save();
                doc.start_build(session);
            }
        }
        self.write_diagram(tree, rel);
    }

    pub(super) fn ask_diagrams_to_save(&mut self) {
        for tab in self.diagram_tabs.all_mut() {
            tab.apply_typed();
            if let (Some(doc), Some(session)) = (tab.doc.as_mut(), tab.session.as_ref()) {
                doc.want_save();
                if doc.save_wanted() {
                    doc.start_build(session);
                }
            }
        }
    }

    /// Before the vault is left or the program ends: saves every diagram with edits, for at most `limit` for all of them together. What is not written then stays in
    /// its tab, and the rules for unsaved text apply. The tree lock is taken only for the writes.
    pub(crate) fn settle_diagrams(&mut self, limit: Duration) {
        self.ask_diagrams_to_save();
        let end = Instant::now() + limit;
        loop {
            self.look_at_diagrams();
            let saving: Vec<PathBuf> = self.diagram_tabs.saving().cloned().collect();
            if saving.is_empty() || Instant::now() >= end {
                return;
            }
            if !saving.iter().any(|rel| self.diagram_tabs.get(rel).and_then(|t| t.doc.as_ref()).is_some_and(|d| d.built().is_some())) {
                std::thread::sleep(SETTLE_STEP);
                continue;
            }
            let Some(tree) = self.hold_sync_tree_following() else { return };
            self.write_built_diagrams(&tree);
        }
    }

    /// Writes every diagram whose save was asked for and whose file is there.
    pub(super) fn write_built_diagrams(&mut self, tree: &TreeGuard) {
        let saving: Vec<PathBuf> = self.diagram_tabs.saving().cloned().collect();
        if saving.is_empty() {
            return;
        }
        tree.own_save();
        for rel in saving {
            self.write_diagram(tree, &rel);
        }
    }

    /// Writes the checked file of `rel`, when there is one that holds every change.
    pub(crate) fn write_diagram(&mut self, tree: &TreeGuard, rel: &Path) {
        let Some(tab) = self.diagram_tabs.tab_mut(rel) else { return };
        let Some(doc) = tab.doc.as_mut().filter(|d| d.dirty()) else { return };
        let Some(built) = doc.built().cloned() else { return };
        // (borrowed only now: every mutable borrow of the index counts as a change of it, VAULT-072)
        let Some(v) = self.vault.as_mut() else { return };
        let name = rel_to_string(rel);
        let abs = v.abs(rel);
        let (mut kept, mut conflict, mut wrote) = (None, None, false);
        let mut gone = false;
        let problem = if let Some(why) = built.refused.clone() {
            Some(why)
        } else if let Err(e) = crate::vault::place::check(&v.root) {
            // said once for all buffers (DATA-050)
            gone = true;
            Some(e.to_string())
        } else if !abs.is_file() {
            Some(tr("diagram-save-gone"))
        } else {
            let keep = doc.foreign_base().then_some("original");
            match v.save_bytes_keeping(tree, rel, &built.bytes, doc.base_stamp(), keep) {
                Ok((Saved::Written(stamp), in_trash)) => {
                    (kept, wrote) = (in_trash, true);
                    doc.written(&built, stamp);
                    crate::app::diagram_tab::written::record(self.addons_app.data_root(), &abs, stamp);
                    if let Some(session) = &tab.session {
                        session.written(&built);
                    }
                    // (the watch of the file takes this write as what it knows; when the file holds something else by now, it looks again)
                    tab.watch.opened = stamp_if_still(&abs, &built.bytes).or(tab.watch.opened.take());
                    None
                }
                Ok((Saved::Conflict { copy, .. }, _)) => {
                    (conflict, wrote) = (Some(copy), true);
                    None
                }
                Err(e) => Some(e.to_string()),
            }
        };
        if conflict.is_some() {
            // the copy holds the edits, whatever happens to the rest of the tab
            tab.copied(&built);
        }
        let saved = conflict.is_none() && tab.doc.as_ref().is_some_and(|d| !d.dirty());
        let message = problem.and_then(|why| {
            let m = tr_args("diagram-save-failed", &[("name", name.as_str()), ("why", why.as_str())]);
            tab.doc.as_mut()?.failed(m.clone()).then_some(m).filter(|_| !gone)
        });
        if wrote {
            self.settle_recovered(rel, &abs);
        }
        if let Some(copy) = conflict {
            // the copy holds the edits: the tab takes the other version from the disk
            self.let_go_of_diagram(rel);
            self.say(conflict_message(&name, &rel_to_string(&copy)));
        } else if message.is_none() && kept.is_none() {
            self.history.note_saved(rel);
        }
        if let Some(original) = kept {
            self.history.note_saved(rel);
            self.toast_note(tr_args("diagram-original-kept", &[("name", name.as_str()), ("copy", rel_to_string(&original).as_str())]), rel.to_path_buf());
        }
        if let Some(m) = message {
            self.toast(m);
        }
        // (a tab that was closed waited for its save only)
        if saved && !self.all_tabs().any(|t| matches!(&t.view, View::Diagram(p) if p == rel)) {
            self.diagram_tabs.forget(rel);
        }
    }

    /// "Save my version as a separate file" (EXT-367): the checked file under a new name next to the original, which stays as it is; an existing file is never replaced.
    pub(crate) fn save_diagram_separately(&mut self, rel: &Path) {
        let tree = self.hold_sync_tree_following();
        if let Some(tab) = self.diagram_tabs.tab_mut(rel) {
            tab.apply_typed();
        }
        let built = self.diagram_tabs.tab_mut(rel).and_then(|t| t.doc.as_ref()).and_then(|d| d.built().cloned());
        let Some(built) = built else {
            self.toast_note(tr_args("diagram-not-checked", &[("name", rel_to_string(rel).as_str())]), rel.to_path_buf());
            return;
        };
        let (Some(tree), Some(v)) = (tree, self.vault.as_ref()) else {
            self.toast(tr("flush-busy"));
            return;
        };
        match crate::vault::write_conflict_copy(&tree, &v.root, rel, &built.bytes) {
            Ok(copy) => {
                if let Some(tab) = self.diagram_tabs.tab_mut(rel) {
                    tab.copied(&built);
                }
                self.let_go_of_diagram(rel);
                self.toast_note(tr_args("diagram-saved-separately", &[("copy", rel_to_string(&copy).as_str())]), copy.to_path_buf());
            }
            Err(e) => {
                let why = e.to_string();
                self.toast_note(tr_args("diagram-save-failed", &[("name", rel_to_string(rel).as_str()), ("why", why.as_str())]), rel.to_path_buf());
            }
        }
    }

    /// The bytes of the diagram at `rel` for a new file: what it was read or written as when nothing was changed, else only a checked file that holds every change. A text that is in no
    /// change refuses. When the checked file is not there yet, it is asked for, so that a second try finds it.
    pub(super) fn diagram_copy(&mut self, rel: &Path) -> Result<DiagramCopy, String> {
        let unchecked = || tr_args("diagram-not-checked", &[("name", rel_to_string(rel).as_str())]);
        let tab = self.diagram_tabs.tab_mut(rel).ok_or_else(unchecked)?;
        tab.apply_typed();
        let doc = tab.doc.as_mut().ok_or_else(unchecked)?;
        if doc.held_text().is_some() {
            return Err(doc.refusal().map_or_else(unchecked, str::to_string));
        }
        if !doc.changed() {
            return Ok(DiagramCopy { bytes: Arc::clone(&doc.base), built: None });
        }
        if let Some(built) = doc.built().cloned() {
            return Ok(DiagramCopy { bytes: Arc::clone(&built.bytes), built: Some(built) });
        }
        if let Some(session) = &tab.session {
            doc.want_save();
            doc.start_build(session);
        }
        if doc.checking() {
            return Err(tr_args("diagram-checking", &[("name", rel_to_string(rel).as_str()), ("button", tr("unplaced-save-as-button").as_str())]));
        }
        Err(unchecked())
    }

    /// The diagram, now at `new`, starts from the file that "Save as…" wrote there.
    pub(super) fn diagram_copy_written(&mut self, new: &Path, copy: &DiagramCopy) {
        let Some(abs) = self.vault.as_ref().map(|v| v.abs(new)) else { return };
        let Some(tab) = self.diagram_tabs.tab_mut(new) else { return };
        let stamp = Stamp::of_bytes(&copy.bytes);
        if let Some(doc) = tab.doc.as_mut() {
            match &copy.built {
                Some(built) => {
                    // (a file the add-on could not make whole counts as foreign: a later write keeps it)
                    if built.refused.is_none() {
                        doc.written(built, stamp);
                    } else {
                        doc.copied(built);
                    }
                    if let Some(session) = &tab.session {
                        session.written(built);
                    }
                }
                None => {
                    doc.error = None;
                    doc.retry.clear();
                }
            }
        }
        tab.watch.opened = stamp_if_still(&abs, &copy.bytes).or(tab.watch.opened.take());
        crate::app::diagram_tab::written::record(self.addons_app.data_root(), &abs, stamp);
    }

    /// After a write of a diagram whose edits came from the recovery folder: that file is not offered again. What it holds and the write did not take goes into a new one first; when that
    /// does not work, the old one is left as it is.
    fn settle_recovered(&mut self, rel: &Path, abs: &Path) {
        use crate::app::diagram_tab::recover::mark_done;
        let Some(doc) = self.diagram_tabs.tab_mut(rel).and_then(|t| t.doc.as_mut()) else { return };
        if doc.keep_recovered {
            return;
        }
        let Some(json) = doc.recovered.take() else { return };
        if !doc.holds_rest() {
            mark_done(&json);
            return;
        }
        let name = rel_to_string(rel);
        for (suffix, bytes) in doc.rescue(abs) {
            let mut kept = rel.as_os_str().to_os_string();
            kept.push(suffix);
            if let Err(why) = self.place_text(&format!("diagram-rest{suffix}-{name}"), Path::new(&kept), &bytes) {
                self.toast_note(tr_args("diagram-save-failed", &[("name", name.as_str()), ("why", why.as_str())]), rel.to_path_buf());
                if let Some(doc) = self.diagram_tabs.tab_mut(rel).and_then(|t| t.doc.as_mut()) {
                    doc.recovered = Some(json);
                }
                return;
            }
        }
        mark_done(&json);
    }

    /// Forgets the tab of `rel` after its changes went into another file. A text that is in no change goes to the recovery folder first; when that does not work the tab stays.
    fn let_go_of_diagram(&mut self, rel: &Path) {
        let text = self.diagram_tabs.get(rel).and_then(|t| t.doc.as_ref()).and_then(|d| d.held_text());
        if let Some(text) = text {
            let mut kept = rel.as_os_str().to_os_string();
            kept.push(crate::app::diagram_tab::recover::LONG_TEXT);
            let name = rel_to_string(rel);
            match self.place_text(&format!("diagram-text-{name}"), Path::new(&kept), &text) {
                Ok(file) => self.toast(tr_args("diagram-text-kept", &[("name", name.as_str()), ("where", &file.display().to_string())])),
                Err(why) => {
                    let message = tr_args("diagram-save-failed", &[("name", name.as_str()), ("why", why.as_str())]);
                    // (the tab stays for the text only, and leaving it asks)
                    if let Some(doc) = self.diagram_tabs.tab_mut(rel).and_then(|t| t.doc.as_mut()) {
                        doc.failed(message.clone());
                    }
                    self.toast_note(message, rel.to_path_buf());
                    return;
                }
            }
        }
        self.diagram_tabs.forget(rel);
    }

    /// Each frame before the autosave: the answers of the add-ons about edits, of every tab, shown or not.
    pub(crate) fn look_at_diagrams(&mut self) {
        let mut notices = Vec::new();
        let shown: std::collections::HashSet<PathBuf> = self.all_tabs().filter_map(|t| if let View::Diagram(p) = &t.view { Some(p.clone()) } else { None }).collect();
        for tab in self.diagram_tabs.all_mut() {
            // (a tab that was closed has no field any more)
            if !shown.contains(&tab.rel) {
                tab.apply_typed();
            }
            tab.pump_edits();
            if let Some(doc) = tab.doc.as_mut() {
                doc.retry.look(doc.changed(), doc.last_edit);
                if doc.save_wanted() {
                    if let Some(session) = tab.session.as_ref() {
                        doc.start_build(session);
                    }
                }
                notices.extend(doc.notices.drain(..).map(|n| (rel_to_string(&tab.rel), n)));
            }
        }
        for (name, notice) in notices {
            self.toast_note(
                match notice {
                    Notice::Told(why) => why,
                    Notice::Failed(why) => tr_args("diagram-save-failed", &[("name", name.as_str()), ("why", why.as_str())]),
                    Notice::Dropped(count, why) => tr_args("diagram-dropped", &[("name", name.as_str()), ("count", count.to_string().as_str()), ("why", why.as_str())]),
                },
                std::path::PathBuf::from(&name),
            );
        }
        self.ask_about_closed_diagrams();
    }

    /// The diagrams whose edits have rested: the file is asked for, and written once it is there.
    pub(crate) fn autosave_diagrams(&mut self, tree: &TreeGuard, now: Instant, wait: Duration, limit: Duration) {
        let due: Vec<PathBuf> = self.diagram_tabs.due(wait, limit).filter(|(_, at)| now >= *at).map(|(rel, _)| rel).collect();
        for rel in due {
            let Some(tab) = self.diagram_tabs.tab_mut(&rel) else { continue };
            if let (Some(doc), Some(session)) = (tab.doc.as_mut(), tab.session.as_ref()) {
                doc.want_save();
                doc.start_build(session);
            }
            self.write_diagram(tree, &rel);
        }
    }
}

/// The fingerprint of `abs`, only when the file still holds `bytes`: a change another program made after a write is not taken as known.
fn stamp_if_still(abs: &Path, bytes: &[u8]) -> Option<FileStamp> {
    let stamp = FileStamp::of(abs)?;
    (crate::limits::read_capped(abs, bytes.len() as u64).ok()? == bytes).then_some(stamp)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-364, EXT-356
    #[test]
    fn ext_364_a_change_made_after_the_write_is_not_taken_as_known() {
        let dir = test_dir::TestDir::new("diagram-stamp");
        let file = dir.join("a.boxes");
        std::fs::write(&file, b"them").unwrap();
        // break: the comparison of the bytes in `stamp_if_still` (the other program's bytes are as long as Shale's)
        assert!(stamp_if_still(&file, b"ours").is_none());
        assert!(stamp_if_still(&file, b"them").is_some());
    }
}
