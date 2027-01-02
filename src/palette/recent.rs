//! The recently used commands (PAL-003): their ids, newest first, kept **per device** in the device-local state of the
//! vault (`device_local::local_dir`, ADR-0005): never in the vault when a sync client carries it, and not synced.

use std::path::{Path, PathBuf};

/// How many ids are kept.
const KEEP: usize = 20;
/// The file in the device-local folder.
const FILE: &str = "palette-recent.json";

/// The recent ids, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recent(Vec<String>);

/// Where the list of the vault at `root` is kept.
pub fn file_of(root: &Path) -> PathBuf {
    crate::device_local::local_dir(root).join(FILE)
}

impl Recent {
    pub fn ids(&self) -> &[String] {
        &self.0
    }

    /// `id` is now the newest.
    pub fn touch(&mut self, id: &str) {
        self.0.retain(|r| r != id);
        self.0.insert(0, id.to_string());
        self.0.truncate(KEEP);
    }

    /// The list of the vault at `root` on this device; empty when there is none or it cannot be read.
    pub fn load(root: &Path) -> Recent {
        let ids: Vec<String> = crate::fsutil::read_to_string(file_of(root)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Recent(ids.into_iter().filter(|i| !i.contains('\n')).take(KEEP).collect())
    }

    /// Write the list for the vault at `root`; a failure is logged and the list stays in memory. A link at the file or
    /// in a folder of it is never followed (SEC-056).
    pub fn save(&self, root: &Path) {
        let path = file_of(root);
        let Ok(text) = serde_json::to_string(&self.0) else { return };
        let dir = path.parent().unwrap_or(Path::new(""));
        let base = if path.starts_with(root) { root } else { dir };
        let written =
            crate::vault::place::check(root).and_then(|()| crate::fsutil::ensure_no_links(base, &path)).and_then(|()| crate::fsutil::make_dirs_for(root, dir)).and_then(|()| crate::fsutil::write_atomic_in(base, &path, text.as_bytes()));
        if let Err(e) = written {
            tracing::warn!("palette: the recent commands were not saved: {e}");
        }
    }
}
