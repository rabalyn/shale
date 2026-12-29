//! Taking over the files an add-on wrote itself (EXT-489, ADR-0087). Under the lock of the document's folder: read the old
//! files without following a link, parse them, write the document, read it back, compare, and only then remove the old
//! files. A stop anywhere leaves either the old files or a whole document that holds all of them, so the next start goes on.

use super::{file_of, folder_name, load, set_aside, store, DeviceStore, Entries};
use crate::fsutil;
use serde_json::Value;
use shale_source_protocol::StateKind;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

#[cfg(not(test))]
fn checkpoint() -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
thread_local!(static LEFT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) });

/// A test's stop of the program after `n` points of a takeover.
#[cfg(test)]
pub fn stop_after(n: Option<usize>) {
    LEFT.set(n);
}

#[cfg(test)]
fn checkpoint() -> Result<(), String> {
    match LEFT.get() {
        Some(0) => Err("stopped".to_string()),
        left => {
            LEFT.set(left.map(|n| n - 1));
            Ok(())
        }
    }
}

/// How much larger than its document an old file may be: the older add-ons wrote them indented.
const OLD_ROOM: u64 = 2;

/// One document and the old files it replaces.
pub struct TakeOver<'a> {
    pub account: Option<&'a str>,
    pub vault: Option<&'a str>,
    pub document: &'a str,
    /// The old files that may be there; one that is not is left out.
    pub old: &'a [PathBuf],
}

/// Whether `new` holds everything of `old`: every key, and of an object every field.
fn holds(new: &Entries, old: &Entries) -> bool {
    old.iter().all(|(key, was)| match (was, new.get(key)) {
        (Value::Object(was), Some(Value::Object(now))) => was.iter().all(|(f, v)| now.get(f) == Some(v)),
        (was, now) => now == Some(was),
    })
}

/// The bytes of an old file, `None` when there is none. A link or anything but a plain file is an error and stays.
fn read_old(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, String> {
    let failed = |e: &dyn std::fmt::Display| format!("{} cannot be taken over and stays: {e}", path.display());
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(failed(&e)),
        Ok(m) if !m.is_file() || fsutil::is_link(&m) => return Err(failed(&"it is not a plain file")),
        Ok(_) => {}
    }
    let mut bytes = Vec::new();
    crate::fsutil::open_plain_file(path).and_then(|f| f.take(limit + 1).read_to_end(&mut bytes)).map_err(|e| failed(&e))?;
    if bytes.len() as u64 > limit {
        return Err(failed(&format!("it is larger than the {limit} bytes that are taken over")));
    }
    Ok(Some(bytes))
}

impl DeviceStore {
    /// Sets the old file of a `cache` document aside, as `<name>.broken-<seconds>`, when it cannot become that document: it is
    /// damaged or too large. A cache is made again, so nothing waits for it; a file that cannot be read is left where it is.
    pub fn set_aside_old_cache(&self, document: &str, path: &Path, parse: impl Fn(&[u8]) -> Result<Entries, String>) -> Result<(), String> {
        let decl = self.decl(document).map_err(|e| e.message)?;
        let limit = decl.max_size.saturating_mul(OLD_ROOM);
        let meta = match std::fs::symlink_metadata(path) {
            Ok(m) if m.is_file() && !fsutil::is_link(&m) => m,
            _ => return Ok(()),
        };
        let why = if meta.len() > limit {
            "is too large".to_string()
        } else {
            match read_old(path, limit)?.map(|bytes| parse(&bytes)) {
                Some(Err(why)) => why,
                Some(Ok(entries)) if serde_json::to_vec(&entries).map_or(0, |b| b.len() as u64) >= decl.max_size => "is too large".to_string(),
                _ => return Ok(()),
            }
        };
        let kept = set_aside(path, &why).map_err(|e| e.message)?;
        tracing::warn!("{} of an older add-on cannot be used ({why}): it is kept as {} and the cache is made again", path.display(), kept.display());
        Ok(())
    }

    /// Moves the old files into the document. `parse` gets the files that are there, with their bytes; its error says why
    /// one is damaged. An error means: the old files are as they were or their content is in the document; do not go on.
    pub fn take_over(&self, what: &TakeOver, parse: impl FnOnce(&[(&Path, Vec<u8>)]) -> Result<Entries, String>) -> Result<(), String> {
        if what.old.iter().all(|p| matches!(std::fs::symlink_metadata(p), Err(e) if e.kind() == ErrorKind::NotFound)) {
            return Ok(());
        }
        let decl = self.decl(what.document).map_err(|e| e.message)?;
        let (dir, _lock) = self.lock(&folder_name(what.account, what.vault)).map_err(|e| e.message)?;
        let mut found = Vec::new();
        for path in what.old {
            checkpoint()?;
            if let Some(bytes) = read_old(path, decl.max_size.saturating_mul(OLD_ROOM))? {
                found.push((path.as_path(), bytes));
            }
        }
        if found.is_empty() {
            return Ok(());
        }
        let old = parse(&found)?;
        let path = file_of(&dir, decl);
        let (new, existed) = load(&dir, decl).map_err(|e| e.message)?;
        if existed && !holds(&new, &old) {
            let both = format!("{} and {} both exist and differ: neither is changed", found[0].0.display(), path.display());
            // a cache can be made again, so the new one is used; data waits for the person
            if decl.kind == StateKind::Cache {
                tracing::warn!("{both}");
                return Ok(());
            }
            return Err(both);
        }
        if !existed {
            checkpoint()?;
            store(&path, decl, &old).map_err(|e| format!("{} cannot be taken over and stays: {}", found[0].0.display(), e.message))?;
            checkpoint()?;
            let (back, _) = load(&dir, decl).map_err(|e| e.message)?;
            if back != old {
                return Err(format!("{} does not read back as it was written: the old files stay", path.display()));
            }
        }
        for (file, _) in &found {
            checkpoint()?;
            std::fs::remove_file(file).map_err(|e| format!("{} could not be removed: {e}", file.display()))?;
            if let Some(parent) = file.parent() {
                fsutil::sync_folder(parent);
            }
        }
        Ok(())
    }
}
