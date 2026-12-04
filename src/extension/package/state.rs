//! The add-ons state (EXT-081, EXT-082): which version of each add-on is installed, and the highest index version
//! that was ever accepted. One small JSON file in the data folder, written atomically.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddonsState {
    /// The version of the newest `addons.json` that was accepted: an index below it is refused (EXT-027).
    #[serde(default)]
    pub index_version: u64,
    /// The installed version of each add-on, by id.
    #[serde(default)]
    pub installed: BTreeMap<String, String>,
}

impl AddonsState {
    /// The state in `path`: a file that is not there is the empty state (a first start), a file that cannot be read or is
    /// damaged is an error, never the empty state (that would let an old index in again, EXT-082).
    pub fn load(path: &Path) -> Result<AddonsState, String> {
        if !path.exists() {
            return Ok(AddonsState::default());
        }
        let text = crate::fsutil::read_to_string(path).map_err(|e| format!("the add-ons state cannot be read ({e})"))?;
        serde_json::from_str(&text).map_err(|e| format!("the add-ons state {} is damaged ({e}); it is not replaced by an empty one", path.display()))
    }

    /// Built for tests only until the download of #1028 installs (EXT-027).
    #[cfg(test)]
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{} could not be made ({e})", parent.display()))?;
        }
        crate::fsutil::write_atomic(path, text.as_bytes()).map_err(|e| format!("the add-ons state cannot be saved ({e})"))
    }
}
