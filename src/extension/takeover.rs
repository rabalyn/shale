//! Before an add-on starts: the files an older version of it wrote itself are taken over into the core's store (EXT-489, ADR-0087). An
//! error means the add-on is not started; the old files are then as they were, or their content is in the store already.

use crate::extension::launch::work_dir;
use crate::extension::services::device_state::{DeviceStore, TakeOver};
use crate::extension::takeover_zammad::ZammadFiles;
use serde_json::{json, Map, Value};
use shale_source_protocol::Manifest;
use std::path::{Path, PathBuf};
use std::sync::Arc;

type Entries = Map<String, Value>;

const ZAMMAD: &str = "zammad";

/// Refuses a package that does not declare `documents` (it would still write its own files), before anything is moved.
fn declares(manifest: Option<&Manifest>, documents: &[&str]) -> Result<(), String> {
    let all = manifest.is_some_and(|m| documents.iter().all(|d| m.state.iter().any(|s| s.id == *d)));
    if all {
        Ok(())
    } else {
        Err("the installed add-on is older than this Shale: update it in Settings → Add-ons. Nothing was moved".to_string())
    }
}

fn parse(path: &Path, bytes: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(bytes).map_err(|e| format!("{} is damaged and stays: {e}", path.display()))
}

fn damaged(path: &Path) -> String {
    format!("{} is damaged and stays", path.display())
}

/// Matrix: `accounts.json` and the notes `<id>.remove` become the document `accounts`, one entry per account.
fn matrix_accounts(found: &[(&Path, Vec<u8>)]) -> Result<Entries, String> {
    let mut out = Entries::new();
    let mut notes = Vec::new();
    for (path, bytes) in found {
        if path.extension().is_some_and(|e| e == "remove") {
            notes.push(path.file_stem().and_then(|s| s.to_str()).ok_or_else(|| damaged(path))?);
            continue;
        }
        let file = parse(path, bytes)?;
        let list = file.get("accounts").and_then(Value::as_array).ok_or_else(|| damaged(path))?;
        for (since, record) in list.iter().enumerate() {
            let id = record["id"].as_str().filter(|i| !i.is_empty()).ok_or_else(|| damaged(path))?;
            let mut record = record.as_object().cloned().ok_or_else(|| damaged(path))?;
            record.insert("since".to_string(), json!(since));
            if out.insert(id.to_string(), Value::Object(record)).is_some() {
                return Err(damaged(path));
            }
        }
    }
    for id in notes {
        let entry = out.entry(id).or_insert_with(|| json!({"id": id}));
        entry["remove"] = Value::Bool(true);
    }
    Ok(out)
}

/// Matrix: `clients.json` becomes the cache `clients`, issuer to client id.
fn matrix_clients(found: &[(&Path, Vec<u8>)]) -> Result<Entries, String> {
    let Some((path, bytes)) = found.first() else { return Ok(Entries::new()) };
    parse(path, bytes)?.get("clients").and_then(Value::as_object).cloned().ok_or_else(|| damaged(path))
}

fn matrix(data_root: &Path, manifest: Option<&Manifest>) -> Result<(), String> {
    declares(manifest, &["accounts", "clients"])?;
    let dir = work_dir(data_root, super::chat::MATRIX);
    let store = DeviceStore::new(data_root, super::chat::MATRIX, manifest.map_or(&[], |m| &m.state));
    let mut old: Vec<PathBuf> = match std::fs::read_dir(&dir) {
        Ok(rd) => {
            let mut notes = Vec::new();
            for entry in rd {
                let path = entry.map_err(|e| format!("{} cannot be listed: {e}", dir.display()))?.path();
                if path.extension().is_some_and(|e| e == "remove") {
                    notes.push(path);
                }
            }
            notes
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("{} cannot be listed: {e}", dir.display())),
    };
    old.sort();
    old.push(dir.join("accounts.json"));
    store.take_over(&TakeOver { account: None, vault: None, document: "accounts", old: &old }, matrix_accounts)?;
    // the client ids are registered again when they are lost, so they hold nothing up
    if let Err(e) = store.take_over(&TakeOver { account: None, vault: None, document: "clients", old: &[dir.join("clients.json")] }, matrix_clients) {
        tracing::warn!("{e}");
    }
    Ok(())
}

/// The store of add-on `id`, told where the files are that are taken over only when their document is first used.
pub fn with_old_files(data_root: &Path, id: &str, store: DeviceStore) -> DeviceStore {
    match id {
        ZAMMAD => store.with_old_files(Arc::new(ZammadFiles(work_dir(data_root, ZAMMAD)))),
        _ => store,
    }
}

/// Whether add-on `id` may have something that an older version left, or an account that waits to be forgotten. In doubt it has.
pub fn something_old(data_root: &Path, id: &str) -> bool {
    if DeviceStore::new(data_root, id, &[]).has_notes() {
        return true;
    }
    let dir = work_dir(data_root, id);
    let linked = |p: &&Path| std::fs::symlink_metadata(p).is_ok_and(|m| crate::fsutil::is_link(&m) || !m.is_dir());
    if dir.ancestors().take(3).any(|p| linked(&p)) {
        return true;
    }
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) => return e.kind() != std::io::ErrorKind::NotFound,
    };
    // the Zammad add-on writes nothing of its own any more; Matrix keeps its stores here
    let old = |name: &str| id == ZAMMAD || ["accounts.json", "clients.json"].contains(&name) || name.ends_with(".remove");
    entries.into_iter().any(|e| e.map_or(true, |e| e.file_name().to_str().is_none_or(old)))
}

/// Refuses an installed package that is older than this Shale, without touching a file.
pub fn refusal(data_root: &Path, id: &str, manifest: Option<&Manifest>) -> Result<(), String> {
    match id {
        super::chat::MATRIX => declares(manifest, &["accounts", "clients"]),
        ZAMMAD if work_dir(data_root, ZAMMAD).is_dir() => declares(manifest, &["cursors", "people", "retired"]),
        _ => Ok(()),
    }
}

/// Takes over what add-on `id` wrote itself. Add-ons that never wrote files have nothing to take over.
pub fn before_start(data_root: &Path, id: &str, manifest: Option<&Manifest>) -> Result<(), String> {
    let store = with_old_files(data_root, id, DeviceStore::new(data_root, id, manifest.map_or(&[], |m| &m.state)));
    // removed accounts are forgotten before the takeover, and again after it, whatever it did
    store.retry_forgotten();
    let taken = match id {
        super::chat::MATRIX => matrix(data_root, manifest),
        // Zammad's files are taken over at the first use of each document: only an older package is turned away here
        _ => refusal(data_root, id, manifest),
    };
    store.retry_forgotten();
    taken
}

#[cfg(test)]
#[path = "takeover_tests.rs"]
mod tests;
