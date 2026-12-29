//! The sync fixtures of the tests: the core's `Env` (a hermetic git in a temporary folder) with the calls of the
//! git sync add-on (a vault connected to a remote, a sync), so the core's own tests need no add-on.

use super::{connect, sync, Report};
use crate::git::tests::Env;
use crate::git::TreeLock;
use std::path::{Path, PathBuf};

impl Env {
    /// A vault connected to `remote` (via the same call the settings use).
    pub(crate) fn vault(&self, name: &str, remote: &Path) -> PathBuf {
        let p = self.folder(name);
        connect(crate::git::TreeGuard::shared_test(), &self.git, &p, remote.to_str().unwrap()).unwrap();
        p
    }

    pub(crate) fn sync(&self, vault: &Path) -> Report {
        let tree = TreeLock::default();
        let r = sync(&self.git, vault, &self.opts("test"), &tree).unwrap_or_else(|e| panic!("sync of {} failed: {e}", vault.display()));
        assert!(tree.try_hold().is_some(), "the sync must release the tree lock");
        r
    }

    pub(crate) fn try_sync(&self, vault: &Path) -> Result<Report, String> {
        sync(&self.git, vault, &self.opts("test"), &TreeLock::default())
    }
}
