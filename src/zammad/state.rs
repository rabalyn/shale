//! What one device remembers of a sync (ADR-0054 §3, ZAM-031, ZAM-032): per query whether its seed is
//! done, the cursor of a seed that stopped, and the start time of the last good run. It lives in
//! `<data folder>/shale/zammad/` (ADR-0005: a clock and a cursor belong to one computer) and is a
//! cache: without it the next run is a seed, which finds the notes by `zammad-id` and rewrites
//! nothing that is equal (ZAM-085).

use crate::vault_state::Versioned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One query's place in its sync.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct QueryState {
    /// the seed ran to its end
    pub(crate) seeded: bool,
    /// a seed that stopped: every ticket up to this id was written
    pub(crate) last_id: u64,
    /// the start of the last good run, seconds since 1970 by the server's clock
    pub(crate) last_ok: i64,
}

/// The state of one account in one vault.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct AccountState {
    pub(crate) version: u64,
    pub(crate) queries: BTreeMap<String, QueryState>,
}

impl Versioned for AccountState {
    const CURRENT: u64 = 1;
    const WHAT: &'static str = "Zammad sync state";
    fn step(_json: &mut Map<String, Value>, from: u64) {
        match from {
            0 => {}
            _ => unreachable!("no migration from version {from}"),
        }
    }
}

/// The folder of the state files of this device.
pub(crate) fn dir() -> PathBuf {
    crate::userdirs::data_dir().unwrap_or_else(std::env::temp_dir).join("shale").join("zammad")
}

/// The state file of an account in a vault: the name of the account and a short hash of the vault's folder.
pub(crate) fn path_of(dir: &Path, account: &str, vault_root: &Path) -> PathBuf {
    let hash = crate::pdf::tex::archive::sha256_hex(vault_root.to_string_lossy().as_bytes());
    dir.join(format!("{}-{}.json", crate::fsutil::portable_name(account, 60), &hash[..10]))
}

impl AccountState {
    pub(crate) fn load(path: &Path) -> AccountState {
        crate::vault_state::load::<AccountState>(path).value
    }

    pub(crate) fn save(&self, path: &Path) -> Result<(), String> {
        crate::vault_state::save(path, self, true).map(|_| ()).map_err(|e| format!("could not save the sync state {}: {e}", path.display()))
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
