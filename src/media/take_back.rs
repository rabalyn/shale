//! Taking back what an import put into the vault, when a later step of it fails (EXT-147, IMP-035, DATA-003).
//!
//! Between the moment a file is in place and the moment the import fails, another program (a sync client, an editor) or the person
//! can save it, or put a file of their own beside it. So the undo never removes a folder with what is in it: it removes **only the
//! files the import wrote, each only while it still holds what the import wrote** ([`crate::fsutil::remove_if_in`]), and then only
//! the folders the import made that are empty. What stays is named, so that the message can say it.
//!
//! It knows no importer and no format: an import says which files and folders it made ([`Put`]).

use std::io;
use std::path::{Path, PathBuf};

/// How many names a message lists before it only counts.
const NAMED: usize = 5;

/// A file that an import put into the vault, and what it wrote into it.
#[derive(Clone, Debug)]
pub struct Put {
    /// the absolute path, below the vault
    pub path: PathBuf,
    pub size: u64,
    /// lower case hex
    pub sha256: String,
}

impl Put {
    /// The file at `path`, written with `bytes`.
    pub fn of_bytes(path: PathBuf, bytes: &[u8]) -> Put {
        Put { path, size: bytes.len() as u64, sha256: crate::digest::sha256_hex(bytes) }
    }

    fn is_in(&self, file: &Path) -> io::Result<bool> {
        let (sha256, size) = super::dedup::hash_file(file)?;
        Ok(size == self.size && sha256 == self.sha256)
    }
}

/// Remove the `files` from the vault at `root` that nobody changed since, and then those of the `folders` (absolute, all of them made
/// by the import) that are empty. Returns what stays, as paths in the vault. The caller holds the lock on the vault's files.
pub fn take_back(root: &Path, files: &[Put], folders: &[PathBuf]) -> Vec<String> {
    let rel = |p: &Path| crate::vault::rel_to_string(p.strip_prefix(root).unwrap_or(p));
    let mut left = Vec::new();
    for f in files {
        // nothing is removed below a drive that is away (DATA-064)
        if let Err(e) = crate::git::drives::refuse_write(root, &f.path) {
            left.push(format!("{} ({e})", rel(&f.path)));
            continue;
        }
        match crate::fsutil::remove_if_in(root, &f.path, |now| f.is_in(now)) {
            Ok(true) => {}
            Ok(false) if std::fs::symlink_metadata(&f.path).is_err() => {} // gone already: moved or deleted by somebody
            Ok(false) => left.push(rel(&f.path)),
            Err(e) => left.push(format!("{} ({e})", rel(&f.path))),
        }
    }
    let mut folders: Vec<&PathBuf> = folders.iter().collect();
    folders.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    for dir in &folders {
        // (a link that took the place of a folder is not looked into)
        let removed = crate::vault::write_path(root, dir).and_then(|_| std::fs::remove_dir(dir));
        let Err(e) = removed else { continue };
        if std::fs::symlink_metadata(dir).is_err() {
            continue;
        }
        let known = |p: &Path| files.iter().any(|f| f.path == p) || folders.iter().any(|d| *d == p);
        match std::fs::symlink_metadata(dir).and_then(|m| if m.is_dir() { std::fs::read_dir(dir) } else { Err(io::Error::other("no folder any more")) }) {
            Ok(entries) => {
                let inside: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
                if inside.is_empty() {
                    left.push(format!("{} ({e})", rel(dir)));
                }
                // the files of the import are named above, its folders on their own turn: the rest is somebody else's
                left.extend(inside.iter().filter(|p| !known(p)).map(|p| rel(p)));
            }
            Err(_) => left.push(rel(dir)),
        }
    }
    left
}

/// What a message says about `left` ([`take_back`]): `nothing` when nothing stays.
pub fn words(left: &[String], nothing: &str) -> String {
    if left.is_empty() {
        return nothing.to_string();
    }
    let more = left.len().saturating_sub(NAMED);
    let names = left.iter().take(NAMED).cloned().collect::<Vec<_>>().join(", ");
    let more = if more > 0 { format!(" and {more} more") } else { String::new() };
    format!("the import was taken back, but this stays in the vault, because it was changed or added meanwhile or could not be removed: {names}{more}")
}

#[cfg(test)]
#[path = "take_back_tests.rs"]
mod tests;
