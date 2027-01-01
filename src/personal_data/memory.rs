//! What the person decided about findings (SITE-093): "I checked this", remembered per file and
//! finding until the file changes. A file is kept in `<vault>/.shale/personal-data.json`; it is
//! state of this vault on this computer, so nothing about it is published or synced as a note.

use super::Finding;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The file of the decisions, below the vault's `.shale` folder.
pub const FILE: &str = "personal-data.json";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
struct Entry {
    /// what the check was for: `publish` (SITE-093), or `push` (#836)
    scope: String,
    path: String,
    finding: String,
    /// the stamp of the file when the finding was allowed
    stamp: u64,
}

/// The findings that were allowed.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Memory {
    version: u32,
    /// random, per file: the decisions are kept as a hash of this and the finding, so that a guessed value cannot be tested against them
    salt: String,
    entries: Vec<Entry>,
}

impl Memory {
    fn path(root: &Path) -> PathBuf {
        root.join(".shale").join(FILE)
    }

    /// The decisions of the vault at `root`; a missing or unreadable file is no decision at all, so
    /// the person is asked again.
    pub fn load(root: &Path) -> Memory {
        crate::fsutil::read(Self::path(root)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, tree: &crate::git::TreeGuard, root: &Path) -> Result<(), String> {
        tree.covers(root).map_err(|e| e.to_string())?;
        let path = Self::path(root);
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        if let Some(dir) = path.parent() {
            crate::fsutil::make_dirs_for(root, dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
        }
        crate::fsutil::write_atomic(&path, &bytes).map_err(|e| format!("could not write {}: {e}", path.display()))
    }

    /// Whether `finding` was allowed for `scope` and its file is still the one that was checked.
    pub fn allowed(&self, scope: &str, finding: &Finding) -> bool {
        let key = self.key(finding);
        self.entries.iter().any(|e| e.scope == scope && e.path == finding.path && e.finding == key && e.stamp == finding.stamp)
    }

    /// What is kept of a finding: a hash with the salt of this file, never its value.
    fn key(&self, f: &Finding) -> String {
        super::digest(&format!("{}\u{1f}{}", self.salt, f.id))
    }

    /// Allow these findings; an earlier decision about a file that has changed is dropped.
    pub fn allow(&mut self, scope: &str, findings: &[Finding]) {
        if self.salt.is_empty() {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
            self.salt = super::digest(&format!("{now}{:p}", &self.entries));
        }
        for f in findings {
            // (the findings about the whole check share one path and have stamps of their own: a new decision about one must not drop the other, #1544)
            let own = (f.path == super::VAULT_WIDE).then(|| self.key(f));
            self.entries.retain(|e| !(e.scope == scope && e.path == f.path && e.stamp != f.stamp && own.as_ref().is_none_or(|k| *k == e.finding)));
        }
        for f in findings {
            if !self.allowed(scope, f) {
                let finding = self.key(f);
                self.entries.push(Entry { scope: scope.into(), path: f.path.clone(), finding, stamp: f.stamp });
            }
        }
        self.version = 1;
    }

    /// The findings that are not allowed for `scope`.
    pub fn open(&self, scope: &str, findings: Vec<Finding>) -> Vec<Finding> {
        findings.into_iter().filter(|f| !self.allowed(scope, f)).collect()
    }
}
