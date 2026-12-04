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
    /// the start of the last pass that read the changed contacts (seconds since 1970), 0: none (ZAM-062)
    pub(crate) contacts_ok: i64,
    /// the start of the last pass that read every known contact one by one, 0: none; it runs at most once a day
    pub(crate) contacts_full: i64,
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
    dir_in(crate::userdirs::data_dir())
}

/// [`dir`] for a given data folder. Without one (no home) it is `userdirs::no_home_dir`, a path that cannot be made, so
/// the sync reports an error and nothing lands in the shared temp folder (SEC-048).
fn dir_in(data_dir: Option<PathBuf>) -> PathBuf {
    data_dir.unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("zammad")
}

fn vault_hash(vault_root: &Path) -> String {
    crate::digest::sha256_hex(vault_root.to_string_lossy().as_bytes())[..10].to_string()
}

/// The part of a state file's name that belongs to the account: its name made portable and a short hash of the exact
/// name, so two names that `portable_name` maps alike (`a/b`, `a-b`) still get two files.
fn account_part(account: &str) -> String {
    format!("{}-{}", crate::fsutil::portable_name(account, 60), &crate::digest::sha256_hex(account.as_bytes())[..8])
}

/// The state file of an account in a vault: the account part and a short hash of the vault's folder.
pub(crate) fn path_of(dir: &Path, account: &str, vault_root: &Path) -> PathBuf {
    dir.join(format!("{}-{}.json", account_part(account), vault_hash(vault_root)))
}

/// The file name of the first format (the portable name and the vault's hash only), still read, then moved to `path_of`.
fn old_path_of(dir: &Path, account: &str, vault_root: &Path) -> PathBuf {
    dir.join(format!("{}-{}.json", crate::fsutil::portable_name(account, 60), vault_hash(vault_root)))
}

/// The state file to use for a run: `path_of`, filled from a file of the first format of this account and vault when
/// there is no file yet (the old one stays; it goes with the account, `is_state_of`).
pub(crate) fn path_for_run(dir: &Path, account: &str, vault_root: &Path) -> PathBuf {
    let new = path_of(dir, account, vault_root);
    let old = old_path_of(dir, account, vault_root);
    if !new.exists() && old.is_file() {
        let _ = AccountState::load(&old).save(&new);
    }
    new
}

/// Whether `file_name` is a state file of exactly this account, in any vault: `<account part>-<10 hex digits>.json`
/// (ZAM-010), or the first format `<portable name>-<10 hex digits>.json`. The state of `a-b` is never the state of `a`.
pub(crate) fn is_state_of(file_name: &str, account: &str) -> bool {
    // (the retired tickets of the account, ZAM-047, go with it: `<account part>-<hash>.retired.json`)
    let file_name = file_name.strip_suffix(super::retention::RETIRED_END).map_or_else(|| file_name.to_string(), |n| format!("{n}.json"));
    let file_name = file_name.as_str();
    let hex10 = |rest: &str| rest.strip_suffix(".json").is_some_and(|h| h.len() == 10 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    [account_part(account), crate::fsutil::portable_name(account, 60)].iter().any(|p| file_name.strip_prefix(p.as_str()).and_then(|r| r.strip_prefix('-')).is_some_and(hex10))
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
