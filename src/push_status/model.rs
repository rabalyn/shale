//! The status of entries as a file (XWIKI-097, EXT-138): `{at, entries: [{entry, state, sent, text, url}]}`. A source writes it after
//! every run, the host reads it. What is read is hostile: a file over its limit is not used, a key that is no vault path (ADDON-003,
//! VAULT-026) is dropped, and at most [`MAX_ORPHANS`] orphan entries are kept (XWIKI-099).

use crate::addons::path::check_relative;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The most orphan entries that are kept; the rest are counted (XWIKI-099).
pub const MAX_ORPHANS: usize = 2000;
/// The largest status file that is read.
pub const MAX_FILE: u64 = 4 << 20;
/// The longest `text` of an entry, in characters.
pub const MAX_TEXT: usize = 80;

/// What a source says of an entry. `pushed` and `unchanged` are no states (the counts of a run keep them); not chosen is no state either,
/// the host knows it from its own rules.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// sent, and `sent` is the hash of what was sent
    InSync,
    /// not sent because it was changed at the other end by somebody else
    Refused,
    /// not sent for another reason
    Failed,
    /// at the other end, and the note is gone: the entry is a former vault path
    Orphan,
}

/// One entry.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// the vault path of the note, with `/`; for an orphan a former one
    pub entry: String,
    pub state: State,
    /// the hash of the plan entry as it was sent; none: never sent
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<String>,
    /// the source's words, at most [`MAX_TEXT`] characters; plain text
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

impl Entry {
    /// The vault path of the entry.
    pub fn path(&self) -> PathBuf {
        self.entry.split('/').collect()
    }
}

/// The status of one source for one vault.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// when the run ended, seconds since 1970 (UTC)
    #[serde(default)]
    pub at: i64,
    #[serde(default)]
    pub entries: Vec<Entry>,
}

/// What was left out of a file that was read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dropped {
    /// entries whose key is no vault path or is there twice, and `in_sync` entries with no `sent`
    pub entries: usize,
    /// orphan entries over [`MAX_ORPHANS`]
    pub orphans: usize,
}

/// Whether `key` is a vault path as text: relative, with `/`, below the vault, every part a name all systems can hold (ADDON-003).
pub fn key_ok(key: &str) -> bool {
    !key.contains('\\') && check_relative(key).is_ok_and(|p| crate::vault::rel_to_string(p.as_path()) == key)
}

fn cut(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(MAX_TEXT).collect()
}

impl Status {
    /// Read a status from the bytes of a file. Not JSON, or over [`MAX_FILE`]: an error and nothing is used. An entry whose key is no
    /// vault path is dropped, so is an `in_sync` entry with no `sent` and a second entry of one key; the orphans over [`MAX_ORPHANS`] are
    /// dropped and counted.
    pub fn parse(bytes: &[u8]) -> Result<(Status, Dropped), String> {
        if bytes.len() as u64 > MAX_FILE {
            return Err("the status file is larger than 4 MB".into());
        }
        let mut status: Status = serde_json::from_slice(bytes).map_err(|e| format!("the status file is not valid: {e}"))?;
        let mut dropped = Dropped::default();
        let mut orphans = 0;
        let mut seen = std::collections::HashSet::new();
        status.entries.retain_mut(|e| {
            let bad = !key_ok(&e.entry) || (e.state == State::InSync && e.sent.as_deref().is_none_or(str::is_empty)) || !seen.insert(e.entry.clone());
            if bad {
                dropped.entries += 1;
                return false;
            }
            e.text = cut(&e.text);
            if e.sent.as_deref() == Some("") {
                e.sent = None;
            }
            if e.state == State::Orphan {
                orphans += 1;
                if orphans > MAX_ORPHANS {
                    dropped.orphans += 1;
                    return false;
                }
            }
            true
        });
        Ok((status, dropped))
    }

    /// The bytes of the file.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text.into_bytes()
    }

    /// The entry of a note.
    #[cfg(test)]
    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.entry == key)
    }
}

/// The status file at `path`: none when it is not there; an error when it cannot be used.
pub fn read(path: &Path) -> Result<Option<(Status, Dropped)>, String> {
    match std::fs::metadata(path) {
        Ok(m) if m.len() > MAX_FILE => return Err("the status file is larger than 4 MB".into()),
        Ok(_) => {}
        Err(_) => return Ok(None),
    }
    let bytes = crate::fsutil::read(path).map_err(|e| format!("{} could not be read ({e})", path.display()))?;
    Status::parse(&bytes).map(Some)
}

/// Write the status file at `path`, replacing the one there (the tests that need a status in a state; the host writes it with `sinks::writeback`, checked, #1433).
#[cfg(test)]
pub fn write(path: &Path, status: &Status) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{} could not be made ({e})", dir.display()))?;
    }
    crate::fsutil::write_atomic(path, &status.to_bytes()).map_err(|e| format!("{} could not be written ({e})", path.display()))
}
