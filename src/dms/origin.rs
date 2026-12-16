//! Where a downloaded copy came from (DMS-042, DMS-044): `.shale/paperless.json` lists the files of the vault that are copies of a
//! Paperless document: the file's path, the document's id, the server's address, when it was downloaded and the checksum of the
//! file. It is a plain record: it holds no secret, but it says which documents the vault holds, so it is on the git sync's ignore
//! list and in its personal-data check (DMS-063). A file that is missing or does not read is an empty record.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The most entries one record keeps: a bigger file is not read (a hostile or damaged one).
const MAX_ENTRIES: usize = 50_000;
/// The biggest record that is read.
const MAX_BYTES: u64 = 16 << 20;

/// One downloaded file.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    /// the file in the vault, relative, with `/`
    pub file: String,
    pub id: u64,
    /// the address of the server it came from
    pub base: String,
    /// seconds since 1970
    pub downloaded: i64,
    /// the SHA-256 of the file, lower-case hex
    pub sha256: String,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Store {
    version: u32,
    files: Vec<Origin>,
}

fn path(root: &Path) -> PathBuf {
    root.join(".shale").join("paperless.json")
}

/// The record of the vault.
pub fn load(root: &Path) -> Vec<Origin> {
    let Ok(bytes) = crate::limits::read_capped(&path(root), MAX_BYTES) else { return Vec::new() };
    let mut files = serde_json::from_slice::<Store>(&bytes).map(|s| s.files).unwrap_or_default();
    files.truncate(MAX_ENTRIES);
    files
}

/// The record as it is on disk, with the bytes it was read from (`None`: there is no record). A record that is there and does not parse, or is over its limits, is
/// **not replaced**: it is kept beside as `paperless.json.broken-…` and a new record is started, and a warning says so (#1433).
fn read_record(p: &Path) -> std::io::Result<(Option<Vec<u8>>, Vec<Origin>)> {
    let bytes = match crate::limits::read_capped(p, MAX_BYTES) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((None, Vec::new())),
        // over the limit (the only `InvalidData` of the read)
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => return keep_beside(p).map(|()| (None, Vec::new())),
        Err(e) => return Err(e),
    };
    match serde_json::from_slice::<Store>(&bytes) {
        Ok(store) if store.files.len() <= MAX_ENTRIES => Ok((Some(bytes), store.files)),
        _ => keep_beside(p).map(|()| (None, Vec::new())),
    }
}

/// Move the record that cannot be used to a name of its own next to it (never over a file), so the next record starts from nothing and nothing is lost.
fn keep_beside(p: &Path) -> std::io::Result<()> {
    let kept = crate::fsutil::broken_name(p);
    match crate::fsutil::rename_noreplace(p, &kept) {
        Ok(()) => {
            tracing::warn!("the record of downloaded files could not be used; it is kept as {}", kept.display());
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Add a file to the record (written whole and atomically); an entry for the same file is replaced. The record is read once and replaced only if it still holds
/// the bytes that were read (`vault::write_file_bytes`, #1433): another download that saved it meanwhile keeps its entry, the record is read again and this
/// entry is added to it, at most `NOTE_TRIES` times in all; then the answer is an error and nothing was written. A record that was deleted meanwhile is not made again.
pub fn record(root: &Path, origin: Origin) -> std::io::Result<()> {
    let p = path(root);
    let rel = Path::new(".shale").join("paperless.json");
    for _ in 0..crate::vault::NOTE_TRIES {
        let (read, mut files) = read_record(&p)?;
        files.retain(|o| o.file != origin.file);
        files.push(origin.clone());
        let bytes = serde_json::to_vec_pretty(&Store { version: 1, files }).map_err(std::io::Error::other)?;
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        match crate::vault::write_file_bytes(root, &rel, read.as_deref(), &bytes)? {
            crate::vault::BytesWrite::Written => return Ok(()),
            crate::vault::BytesWrite::Changed { .. } => {}
        }
    }
    Err(std::io::Error::other("the record of downloaded files was changed by another program again and again; nothing was written"))
}

/// A copy of this document with this checksum that is still in the vault (DMS-044).
pub fn existing(root: &Path, id: u64, base: &str, sha256: &str) -> Option<Origin> {
    load(root).into_iter().find(|o| o.id == id && o.base == base && o.sha256 == sha256 && plain_relative(&o.file) && std::fs::symlink_metadata(root.join(&o.file)).is_ok_and(|m| m.is_file()))
}

/// A path of the record that stays below the vault: no `..`, no root, no drive (the record may come from anywhere).
fn plain_relative(p: &str) -> bool {
    !p.is_empty() && Path::new(p).components().all(|c| matches!(c, std::path::Component::Normal(_)))
}

#[cfg(test)]
#[path = "origin_tests.rs"]
mod tests;
