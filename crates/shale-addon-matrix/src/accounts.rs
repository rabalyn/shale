//! Where the Matrix accounts live on disk (CHAT-230, ADR-0005, EXT-179).
//!
//! One folder for the whole client: the add-on's data folder, `<data>/shale/addons/matrix/` (EXT-174; the data folder of the person, not a vault: an
//! account belongs to the person, and a store holds keys that must never travel with a synced vault), owner-only
//! (DATA-014). The helper is started in it and writes nothing outside it. In it:
//!
//! - `<id>/`: the SDK's encrypted SQLite store of one account (room state, end-to-end keys, later the archive's cache).
//!
//! The two small lists are the host's to keep ([`crate::records`], EXT-485): the signed-in accounts, **without any secret**
//! (Shale's own id of the account, the Matrix user ID, the device ID, the homeserver, how the person signed in and (OAuth)
//! the client ID), and the OAuth client ID registered at each account service (issuer), so a sign-in does not register Shale
//! again every time. A client ID is public, not a secret.
//!
//! The secrets are in no file (CHAT-005): the random passphrase of the store and the access and refresh tokens come from the
//! host's keyring in `account/open` and go back to it in `account/session` (EXT-171, [`crate::sessions`]).
//!
//! The folder and the files are made by name from an account id that is the host's own (letters, digits, `-` and `_`; any other id is
//! hashed, [`local_id`]), so no Matrix user ID or server name ever becomes a file name (`:` and `@` are not portable, DEV-049).

use crate::files::{hex, random_bytes};
use crate::records::{Entries, Records, ACCOUNTS, CLIENTS};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// How an account signed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    /// OAuth 2.0 through the account service of the server (Matrix Authentication Service).
    OAuth,
    /// The older single sign-on of the homeserver itself (`m.login.sso`, then `m.login.token`).
    Sso,
}

/// What Shale knows of an account without the keyring.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Shale's id of the account: names its folder and its keyring entries.
    pub id: String,
    pub user_id: String,
    pub device_id: String,
    /// The address of the homeserver as it was found at sign-in.
    pub homeserver: String,
    pub method: Method,
    /// OAuth: the client ID this account's tokens belong to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    /// The servers of the account service that the homeserver named (SEC-065), kept so that the renewal of the session
    /// reaches them after a start without the network. A record from before this field has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
}

/// The files of the client and its two lists: all reads and writes of them go through one place (and one lock).
#[derive(Debug, Clone)]
pub struct Layout {
    root: PathBuf,
    records: Arc<dyn Records>,
}

/// A read with the write that follows it takes its turn (the Matrix thread runs commands as tasks).
static TURN: Mutex<()> = Mutex::new(());

/// Where an entry of the list says which sign-in it was (the list is in that order), and that its store is still to be removed.
const SINCE: &str = "since";
const REMOVE: &str = "remove";

impl Layout {
    pub fn new(root: PathBuf, records: Arc<dyn Records>) -> Layout {
        Layout { root, records }
    }

    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    /// The folder of the SDK's store of an account.
    pub fn store_dir(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    /// The accounts, in the order they signed in. One whose removal is decided is none any more (CHAT-585).
    pub fn accounts(&self) -> Result<Vec<Record>, String> {
        let mut entries: Vec<Value> = self.records.read(ACCOUNTS)?.into_values().filter(|e| e.get("user_id").is_some() && e[REMOVE] != true).collect();
        entries.sort_by_key(|e| e[SINCE].as_u64().unwrap_or(u64::MAX));
        entries.into_iter().map(|e| serde_json::from_value(e).map_err(|e| format!("an account of the Matrix client is damaged: {e}"))).collect()
    }

    /// An account by Shale's id or by its Matrix user ID.
    pub fn find(&self, id_or_user: &str) -> Result<Option<Record>, String> {
        Ok(self.accounts()?.into_iter().find(|a| a.id == id_or_user || a.user_id == id_or_user))
    }

    /// Add an account, or replace the one with the same id. An account that signed in is not one to remove.
    pub fn save(&self, record: &Record) -> Result<(), String> {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let entries = self.records.read(ACCOUNTS)?;
        let since = entries.get(&record.id).and_then(|e| e[SINCE].as_u64()).unwrap_or_else(|| entries.values().filter_map(|e| e[SINCE].as_u64()).max().map_or(0, |n| n.saturating_add(1)));
        let mut entry = serde_json::to_value(record).map_err(|e| e.to_string())?;
        entry[SINCE] = since.into();
        self.records.write(ACCOUNTS, Entries::from([(record.id.clone(), entry)]), Vec::new())
    }

    /// Take an account out of the list.
    pub fn remove(&self, id: &str) -> Result<(), String> {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        self.records.write(ACCOUNTS, Entries::new(), vec![id.to_string()])
    }

    /// The client ID registered at an account service, if there is one.
    pub fn client_id(&self, issuer: &str) -> Option<String> {
        self.records.read(CLIENTS).ok()?.get(issuer)?.as_str().map(str::to_string)
    }

    /// Remember a client ID of an account service.
    pub fn set_client_id(&self, issuer: &str, client_id: &str) -> Result<(), String> {
        self.records.write(CLIENTS, Entries::from([(issuer.to_string(), client_id.into())]), Vec::new())
    }

    /// Forget the client ID of an account service (the service no longer knows it, or a sign-in with it failed: the next one registers again).
    pub fn forget_client_id(&self, issuer: &str) {
        if self.client_id(issuer).is_some() {
            // a write that fails leaves the old id: the next sign-in tries it and forgets it again
            let _ = self.records.write(CLIENTS, Entries::new(), vec![issuer.to_string()]);
        }
    }

    /// One try to remove the folder of an account's store; a folder that is not there is removed already. Windows refuses to
    /// remove a folder with an open file in it (`ERROR_SHARING_VIOLATION`), and the SDK closes its files when its last
    /// handle goes, which is a matter of the runtime's turns: [`Hub::remove_store`](super::hub::Hub::remove_store) tries
    /// again between them.
    pub fn try_remove_store(&self, id: &str) -> std::io::Result<()> {
        match std::fs::remove_dir_all(self.store_dir(id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Note that the account of `id` and its store are to be removed (CHAT-585, CHAT-227): the note is on the disk until the removal is
    /// finished, by the host's `forgotten` for an account and by [`Layout::finish_pending_removals`] for a store that never was one.
    pub fn mark_store_for_removal(&self, id: &str) -> Result<(), String> {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let mut entry = self.records.read(ACCOUNTS)?.remove(id).unwrap_or_else(|| serde_json::json!({ "id": id }));
        entry[REMOVE] = true.into();
        self.records.write(ACCOUNTS, Entries::from([(id.to_string(), entry)]), Vec::new()).map_err(|e| format!("the removal cannot be noted: {e}"))
    }

    /// Whether the entry of `id` is noted for removal; `None` when there is no entry.
    pub fn removal_of(&self, id: &str) -> Result<Option<bool>, String> {
        Ok(self.records.read(ACCOUNTS)?.get(id).map(|e| e[REMOVE] == true))
    }

    /// Remove the stores that an earlier sign-in left behind (one try each, before the first command). A store that is
    /// gone takes its entry of the list with it. The entry of an account is not touched here: the host still has to clear its keyring
    /// entries and then asks for the rest (CHAT-585). Returns what could not be removed yet, with why.
    pub fn finish_pending_removals(&self) -> Vec<String> {
        let entries = match self.records.read(ACCOUNTS) {
            Ok(entries) => entries,
            Err(e) => return vec![e],
        };
        let mut failed = vec![];
        // only a name that is a folder of its own in the data folder is ever removed
        for (id, _) in entries.iter().filter(|(id, e)| e[REMOVE] == true && e.get("user_id").is_none() && local_id(id) == **id) {
            match self.try_remove_store(id) {
                Ok(()) => {
                    let _ = self.remove(id);
                }
                Err(e) => failed.push(format!("{}: {e}", self.store_dir(id).display())),
            }
        }
        failed
    }
}

/// A new account id: `a` and 16 hex digits.
pub fn new_account_id() -> Result<String, String> {
    let bytes = random_bytes(8)?;
    Ok(format!("a{}", hex(&bytes)))
}

/// The name of an account's folder and files for the host's id of the account: the id itself when it is made of letters, digits, `-` and `_` only
/// (and not long), else `a` and 16 hex digits of its hash, so that nothing a person typed ever becomes a file name (DEV-049).
pub fn local_id(host_id: &str) -> String {
    let plain = !host_id.is_empty() && host_id.len() <= 48 && host_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if plain {
        return host_id.to_string();
    }
    use sha2::{Digest, Sha256};
    format!("a{}", &hex(&Sha256::digest(host_id.as_bytes()))[..16])
}

/// A new random passphrase for a store: 32 random bytes as 64 hex digits.
pub fn new_store_key() -> Result<String, String> {
    Ok(hex(&random_bytes(32)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use test_dir::TestDir;

    fn layout(dir: &TestDir) -> Layout {
        Layout::new(dir.path().join("matrix"), crate::testkit::records(dir.path()))
    }

    fn record(id: &str, user: &str) -> Record {
        Record { id: id.into(), user_id: user.into(), device_id: "DEV".into(), homeserver: "https://matrix.example.org".into(), method: Method::OAuth, client_id: Some("CLIENT".into()), hosts: Vec::new() }
    }

    // spec: SEC-065
    #[test]
    fn sec_065_a_record_keeps_the_servers_of_the_account_service_and_an_old_record_has_none() {
        let dir = TestDir::new("matrix-account-hosts");
        let layout = layout(&dir);
        // a record written before the field existed
        let old = serde_json::json!({"id":"a1","user_id":"@alice:example.org","device_id":"D","homeserver":"https://matrix.example.org","method":"oauth","client_id":"C","since":0});
        crate::testkit::records(dir.path()).write(ACCOUNTS, Entries::from([("a1".to_string(), old)]), Vec::new()).unwrap();
        let loaded = layout.accounts().unwrap();
        assert_eq!(loaded.len(), 1, "an old record still loads");
        assert!(loaded[0].hosts.is_empty());
        let mut kept = loaded[0].clone();
        kept.hosts = vec!["https://auth.example.org".to_string()];
        layout.save(&kept).unwrap();
        assert_eq!(layout.accounts().unwrap()[0].hosts, vec!["https://auth.example.org".to_string()]);
    }

    // spec: CHAT-230
    #[test]
    fn chat_230_the_accounts_are_a_list_without_secrets() {
        let dir = TestDir::new("matrix-accounts");
        let layout = layout(&dir);
        assert_eq!(layout.accounts().unwrap(), vec![], "nothing before the first sign-in");
        layout.save(&record("a1", "@alice:example.org")).unwrap();
        layout.save(&record("a2", "@bob:example.org")).unwrap();
        let mut changed = record("a1", "@alice:example.org");
        changed.device_id = "NEWDEVICE".into();
        layout.save(&changed).unwrap();
        let accounts = layout.accounts().unwrap();
        assert_eq!(accounts.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["a1", "a2"], "in order, an id once");
        assert_eq!(accounts[0].device_id, "NEWDEVICE");
        assert_eq!(layout.find("@bob:example.org").unwrap().unwrap().id, "a2", "by user ID");
        assert_eq!(layout.find("a1").unwrap().unwrap().user_id, "@alice:example.org", "by id");
        assert_eq!(layout.find("nobody").unwrap(), None);
        layout.remove("a1").unwrap();
        assert_eq!(layout.accounts().unwrap().len(), 1);
        let text = std::fs::read_to_string(dir.path().join("records-accounts.json")).unwrap();
        assert!(!text.contains("token") && !text.contains("key"), "no secret field: {text}");
    }

    // spec: CHAT-230
    #[test]
    fn chat_230_a_damaged_list_is_an_error_and_not_replaced() {
        let dir = TestDir::new("matrix-damaged");
        let layout = layout(&dir);
        layout.save(&record("a1", "@alice:example.org")).unwrap();
        let file = dir.path().join("records-accounts.json");
        std::fs::write(&file, "{ not json").unwrap();
        assert!(layout.accounts().unwrap_err().contains("damaged"));
        assert!(layout.save(&record("a2", "@bob:example.org")).is_err(), "it is not overwritten with a list of one");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ not json");
    }

    // spec: CHAT-222
    #[test]
    fn chat_222_a_client_id_is_kept_per_issuer_and_can_be_forgotten() {
        let dir = TestDir::new("matrix-clients");
        let layout = layout(&dir);
        assert_eq!(layout.client_id("https://auth.example.org/"), None);
        layout.set_client_id("https://auth.example.org/", "C1").unwrap();
        layout.set_client_id("https://other.example.org/", "C2").unwrap();
        assert_eq!(layout.client_id("https://auth.example.org/").as_deref(), Some("C1"));
        layout.forget_client_id("https://auth.example.org/");
        assert_eq!(layout.client_id("https://auth.example.org/"), None);
        assert_eq!(layout.client_id("https://other.example.org/").as_deref(), Some("C2"), "the other issuer keeps its id");
        layout.forget_client_id("https://never.example.org/");
    }

    // spec: CHAT-230
    #[test]
    fn chat_230_ids_and_keys_are_random_and_portable_names() {
        let (a, b) = (new_account_id().unwrap(), new_account_id().unwrap());
        assert_ne!(a, b);
        assert!(a.len() == 17 && a.starts_with('a') && a.bytes().all(|c| c.is_ascii_alphanumeric()), "{a}");
        let key = new_store_key().unwrap();
        assert_eq!(key.len(), 64);
        assert_ne!(key, new_store_key().unwrap());
    }

    // spec: EXT-179, CHAT-230
    #[test]
    fn ext_179_the_folder_name_of_an_account_is_the_hosts_id_when_it_is_plain_else_a_hash_that_never_holds_what_was_typed() {
        assert_eq!(local_id("a1b2-C3_d"), "a1b2-C3_d");
        let hashed = local_id("@alice:example.org");
        assert!(hashed.len() == 17 && hashed.starts_with('a') && hashed.bytes().all(|c| c.is_ascii_alphanumeric()), "{hashed}");
        assert_eq!(hashed, local_id("@alice:example.org"), "the same id gives the same folder");
        assert_ne!(hashed, local_id("@bob:example.org"));
        assert_eq!(local_id(&"x".repeat(49)).len(), 17, "a long id is hashed");
        assert!(local_id("").starts_with('a') && local_id("").len() == 17);
    }

    // spec: CHAT-230
    #[test]
    fn chat_230_the_store_folder_is_removed_and_a_missing_one_is_fine() {
        let dir = TestDir::new("matrix-store-remove");
        let layout = layout(&dir);
        std::fs::create_dir_all(layout.store_dir("a1")).unwrap();
        std::fs::write(layout.store_dir("a1").join("x.sqlite3"), b"x").unwrap();
        layout.try_remove_store("a1").unwrap();
        assert!(!layout.store_dir("a1").exists());
        layout.try_remove_store("a1").unwrap();
    }

    // spec: CHAT-227
    #[test]
    fn chat_227_a_store_that_could_not_be_removed_is_removed_at_the_next_start_with_its_entry_of_the_list() {
        let dir = TestDir::new("matrix-store-pending");
        let layout = layout(&dir);
        layout.save(&record("a1", "@alice:example.org")).unwrap();
        layout.save(&record("a2", "@bob:example.org")).unwrap();
        for id in ["a1", "a2", "a3"] {
            std::fs::create_dir_all(layout.store_dir(id)).unwrap();
            std::fs::write(layout.store_dir(id).join("x.sqlite3"), b"x").unwrap();
        }
        // a1 and a3 were stores of sign-ins that failed (a1 with no record left); a2 is an account of the person's
        layout.remove("a1").unwrap();
        layout.mark_store_for_removal("a1").unwrap();
        layout.mark_store_for_removal("a3").unwrap();
        assert!(layout.finish_pending_removals().is_empty());
        assert!(!layout.store_dir("a1").exists() && !layout.store_dir("a3").exists(), "the stores that were noted are gone");
        assert!(layout.store_dir("a2").is_dir(), "a store that was not noted stays");
        assert_eq!(layout.accounts().unwrap().iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["a2"], "the forgotten account is off the list");
        assert!(layout.finish_pending_removals().is_empty(), "the notes went with the stores");
        let left = std::fs::read_to_string(dir.path().join("records-accounts.json")).unwrap();
        assert!(!left.contains("a1") && !left.contains("a3"), "{left}");
    }
}
