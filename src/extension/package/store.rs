//! Where installed packages live and how one is installed (EXT-081): a program folder per add-on and version below
//! `<data>/shale/addon-programs/`, apart from the add-on's own data folder (EXT-022); the version in use is named by
//! the add-ons state. This half reads: the state, the helper and the manifest of an installed version (what the app
//! lists and starts, EXT-086). The installing half is `install` (built for tests only until the download of #1028).

use super::state::AddonsState;
use super::target::Target;
use shale_source_protocol::Manifest;
use std::path::PathBuf;

#[cfg(test)]
mod install;
#[cfg(test)]
pub use install::{Installed, Outcome, Staged};

/// The programs and the state below one data folder (`userdirs::data_dir()`).
#[derive(Clone, Debug)]
pub struct Store {
    data_root: PathBuf,
}

impl Store {
    pub fn new(data_root: PathBuf) -> Store {
        Store { data_root }
    }

    /// `<data>/shale/addon-programs`
    pub fn programs_dir(&self) -> PathBuf {
        self.data_root.join("shale").join("addon-programs")
    }

    /// `<data>/shale/addon-programs/<id>/<ver>`
    pub fn program_dir(&self, id: &str, version: &str) -> PathBuf {
        self.programs_dir().join(id).join(version)
    }

    /// `<data>/shale/addons-state.json`
    pub fn state_path(&self) -> PathBuf {
        self.data_root.join("shale").join("addons-state.json")
    }

    pub fn state(&self) -> Result<AddonsState, String> {
        AddonsState::load(&self.state_path())
    }

    /// The helper of the installed version of `id`, when there is one.
    pub fn helper(&self, id: &str, target: Target) -> Option<PathBuf> {
        let version = self.state().ok()?.installed.get(id)?.clone();
        let helper = self.program_dir(id, &version).join(target.helper_name(id));
        std::fs::symlink_metadata(&helper).ok()?.is_file().then_some(helper)
    }

    /// The manifest of the installed version of `id`, when there is one and it reads.
    pub fn manifest_of(&self, id: &str) -> Option<Manifest> {
        let version = self.state().ok()?.installed.get(id)?.clone();
        let text = crate::fsutil::read_small_to_string(self.program_dir(id, &version).join("manifest.toml"), 256 << 10)?;
        toml::from_str(&text).ok()
    }
}
