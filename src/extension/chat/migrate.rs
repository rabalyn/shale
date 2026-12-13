//! The move of an existing Matrix install to the add-on (EXT-174, ADR-0072 fixed part 4; like EXT-108 and EXT-196): **automatic, once, by rename, safe to repeat**.
//!
//! * the store of each account, `<data>/shale/matrix/<id>/`, **moves by rename** (never a copy: a store holds the device's keys, and a copy of a store that is
//!   open would fork them) to `<data>/shale/addons/matrix/<id>/`, and only for an account no client of which is open (`is_open`); the account's id stays, so
//!   the keyring names and the folder name stay what they were;
//! * the list of accounts, `accounts.json`, is carried over **into the add-on's own `accounts.json`** (the helper opens only accounts that are in its list,
//!   EXT-179), record by record, for the accounts whose move worked; `clients.json` (the OAuth client ids, no secret) moves with it when the add-on has none;
//! * the keyring entries move to the add-on layer, `shale-addon/matrix/<id>/{tokens,store-key}` (EXT-049, EXT-171): read from the names of the first built-in
//!   client (`shale-addon/shale`, account `matrix:<id>`, then `shale-matrix`), written under the new name, read back, and only then cleared.
//!
//! A step that fails leaves what it was working on where it was: an account whose store cannot be renamed stays in the old list with its old folder and its old
//! secrets, and the next run tries again. The device keys, and so the verification, survive because the store is the same files.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The id of the add-on whose folder and keyring layer the accounts move to.
pub const ADDON: &str = "matrix";
/// The keyring fields of an account.
const FIELDS: [&str; 2] = [super::session::TOKENS, super::session::STORE_KEY];

/// What a run did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The accounts whose store (and record) moved.
    pub moved: Vec<String>,
    /// The accounts left where they were, with why (a client of the account is open, the new folder has one already, a rename or the keyring failed).
    pub left: Vec<(String, String)>,
}

fn old_root(data: &Path) -> PathBuf {
    data.join("shale").join("matrix")
}

fn new_root(data: &Path) -> PathBuf {
    data.join("shale").join("addons").join(ADDON)
}

fn plain(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn read_list(path: &Path) -> Result<Vec<Value>, String> {
    match crate::fsutil::read_to_string(path) {
        Ok(text) => Ok(serde_json::from_str::<Value>(&text).map_err(|e| format!("{} is damaged: {e}", path.display()))?["accounts"].as_array().cloned().unwrap_or_default()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("{} cannot be read: {e}", path.display())),
    }
}

fn write_list(path: &Path, records: &[Value]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&json!({"accounts": records})).map_err(|e| e.to_string())?;
    crate::fsutil::write_atomic_private(path, text.as_bytes()).map_err(|e| format!("{} cannot be written: {e}", path.display()))
}

/// Moves the secrets of account `id` to the add-on layer; `Err` says which one the keyring refused.
fn move_secrets(id: &str) -> Result<(), String> {
    for field in FIELDS {
        // the name of the first built-in client's keyring layer first, then the one before it (`shale-matrix`)
        crate::secrets::move_legacy_addon_secret(ADDON, id, field, "shale-addon/shale", &format!("matrix:{id}"), field, "")?;
        crate::secrets::move_legacy_addon_secret(ADDON, id, field, "shale-matrix", id, field, "")?;
    }
    Ok(())
}

/// Runs the move under `data` (`userdirs::data_dir()`); `is_open(id)` says whether a client of the account is open now.
pub fn run(data: &Path, is_open: &dyn Fn(&str) -> bool) -> Result<Report, String> {
    let (old, new) = (old_root(data), new_root(data));
    let old_records = read_list(&old.join("accounts.json"))?;
    let mut report = Report::default();
    if old_records.is_empty() {
        return Ok(report);
    }
    crate::fsutil::ensure_private_dir(&new).map_err(|e| format!("the folder of the add-on cannot be made: {e}"))?;
    let mut new_records = read_list(&new.join("accounts.json"))?;
    let mut remaining = Vec::new();
    for record in old_records {
        let Some(id) = record["id"].as_str().filter(|i| plain(i)).map(str::to_string) else {
            remaining.push(record);
            continue;
        };
        match move_account(&old, &new, &id, is_open) {
            Ok(()) => {
                if !new_records.iter().any(|r| r["id"] == record["id"]) {
                    new_records.push(record);
                }
                report.moved.push(id);
            }
            Err(why) => {
                report.left.push((id, why));
                remaining.push(record);
            }
        }
    }
    if !report.moved.is_empty() {
        // the add-on's list first: only when it is written do the old records go
        write_list(&new.join("accounts.json"), &new_records)?;
        if remaining.is_empty() {
            let _ = std::fs::remove_file(old.join("accounts.json"));
        } else {
            write_list(&old.join("accounts.json"), &remaining)?;
        }
        // the OAuth client ids are public and belong to no account: they follow when the add-on has none
        let (from, to) = (old.join("clients.json"), new.join("clients.json"));
        if from.is_file() && !to.exists() {
            std::fs::rename(&from, &to).map_err(|e| format!("clients.json cannot be moved: {e}"))?;
        }
    }
    Ok(report)
}

/// One account: its store by rename and its secrets. Nothing is changed when it says `Err`, except secrets that moved (a second run moves the rest).
fn move_account(old: &Path, new: &Path, id: &str, is_open: &dyn Fn(&str) -> bool) -> Result<(), String> {
    if is_open(id) {
        return Err("a client of this account is open".to_string());
    }
    let (from, to) = (old.join(id), new.join(id));
    if from.exists() {
        if to.exists() {
            return Err("the add-on has a folder for this account already".to_string());
        }
        std::fs::rename(&from, &to).map_err(|e| format!("the store cannot be renamed: {e}"))?;
    }
    // (when the keyring refuses, the store is where the add-on looks for it already and the secrets move at the next run)
    move_secrets(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use test_dir::TestDir;

    fn record(id: &str) -> Value {
        json!({"id": id, "user_id": format!("@{id}:example.org"), "device_id": "DEV", "homeserver": "https://example.org", "method": "oauth"})
    }

    fn old_install(data: &Path, ids: &[&str]) {
        let old = old_root(data);
        std::fs::create_dir_all(&old).unwrap();
        write_list(&old.join("accounts.json"), &ids.iter().map(|i| record(i)).collect::<Vec<_>>()).unwrap();
        std::fs::write(old.join("clients.json"), b"{\"clients\":{\"https://auth.example.org\":\"CLIENT\"}}").unwrap();
        for id in ids {
            std::fs::create_dir_all(old.join(id)).unwrap();
            std::fs::write(old.join(id).join("matrix-sdk-crypto.sqlite3"), format!("keys of {id}")).unwrap();
        }
    }

    // spec: EXT-174
    #[test]
    fn ext_174_the_stores_the_list_the_client_ids_and_the_secrets_move_once_and_a_second_run_changes_nothing() {
        let data = TestDir::new("migrate-matrix");
        old_install(&data, &["mig1", "mig2"]);
        // the secrets as the first built-in client kept them, and as the one before it did
        assert!(crate::secrets::raw_store_for_test("shale-addon/shale", "matrix:mig1", "tokens", "{\"access_token\":\"A1\"}"));
        assert!(crate::secrets::raw_store_for_test("shale-addon/shale", "matrix:mig1", "store-key", "K1"));
        assert!(crate::secrets::raw_store_for_test("shale-matrix", "mig2", "tokens", "{\"access_token\":\"A2\"}"));
        assert!(crate::secrets::raw_store_for_test("shale-matrix", "mig2", "store-key", "K2"));
        let report = run(&data, &|_| false).unwrap();
        assert_eq!(report, Report { moved: vec!["mig1".into(), "mig2".into()], left: vec![] });
        let new = new_root(&data);
        assert_eq!(std::fs::read_to_string(new.join("mig1").join("matrix-sdk-crypto.sqlite3")).unwrap(), "keys of mig1", "the very files of the store");
        assert!(!old_root(&data).join("mig1").exists() && !old_root(&data).join("accounts.json").exists(), "nothing is left of the old list when all moved");
        let ids: Vec<String> = read_list(&new.join("accounts.json")).unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect();
        assert_eq!(ids, ["mig1", "mig2"], "the helper opens the accounts of its own list");
        assert!(new.join("clients.json").is_file() && !old_root(&data).join("clients.json").exists());
        for (id, access, key) in [("mig1", "A1", "K1"), ("mig2", "A2", "K2")] {
            let s = super::super::session::read(ADDON, id).unwrap().unwrap_or_else(|| panic!("the session of {id} is in the add-on layer"));
            assert_eq!((s.access_token.expose(), s.store_key.expose()), (access, key));
        }
        assert!(
            crate::secrets::raw_lookup_for_test("shale-addon/shale", "matrix:mig1", "tokens").is_none() && crate::secrets::raw_lookup_for_test("shale-matrix", "mig2", "tokens").is_none(),
            "the old names are cleared once the new ones are there"
        );
        // safe to repeat
        assert_eq!(run(&data, &|_| false).unwrap(), Report::default());
        assert_eq!(read_list(&new.join("accounts.json")).unwrap().len(), 2);
        for id in ["mig1", "mig2"] {
            super::super::session::clear(ADDON, id);
        }
    }

    // spec: EXT-174
    #[test]
    fn ext_174_an_account_whose_client_is_open_or_whose_new_folder_exists_is_left_untouched_and_the_others_move() {
        let data = TestDir::new("migrate-matrix-left");
        old_install(&data, &["lef1", "lef2", "lef3"]);
        std::fs::create_dir_all(new_root(&data).join("lef3")).unwrap();
        let report = run(&data, &|id| id == "lef1").unwrap();
        assert_eq!(report.moved, ["lef2"]);
        assert_eq!(report.left.iter().map(|(i, _)| i.as_str()).collect::<Vec<_>>(), ["lef1", "lef3"]);
        assert!(report.left[0].1.contains("open") && report.left[1].1.contains("already"));
        let old = old_root(&data);
        assert!(old.join("lef1").join("matrix-sdk-crypto.sqlite3").is_file() && old.join("lef3").join("matrix-sdk-crypto.sqlite3").is_file(), "the old folders are untouched");
        let left: Vec<String> = read_list(&old.join("accounts.json")).unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect();
        assert_eq!(left, ["lef1", "lef3"], "they stay in the old list");
        // the client is closed: the next run moves the account that was open
        let report = run(&data, &|_| false).unwrap();
        assert_eq!(report.moved, ["lef1"]);
    }

    // spec: EXT-174
    #[test]
    fn ext_174_nothing_to_move_makes_no_folder_and_a_damaged_list_is_an_error_that_changes_nothing() {
        let data = TestDir::new("migrate-matrix-none");
        assert_eq!(run(&data, &|_| false).unwrap(), Report::default());
        assert!(!new_root(&data).exists(), "no add-on folder is made for nothing");
        std::fs::create_dir_all(old_root(&data)).unwrap();
        std::fs::write(old_root(&data).join("accounts.json"), b"not json").unwrap();
        assert!(run(&data, &|_| false).unwrap_err().contains("damaged"));
        assert!(old_root(&data).join("accounts.json").is_file());
    }
}
