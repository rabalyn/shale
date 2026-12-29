//! The stopgap consent to write a document of the server into the vault (DMS-043, ADR-0061): the first download in a vault asks, once.
//! The answer is kept by [`crate::vault_consent`], under the name and in the format it always had, so that earlier answers stay valid.

use std::path::Path;

/// The name of the file that keeps these answers.
const ASKER: &str = "paperless-consent";

/// Did the person allow Paperless files in this vault?
pub fn given(root: &Path) -> bool {
    crate::vault_consent::given(ASKER, root)
}

/// Remember the yes for this vault.
pub fn give(root: &Path) -> std::io::Result<()> {
    crate::vault_consent::give(ASKER, root)
}
