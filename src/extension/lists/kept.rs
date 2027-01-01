//! The last state read of an account, kept on this computer (EXT-567, DATA-004): one file for each account in the core's place for the
//! add-on (EXT-480), never in a vault. A file that is damaged, too big or of a newer version is not read; it is replaced only when a good
//! answer brought something to keep. It is never the base of a write to a server.

use crate::extension::launch::host_dir;
use serde::{Deserialize, Serialize};
use shale_source_protocol::ListContent;
use std::path::{Path, PathBuf};

const VERSION: u32 = 1;
/// The most bytes of a kept file.
pub const MAX_BYTES: u64 = 16 << 20;
/// The folder of the kept files, in the core's folder of an add-on.
const FOLDER: &str = "shared-lists";
/// The most bytes of an account id that gets a file (the name is twice as long).
const MAX_ACCOUNT: usize = 100;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stored {
    pub version: u32,
    /// The address of the account the lists were read from; another one reads nothing of this.
    pub url: String,
    #[serde(default)]
    pub read_at: Option<i64>,
    #[serde(default)]
    pub groups: Vec<StoredGroup>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredGroup {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub lists: Vec<StoredList>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredList {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub url: Option<String>,
    /// None: never read.
    #[serde(default)]
    pub content: Option<ListContent>,
    #[serde(default)]
    pub read_at: Option<i64>,
}

impl Stored {
    pub fn empty(url: &str) -> Stored {
        Stored { version: VERSION, url: url.to_string(), ..Stored::default() }
    }

    /// Without the times: what decides whether the file is written again.
    pub fn timeless(&self) -> Stored {
        let mut copy = self.clone();
        copy.read_at = None;
        copy.groups.iter_mut().flat_map(|g| g.lists.iter_mut()).for_each(|l| l.read_at = None);
        copy
    }

    pub fn list_mut(&mut self, id: &str) -> Option<&mut StoredList> {
        self.groups.iter_mut().flat_map(|g| g.lists.iter_mut()).find(|l| l.id == id)
    }

    pub fn has_list(&self, id: &str) -> bool {
        self.groups.iter().any(|g| g.lists.iter().any(|l| l.id == id))
    }
}

fn file(data_root: &Path, addon: &str, account: &str) -> Option<PathBuf> {
    if account.is_empty() || account.len() > MAX_ACCOUNT {
        return None;
    }
    let name: String = account.bytes().map(|b| format!("{b:02x}")).collect();
    Some(host_dir(data_root, addon).join(FOLDER).join(format!("{name}.json")))
}

/// What is kept for the account at `url`; nothing read when there is no file or it cannot be used.
pub fn load(data_root: &Path, addon: &str, account: &str, url: &str) -> Stored {
    let Some(path) = file(data_root, addon, account) else { return Stored::empty(url) };
    let bytes = match crate::kept_file::read_bounded(&path, MAX_BYTES) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Stored::empty(url),
        Err(e) => {
            tracing::warn!(extension = %addon, "the kept lists are not read: {e}");
            return Stored::empty(url);
        }
    };
    match serde_json::from_slice::<Stored>(&bytes) {
        Ok(stored) if stored.version == VERSION && stored.url == url => stored,
        Ok(stored) if stored.version == VERSION => Stored::empty(url),
        _ => {
            tracing::warn!(extension = %addon, "the kept lists are damaged or of another version and are not read");
            Stored::empty(url)
        }
    }
}

/// Writes the file whole and atomically; one over the limit is not written.
pub fn save(data_root: &Path, addon: &str, account: &str, stored: &Stored) -> Result<(), String> {
    let path = file(data_root, addon, account).ok_or("the account id is too long to keep lists for")?;
    let bytes = serde_json::to_vec(stored).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!("the lists are over {MAX_BYTES} bytes and are not kept"));
    }
    crate::kept_file::write_private(&path, &bytes)
}

/// Removes what is kept for the account (it was removed).
pub fn forget(data_root: &Path, addon: &str, account: &str) -> Result<(), String> {
    match file(data_root, addon, account) {
        Some(path) => crate::kept_file::remove_file(&path),
        None => Ok(()),
    }
}

/// The folders with kept lists below the core's add-on folder, with the add-on of each, for Data usage.
pub fn folders(addon_host: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(addon_host) else { return Vec::new() };
    let mut found: Vec<(String, PathBuf)> = entries.flatten().filter_map(|e| Some((e.file_name().into_string().ok()?, e.path().join(FOLDER)))).filter(|(_, folder)| folder.is_dir()).collect();
    found.sort();
    found
}

#[cfg(test)]
#[path = "kept_tests.rs"]
mod tests;
