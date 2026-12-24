//! The write of an edited diagram (EXT-355, EXT-356, EXT-357, EXT-367): only a file that the add-on made and the host checked is written, through the vault's safe write against the bytes the
//! diagram was opened with. A file that another program changed stays, and the edits become a conflict copy; a file that is gone is not made again. Edits that could not be written stay in the
//! tab, and the person can put them into a new file next to the original.

use super::{conflict_message, ShaleApp};
use crate::git::TreeGuard;
use crate::i18n::{tr, tr_args};
use crate::vault::{rel_to_string, Saved};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

impl ShaleApp {
    /// Save the diagram `rel` now, waiting for the add-on. The caller holds the tree lock.
    pub(crate) fn save_diagram(&mut self, tree: &TreeGuard, rel: &Path) {
        if let Some(tab) = self.diagram_tabs.tab_mut(rel) {
            tab.settle_edits();
        }
        self.write_diagram(tree, rel);
    }

    /// Writes the checked file of `rel`, when there is one that holds every change.
    pub(crate) fn write_diagram(&mut self, tree: &TreeGuard, rel: &Path) {
        let (Some(v), Some(tab)) = (self.vault.as_mut(), self.diagram_tabs.tab_mut(rel)) else { return };
        let Some(doc) = tab.doc.as_mut().filter(|d| d.dirty()) else { return };
        let Some(built) = doc.built().cloned() else { return };
        let name = rel_to_string(rel);
        let abs = v.abs(rel);
        let (mut kept, mut conflict) = (None, None);
        let problem = if let Some(why) = built.refused.clone() {
            Some(why)
        } else if !abs.is_file() {
            Some(tr("diagram-save-gone"))
        } else {
            let keep = doc.foreign_base().then_some("original");
            match v.save_bytes_keeping(tree, rel, &built.bytes, doc.base_stamp(), keep) {
                Ok((Saved::Written(stamp), in_trash)) => {
                    kept = in_trash;
                    doc.written(&built, stamp);
                    if let Some(session) = &tab.session {
                        session.written(&built);
                    }
                    // (the watch of the file takes this write as what it knows)
                    tab.watch.opened = crate::vault::FileStamp::of(&abs);
                    None
                }
                Ok((Saved::Conflict { copy, .. }, _)) => {
                    conflict = Some(copy);
                    None
                }
                Err(e) => Some(e.to_string()),
            }
        };
        let message = problem.and_then(|why| {
            let m = tr_args("diagram-save-failed", &[("name", name.as_str()), ("why", why.as_str())]);
            doc.failed(m.clone()).then_some(m)
        });
        if let Some(copy) = conflict {
            // the copy holds the edits: the tab takes the other version from the disk
            self.diagram_tabs.forget(rel);
            self.toast(conflict_message(&name, &rel_to_string(&copy)));
        } else if message.is_none() && kept.is_none() {
            self.history.note_saved(rel);
        }
        if let Some(original) = kept {
            self.history.note_saved(rel);
            self.toast(tr_args("diagram-original-kept", &[("name", name.as_str()), ("copy", rel_to_string(&original).as_str())]));
        }
        if let Some(m) = message {
            self.toast(m);
        }
    }

    /// "Save my version as a separate file" (EXT-367): the checked file under a new name next to the original, which stays as it is; an existing file is never replaced.
    pub(crate) fn save_diagram_separately(&mut self, rel: &Path) {
        let tree = self.hold_sync_tree_following();
        let built = self.diagram_tabs.tab_mut(rel).and_then(|t| t.doc.as_ref()).and_then(|d| d.built().cloned());
        let (Some(tree), Some(built), Some(v)) = (tree, built, self.vault.as_ref()) else {
            self.toast(tr("flush-busy"));
            return;
        };
        match crate::vault::write_conflict_copy(&tree, &v.root, rel, &built.bytes) {
            Ok(copy) => {
                self.diagram_tabs.forget(rel);
                self.toast(tr_args("diagram-saved-separately", &[("copy", rel_to_string(&copy).as_str())]));
            }
            Err(e) => {
                let why = e.to_string();
                self.toast(tr_args("diagram-save-failed", &[("name", rel_to_string(rel).as_str()), ("why", why.as_str())]));
            }
        }
    }

    /// Each frame before the autosave: the answers of the add-ons about edits, of every tab, shown or not.
    pub(crate) fn look_at_diagrams(&mut self) {
        for tab in self.diagram_tabs.all_mut() {
            tab.pump_edits();
            let dirty = tab.dirty();
            if let Some(doc) = tab.doc.as_mut() {
                doc.retry.look(dirty, doc.last_edit);
            }
        }
    }

    /// The diagrams whose edits have rested: the file is asked for, and written once it is there.
    pub(crate) fn autosave_diagrams(&mut self, tree: &TreeGuard, now: Instant, wait: Duration, limit: Duration) {
        let due: Vec<PathBuf> = self.diagram_tabs.due(wait, limit).filter(|(_, at)| now >= *at).map(|(rel, _)| rel).collect();
        for rel in due {
            let Some(tab) = self.diagram_tabs.tab_mut(&rel) else { continue };
            if let (Some(doc), Some(session)) = (tab.doc.as_mut(), tab.session.as_ref()) {
                doc.start_build(session);
            }
            self.write_diagram(tree, &rel);
        }
    }
}
