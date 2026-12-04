//! What the add-on remembers on this computer (ADR-0054 §3, ZAM-031, ZAM-032, EXT-103): per query whether its seed is done,
//! the cursor of a seed that stopped, and the start time of the last good run; the ids of the tickets that the retention
//! deleted; and the accounts it has served (for the retention, which the host asks for without naming one). All of it lives in the
//! add-on's own data folder `<data>/shale/addons/zammad/` (the helper's working directory, EXT-022; ADR-0005: a clock and a
//! cursor belong to one computer) and is a cache: without it the next run is a seed, which proposes every ticket and
//! rewrites nothing that is equal (ZAM-085).
//!
//! **This is the only module of the crate that touches a file** (EXT-102: the add-on has no path into the vault; a guard
//! in `tests/crate_rules.rs` reads the source). Every function takes the data folder.

use crate::account::AccountConfig;
use crate::names::portable_name;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The ending of the file of the retired ids, which sits next to the sync state of the account.
pub const RETIRED_END: &str = ".retired.json";
/// The file of the accounts the add-on has served.
const ACCOUNTS_FILE: &str = "accounts.json";

/// One query's place in its sync.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QueryState {
    /// the seed ran to its end
    pub seeded: bool,
    /// a seed that stopped: every ticket up to this id was proposed
    pub last_id: u64,
    /// the start of the last good run, seconds since 1970 by the server's clock
    pub last_ok: i64,
}

/// The state of one account in one vault.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountState {
    pub version: u64,
    pub queries: BTreeMap<String, QueryState>,
}

/// The ids of the tickets the retention deleted, on this computer (ZAM-047).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Retired {
    pub version: u64,
    pub ids: BTreeSet<u64>,
}

/// An account the add-on has served: its settings of the last run and the vault of that run.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Remembered {
    pub settings: AccountConfig,
    pub vault: String,
}

/// The accounts the add-on has served.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Accounts {
    pub version: u64,
    pub accounts: BTreeMap<String, Remembered>,
}

/// The version of every file this module writes.
const CURRENT: u64 = 1;

/// A file of this module: read leniently (a missing or damaged file is the default, which is a seed).
fn load<T: Default + DeserializeOwned>(path: &Path) -> T {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Written whole through a temporary file and renamed, so a stop never leaves half a file.
fn save<T: Serialize>(path: &Path, value: &T, what: &str) -> Result<(), String> {
    let fail = |e: &dyn std::fmt::Display| format!("could not save {what} {}: {e}", path.display());
    let mut value = serde_json::to_value(value).map_err(|e| fail(&e))?;
    value["version"] = CURRENT.into();
    let bytes = serde_json::to_vec_pretty(&value).map_err(|e| fail(&e))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| fail(&e))?;
    }
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, bytes).map_err(|e| fail(&e))?;
    std::fs::rename(&temp, path).map_err(|e| fail(&e))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The SHA-256 of a text as lower-case hex.
pub fn sha256_hex(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes()))
}

/// The part of a state file's name that belongs to the account: its name made portable and a short hash of the exact name, so
/// two names that `portable_name` maps alike (`a/b`, `a-b`) still get two files.
fn account_part(account: &str) -> String {
    format!("{}-{}", portable_name(account, 60), &sha256_hex(account)[..8])
}

/// The state file of an account in a vault: the account part and the opaque vault id the host sent (EXT-103; the vault's path
/// is never known here, the id is a hash of it).
pub fn path_of(dir: &Path, account: &str, vault: &str) -> PathBuf {
    dir.join(format!("{}-{}.json", account_part(account), portable_name(vault, 64)))
}

/// The file of the retired ids that belongs to a sync state file (`<name>.json`: `<name>.retired.json`).
pub fn retired_path(state_path: &Path) -> PathBuf {
    state_path.with_extension("retired.json")
}

/// The file name of the first format (the portable name and the vault's id only), still read, then moved to `path_of`.
fn old_path_of(dir: &Path, account: &str, vault: &str) -> PathBuf {
    dir.join(format!("{}-{}.json", portable_name(account, 60), portable_name(vault, 64)))
}

/// The state file to use for a run: `path_of`, filled from a file of the first format of this account and vault when there is
/// no file yet (the old one stays; it goes with the account, [`is_state_of`]).
pub fn path_for_run(dir: &Path, account: &str, vault: &str) -> PathBuf {
    let new = path_of(dir, account, vault);
    let old = old_path_of(dir, account, vault);
    if !new.exists() && old.is_file() {
        let _ = save(&new, &load::<AccountState>(&old), "the sync state");
    }
    new
}

/// Whether `file_name` is a state file of exactly this account, in any vault: `<account part>-<10 hex digits>.json`
/// (ZAM-010), or the first format `<portable name>-<10 hex digits>.json`, or the retired ids of either. The state of `a-b`
/// is never the state of `a`.
pub fn is_state_of(file_name: &str, account: &str) -> bool {
    let file_name = file_name.strip_suffix(RETIRED_END).map_or_else(|| file_name.to_string(), |n| format!("{n}.json"));
    let hex10 = |rest: &str| rest.strip_suffix(".json").is_some_and(|h| h.len() == 10 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    [account_part(account), portable_name(account, 60)].iter().any(|p| file_name.strip_prefix(p.as_str()).and_then(|r| r.strip_prefix('-')).is_some_and(hex10))
}

/// The files of an account's state in the data folder: the sync state of every vault and the retired ids.
fn files_of(dir: &Path, account: &str) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut out: Vec<PathBuf> = rd.flatten().filter(|e| e.file_name().to_str().is_some_and(|n| is_state_of(n, account))).map(|e| e.path()).collect();
    out.sort();
    out
}

/// The bytes of an account's state, for the cache row of the data usage (EXT-058).
pub fn size_of(dir: &Path, account: &str) -> u64 {
    files_of(dir, account).iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum()
}

/// Forget an account: its state files, the retired ids and its entry of the accounts served (ZAM-010: the host tells the
/// add-on to drop its state when an account is removed). The notes are the host's and stay.
pub fn forget(dir: &Path, account: &str) -> Result<(), String> {
    for p in files_of(dir, account) {
        std::fs::remove_file(&p).map_err(|e| format!("could not remove {}: {e}", p.display()))?;
    }
    let mut accounts = Accounts::read(dir);
    if accounts.accounts.remove(account).is_some() {
        accounts.write(dir)?;
    }
    Ok(())
}

impl AccountState {
    pub fn load(path: &Path) -> AccountState {
        load(path)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        save(path, self, "the sync state")
    }
}

impl Retired {
    pub fn load(path: &Path) -> Retired {
        load(path)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        save(path, self, "the retired tickets")
    }
}

impl Accounts {
    pub fn read(dir: &Path) -> Accounts {
        load(&dir.join(ACCOUNTS_FILE))
    }

    fn write(&self, dir: &Path) -> Result<(), String> {
        save(&dir.join(ACCOUNTS_FILE), self, "the accounts served")
    }

    /// Remember that an account was served with these settings in this vault (the retention has no account of its own).
    pub fn remember(dir: &Path, account: &str, settings: &AccountConfig, vault: &str) -> Result<(), String> {
        let mut accounts = Accounts::read(dir);
        let now = Remembered { settings: settings.clone(), vault: vault.to_string() };
        if accounts.accounts.get(account) == Some(&now) {
            return Ok(());
        }
        accounts.accounts.insert(account.to_string(), now);
        accounts.write(dir)
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
