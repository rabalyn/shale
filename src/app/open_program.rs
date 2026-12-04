//! Opening a vault file with the system's program (SEC-090): a type on the list of documents,
//! pictures, sound and video opens at once; any other type, whoever wrote the file, waits for a
//! question whose default is No. A program is never opened.

use super::{Modal, ShaleApp};
use std::path::Path;

impl ShaleApp {
    /// Open the vault file `abs` with the system's program, or ask first when its type is not on the
    /// list that opens at once. A refusal is a toast.
    pub(crate) fn open_in_program(&mut self, abs: &Path) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        match crate::opener::vault_file_question_for(abs, &root) {
            Ok(None) => {
                if let Err(e) = crate::opener::open_vault_file(abs, &root) {
                    self.toast(e);
                }
            }
            Ok(Some(question)) => self.modal = Some(Modal::OpenUnlisted { path: abs.to_path_buf(), question }),
            Err(e) => self.toast(e),
        }
    }

    /// The person said yes to "Open this file?": every type but programs opens.
    pub(crate) fn open_in_program_asked(&mut self, abs: &Path) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        if let Err(e) = crate::opener::open_vault_file_asked(abs, &root) {
            self.toast(e);
        }
    }
}
