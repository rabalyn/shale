//! Changing the addons folder in Settings → Vault (ADDON-008): the value is checked as text and on
//! the resolved path ([`super::path::addons_dir`]), an invalid one keeps the old and says why, and
//! while the sources already have folders below the old addons folder the change is refused,
//! because moving them (ADDON-020) is not built yet; the move will ask before it runs.

use super::path::addons_dir;
use crate::source_folders::SourceFolder;
use crate::vault_state::VaultSettings;
use std::path::Path;

/// What saving the typed value did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The value names the folder the vault has already.
    Same,
    /// The setting is now the folder (stored as the checked name).
    Changed,
    /// The old value stays; the text says why, for the person.
    Refused(String),
}

/// The state of the field on the Settings → Vault page: the text being typed, and why the last
/// try was refused.
#[derive(Default)]
pub struct FolderField {
    /// The text while it differs from the setting; `None` shows the setting.
    pub draft: Option<String>,
    pub problem: Option<String>,
}

impl FolderField {
    /// The text the field shows.
    pub fn shown<'a>(&'a self, settings: &'a VaultSettings) -> &'a str {
        self.draft.as_deref().unwrap_or(&settings.addons_folder)
    }

    /// Save the typed text into `settings` (ADDON-008) and remember why it was refused. Returns
    /// true when the setting changed. After a success, or when the text is the setting again, the
    /// field shows the setting; after a refusal it keeps the text so it can be corrected.
    pub fn commit(&mut self, root: &Path, settings: &mut VaultSettings, sources: &[SourceFolder]) -> bool {
        let Some(typed) = self.draft.clone() else { return false };
        match change(root, settings, &typed, sources) {
            Outcome::Same => {
                self.draft = None;
                self.problem = None;
                false
            }
            Outcome::Changed => {
                self.draft = None;
                self.problem = None;
                true
            }
            Outcome::Refused(why) => {
                self.problem = Some(why);
                false
            }
        }
    }
}

/// Whether a source folder of `sources` below the addons folder `addons` (vault-relative, with `/`)
/// is on disk in the vault at `root`.
fn has_source_folders(root: &Path, addons: &str, sources: &[SourceFolder]) -> bool {
    sources.iter().any(|s| s.folder.strip_prefix(addons).is_some_and(|rest| rest.starts_with('/')) && root.join(&s.folder).is_dir())
}

/// Set the addons folder of the vault at `root` to `typed` (ADDON-008). `sources` is the list of
/// [`crate::source_folders::source_folders`]. An invalid value, or one that would leave existing
/// source folders behind, changes nothing.
pub fn change(root: &Path, settings: &mut VaultSettings, typed: &str, sources: &[SourceFolder]) -> Outcome {
    let new = match addons_dir(root, typed) {
        Ok(p) => crate::vault::rel_to_string(p.as_path()),
        Err(e) => return Outcome::Refused(format!("{e}. “{}” stays.", settings.addons_folder)),
    };
    if new == settings.addons_folder {
        return Outcome::Same;
    }
    if has_source_folders(root, &settings.addons_folder, sources) {
        return Outcome::Refused(format!("The sources already have folders in “{old}”, and moving them to another folder is not built yet, so “{old}” stays.", old = settings.addons_folder));
    }
    settings.addons_folder = new;
    Outcome::Changed
}
