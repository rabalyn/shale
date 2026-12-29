//! The files an older Zammad add-on wrote itself (EXT-489, ZAM-031, ZAM-047, ZAM-048): per account and vault the sync state,
//! the people of the tickets and the retired tickets. Each is taken over into its document at the first use of that document.

use crate::extension::services::device_state::{DeviceStore, OldFiles, TakeOver};
use crate::{digest, fsutil};
use serde_json::{Map, Value};
use shale_source_protocol::split_entry;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

type Entries = Map<String, Value>;

const RETIRED_END: &str = ".retired.json";
const PEOPLE_END: &str = ".people.json";
/// The newest format an older add-on wrote.
const OLD_VERSION: u64 = 1;

/// The folder the older add-on wrote into.
#[derive(Debug)]
pub struct ZammadFiles(pub PathBuf);

/// The part of a file name that belongs to the account, as the older add-on made it.
fn account_part(account: &str) -> String {
    format!("{}-{}", fsutil::portable_name(account, 60), &digest::sha256_hex(account.as_bytes())[..8])
}

/// Whether `file_name` is a state file of exactly this account, in any vault (ZAM-010): the state of `a-b` is never the state of `a`.
fn is_state_of(file_name: &str, account: &str) -> bool {
    let file_name = [RETIRED_END, PEOPLE_END].iter().find_map(|end| file_name.strip_suffix(end)).map_or_else(|| file_name.to_string(), |n| format!("{n}.json"));
    let hex10 = |rest: &str| rest.strip_suffix(".json").is_some_and(|h| h.len() == 10 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    [account_part(account), fsutil::portable_name(account, 60)].iter().any(|p| file_name.strip_prefix(p.as_str()).and_then(|r| r.strip_prefix('-')).is_some_and(hex10))
}

fn parsed(path: &Path, bytes: &[u8]) -> Result<Entries, String> {
    let damaged = |why: &dyn std::fmt::Display| format!("{} is damaged and stays ({why}); restore it or move it away", path.display());
    let file: Entries = serde_json::from_slice(bytes).map_err(|e| damaged(&e))?;
    if file.get("version").is_some_and(|v| v.as_u64().is_none_or(|n| n > OLD_VERSION)) {
        return Err(damaged(&"a version this Shale does not know"));
    }
    Ok(file)
}

/// The entries of one old file, `what` being the document it becomes.
fn entries_of(what: &str, path: &Path, bytes: &[u8]) -> Result<Entries, String> {
    let damaged = || format!("{} is damaged and stays; restore it or move it away", path.display());
    let mut file = parsed(path, bytes)?;
    let mut out = Entries::new();
    match what {
        "cursors" => {
            file.remove("version");
            out.extend(split_entry("state", Value::Object(file)));
        }
        "people" => match file.remove("tickets") {
            Some(Value::Object(tickets)) => tickets.into_iter().for_each(|(id, people)| out.extend(split_entry(&id, people))),
            None => {}
            Some(_) => return Err(damaged()),
        },
        _ => match file.remove("ids") {
            Some(Value::Array(ids)) => {
                for id in ids {
                    out.insert(id.as_u64().ok_or_else(damaged)?.to_string(), Value::Bool(true));
                }
            }
            None => {}
            Some(_) => return Err(damaged()),
        },
    }
    Ok(out)
}

impl ZammadFiles {
    /// The files of the folder that `of` takes. Only a folder that is not there has none.
    fn named(&self, of: impl Fn(&str) -> bool) -> Result<Vec<PathBuf>, String> {
        let fail = |e: &dyn std::fmt::Display| format!("{} cannot be listed: {e}", self.0.display());
        match std::fs::symlink_metadata(&self.0) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Err(fail(&"it is not a folder")),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(fail(&e)),
        }
        let mut out = Vec::new();
        for entry in std::fs::read_dir(&self.0).map_err(|e| fail(&e))? {
            let entry = entry.map_err(|e| fail(&e))?;
            // (what was set aside goes with the file it was)
            if entry.file_name().to_str().is_some_and(|n| of(n.find(".json.broken-").map_or(n, |at| &n[..at + ".json".len()]))) {
                out.push(entry.path());
            }
        }
        Ok(out)
    }
}

impl OldFiles for ZammadFiles {
    fn take_over(&self, store: &DeviceStore, account: &str, vault: &str, document: &str) -> Result<(), String> {
        let vault_part = fsutil::portable_name(vault, 64);
        let name = format!("{}-{vault_part}", account_part(account));
        let file = match document {
            "cursors" => {
                let new = self.0.join(format!("{name}.json"));
                // (the first format had no hash in the name: it is the state only while there is no file of the later one)
                match std::fs::symlink_metadata(&new) {
                    Err(e) if e.kind() == ErrorKind::NotFound => self.0.join(format!("{}-{vault_part}.json", fsutil::portable_name(account, 60))),
                    _ => new,
                }
            }
            "people" => self.0.join(format!("{name}{PEOPLE_END}")),
            "retired" => self.0.join(format!("{name}{RETIRED_END}")),
            _ => return Ok(()),
        };
        // the cursors are a cache: a file that cannot be used holds nothing up
        if document == "cursors" {
            store.set_aside_old_cache(document, &file, |bytes| entries_of(document, &file, bytes))?;
        }
        store.take_over(&TakeOver { account: Some(account), vault: Some(vault), document, old: &[file] }, |found| match found.first() {
            Some((path, bytes)) => entries_of(document, path, bytes),
            None => Ok(Entries::new()),
        })
    }

    fn of_account(&self, account: &str) -> Result<Vec<PathBuf>, String> {
        self.named(|n| is_state_of(n, account))
    }

    fn caches(&self) -> Result<Vec<PathBuf>, String> {
        self.named(|n| n.ends_with(".json") && !n.ends_with(RETIRED_END) && !n.ends_with(PEOPLE_END))
    }

    fn all(&self) -> Result<Vec<PathBuf>, String> {
        self.named(|n| n.ends_with(".json"))
    }
}

#[cfg(test)]
#[path = "takeover_zammad_tests.rs"]
mod tests;
