//! The home folder of a sink in the window (XWIKI-148, #1194): which sinks there are is told to `sinks::new_note` (the hook of the new notes
//! reads it), and a note that is moved into a home gets the sink's note property `false` when it has none, so it is not published until the
//! person ticks it and the property shows that it belongs to the home.

use super::ShaleApp;
use crate::sinks::new_note::{self, Known};
use crate::vault::{kind_of, FileKind};
use std::path::{Path, PathBuf};

impl ShaleApp {
    /// Tell `sinks::new_note` which sinks of the add-ons that are switched on have a note property (cheap: it replaces the list only when it changed).
    pub(crate) fn publish_known_sinks(&self) {
        // the list is one for the whole process: a test that sets it itself holds `TEST_TURN`, and the window of another test (or its own) leaves it alone meanwhile
        #[cfg(test)]
        let _turn = match new_note::TEST_TURN.try_lock() {
            Ok(turn) => turn,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return,
        };
        let known: Vec<Known> = self
            .addons_app
            .sink_list(&self.cfg.enabled_addons)
            .into_iter()
            .filter_map(|(addon, decl)| decl.note_property.clone().map(|property| Known { addon, sink: decl.id.clone(), property, home_keys: decl.home_keys.clone() }))
            .collect();
        self.front_hub.set_sink_properties(known.iter().map(|k| k.property.clone()).collect());
        new_note::set_known(known);
    }

    /// `from` (a note or a folder) was moved to `to`: every note that is now in the home of a sink and was not before gets the property `false`,
    /// unless it has the key (XWIKI-148). The notes of a moved folder count one by one. Only the moves of the file list and the rename come here,
    /// so no import, sync or add-on is asked, and they call it with the lock on the vault's files that they hold (`tree`): the property of an open note is written under
    /// it and takes no second one (#1540).
    pub(crate) fn mark_moved_into_homes(&mut self, tree: &crate::git::TreeGuard, from: &Path, to: &Path, is_dir: bool) {
        let homes = new_note::homes(&self.vdata.settings, &new_note::known());
        let Some(vault) = self.vault.as_ref().filter(|_| !homes.is_empty()) else { return };
        let moved: Vec<(PathBuf, PathBuf)> = if is_dir {
            vault.files.iter().filter(|f| f.kind == FileKind::Note).filter_map(|f| f.rel.strip_prefix(to).ok().map(|rest| (from.join(rest), f.rel.clone()))).collect()
        } else if kind_of(to) == FileKind::Note {
            vec![(from.to_path_buf(), to.to_path_buf())]
        } else {
            vec![]
        };
        let mut problems = Vec::new();
        for (old, new) in moved {
            for property in new_note::moved_into(&homes, &old, &new) {
                let has = self.vault.as_ref().and_then(|v| crate::vault::read_note_file(&v.abs(&new)).ok()).is_some_and(|(t, _)| new_note::has_key(&t, &property));
                if !has {
                    if let Err(why) = self.set_note_value_held(tree, &new, &property, Some(&crate::properties::Value::Raw("false".to_string()))) {
                        problems.push(why);
                    }
                }
            }
        }
        if let Some(first) = problems.into_iter().next() {
            self.toast(first);
        }
    }
}
