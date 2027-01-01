//! The notes the check looked at and found clean (SITE-099), so that the next check skips them while they are unchanged.
//! Kept in `<vault>/.shale/personal-scan.json`: state of this vault on this computer, never published and never synced
//! (like the decisions of SITE-093). It holds a path and the SHA-256 of the file's text, no text and no finding. A
//! result is only good for the rules that made it: a new version of the detectors, another set of known contacts (SITE-100)
//! or other private folders start with an empty list.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// The file, below the vault's `.shale` folder.
pub const FILE: &str = crate::one_state::SCAN_CACHE_FILE;

/// Bump when a detector changes: older results are then not used. 3: files are read as the vault reads them (Windows-1252, UTF-16), so every
/// earlier "clean" result, made from a lossy reading, is dropped (#1487).
pub const DETECTORS: u32 = 3;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Clean {
    /// what the results were made with: the detectors, the known contacts, the private folders (a hash)
    rules: String,
    /// path in the vault to the SHA-256 of the text that was found clean
    files: BTreeMap<String, String>,
}

/// What a result depends on, as a hash.
pub fn rules_key(known: &str, private_folders: &[String]) -> String {
    crate::digest::sha256_hex(format!("{DETECTORS}\u{1f}{known}\u{1f}{}", private_folders.join("\u{1e}")).as_bytes())
}

impl Clean {
    fn path(root: &Path) -> PathBuf {
        root.join(".shale").join(FILE)
    }

    /// The results of the vault at `root` for `rules`; a missing, damaged or older file is an empty list.
    pub fn load(root: &Path, rules: &str) -> Clean {
        let stored: Clean = crate::fsutil::read(Self::path(root)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if stored.rules == rules {
            stored
        } else {
            Clean { rules: rules.to_string(), files: BTreeMap::new() }
        }
    }

    /// The results are only a speed-up: a file that cannot be written is only a slower next check.
    pub fn save(&self, root: &Path) {
        let path = Self::path(root);
        let Ok(bytes) = serde_json::to_vec(self) else { return };
        if let Some(dir) = path.parent() {
            let _ = crate::fsutil::make_dirs_for(root, dir);
        }
        let _ = crate::fsutil::write_atomic(&path, &bytes);
    }

    /// Whether the file at `path` was found clean with this text.
    pub fn is_clean(&self, path: &str, hash: &str) -> bool {
        self.files.get(path).is_some_and(|h| h == hash)
    }

    pub fn set(&mut self, path: &str, hash: &str) {
        self.files.insert(path.to_string(), hash.to_string());
    }

    /// Forget the files that are not in `keep` (deleted, renamed, or no longer published).
    pub fn keep_only(&mut self, keep: &HashSet<String>) {
        self.files.retain(|p, _| keep.contains(p));
    }
}
