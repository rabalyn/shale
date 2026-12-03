//! The clip target as a setting of Shale (CLIP-057, CLIP-058, CLIP-062, CLIP-063): the clip vault, the clip folder
//! in it and the revision that counts every change. Shale is the one writer of `config.toml` (CFG-002); the native
//! host only reads it (CLIP-060) and never changes the target, it only stores a request (CLIP-075) that
//! [`ClipperConfig::apply`] checks and applies.

use super::SetTarget;
use crate::known_vaults::KnownVaults;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The clip folder, below the addons folder of the clip vault, when the settings name none (CLIP-057): the default
/// folder of the web clipper's source (ADDON-016).
pub const DEFAULT_FOLDER: &str = "Clips";

/// The `[clipper]` table of `config.toml` (CLIP-057). Missing fields take their defaults, so older files load.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct ClipperConfig {
    /// The canonical path of the clip vault, one of the known vaults when it was chosen; none: the vault opened
    /// last, the first of the known vaults. It stays when the vault leaves the known vaults (CLIP-057).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vault: Option<PathBuf>,
    /// The clip folder, relative to the addons folder of the clip vault (CLIP-057, ADDON-002).
    pub folder: String,
    /// Raised by one with every change of the target (CLIP-058).
    pub rev: u64,
}

impl Default for ClipperConfig {
    fn default() -> Self {
        ClipperConfig { vault: None, folder: DEFAULT_FOLDER.into(), rev: 0 }
    }
}

/// The `clipper` key of a vault's own settings file (CLIP-071): the one preference of the clipper that belongs to
/// the vault.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct ClipperVault {
    /// Whether a clip made with **Save to vault** opens the Import dialog; unset until the first clip asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_import_dialog: Option<bool>,
}

impl ClipperVault {
    /// Left out of the file while nothing is set.
    pub fn is_default(&self) -> bool {
        self.show_import_dialog.is_none()
    }

    /// The setting: on unless the vault says otherwise (CLIP-071).
    pub fn show(&self) -> bool {
        self.show_import_dialog.unwrap_or(true)
    }
}

/// Why a request to change the clip target is dropped (CLIP-063): nothing is changed and it is not retried.
#[derive(Debug, PartialEq, Eq)]
pub enum Dropped {
    /// The request was made on another revision than the one in force.
    Stale,
    UnknownVault,
    Folder(String),
}

impl std::fmt::Display for Dropped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Dropped::Stale => write!(f, "the clip target was changed in Shale since the browser last looked"),
            Dropped::UnknownVault => write!(f, "the vault is not one of the known vaults"),
            Dropped::Folder(why) => write!(f, "the clip folder can't be used: {why}"),
        }
    }
}

/// A clip folder as the addons rules take it (ADDON-003, built on VAULT-018), in the form that is stored: `/`
/// between the parts. It is relative to the addons folder. An empty folder (or one that names the addons folder
/// itself, `/` or `.`) is the default folder: a clip never lands in the top level of the addons folder (CLIP-057).
pub fn check_folder(typed: &str) -> Result<String, String> {
    if typed.chars().all(|c| c.is_whitespace() || c == '/' || c == '\\' || c == '.') && !typed.contains("..") {
        return Ok(DEFAULT_FOLDER.into());
    }
    let path = crate::addons::path::check_relative(typed).map_err(|e| e.to_string())?;
    let stored = crate::vault::rel_to_string(path.as_path());
    // the vault path rules have the last word (VAULT-018)
    crate::vault_path::VaultPath::parse(&stored).map_err(|e| e.to_string())?;
    Ok(stored)
}

impl ClipperConfig {
    /// The folder, the default one when the file names none.
    pub fn folder(&self) -> &str {
        if self.folder.is_empty() {
            DEFAULT_FOLDER
        } else {
            &self.folder
        }
    }

    /// The clip vault: the stored one, else the vault opened last (CLIP-057). None while no vault is known.
    pub fn vault_path(&self, known: &KnownVaults) -> Option<PathBuf> {
        self.vault.clone().filter(|v| !v.as_os_str().is_empty()).or_else(|| known.entries().first().map(|e| e.path.clone()))
    }

    /// Make `vault` and `folder` the target and raise the revision (CLIP-058). `folder` has passed
    /// [`check_folder`].
    pub fn change(&mut self, vault: PathBuf, folder: String) {
        self.vault = Some(vault);
        self.folder = folder;
        self.rev += 1;
    }

    /// The person picked `vault` and typed `folder` in the Settings dialog (CLIP-057): the folder is checked by the
    /// vault path rules, and the revision is raised only when the target is another one (CLIP-058). Says whether
    /// the target changed.
    pub fn choose(&mut self, known: &KnownVaults, vault: PathBuf, typed_folder: &str) -> Result<bool, String> {
        let folder = check_folder(typed_folder)?;
        let same = self.vault_path(known).is_some_and(|v| crate::known_vaults::canonical(&v) == crate::known_vaults::canonical(&vault)) && self.folder() == folder;
        if same {
            return Ok(false);
        }
        self.change(vault, folder);
        Ok(true)
    }

    /// Apply the request of the browser (CLIP-062): only when it saw the revision in force, names a known vault by
    /// its id and a folder the vault path rules take (CLIP-063). Nothing changes otherwise.
    pub fn apply(&mut self, known: &KnownVaults, request: &SetTarget) -> Result<(), Dropped> {
        if request.rev != self.rev {
            return Err(Dropped::Stale);
        }
        let vault = known.entries().iter().find(|e| super::target::vault_id(&e.path) == request.vault).map(|e| e.path.clone()).ok_or(Dropped::UnknownVault)?;
        let folder = check_folder(&request.folder).map_err(Dropped::Folder)?;
        self.change(vault, folder);
        Ok(())
    }

    /// Whether the clip vault is stored but no longer a known vault (CLIP-057).
    pub fn missing(&self, known: &KnownVaults) -> bool {
        self.vault_path(known).is_some_and(|v| !known.contains(&v))
    }
}
