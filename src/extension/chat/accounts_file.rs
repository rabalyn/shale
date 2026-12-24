//! The Matrix add-on's own list of accounts, as the host reads it (EXT-179, EXT-181; the file `accounts.json` in `<data>/shale/addons/matrix/`). The add-on writes it:
//! it saves a record when a sign-in ends and takes it away on a sign-out or a forget. The host reads it for what it must know without asking the helper: the
//! accounts of Settings after a start ([`FileBook`]), the size of each account's store (`usage`), the account a redirect question names (`redirects`) and the hosts
//! each account has from the start (`hosts::accounts_hosts`). **No secret is in it.** The one thing the host writes is the new address of a homeserver after the person
//! said "This is the new address of my server" ([`set_homeserver`]); every other field of the record, and of the file, is kept as it was.

use super::backend::AccountBook;
use crate::chat::backend::AccountRow;
use crate::extension::services::device_state::DeviceStore;
use serde_json::{json, Value};
use shale_source_protocol::{StateDecl, StateKind};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The file in the add-on's folder.
pub const FILE: &str = "accounts.json";

/// The documents the add-on's manifest declares (EXT-486): the accounts and the client ids.
const DOCUMENT: &str = "accounts";
const CLIENTS: &str = "clients";
const MAX_SIZE: u64 = 1 << 20;

fn declared() -> [StateDecl; 2] {
    let decl = |id: &str, kind| StateDecl { id: id.to_string(), kind, max_size: MAX_SIZE };
    [decl(DOCUMENT, StateKind::Data), decl(CLIENTS, StateKind::Cache)]
}

/// The core's store of the add-on whose folder is `dir`; none for a folder that is not where an add-on's is.
fn store_of(dir: &Path) -> Option<DeviceStore> {
    let data_root = crate::extension::launch::data_root_of(dir, super::MATRIX)?;
    Some(DeviceStore::new(data_root, super::MATRIX, &declared()))
}

/// What a `write` of the store takes.
fn write_record(store: &DeviceStore, id: &str, record: &Value) -> Result<(), String> {
    let set = BTreeMap::from([(id.to_string(), record.clone())]);
    let params = json!({"op": "write", "document": DOCUMENT, "set": set});
    store.handle(&params).map(|_| ()).map_err(|e| e.message)
}

/// The accounts of the core's store in the order they signed in, `None` while the add-on's own file is the list still.
fn stored(store: &DeviceStore) -> Result<Option<Value>, String> {
    let Some(entries) = store.document(DOCUMENT).map_err(|e| e.message)? else { return Ok(None) };
    let mut records: Vec<Value> = entries.into_iter().map(|(_, r)| r).filter(|r| r["user_id"].is_string()).collect();
    records.sort_by_key(|r| r["since"].as_u64().unwrap_or(u64::MAX));
    Ok(Some(json!({"accounts": records})))
}

/// What the host reads of a record besides what [`AccountRow`] holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub id: String,
    pub user_id: String,
    pub homeserver: String,
}

/// The whole file as JSON; a file that is not there is an empty list, and one that cannot be read or is not JSON is told in words.
fn read_file(dir: &Path) -> Result<Value, String> {
    if let Some(store) = store_of(dir) {
        if let Some(file) = stored(&store)? {
            return Ok(file);
        }
    }
    match crate::fsutil::read_to_string(dir.join(FILE)) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| format!("The list of Matrix accounts is damaged: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({"accounts": []})),
        Err(e) => Err(format!("The list of Matrix accounts cannot be read: {e}")),
    }
}

fn text(record: &Value, field: &str) -> String {
    record[field].as_str().unwrap_or_default().to_string()
}

/// The records as they are; a list that cannot be read is none.
pub(super) fn values(dir: &Path) -> Vec<Value> {
    read_file(dir).ok().and_then(|mut file| file["accounts"].as_array_mut().map(std::mem::take)).unwrap_or_default()
}

/// The records of the folder `dir`, in the order of the file; a record without an id is left out.
pub fn records(dir: &Path) -> Result<Vec<Record>, String> {
    let file = read_file(dir)?;
    Ok(file["accounts"].as_array().into_iter().flatten().filter(|r| r["id"].as_str().is_some_and(|i| !i.is_empty())).map(|r| Record { id: text(r, "id"), user_id: text(r, "user_id"), homeserver: text(r, "homeserver") }).collect())
}

/// The accounts of the folder as Settings lists them (a list that cannot be read is no accounts: the sign-in of the person starts again).
pub fn rows(dir: &Path) -> Vec<AccountRow> {
    let Ok(file) = read_file(dir) else { return Vec::new() };
    file["accounts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["id"].as_str().is_some_and(|i| !i.is_empty()))
        .map(|r| AccountRow { id: text(r, "id"), user_id: text(r, "user_id"), device_id: text(r, "device_id"), homeserver: text(r, "homeserver"), oauth: r["method"].as_str() != Some("sso") })
        .collect()
}

/// The homeserver address of the account `id`, when the folder has it.
pub fn homeserver_of(dir: &Path, id: &str) -> Option<String> {
    records(dir).ok()?.into_iter().find(|r| r.id == id).map(|r| r.homeserver)
}

/// Makes `homeserver` the address of the account `id`; every other field and record stays. False when there is no such account.
pub fn set_homeserver(dir: &Path, id: &str, homeserver: &str) -> Result<bool, String> {
    let mut file = read_file(dir)?;
    let Some(record) = file["accounts"].as_array_mut().and_then(|list| list.iter_mut().find(|r| r["id"].as_str() == Some(id))) else { return Ok(false) };
    record["homeserver"] = Value::String(homeserver.to_string());
    if let Some(store) = store_of(dir).filter(|s| matches!(s.document(DOCUMENT), Ok(Some(_)))) {
        write_record(&store, id, record)?;
        return Ok(true);
    }
    let bytes = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    crate::fsutil::write_atomic_private(&dir.join(FILE), bytes.as_bytes()).map_err(|e| format!("The list of Matrix accounts cannot be written: {e}"))?;
    Ok(true)
}

/// The window's view of the add-on's accounts (`AccountBook`): what the helper keeps is read, never copied. The helper saves a record when a sign-in ends and
/// drops it on a sign-out and a forget, so `save` and `remove` have nothing to do here.
pub struct FileBook {
    dir: PathBuf,
}

impl FileBook {
    pub fn new(dir: PathBuf) -> FileBook {
        FileBook { dir }
    }
}

impl AccountBook for FileBook {
    fn rows(&self) -> Vec<AccountRow> {
        rows(&self.dir)
    }

    fn save(&self, _row: &AccountRow) {}

    fn remove(&self, _id: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use test_dir::TestDir;

    /// Writes the list of the add-on as the helper would.
    pub(crate) fn write(dir: &Path, records: Value) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(FILE), json!({"accounts": records}).to_string()).unwrap();
    }

    // spec: EXT-486
    #[test]
    fn ext_486_the_core_reads_the_documents_as_the_add_on_declares_them() {
        let manifest: shale_source_protocol::Manifest = toml::from_str(include_str!("../../../crates/shale-addon-matrix/manifest.toml")).unwrap();
        assert_eq!(manifest.state, declared());
    }

    // spec: EXT-181, EXT-170
    #[test]
    fn ext_181_the_accounts_are_read_from_the_list_of_the_add_on_and_a_damaged_list_is_told() {
        let dir = TestDir::new("accounts-file-read");
        assert_eq!(records(&dir).unwrap(), vec![], "no file, no accounts");
        write(
            &dir,
            json!([
                {"id": "a1", "user_id": "@ada:x.org", "device_id": "D1", "homeserver": "https://x.org", "method": "oauth", "client_id": "c"},
                {"id": "b2", "user_id": "@ben:x.org", "device_id": "D2", "homeserver": "https://y.org", "method": "sso"},
                {"id": "", "user_id": "@nobody:x.org"}
            ]),
        );
        assert_eq!(records(&dir).unwrap().iter().map(|r| (r.id.as_str(), r.user_id.as_str())).collect::<Vec<_>>(), [("a1", "@ada:x.org"), ("b2", "@ben:x.org")]);
        let rows = FileBook::new(dir.to_path_buf()).rows();
        assert_eq!((rows[0].device_id.as_str(), rows[0].oauth, rows[1].oauth), ("D1", true, false), "single sign-on is not OAuth");
        assert_eq!(homeserver_of(&dir, "b2").as_deref(), Some("https://y.org"));
        assert_eq!(homeserver_of(&dir, "nobody"), None);
        std::fs::write(dir.join(FILE), b"{ not json").unwrap();
        assert!(records(&dir).unwrap_err().contains("damaged"));
        assert!(rows_of_damaged(&dir).is_empty());
    }

    fn rows_of_damaged(dir: &Path) -> Vec<AccountRow> {
        FileBook::new(dir.to_path_buf()).rows()
    }

    // spec: EXT-181
    #[test]
    fn ext_181_a_new_address_changes_the_homeserver_of_one_record_and_nothing_else() {
        let dir = TestDir::new("accounts-file-move");
        write(&dir, json!([{"id": "a1", "homeserver": "https://old.example", "hosts": ["mas.example"], "client_id": "c"}, {"id": "b2", "homeserver": "https://other.example"}]));
        assert!(!set_homeserver(&dir, "nobody", "https://x.example").unwrap());
        assert!(set_homeserver(&dir, "a1", "https://new.example").unwrap());
        let file: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).unwrap()).unwrap();
        assert_eq!(file["accounts"][0], json!({"id": "a1", "homeserver": "https://new.example", "hosts": ["mas.example"], "client_id": "c"}), "the other fields are kept");
        assert_eq!(file["accounts"][1]["homeserver"], "https://other.example");
    }
}
