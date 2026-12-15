//! The yes of this device to the move of a vault's source folders (ADDON-041, ADR-0058 §5, #1389; owner decision 2026-12-15). The yes is kept in
//! Shale's own device settings (`Config::addons_move_yes`), by the **resolved path** of the vault ([`crate::known_vaults::canonical`]), and never in
//! the vault: a folder that comes from elsewhere can bring its own `.shale/` with a marker and a journal, and neither is a yes. Being in the list
//! of known vaults is no yes either.

use std::path::Path;

/// The entry of the vault at `root`: its resolved path as text.
pub fn key(root: &Path) -> String {
    crate::known_vaults::canonical(root).to_string_lossy().into_owned()
}

/// Whether this device said yes to moving the source folders of the vault at `root`.
pub fn is_given(yes: &[String], root: &Path) -> bool {
    let key = key(root);
    yes.iter().any(|y| *y == key)
}

/// Record the yes for the vault at `root`; false when it was there already.
pub fn give(yes: &mut Vec<String>, root: &Path) -> bool {
    if is_given(yes, root) {
        return false;
    }
    yes.push(key(root));
    true
}

/// Take the yes for the vault at `root` back (a yes that could not be saved).
pub fn withdraw(yes: &mut Vec<String>, root: &Path) {
    let key = key(root);
    yes.retain(|y| *y != key);
}
