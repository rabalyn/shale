//! When each cache was last cleared or pruned and with what result, kept in
//! `<data folder>/shale/cache-cleanup.json` so the daily cleanup counts across restarts (USE-024).

use super::{CacheId, Finished, Freed, Kind};
use crate::vault_state::{Loaded, Versioned};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// `<data folder>/shale/cache-cleanup.json`
pub fn default_path() -> std::path::PathBuf {
    crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("cache-cleanup.json")
}

/// The last clear or prune of one cache.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Last {
    pub kind: Kind,
    /// seconds since 1970
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freed: Option<Freed>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

///
/// An entry of `caches` that names a cache this Shale does not have (the cache of an extension that
/// is not installed, or of a newer Shale), or that does not read, does not fail the file (EXT-050):
/// it is kept as it was and written back unchanged, like a saved tab of an unknown view (EXT-046).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Stored", into = "Stored")]
pub struct Record {
    pub version: u64,
    /// when the scheduled cleanup last ran (seconds since 1970)
    pub last_run: Option<i64>,
    pub caches: BTreeMap<CacheId, Last>,
    /// the entries of `caches` of caches that are not registered, as the file had them
    kept: BTreeMap<String, Value>,
    /// fields of a newer Shale, written back unchanged
    pub other: Map<String, Value>,
    /// the file may not be written (from a newer Shale, or unreadable)
    pub read_only: bool,
}

/// The file's own shape: the caches by the text that names them, each as the JSON it is.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Stored {
    version: u64,
    last_run: Option<i64>,
    caches: BTreeMap<String, Value>,
    #[serde(flatten)]
    other: Map<String, Value>,
}

impl From<Stored> for Record {
    fn from(s: Stored) -> Record {
        let mut caches = BTreeMap::new();
        let mut kept = BTreeMap::new();
        for (name, value) in s.caches {
            match (CacheId::from_stored(&name), Last::deserialize(&value)) {
                (Some(id), Ok(last)) => {
                    caches.insert(id, last);
                }
                _ => {
                    kept.insert(name, value);
                }
            }
        }
        Record { version: s.version, last_run: s.last_run, caches, kept, other: s.other, read_only: false }
    }
}

impl From<Record> for Stored {
    fn from(r: Record) -> Stored {
        let mut caches = r.kept;
        for (id, last) in &r.caches {
            if let Ok(v) = serde_json::to_value(last) {
                caches.insert(id.stored().to_string(), v);
            }
        }
        Stored { version: r.version, last_run: r.last_run, caches, other: r.other }
    }
}

impl Versioned for Record {
    const CURRENT: u64 = 1;
    const WHAT: &'static str = "cache cleanup record";
    fn step(_json: &mut Map<String, Value>, from: u64) {
        match from {
            // 0 → 1: the first format
            0 => {}
            _ => unreachable!("no migration from version {from}"),
        }
    }
}

/// Load the record; a missing file counts as "never", a broken one is kept aside (CFG-004).
pub fn load(path: &Path) -> Loaded<Record> {
    let mut l = crate::vault_state::load::<Record>(path);
    l.value.version = Record::CURRENT.max(l.value.version);
    l.value.read_only = !l.writable;
    l
}

impl Record {
    /// Whether the scheduled cleanup is due: never ran, or more than 24 h ago (USE-023).
    pub fn due(&self, now: i64) -> bool {
        self.last_run.is_none_or(|t| now - t >= super::EVERY.as_secs() as i64 || t > now)
    }

    /// Remember what a clear or prune did.
    pub fn note(&mut self, f: &Finished, at: i64) {
        let (freed, error) = match &f.result {
            Ok(fr) => (Some(*fr), None),
            Err(e) => (None, Some(e.clone())),
        };
        self.caches.insert(f.id, Last { kind: f.kind, at, freed, error });
    }

    /// Write the record atomically (DATA-004); a record from a newer Shale is left alone.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::vault_state::save(path, self, !self.read_only).map(|_| ())
    }

    /// "pruned 3 hours ago: 12 entries, 1.2 MB" / "never"
    pub fn text(&self, id: CacheId, now: i64) -> String {
        let Some(l) = self.caches.get(&id) else { return "never cleaned".into() };
        let what = match (l.kind, id) {
            (Kind::Clear, CacheId::MAIL_INDEX) => "rebuilt",
            (Kind::Clear, _) => "cleared",
            (Kind::Prune, _) => "cleaned up",
        };
        let when = match now - l.at {
            s if s < 60 => format!("{what} just now"),
            s => format!("{what} {} ago", super::human_age(s)),
        };
        match (&l.error, &l.freed) {
            (Some(e), _) => format!("{when}: failed: {e}"),
            (None, Some(fr)) if l.kind == Kind::Clear && id == CacheId::MAIL_INDEX => format!("{when}: {} message(s)", fr.entries),
            (None, Some(fr)) => format!("{when}: {} entr{}, {}", fr.entries, if fr.entries == 1 { "y" } else { "ies" }, super::human_bytes(fr.bytes)),
            (None, None) => when,
        }
    }
}
