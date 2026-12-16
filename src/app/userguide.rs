//! "Open user guide" (DEV-020): the guide is copied into a folder of its own, per version, and
//! opened as a vault like any other. What finds and copies it is `crate::userguide`. A copy the
//! person edited is not opened without asking: **Open my copy** or **Restore the original** (DEV-050).

use super::{Modal, ShaleApp};
use crate::userguide::{self, CopyState};

const VERSION: &str = env!("CARGO_PKG_VERSION");

impl ShaleApp {
    /// Open the user guide as the vault (F1, Settings → Help, the start screen). Says in words why
    /// when it cannot. A copy with edits asks first (DEV-050).
    pub fn open_user_guide(&mut self) {
        match userguide::inspect(&self.guide, VERSION) {
            Ok(CopyState::Edited(edits)) => self.modal = Some(Modal::UserGuide(Box::new(edits))),
            Ok(_) => self.open_guide_copy(),
            Err(e) => self.toast(e),
        }
    }

    /// Settings → Help → Restore user guide… (DEV-050): the same question as F1 when the copy has
    /// edits; with no copy the guide is made and opened, with an unchanged one it says so.
    pub fn restore_user_guide(&mut self) {
        match userguide::inspect(&self.guide, VERSION) {
            Ok(CopyState::Edited(edits)) => self.modal = Some(Modal::UserGuide(Box::new(edits))),
            Ok(CopyState::Same) => self.toast("Your copy of the user guide has no changes, so there is nothing to restore."),
            Ok(CopyState::Missing) => self.open_guide_copy(),
            Err(e) => self.toast(e),
        }
    }

    /// Open the user guide at a heading of a note, as a link of the app's own help (SYNC-082). It
    /// opens the copy as it is and never asks.
    pub fn open_user_guide_at(&mut self, note: &str, heading: &str) {
        self.open_guide_note(note, Some(heading.to_string()));
    }

    /// Open the copy as it is, made when it is not there ("Open my copy").
    pub(crate) fn open_guide_copy(&mut self) {
        self.open_guide_note("Start here", None);
    }

    /// "Restore the original" (DEV-050): the copy is set aside, never deleted, the original is
    /// unpacked and opened. When the copy is the open vault it is saved and left first.
    pub(crate) fn restore_guide_original(&mut self) {
        let Some(root) = self.guide.root.clone() else { return self.toast("There is no data folder on this computer to keep a copy of the user guide in.") };
        let copy = userguide::copy_dir(&root, VERSION);
        let open = self.vault.as_ref().is_some_and(|v| crate::known_vaults::canonical(&v.root) == crate::known_vaults::canonical(&copy));
        if open {
            // a running sync and the group list updates end first, as for every leave (PPL-057)
            if !self.leave_ready(&super::vault_close::Leave::RestoreGuide) {
                return;
            }
            self.drop_open_vault();
        }
        let date = crate::panels::today().unwrap_or_default();
        match userguide::restore(&self.guide, VERSION, &date) {
            Ok((_, aside)) => {
                if let Some(aside) = aside {
                    self.toast(format!("Your edited copy of the user guide was kept in {}", aside.display()));
                }
                self.open_guide_copy();
            }
            Err(e) => self.toast(e),
        }
    }

    fn open_guide_note(&mut self, note: &str, heading: Option<String>) {
        match userguide::prepare(&self.guide, VERSION) {
            Ok(dir) => {
                // the guide opens on its start note (tabs the person left in an older visit stay)
                self.open_vault_in_background(&dir, super::vault_load::After::Guide(format!("{note}.md").into(), heading));
            }
            Err(e) => self.toast(e),
        }
    }
}
