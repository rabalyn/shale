//! What the exports ask (PPL-019, PPL-020): the colour of the person a link points to, and the snapshot for an export that runs without a
//! window (the command line).
//!
//! The colour an export writes is always one of the computed forms of [`Colour`] (the palette, or a strictly parsed `#rrggbb`), never text
//! of a note. A link the export writes as plain text gets none: the caller asks only for the links it keeps.

use super::{auto, snapshot, Colour, Snapshot};
use crate::vault::Vault;
use std::path::Path;
use std::sync::Arc;

/// The colour of the person note that the link `target` of the note `from` resolves to; none for a link to anything else, and for a
/// link to a heading of the note itself. **For an export that has the vault** and so resolves the target exactly as the link does; a painter
/// without a vault (the editor, the reading view) asks [`super::Snapshot::of_link`], which goes by the target as written.
pub fn resolve_link(vault: &Vault, target: &str, from: Option<&Path>) -> Colour {
    if target.trim().is_empty() {
        return Colour::default();
    }
    vault.resolve(target, from).map_or_else(Colour::default, |rel| super::of_path(&rel))
}

/// The paper form of the colour of [`resolve_link`] (PDF, TeX, Typst, Word): the personal colour, else the group colour. Exports only; a
/// painter without a vault uses [`super::Snapshot::of_link`].
pub fn paper_of_resolved(vault: &Vault, target: &str, from: Option<&Path>) -> Option<[u8; 3]> {
    resolve_link(vault, target, from).paper()
}

/// Make the colours of the people of `vault` the ones the export reads, when no window does it (the command line: `shale export …`):
/// the vault's own setting `person_colours` and address books, and the automatic colours the app kept for the vault on this device (PPL-008), so the
/// export has the colours the app shows. A vault never opened in the app has no kept choice and so no automatic colours.
pub fn use_vault(vault: &Vault) {
    let settings = crate::vault_state::VaultData::load(&vault.root).0.settings;
    let snapshot = Snapshot::build(vault, &settings.book_folders(), settings.person_colours, &auto::load_unplaced(&vault.root, &crate::device_local::default_base()));
    snapshot::set(Arc::new(snapshot));
}

/// [`use_vault`] for a vault that is not open yet: the command line's builtin PDF, which opens the vault in the core.
pub fn use_root(root: &Path) -> Result<(), String> {
    let vault = Vault::open_existing(root).map_err(|e| format!("could not open {}: {e}", root.display()))?;
    use_vault(&vault);
    Ok(())
}
