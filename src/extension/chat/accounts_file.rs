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

#[cfg(test)]
thread_local!(static BETWEEN: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) });

/// Where another program may move the list between the two places while it is read.
fn between() {
    #[cfg(test)]
    if let Some(step) = BETWEEN.take() {
        step();
    }
}

/// The accounts of the core's store in the order they signed in, `None` while the add-on's own file is the list still.
fn stored(store: &DeviceStore) -> Result<Option<Value>, String> {
    Ok(store.document(DOCUMENT).map_err(|e| e.message)?.map(listed))
}

fn listed(entries: serde_json::Map<String, Value>) -> Value {
    let mut records: Vec<Value> = entries.into_iter().map(|(_, r)| r).filter(|r| r["user_id"].is_string()).collect();
    records.sort_by_key(|r| r["since"].as_u64().unwrap_or(u64::MAX));
    json!({"accounts": records})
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
    let store = store_of(dir);
    if let Some(file) = store.as_ref().map(stored).transpose()?.flatten() {
        return Ok(file);
    }
    between();
    if let Some(file) = old_file(dir)? {
        return Ok(file);
    }
    // no old file: it may have moved into the store since the first look (the takeover writes before it removes)
    Ok(store.as_ref().map(stored).transpose()?.flatten().unwrap_or_else(|| json!({"accounts": []})))
}

/// The add-on's own file, `None` when there is none.
fn old_file(dir: &Path) -> Result<Option<Value>, String> {
    match crate::fsutil::read_to_string(dir.join(FILE)) {
        Ok(text) => serde_json::from_str(&text).map(Some).map_err(|e| format!("The list of Matrix accounts is damaged: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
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
    listed_rows(dir, false)
}

/// The accounts that are noted for removal and not yet gone (CHAT-585).
pub fn removing(dir: &Path) -> Vec<AccountRow> {
    listed_rows(dir, true)
}

fn listed_rows(dir: &Path, removed: bool) -> Vec<AccountRow> {
    let Ok(file) = read_file(dir) else { return Vec::new() };
    file["accounts"]
        .as_array()
        .into_iter()
        .flatten()
        // (a store that never was an account has no user id and is the add-on's alone)
        .filter(|r| r["id"].as_str().is_some_and(|i| !i.is_empty()) && (r["remove"] == true) == removed && (!removed || r["user_id"].is_string()))
        .map(|r| AccountRow { id: text(r, "id"), user_id: text(r, "user_id"), device_id: text(r, "device_id"), homeserver: text(r, "homeserver"), oauth: r["method"].as_str() != Some("sso") })
        .collect()
}

/// The homeserver address of the account `id`, when the folder has it.
pub fn homeserver_of(dir: &Path, id: &str) -> Option<String> {
    records(dir).ok()?.into_iter().find(|r| r.id == id).map(|r| r.homeserver)
}

/// Makes `homeserver` the address of the account `id`; every other field and record stays. False when there is no such account.
/// The list is read and written under the lock that the takeover of the old file holds, and nothing waits for it.
pub fn set_homeserver(dir: &Path, id: &str, homeserver: &str) -> Result<bool, String> {
    let Some(store) = store_of(dir) else { return moved_in_file(dir, id, homeserver) };
    let mut found = false;
    store.change_now(DOCUMENT, |entries| {
        let Some(entries) = entries else {
            found = moved_in_file(dir, id, homeserver)?;
            return Ok(serde_json::Map::new());
        };
        let mut file = listed(entries);
        let record = moved(&mut file, id, homeserver);
        found = record.is_some();
        Ok(record.map(|r| (id.to_string(), r)).into_iter().collect())
    })?;
    Ok(found)
}

/// The record of the account `id` in `file` with its new address, which is put into `file` too.
fn moved(file: &mut Value, id: &str, homeserver: &str) -> Option<Value> {
    let record = file["accounts"].as_array_mut()?.iter_mut().find(|r| r["id"].as_str() == Some(id))?;
    record["homeserver"] = Value::String(homeserver.to_string());
    Some(record.clone())
}

/// [`set_homeserver`] while the add-on's own file is the list still.
fn moved_in_file(dir: &Path, id: &str, homeserver: &str) -> Result<bool, String> {
    let Some(mut file) = old_file(dir)? else { return Ok(false) };
    if moved(&mut file, id, homeserver).is_none() {
        return Ok(false);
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

    fn removing(&self) -> Vec<AccountRow> {
        removing(&self.dir)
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

    /// An add-on folder of a data folder, with its list in the add-on's own file.
    fn installed(tag: &str) -> (TestDir, PathBuf) {
        let root = TestDir::new(tag);
        let dir = crate::extension::launch::work_dir(&root, crate::extension::chat::MATRIX);
        write(&dir, json!([{"id": "a1", "user_id": "@ada:x.org", "homeserver": "https://old.example"}]));
        (root, dir)
    }

    fn state_folder(root: &Path) -> PathBuf {
        root.join("shale").join("addon-state").join(crate::extension::chat::MATRIX).join("none.none")
    }

    fn take_over(root: &Path) {
        let manifest = toml::from_str(include_str!("../../../crates/shale-addon-matrix/manifest.toml")).unwrap();
        crate::extension::takeover::before_start(root, crate::extension::chat::MATRIX, Some(&manifest)).unwrap();
    }

    fn pauses() -> u32 {
        crate::extension::services::device_state::LOCK_PAUSES.get()
    }

    // spec: EXT-489, EXT-181
    #[test]
    fn ext_489_the_window_reads_the_accounts_without_the_lock_and_makes_nothing() {
        let (root, dir) = installed("accounts-file-peek");
        assert_eq!(records(&dir).unwrap().len(), 1);
        assert!(!root.join("shale").join("addon-state").exists(), "a read makes no folder");
        take_over(&root);
        let held = crate::fsutil::try_lock_file(&state_folder(&root).join(".lock")).unwrap().unwrap();
        let before = pauses();
        assert_eq!(homeserver_of(&dir, "a1").as_deref(), Some("https://old.example"));
        assert_eq!((rows(&dir).len(), pauses()), (1, before));
        drop(held);
    }

    // spec: EXT-489, EXT-181
    #[test]
    fn ext_489_a_new_address_neither_waits_for_the_lock_nor_writes_beside_it() {
        for moved_already in [false, true] {
            let (root, dir) = installed("accounts-file-busy");
            std::fs::create_dir_all(state_folder(&root)).unwrap();
            if moved_already {
                take_over(&root);
            }
            let held = crate::fsutil::try_lock_file(&state_folder(&root).join(".lock")).unwrap().unwrap();
            let before = pauses();
            let e = set_homeserver(&dir, "a1", "https://new.example").unwrap_err();
            assert!(e.contains("another Shale holds it") && pauses() == before, "{e}");
            assert_eq!(homeserver_of(&dir, "a1").as_deref(), Some("https://old.example"), "moved_already {moved_already}");
            drop(held);
            assert!(set_homeserver(&dir, "a1", "https://new.example").unwrap());
            assert!(!set_homeserver(&dir, "nobody", "https://new.example").unwrap());
            assert_eq!(homeserver_of(&dir, "a1").as_deref(), Some("https://new.example"));
            assert_eq!(dir.join(FILE).exists(), !moved_already);
        }
    }

    // spec: EXT-489
    #[test]
    fn ext_489_a_list_that_moves_while_it_is_read_is_not_taken_for_an_empty_one() {
        let (root, dir) = installed("accounts-file-moving");
        let path = root.to_path_buf();
        BETWEEN.set(Some(Box::new(move || take_over(&path))));
        assert_eq!(records(&dir).unwrap().len(), 1);
        assert!(!dir.join(FILE).exists(), "it moved between the two looks");
    }
}
