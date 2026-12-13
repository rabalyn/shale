//! Where the Matrix accounts live on disk and in the keyring (CHAT-230, ADR-0005).
//!
//! One folder for the whole client, `<data>/shale/matrix/` (the data folder of the person, not a vault: an account
//! belongs to the person, and a store holds keys that must never travel with a synced vault), owner-only
//! (DATA-014). In it:
//!
//! - `accounts.json`: the list of the signed-in accounts, **without any secret**: Shale's own id of the account,
//!   the Matrix user ID, the device ID, the homeserver, how the person signed in and (OAuth) the client ID;
//! - `clients.json`: the OAuth client ID registered at each account service (issuer), so a sign-in does not
//!   register Shale again every time. A client ID is public, not a secret;
//! - `<id>/`: the SDK's encrypted SQLite store of one account (room state, end-to-end keys, later the archive's cache).
//!
//! The secrets are in the system keyring, never in a file (CHAT-005): the random passphrase of the store, and the
//! access and refresh tokens (`secrets::MatrixSecret`).
//!
//! The folder and the files are made by name from an account id that Shale makes itself (letters and digits), so
//! no Matrix user ID or server name ever becomes a file name (`:` and `@` are not portable, DEV-049).

use crate::fsutil;
use crate::random::random_bytes;
use crate::secret::Secret;
use crate::secrets::{self, MatrixSecret};
use matrix_sdk::SessionTokens;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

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

#[derive(Default, Serialize, Deserialize)]
struct Index {
    #[serde(default)]
    accounts: Vec<Record>,
}

#[derive(Default, Serialize, Deserialize)]
struct Clients {
    /// issuer -> client ID
    #[serde(default)]
    clients: BTreeMap<String, String>,
}

/// The files of the client: all reads and writes of them go through one place (and one lock).
#[derive(Debug, Clone)]
pub struct Layout {
    root: PathBuf,
}

/// Reads and writes of the two small files take turns (the Matrix thread runs commands as tasks).
static FILES: Mutex<()> = Mutex::new(());

impl Layout {
    /// The folder of this person's client: `<data>/shale/matrix`.
    pub fn default_root() -> PathBuf {
        crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("matrix")
    }

    pub fn new(root: PathBuf) -> Layout {
        Layout { root }
    }

    #[cfg(test)]
    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    /// The folder of the SDK's store of an account.
    pub fn store_dir(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    fn read<T: Default + for<'a> Deserialize<'a>>(&self, name: &str) -> Result<T, String> {
        match fsutil::read_to_string(self.root.join(name)) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| format!("{name} of the Matrix client is damaged: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
            Err(e) => Err(format!("{name} of the Matrix client cannot be read: {e}")),
        }
    }

    fn write<T: Serialize>(&self, name: &str, value: &T) -> Result<(), String> {
        fsutil::ensure_private_dir(&self.root).map_err(|e| format!("the folder of the Matrix client cannot be made: {e}"))?;
        let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
        fsutil::write_atomic_private(&self.root.join(name), text.as_bytes()).map_err(|e| format!("{name} of the Matrix client cannot be written: {e}"))
    }

    /// The accounts, in the order they signed in.
    pub fn accounts(&self) -> Result<Vec<Record>, String> {
        let _turn = FILES.lock().unwrap_or_else(|e| e.into_inner());
        Ok(self.read::<Index>("accounts.json")?.accounts)
    }

    /// An account by Shale's id or by its Matrix user ID.
    pub fn find(&self, id_or_user: &str) -> Result<Option<Record>, String> {
        Ok(self.accounts()?.into_iter().find(|a| a.id == id_or_user || a.user_id == id_or_user))
    }

    /// Add an account, or replace the one with the same id.
    pub fn save(&self, record: &Record) -> Result<(), String> {
        let _turn = FILES.lock().unwrap_or_else(|e| e.into_inner());
        let mut index = self.read::<Index>("accounts.json")?;
        match index.accounts.iter_mut().find(|a| a.id == record.id) {
            Some(old) => *old = record.clone(),
            None => index.accounts.push(record.clone()),
        }
        self.write("accounts.json", &index)
    }

    /// Take an account out of the list.
    pub fn remove(&self, id: &str) -> Result<(), String> {
        let _turn = FILES.lock().unwrap_or_else(|e| e.into_inner());
        let mut index = self.read::<Index>("accounts.json")?;
        index.accounts.retain(|a| a.id != id);
        self.write("accounts.json", &index)
    }

    /// The client ID registered at an account service, if there is one.
    pub fn client_id(&self, issuer: &str) -> Option<String> {
        let _turn = FILES.lock().unwrap_or_else(|e| e.into_inner());
        self.read::<Clients>("clients.json").ok()?.clients.get(issuer).cloned()
    }

    /// Remember a client ID of an account service.
    pub fn set_client_id(&self, issuer: &str, client_id: &str) -> Result<(), String> {
        let _turn = FILES.lock().unwrap_or_else(|e| e.into_inner());
        let mut clients = self.read::<Clients>("clients.json")?;
        clients.clients.insert(issuer.to_string(), client_id.to_string());
        self.write("clients.json", &clients)
    }

    /// Forget the client ID of an account service (the service no longer knows it, or a sign-in with it failed: the next one registers again).
    pub fn forget_client_id(&self, issuer: &str) {
        let _turn = FILES.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(mut clients) = self.read::<Clients>("clients.json") {
            if clients.clients.remove(issuer).is_some() {
                // a file that cannot be written leaves the old id: the next sign-in tries it and forgets it again
                let _ = self.write("clients.json", &clients);
            }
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

    /// The file that says the store of `id` is still to be removed (a removal that did not work, tried again at the next start).
    fn pending_file(&self, id: &str) -> PathBuf {
        self.root.join(format!("{id}.remove"))
    }

    /// Note that the store of `id` could not be removed now, so that [`Layout::finish_pending_removals`] does it at the next start.
    pub fn mark_store_for_removal(&self, id: &str) -> Result<(), String> {
        fsutil::write_atomic_private(&self.pending_file(id), b"remove\n").map_err(|e| format!("the removal cannot be noted: {e}"))
    }

    /// Remove the stores that an earlier removal left behind (one try each, at the start of the Matrix thread). A store that is
    /// gone takes its note and its entry of the list with it: its secrets went when the person forgot the account. Returns
    /// what could not be removed yet, with why.
    pub fn finish_pending_removals(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(&self.root) else { return vec![] };
        let mut failed = vec![];
        for note in entries.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "remove")) {
            let Some(id) = note.file_stem().and_then(|s| s.to_str()).map(str::to_string) else { continue };
            match self.try_remove_store(&id) {
                Ok(()) => {
                    let _ = self.remove(&id);
                    let _ = std::fs::remove_file(&note);
                }
                Err(e) => failed.push(format!("{}: {e}", self.store_dir(&id).display())),
            }
        }
        failed
    }
}

/// A new account id: `a` and 16 hex digits.
pub fn new_account_id() -> Result<String, String> {
    let bytes = random_bytes(8).map_err(|e| e.to_string())?;
    Ok(format!("a{}", hex(&bytes)))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A new random passphrase for a store: 32 random bytes as 64 hex digits.
pub fn new_store_key() -> Result<String, String> {
    Ok(hex(&random_bytes(32).map_err(|e| e.to_string())?))
}

/// The tokens of a session as the keyring holds them. Its `Debug` shows no token (the SDK's type prints none).
pub fn save_tokens(id: &str, tokens: &SessionTokens) -> Result<(), String> {
    let text = zeroize::Zeroizing::new(serde_json::to_string(tokens).map_err(|e| e.to_string())?);
    if secrets::set_matrix_secret(id, MatrixSecret::Tokens, &text) {
        Ok(())
    } else {
        Err(NO_KEYRING.to_string())
    }
}

/// The tokens of an account from the keyring.
pub fn load_tokens(id: &str) -> Result<SessionTokens, String> {
    let secret = secrets::matrix_secret(id, MatrixSecret::Tokens).ok_or_else(|| "The sign-in of this account is not in the system keyring any more.".to_string())?;
    serde_json::from_str(secret.expose()).map_err(|_| "The sign-in of this account in the system keyring is damaged.".to_string())
}

/// The passphrase of an account's store from the keyring.
pub fn load_store_key(id: &str) -> Result<Secret, String> {
    secrets::matrix_secret(id, MatrixSecret::StoreKey).ok_or_else(|| "The key of this account's local data is not in the system keyring any more.".to_string())
}

/// Put the passphrase of a new store into the keyring.
pub fn save_store_key(id: &str, key: &str) -> Result<(), String> {
    if secrets::set_matrix_secret(id, MatrixSecret::StoreKey, key) {
        Ok(())
    } else {
        Err(NO_KEYRING.to_string())
    }
}

/// Remove an account's secrets from the keyring.
pub fn clear_secrets(id: &str) {
    secrets::clear_matrix_secret(id, MatrixSecret::Tokens);
    secrets::clear_matrix_secret(id, MatrixSecret::StoreKey);
}

/// Why nothing is signed in without a keyring (CHAT-230): the tokens and the key of the store are never kept in a file.
pub const NO_KEYRING: &str = "Shale keeps the Matrix sign-in in the system keyring, and the keyring cannot be used (none is running, or it refused). Nothing was saved.";

#[cfg(test)]
mod tests {
    use super::*;
    use test_dir::TestDir;

    fn record(id: &str, user: &str) -> Record {
        Record { id: id.into(), user_id: user.into(), device_id: "DEV".into(), homeserver: "https://matrix.example.org".into(), method: Method::OAuth, client_id: Some("CLIENT".into()), hosts: Vec::new() }
    }

    // spec: SEC-065
    #[test]
    fn sec_065_a_record_keeps_the_servers_of_the_account_service_and_an_old_record_has_none() {
        let dir = TestDir::new("matrix-account-hosts");
        let layout = Layout::new(dir.path().join("matrix"));
        // a record written before the field existed
        std::fs::create_dir_all(layout.root()).unwrap();
        let old = r#"{"accounts":[{"id":"a1","user_id":"@alice:example.org","device_id":"D","homeserver":"https://matrix.example.org","method":"oauth","client_id":"C"}]}"#;
        std::fs::write(layout.root().join("accounts.json"), old).unwrap();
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
    fn chat_230_the_accounts_are_a_list_without_secrets_in_the_owner_only_folder() {
        let dir = TestDir::new("matrix-accounts");
        let layout = Layout::new(dir.path().join("matrix"));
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
        let text = std::fs::read_to_string(layout.root().join("accounts.json")).unwrap();
        assert!(!text.contains("token") && !text.contains("key"), "no secret field: {text}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(layout.root()).unwrap().permissions().mode() & 0o777, 0o700);
            assert_eq!(std::fs::metadata(layout.root().join("accounts.json")).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    // spec: CHAT-230
    #[test]
    fn chat_230_a_damaged_list_is_an_error_and_not_replaced() {
        let dir = TestDir::new("matrix-damaged");
        let layout = Layout::new(dir.path().join("matrix"));
        layout.save(&record("a1", "@alice:example.org")).unwrap();
        std::fs::write(layout.root().join("accounts.json"), "{ not json").unwrap();
        assert!(layout.accounts().unwrap_err().contains("damaged"));
        assert!(layout.save(&record("a2", "@bob:example.org")).is_err(), "it is not overwritten with a list of one");
        assert_eq!(std::fs::read_to_string(layout.root().join("accounts.json")).unwrap(), "{ not json");
    }

    // spec: CHAT-222
    #[test]
    fn chat_222_a_client_id_is_kept_per_issuer_and_can_be_forgotten() {
        let dir = TestDir::new("matrix-clients");
        let layout = Layout::new(dir.path().join("matrix"));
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

    // spec: CHAT-230
    #[test]
    fn chat_230_the_secrets_of_an_account_go_to_the_keyring_and_come_back() {
        let id = new_account_id().unwrap();
        assert!(load_tokens(&id).unwrap_err().contains("keyring"));
        assert!(load_store_key(&id).is_err());
        let tokens = SessionTokens { access_token: "ACCESS-1".into(), refresh_token: Some("REFRESH-1".into()) };
        save_tokens(&id, &tokens).unwrap();
        save_store_key(&id, "KEY-1").unwrap();
        assert_eq!(load_tokens(&id).unwrap(), tokens);
        assert_eq!(load_store_key(&id).unwrap().expose(), "KEY-1");
        clear_secrets(&id);
        assert!(load_tokens(&id).is_err() && load_store_key(&id).is_err());
        // a keyring that refuses: nothing is kept anywhere, and the error says so
        crate::secrets::pretend_no_keyring(true);
        assert_eq!(save_tokens(&id, &tokens).unwrap_err(), NO_KEYRING);
        assert_eq!(save_store_key(&id, "KEY-1").unwrap_err(), NO_KEYRING);
        crate::secrets::pretend_no_keyring(false);
    }

    // spec: CHAT-230
    #[test]
    fn chat_230_the_store_folder_is_removed_and_a_missing_one_is_fine() {
        let dir = TestDir::new("matrix-store-remove");
        let layout = Layout::new(dir.path().join("matrix"));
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
        let layout = Layout::new(dir.path().join("matrix"));
        layout.save(&record("a1", "@alice:example.org")).unwrap();
        layout.save(&record("a2", "@bob:example.org")).unwrap();
        for id in ["a1", "a2", "a3"] {
            std::fs::create_dir_all(layout.store_dir(id)).unwrap();
            std::fs::write(layout.store_dir(id).join("x.sqlite3"), b"x").unwrap();
        }
        // a1 was forgotten, a3 was the store of a sign-in that failed; a2 is an account of the person's
        layout.mark_store_for_removal("a1").unwrap();
        layout.mark_store_for_removal("a3").unwrap();
        assert!(layout.finish_pending_removals().is_empty());
        assert!(!layout.store_dir("a1").exists() && !layout.store_dir("a3").exists(), "the stores that were noted are gone");
        assert!(layout.store_dir("a2").is_dir(), "a store that was not noted stays");
        assert_eq!(layout.accounts().unwrap().iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["a2"], "the forgotten account is off the list");
        assert!(layout.finish_pending_removals().is_empty(), "the notes went with the stores");
        assert!(!layout.root().join("a1.remove").exists());
    }
}
