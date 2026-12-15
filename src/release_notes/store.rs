//! The versions of Shale that ran on this computer, with the day each first ran (UPD-032): the one
//! file `<data folder>/shale/installed-versions.json`. It belongs to the computer, not to a vault
//! (a vault can be synced or shared), is written atomically, and is session-like state that may
//! be lost (ADR-0005): a missing, damaged or too big file starts a new list, a file from a newer
//! Shale is read as far as it is understood and not changed.

use crate::update::check::Version;
use crate::vault_state::{Loaded, Versioned};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// The most versions the list keeps (the oldest go first).
pub const MAX_ENTRIES: usize = 500;

/// The biggest file that is read; a bigger one is set aside as damaged. 500 entries are some 30 KB.
pub const MAX_BYTES: u64 = 256 * 1024;

/// A version that ran here.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub version: String,
    /// When it ran for the first time (unix seconds).
    pub since: i64,
}

/// What the file holds.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Saved {
    pub version: u64,
    /// The version that ran last; "" = none.
    pub last: String,
    /// Every version that ran here, in the order they first ran.
    pub installed: Vec<Entry>,
}

impl Versioned for Saved {
    const CURRENT: u64 = 1;
    const WHAT: &'static str = "list of installed versions";
    fn step(_json: &mut Map<String, Value>, from: u64) {
        match from {
            // 0 → 1: the first format
            0 => {}
            _ => unreachable!("no migration from version {from}"),
        }
    }
}

impl Saved {
    /// What a file may say and the program cannot use is dropped: an entry whose version is no version, a
    /// version twice, more entries than [`MAX_ENTRIES`]; a `last` that is no version is no last.
    fn tidy(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.installed.retain(|e| Version::parse(&e.version).is_some() && seen.insert(e.version.clone()));
        let extra = self.installed.len().saturating_sub(MAX_ENTRIES);
        self.installed.drain(..extra);
        if Version::parse(&self.last).is_none() {
            self.last.clear();
        }
    }

    /// The version that ran last, if the file says one.
    pub fn last_version(&self) -> Option<Version> {
        Version::parse(&self.last)
    }

    /// `version` runs now: it is in the list (with `now` as its first day when it was not) and is the last one.
    pub fn ran(&mut self, version: &str, now: i64) {
        if !self.installed.iter().any(|e| e.version == version) {
            self.installed.push(Entry { version: version.to_string(), since: now });
        }
        self.last = version.to_string();
        self.tidy();
    }
}

/// The file of this computer; none where there is no data folder.
pub fn path() -> Option<PathBuf> {
    crate::userdirs::data_dir().map(|d| d.join("shale").join("installed-versions.json"))
}

/// The list as the file has it (never fails: a problem comes back with it, the file is left alone or set aside).
pub fn load(path: &Path) -> Loaded<Saved> {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let kept = crate::vault_state::broken_name(path);
        return match crate::fsutil::rename_noreplace(path, &kept) {
            Ok(()) => Loaded { value: Saved::default(), writable: true, existed: false, problem: Some(format!("The {} is too big and was kept as {}; a new one is started.", Saved::WHAT, kept.display())), bytes: None },
            Err(e) => Loaded { value: Saved::default(), writable: false, existed: true, problem: Some(format!("The {} is too big and could not be set aside ({e}); it is left alone.", Saved::WHAT)), bytes: None },
        };
    }
    let mut loaded = crate::vault_state::load::<Saved>(path);
    loaded.value.tidy();
    loaded
}

/// Write the list atomically, when it may be written and is not what the file has.
pub fn save(path: &Path, saved: &Saved, writable: bool) -> std::io::Result<bool> {
    let mut saved = saved.clone();
    saved.version = Saved::CURRENT;
    crate::vault_state::save(path, &saved, writable)
}
