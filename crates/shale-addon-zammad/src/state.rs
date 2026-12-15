//! What the add-on remembers on this computer (ADR-0054 §3, ZAM-031, ZAM-032, EXT-103): per query whether its seed is done,
//! the cursor of a seed that stopped, and the start time of the last good run; the ids of the tickets that the retention
//! deleted; and what it knows of the people of each ticket (so that the retention anonymizes without asking Zammad, ZAM-048). All of it lives in the
//! add-on's own data folder `<data>/shale/addons/zammad/` (the helper's working directory, EXT-022; ADR-0005: a clock and a
//! cursor belong to one computer) and is a cache: without it the next run is a seed, which proposes every ticket and
//! rewrites nothing that is equal (ZAM-085).
//!
//! **This is the only module of the crate that touches a file** (EXT-102: the add-on has no path into the vault; a guard
//! in `tests/crate_rules.rs` reads the source). Every function takes the data folder.

use crate::names::portable_name;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The ending of the file of the retired ids, which sits next to the sync state of the account.
pub const RETIRED_END: &str = ".retired.json";
/// The ending of the file of the people of the tickets, which sits next to the sync state of the account.
pub const PEOPLE_END: &str = ".people.json";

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
    /// The search text the state belongs to (ZAM-125): a query whose text changed under the same name runs completely once. `None`: a
    /// state file from before this was kept, which takes the current text as the known one.
    pub text: Option<String>,
    /// How far back the state reaches, seconds since 1970: every ticket updated since then has been fetched and kept up to date, whatever
    /// the age limit and the fetch window were (ZAM-124, ZAM-125). 0: all tickets. A run that asks for older ones than this goes through the
    /// seed again.
    pub from: i64,
    /// This seed repeats a query that was complete before (the full run of ZAM-059): a ticket that has no note and was last changed before
    /// what an incremental run would have asked for (`last_ok` less the margin) is a note the person deleted, and stays gone. A first seed
    /// (a new query, a changed text, ZAM-125) has it false and fetches every ticket.
    pub repeat: bool,
    /// The start of the first run of the seed that is going (the server's clock): it is the `last_ok` of the query when the seed ends, so a
    /// ticket that changed between a stop and the run that goes on is found by the next incremental run (#1099). `None`: no seed is going,
    /// or the file is from before it was kept, in which case a seed that had stopped starts over.
    pub seed_start: Option<i64>,
}

/// Where the full run that gives every note its `zammad-state-type` stands (ZAM-059).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TypeRun {
    /// not run yet (also: the list of the states could not be read, so the run is still owed)
    #[default]
    Todo,
    /// the run would fetch more tickets than the account allows without asking, and the person was asked: only a yes (or "Sync now" and a
    /// yes) starts it, a no leaves the normal runs as they are
    Asked,
    /// begun: the queries are seeds that go on from their cursors until they are done
    Running,
    /// every active query went through completely with the list of the states read
    Done,
}

/// The state of one account in one vault.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountState {
    pub version: u64,
    pub queries: BTreeMap<String, QueryState>,
    /// the start of the last pass over the contacts, seconds since 1970 (ZAM-062); 0: none yet, so the next run does the pass
    pub contacts_ok: i64,
    /// the start of the last pass that read every known contact one by one, for a server that refuses the search for users (ZAM-062)
    pub contacts_full: i64,
    /// the full run of ZAM-059; a state file from before has none, so the first run that can read the states makes it
    pub state_types: TypeRun,
}

/// The ids of the tickets the retention deleted, on this computer (ZAM-047).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Retired {
    pub version: u64,
    pub ids: BTreeSet<u64>,
}

/// What the add-on knows of the people of one ticket, kept so that the retention anonymizes without asking Zammad again (ZAM-048):
/// the names the note names, the addresses and the phone numbers its texts hold, as they are written there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TicketPeople {
    pub title: String,
    pub owner: String,
    pub customer: String,
    /// the value of the note's `people`
    pub people: Vec<String>,
    /// the Zammad user ids the ticket names as people (owner, customer and the authors it knows): the contacts that a ticket
    /// from the horizon on keeps (ZAM-048). `None`: the ticket was synced before the add-on kept them, so nothing is known
    pub users: Option<Vec<u64>>,
    /// the names to replace (three characters or more)
    pub names: Vec<String>,
    pub addresses: Vec<String>,
    pub phones: Vec<String>,
}

/// The people of the tickets of one account in one vault, by ticket id; an entry goes when its ticket is retired.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PeopleStore {
    pub version: u64,
    pub tickets: BTreeMap<String, TicketPeople>,
}

/// The version of every file this module writes.
const CURRENT: u64 = 1;

/// A file of this module: read leniently (a missing or damaged file is the default, which is a seed).
fn load<T: Default + DeserializeOwned>(path: &Path) -> T {
    shale_fsio::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// `name.broken-<seconds since 1970>` next to the file (a number is added if that is taken).
fn broken_name(path: &Path) -> PathBuf {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut out = path.with_file_name(format!("{name}.broken-{secs}"));
    let mut n = 1;
    while std::fs::symlink_metadata(&out).is_ok() {
        out = path.with_file_name(format!("{name}.broken-{secs}-{n}"));
        n += 1;
    }
    out
}

/// Looks at the state file `path` before a run reads it or a save replaces it (#1394): a file that is not there is empty (`Ok`), and so is a file that
/// parses as a `T`. A file that cannot be read is **left alone** and the error says so. A file that does not parse is **kept beside it** as
/// `<name>.broken-<seconds>` when `set_aside` (the next run starts without it), else it is left where it is; both are errors, so a run never goes on
/// as if the file had been empty. The retired ids are not set aside: a run without them would fetch the tickets the retention deleted again (ZAM-047).
pub fn check<T: DeserializeOwned>(path: &Path, set_aside: bool) -> Result<(), String> {
    let bytes = match shale_fsio::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("{} cannot be read ({e}): it is left as it is and nothing was changed", path.display())),
    };
    let Err(e) = serde_json::from_slice::<T>(&bytes) else { return Ok(()) };
    if !set_aside {
        return Err(format!("{} is damaged ({e}): it is left as it is, so that nothing the retention deleted comes back; restore it or move it away, then run again", path.display()));
    }
    let kept = broken_name(path);
    shale_fsio::rename_noreplace(path, &kept).map_err(|r| format!("{} is damaged ({e}) and could not be set aside ({r}): it is left as it is", path.display()))?;
    Err(format!("{} was damaged ({e}): it is kept as {} and the next run starts without it", path.display(), kept.display()))
}

/// Written whole (a temporary file, synced, and renamed over the old one, by the file crate that the program uses too, DATA-004, #1366), so a stop or a
/// full disk never leaves half a file and the old file stays when the write fails. A file that is there and cannot be read or does not parse is
/// never replaced silently: see [`check`] (`set_aside`: false for the retired ids, which stay where they are).
fn save<T: Serialize + DeserializeOwned>(path: &Path, value: &T, what: &str, set_aside: bool) -> Result<(), String> {
    let fail = |e: &dyn std::fmt::Display| format!("could not save {what} {}: {e}", path.display());
    check::<T>(path, set_aside).map_err(|e| fail(&e))?;
    let mut value = serde_json::to_value(value).map_err(|e| fail(&e))?;
    value["version"] = CURRENT.into();
    let bytes = serde_json::to_vec_pretty(&value).map_err(|e| fail(&e))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| fail(&e))?;
    }
    shale_fsio::write_atomic(path, &bytes).map_err(|e| fail(&e))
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

/// The file of the people of the tickets that belongs to a sync state file (`<name>.json`: `<name>.people.json`).
pub fn people_path(state_path: &Path) -> PathBuf {
    state_path.with_extension("people.json")
}

/// The file name of the first format (the portable name and the vault's id only), still read, then moved to `path_of`.
fn old_path_of(dir: &Path, account: &str, vault: &str) -> PathBuf {
    dir.join(format!("{}-{}.json", portable_name(account, 60), portable_name(vault, 64)))
}

/// The state file to use for a run: `path_of`, filled from a file of the first format of this account and vault when there is
/// no file yet (the old one stays; it goes with the account, [`is_state_of`]). The old file is looked at first (#1394): one that cannot be
/// read or does not parse is **not** taken for an empty state and nothing is written; the error says so and the old file is left as it is. A new
/// file that cannot be looked at (a permission error is not "not there") stops the run in the same way.
pub fn path_for_run(dir: &Path, account: &str, vault: &str) -> Result<PathBuf, String> {
    let new = path_of(dir, account, vault);
    let old = old_path_of(dir, account, vault);
    // (`exists()` is false on an error such as a refused permission: only "not found" means there is no file)
    match std::fs::symlink_metadata(&new) {
        Ok(_) => return Ok(new),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{} cannot be looked at ({e}): it is left as it is and nothing was changed", new.display())),
    }
    match std::fs::metadata(&old) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(new),
        Err(e) => return Err(format!("{} cannot be looked at ({e}): it is left as it is and nothing was changed", old.display())),
    }
    let bytes = shale_fsio::read(&old).map_err(|e| format!("{} cannot be read ({e}): it is left as it is and nothing was changed", old.display()))?;
    let state: AccountState = serde_json::from_slice(&bytes).map_err(|e| format!("{} is damaged ({e}): it is left as it is and nothing was changed; restore it or move it away, then run again", old.display()))?;
    save(&new, &state, "the sync state", true)?;
    Ok(new)
}

/// Whether `file_name` is a state file of exactly this account, in any vault: `<account part>-<10 hex digits>.json`
/// (ZAM-010), or the first format `<portable name>-<10 hex digits>.json`, or the retired ids of either. The state of `a-b`
/// is never the state of `a`.
pub fn is_state_of(file_name: &str, account: &str) -> bool {
    let file_name = [RETIRED_END, PEOPLE_END].iter().find_map(|end| file_name.strip_suffix(end)).map_or_else(|| file_name.to_string(), |n| format!("{n}.json"));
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

/// Every file of the data folder that is state of some account: the sync states, the retired ids and the people.
fn all_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut out: Vec<PathBuf> = rd.flatten().filter(|e| e.file_name().to_str().is_some_and(|n| n.ends_with(".json"))).map(|e| e.path()).collect();
    out.sort();
    out
}

/// The bytes of everything the add-on keeps, for the cache row of the data usage (EXT-058).
pub fn size_all(dir: &Path) -> u64 {
    all_files(dir).iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum()
}

/// Clear the cache: the sync states, so that the next run of every account is a seed (ZAM-031). The retired ids and the people are
/// data, not cache: they stay (a ticket the retention deleted must not come back, and an anonymize needs the people).
pub fn clear_cache(dir: &Path) -> Result<(), String> {
    for p in all_files(dir) {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.ends_with(RETIRED_END) || name.ends_with(PEOPLE_END) {
            continue;
        }
        std::fs::remove_file(&p).map_err(|e| format!("could not remove {}: {e}", p.display()))?;
    }
    Ok(())
}

/// Forget an account: its state files, the retired ids and the people of its tickets (ZAM-010: the host tells the add-on with
/// `account_removed` when an account is removed). The notes are the host's and stay.
pub fn forget(dir: &Path, account: &str) -> Result<(), String> {
    for p in files_of(dir, account) {
        std::fs::remove_file(&p).map_err(|e| format!("could not remove {}: {e}", p.display()))?;
    }
    Ok(())
}

impl AccountState {
    pub fn load(path: &Path) -> AccountState {
        load(path)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        save(path, self, "the sync state", true)
    }
}

impl Retired {
    pub fn load(path: &Path) -> Retired {
        load(path)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        save(path, self, "the retired tickets", false)
    }
}

impl PeopleStore {
    pub fn load(path: &Path) -> PeopleStore {
        load(path)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        save(path, self, "the people of the tickets", true)
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
