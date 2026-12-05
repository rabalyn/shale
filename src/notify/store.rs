//! The recent list on disk (NOTIF-021 to NOTIF-024): `<data dir>/shale/notifications.json`, for
//! all vaults, never inside one (ADR-0005: session-like state that may be lost).

use super::{Notification, KEEP_SECS, MAX_ENTRIES};
use crate::vault_state::Versioned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What the file holds: the entries and the dedup keys with the time each was seen. A key is made
/// of ids, dates and hashes, never of text (NOTIF-013).
///
/// An entry this version cannot read (its source is the key of an extension that is not installed,
/// or it is of a newer Shale) does not fail the file (EXT-050): it is kept as it was, apart from the
/// entries, and written back unchanged, like a saved tab of an unknown view (EXT-046). It is
/// forgotten after [`KEEP_SECS`] like any other, by its `time`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(from = "Stored", into = "Stored")]
pub struct Recent {
    pub version: u64,
    pub next_id: u64,
    pub entries: Vec<Notification>,
    pub seen: BTreeMap<String, i64>,
    /// the entries of the file that are not in `entries`, as the file had them
    kept: Vec<Value>,
}

impl Default for Recent {
    fn default() -> Self {
        Recent { version: Recent::CURRENT, next_id: 0, entries: Vec::new(), seen: BTreeMap::new(), kept: Vec::new() }
    }
}

/// The file's own shape: every entry as the JSON it is, so that one that does not read stays what it was.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    version: u64,
    next_id: u64,
    entries: Vec<Value>,
    seen: BTreeMap<String, i64>,
}

impl Default for Stored {
    fn default() -> Self {
        Recent::default().into()
    }
}

impl From<Stored> for Recent {
    fn from(s: Stored) -> Recent {
        let mut entries = Vec::new();
        let mut kept = Vec::new();
        for v in s.entries {
            match Notification::deserialize(&v) {
                Ok(n) => entries.push(n),
                Err(_) => kept.push(v),
            }
        }
        Recent { version: s.version, next_id: s.next_id, entries, seen: s.seen, kept }
    }
}

impl From<Recent> for Stored {
    fn from(r: Recent) -> Stored {
        // (the entries kept as they were come first: they are not ordered with the others)
        let entries = r.kept.into_iter().chain(r.entries.iter().filter_map(|n| serde_json::to_value(n).ok())).collect();
        Stored { version: r.version, next_id: r.next_id, entries, seen: r.seen }
    }
}

impl Versioned for Recent {
    const CURRENT: u64 = 1;
    const WHAT: &'static str = "list of recent notifications";
    fn step(_json: &mut Map<String, Value>, _from: u64) {}
}

impl Recent {
    /// Drops what is older than 30 days and the oldest entries over 200 (NOTIF-022).
    pub fn prune(&mut self, now: i64) {
        self.entries.retain(|n| now - n.time < KEEP_SECS);
        if self.entries.len() > MAX_ENTRIES {
            let over = self.entries.len() - MAX_ENTRIES;
            self.entries.drain(..over);
        }
        // an entry that is kept as it was goes by the same age, and when it has no `time` (it is no notification at all)
        self.kept.retain(|v| v.get("time").and_then(Value::as_i64).is_some_and(|t| now - t < KEEP_SECS));
        self.seen.retain(|_, t| now - *t < KEEP_SECS);
    }

    /// How many entries are kept as they were because this version cannot read them (tests).
    #[cfg(test)]
    pub fn kept_len(&self) -> usize {
        self.kept.len()
    }
}

/// The file of the list in the data folder.
pub fn default_path() -> Option<PathBuf> {
    crate::userdirs::data_dir().map(|d| d.join("shale").join("notifications.json"))
}

/// Reads the list: a missing or unreadable file gives an empty list (NOTIF-023); the third value
/// says what went wrong, to be shown once.
pub fn load(path: &Path) -> (Recent, bool, Option<String>) {
    let loaded = crate::vault_state::load::<Recent>(path);
    (loaded.value, loaded.writable, loaded.problem)
}
