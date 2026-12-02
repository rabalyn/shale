//! Changing the addons folder in Settings → Vault (ADDON-008): the value is checked as text and on
//! the resolved path ([`super::path::addons_dir`]), an invalid one keeps the old and says why, and
//! while the sources already have folders below the old addons folder the change **asks** whether to
//! move the folder to the new name (ADDON-008); the setting changes when the person says yes and the
//! folder is moved, with every link to what is in it (VAULT-016).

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
    /// The sources have folders below the old addons folder: the setting stays until the person agrees to move `from` to `to`
    /// (vault-relative, checked names), which the window then does.
    Move { from: String, to: String },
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
    /// The question that waits for an answer: move the old addons folder to the new name (ADDON-008).
    pub ask: Option<(String, String)>,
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
            Outcome::Move { from, to } => {
                self.problem = None;
                self.ask = Some((from, to));
                false
            }
            Outcome::Refused(why) => {
                self.problem = Some(why);
                false
            }
        }
    }

    /// The person said yes to the question and the folder was moved: the setting is the new name.
    pub fn moved(&mut self, settings: &mut VaultSettings) {
        if let Some((_, to)) = self.ask.take() {
            settings.addons_folder = to;
        }
        self.draft = None;
        self.problem = None;
    }

    /// The person said no (or the move failed with `problem`): the setting stays.
    pub fn declined(&mut self, problem: Option<String>) {
        self.ask = None;
        self.draft = None;
        self.problem = problem;
    }
}

/// Whether a source folder of `sources` below the addons folder `addons` (vault-relative, with `/`)
/// is on disk in the vault at `root`.
fn has_source_folders(root: &Path, addons: &str, sources: &[SourceFolder]) -> bool {
    sources.iter().any(|s| s.folder.strip_prefix(addons).is_some_and(|rest| rest.starts_with('/')) && root.join(&s.folder).is_dir())
}

/// Set the addons folder of the vault at `root` to `typed` (ADDON-008). `sources` is the list of
/// [`crate::source_folders::source_folders`]. An invalid value changes nothing; one that would leave existing source folders
/// behind asks first ([`Outcome::Move`]), and is refused when the new folder is there already (nothing is merged).
pub fn change(root: &Path, settings: &mut VaultSettings, typed: &str, sources: &[SourceFolder]) -> Outcome {
    let new = match addons_dir(root, typed) {
        Ok(p) => crate::vault::rel_to_string(p.as_path()),
        Err(e) => return Outcome::Refused(format!("{e}. “{}” stays.", settings.addons_folder)),
    };
    if new == settings.addons_folder {
        return Outcome::Same;
    }
    if has_source_folders(root, &settings.addons_folder, sources) {
        let old = &settings.addons_folder;
        if root.join(&new).exists() {
            return Outcome::Refused(format!("The sources have folders in “{old}”, and “{new}” exists already, so nothing can be moved there; “{old}” stays."));
        }
        return Outcome::Move { from: old.clone(), to: new };
    }
    settings.addons_folder = new;
    Outcome::Changed
}
