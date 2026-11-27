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
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Recent {
    pub version: u64,
    pub next_id: u64,
    pub entries: Vec<Notification>,
    pub seen: BTreeMap<String, i64>,
}

impl Default for Recent {
    fn default() -> Self {
        Recent { version: Recent::CURRENT, next_id: 0, entries: Vec::new(), seen: BTreeMap::new() }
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
        self.seen.retain(|_, t| now - *t < KEEP_SECS);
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
