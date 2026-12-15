//! The move of an existing Matrix install to the add-on (EXT-174, ADR-0072 fixed part 4; like EXT-108 and EXT-196): **automatic, once, by rename, safe to repeat**.
//!
//! * the store of each account, `<data>/shale/matrix/<id>/`, **moves by rename** (never a copy: a store holds the device's keys, and a copy of a store that is
//!   open would fork them) to `<data>/shale/addons/matrix/<id>/`, and only for an account no client of which is open (`is_open`); the account's id stays, so
//!   the keyring names and the folder name stay what they were;
//! * the list of accounts, `accounts.json`, is carried over **into the add-on's own `accounts.json`** (the helper opens only accounts that are in its list,
//!   EXT-179), record by record, for the accounts whose move worked; `clients.json` (the OAuth client ids, no secret) moves when the add-on has none, **in every run** (#1370: also when the old list is empty by now or gone, and a failure is a `problems` entry of the report, not a lost report);
//! * the keyring entries move to the add-on layer, `shale-addon/matrix/<id>/{tokens,store-key}` (EXT-049, EXT-171): read from the names of the first built-in
//!   client (`shale-addon/shale`, account `matrix:<id>`, then `shale-matrix`), written under the new name, read back, and only then cleared.
//!
//! * the answers of the person to "Allow redirects to ..." (`connector_hosts`) move from the key of the first client, `matrix/<id>`, to the key of an add-on's
//!   account, `addon/matrix/<id>` (`credential::redirect_key`): each entry is put under the new key and only then taken off the old one, so nothing is lost
//!   and a second run has nothing left to move.
//!
//! * **the add-on is switched on** (#1359, like EXT-196 and EXT-108): a profile that had Matrix accounts, in the old list or in the add-on's, gets `matrix` in
//!   `enabled_addons` ([`enable_once`]), because the chat worked before and must work after. It is written **once**: `addons.matrix.migrated` records that the
//!   step ran (not when an account list cannot be read or is damaged and the other shows none: that start changes nothing and sets no mark, so the next one asks
//!   again; a list that is missing is "no accounts"), so a person who switches the add-on off later is not overruled at the next start. Shale keeps no other record of a switch-off (the id just leaves
//!   `enabled_addons`), so the mark is also what makes the repair for profiles moved by an earlier build safe: that build left `matrix` out and set no mark, so the
//!   first start with this one enables it (when accounts are there) and sets the mark, and every later start leaves the list alone.
//!
//! A step that fails leaves what it was working on where it was: an account whose store cannot be renamed stays in the old list with its old folder and its old
//! secrets, and the next run tries again. The device keys, and so the verification, survive because the store is the same files.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The id of the add-on whose folder and keyring layer the accounts move to.
pub const ADDON: &str = "matrix";
/// The keyring fields of an account.
const FIELDS: [&str; 2] = [super::session::TOKENS, super::session::STORE_KEY];

/// Where the answers about redirects are kept (`connector_hosts`): a trait so that a test has its own and touches no file of the person.
pub trait Approvals {
    fn list(&self, key: &str) -> Vec<String>;
    fn add(&self, key: &str, entry: &str) -> Result<(), String>;
    fn remove(&self, key: &str, entry: &str) -> Result<(), String>;
}

/// The answers of `connector_hosts`.
pub struct Stored;

impl Approvals for Stored {
    fn list(&self, key: &str) -> Vec<String> {
        crate::connector_hosts::approved(key)
    }

    fn add(&self, key: &str, entry: &str) -> Result<(), String> {
        let (host, port) = crate::grant::Grant::entry(entry)?;
        // (a pattern like `*.example.org` stays under the old key: it names no one server)
        let origin = crate::http_curl::Origin::parse(&format!("https://{host}:{port}")).map_err(|e| format!("{entry}: {e}"))?;
        crate::connector_hosts::allow_redirects(key, &origin)
    }

    fn remove(&self, key: &str, entry: &str) -> Result<(), String> {
        crate::connector_hosts::remove(key, entry)
    }
}

/// What a run did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The accounts whose store (and record) moved.
    pub moved: Vec<String>,
    /// The accounts left where they were, with why (a client of the account is open, the new folder has one already, a rename or the keyring failed).
    pub left: Vec<(String, String)>,
    /// What could not be moved of the answers about redirects (it stays under the old key).
    pub problems: Vec<String>,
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
        Ok(text) => {
            let value = serde_json::from_str::<Value>(&text).map_err(|e| format!("{} is damaged: {e}", path.display()))?;
            // (Shale always writes the array, `{"accounts": []}` at the least: valid JSON without it is damaged, not "no accounts", #1368)
            value["accounts"].as_array().cloned().ok_or_else(|| format!("{} is damaged: it has no list of accounts", path.display()))
        }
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

/// The value of `addons.matrix.migrated`: the version of the step that switches the add-on on.
pub const VERSION: u64 = 1;

/// Whether the step that switches the add-on on has run for these settings.
pub fn is_done(cfg: &crate::config::Config) -> bool {
    cfg.addons.get(ADDON).and_then(|t| t.get("migrated")).and_then(Value::as_u64).is_some_and(|v| v >= VERSION)
}

/// Switches the Matrix add-on on, once (#1359): when the person had Matrix accounts (in the old list `<data>/shale/matrix/accounts.json` or in the add-on's own),
/// `matrix` goes into `enabled_addons`. Either way the mark `addons.matrix.migrated` is set, so a later switch-off stays (see the module), **except** when a list
/// cannot be read or is damaged and the other shows no accounts: then nothing changes, no mark is set (`false`) and the next start tries again. A list that is not
/// there is "no accounts". `available`: the add-on is installed; without it nothing happens and the step waits. Whether the settings changed.
pub fn enable_once(cfg: &mut crate::config::Config, data: &Path, available: bool) -> bool {
    if !available || is_done(cfg) {
        return false;
    }
    let lists = [old_root(data), new_root(data)].map(|root| read_list(&root.join("accounts.json")));
    let had_accounts = lists.iter().any(|l| l.as_ref().is_ok_and(|l| !l.is_empty()));
    // a list that cannot be read or is damaged is not "no accounts": with nothing else to go by, nothing changes and no mark is set, so the next start asks again
    if !had_accounts && lists.iter().any(Result::is_err) {
        return false;
    }
    if had_accounts && !cfg.enabled_addons.iter().any(|e| e == ADDON) {
        cfg.enabled_addons.push(ADDON.to_string());
        cfg.enabled_addons.sort();
    }
    if let Some(t) = cfg.addons.entry(ADDON.to_string()).or_insert_with(|| Value::Object(Default::default())).as_object_mut() {
        t.insert("migrated".into(), json!(VERSION));
    }
    true
}

/// Runs the move under `data` (`userdirs::data_dir()`); `is_open(id)` says whether a client of the account is open now.
pub fn run(data: &Path, is_open: &dyn Fn(&str) -> bool, approvals: &dyn Approvals) -> Result<Report, String> {
    run_with(data, is_open, approvals, &crate::fsutil::rename_noreplace)
}

/// [`run`] with the rename of `clients.json` given (a test makes it fail once).
fn run_with(data: &Path, is_open: &dyn Fn(&str) -> bool, approvals: &dyn Approvals, rename_file: &dyn Fn(&Path, &Path) -> std::io::Result<()>) -> Result<Report, String> {
    let (old, new) = (old_root(data), new_root(data));
    let old_records = read_list(&old.join("accounts.json"))?;
    let mut report = Report::default();
    if old_records.is_empty() {
        // (the client ids may be left behind by a run that failed to move them, when the list is empty by now)
        move_clients(&old, &new, rename_file, &mut report.problems);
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
                move_approvals(&id, approvals, &mut report.problems);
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
    }
    move_clients(&old, &new, rename_file, &mut report.problems);
    Ok(report)
}

/// The OAuth client ids are public and belong to no account: they follow when the add-on has none, in every run (also when no account moves in this one,
/// #1370). A failure is a problem of the report and hides nothing of what moved; nothing to move makes no folder.
fn move_clients(old: &Path, new: &Path, rename_file: &dyn Fn(&Path, &Path) -> std::io::Result<()>, problems: &mut Vec<String>) {
    let (from, to) = (old.join("clients.json"), new.join("clients.json"));
    if !from.is_file() || to.exists() {
        return;
    }
    let moved = crate::fsutil::ensure_private_dir(new).and_then(|()| rename_file(&from, &to));
    if let Err(e) = moved {
        problems.push(format!("clients.json cannot be moved: {e}"));
    }
}

/// The answers about redirects of account `id`: under the new key first, off the old key after.
fn move_approvals(id: &str, approvals: &dyn Approvals, problems: &mut Vec<String>) {
    let (old, new) = (format!("matrix/{id}"), crate::extension::accounts::credential::redirect_key(ADDON, id));
    for entry in approvals.list(&old) {
        match approvals.add(&new, &entry).and_then(|()| approvals.remove(&old, &entry)) {
            Ok(()) => {}
            Err(why) => problems.push(format!("{id}: {why}")),
        }
    }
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
        crate::fsutil::rename_noreplace(&from, &to).map_err(|e| format!("the store cannot be renamed: {e}"))?;
    }
    // (when the keyring refuses, the store is where the add-on looks for it already and the secrets move at the next run)
    move_secrets(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use test_dir::TestDir;

    /// The answers in memory: the person's own file is not touched.
    #[derive(Default)]
    struct Memory(std::sync::Mutex<Vec<(String, String)>>);

    impl Approvals for Memory {
        fn list(&self, key: &str) -> Vec<String> {
            self.0.lock().unwrap().iter().filter(|(k, _)| k == key).map(|(_, e)| e.clone()).collect()
        }

        fn add(&self, key: &str, entry: &str) -> Result<(), String> {
            if entry.starts_with("*.") {
                return Err(format!("{entry} is a pattern"));
            }
            let mut all = self.0.lock().unwrap();
            if !all.iter().any(|(k, e)| k == key && e == entry) {
                all.push((key.to_string(), entry.to_string()));
            }
            Ok(())
        }

        fn remove(&self, key: &str, entry: &str) -> Result<(), String> {
            self.0.lock().unwrap().retain(|(k, e)| !(k == key && e == entry));
            Ok(())
        }
    }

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
        let report = run(&data, &|_| false, &Memory::default()).unwrap();
        assert_eq!(report, Report { moved: vec!["mig1".into(), "mig2".into()], left: vec![], problems: vec![] });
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
        assert_eq!(run(&data, &|_| false, &Memory::default()).unwrap(), Report::default());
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
        let report = run(&data, &|id| id == "lef1", &Memory::default()).unwrap();
        assert_eq!(report.moved, ["lef2"]);
        assert_eq!(report.left.iter().map(|(i, _)| i.as_str()).collect::<Vec<_>>(), ["lef1", "lef3"]);
        assert!(report.left[0].1.contains("open") && report.left[1].1.contains("already"));
        let old = old_root(&data);
        assert!(old.join("lef1").join("matrix-sdk-crypto.sqlite3").is_file() && old.join("lef3").join("matrix-sdk-crypto.sqlite3").is_file(), "the old folders are untouched");
        let left: Vec<String> = read_list(&old.join("accounts.json")).unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect();
        assert_eq!(left, ["lef1", "lef3"], "they stay in the old list");
        // the client is closed: the next run moves the account that was open
        let report = run(&data, &|_| false, &Memory::default()).unwrap();
        assert_eq!(report.moved, ["lef1"]);
    }

    // spec: EXT-174, SEC-066
    #[test]
    fn ext_174_the_answers_about_redirects_move_to_the_key_of_the_add_ons_account_once_and_nothing_is_lost() {
        let data = TestDir::new("migrate-matrix-redirects");
        old_install(&data, &["red1", "red2"]);
        let answers = Memory::default();
        for (key, entry) in [
            ("matrix/red1", "cdn.example.org"),
            ("matrix/red1", "media.example.org:8443"),
            ("matrix/red1", "*.pattern.example"),
            ("matrix/red2", "other.example.net"),
            ("matrix/someone-else", "x.example.org"),
            ("matrix-login/typed.example", "y.example.org"),
        ] {
            answers.add(key, entry).ok();
        }
        // a pattern is refused by the pretend store as the real one would refuse it: it stays under the old key
        answers.0.lock().unwrap().push(("matrix/red1".into(), "*.pattern.example".into()));
        let report = run(&data, &|_| false, &answers).unwrap();
        assert_eq!(report.problems.len(), 1, "{:?}", report.problems);
        let key = |id: &str| crate::extension::accounts::credential::redirect_key(ADDON, id);
        assert_eq!(answers.list(&key("red1")), ["cdn.example.org", "media.example.org:8443"]);
        assert_eq!(answers.list(&key("red2")), ["other.example.net"]);
        assert_eq!(answers.list("matrix/red1"), ["*.pattern.example"], "what could not move stays where it was");
        assert!(answers.list("matrix/red2").is_empty());
        assert_eq!((answers.list("matrix/someone-else").len(), answers.list("matrix-login/typed.example").len()), (1, 1), "another account's and a sign-in's answers are not touched");
        // safe to repeat: a second run (of an account that moved) has nothing left to move
        old_install(&data, &["red3"]);
        let before = answers.0.lock().unwrap().clone();
        run(&data, &|_| false, &answers).unwrap();
        assert_eq!(answers.0.lock().unwrap().len(), before.len());
        for id in ["red1", "red2", "red3"] {
            super::super::session::clear(ADDON, id);
        }
    }

    // spec: EXT-174
    #[test]
    fn ext_174_the_stored_answers_refuse_a_pattern_before_they_write_anything_and_know_no_answer_for_an_unknown_key() {
        assert!(Stored.list("matrix/no-such-account-of-a-test").is_empty());
        assert!(Stored.add("addon/matrix/no-such-account-of-a-test", "*.example.org").is_err(), "a pattern names no one server: it stays under the old key");
        assert!(Stored.add("addon/matrix/no-such-account-of-a-test", "2130706433").is_err());
    }

    // spec: EXT-174
    #[test]
    fn ext_174_nothing_to_move_makes_no_folder_and_a_damaged_list_is_an_error_that_changes_nothing() {
        let data = TestDir::new("migrate-matrix-none");
        assert_eq!(run(&data, &|_| false, &Memory::default()).unwrap(), Report::default());
        assert!(!new_root(&data).exists(), "no add-on folder is made for nothing");
        std::fs::create_dir_all(old_root(&data)).unwrap();
        std::fs::write(old_root(&data).join("accounts.json"), b"not json").unwrap();
        assert!(run(&data, &|_| false, &Memory::default()).unwrap_err().contains("damaged"));
        assert!(old_root(&data).join("accounts.json").is_file());
    }

    fn available_cfg(enabled: &[&str]) -> crate::config::Config {
        crate::config::Config { enabled_addons: enabled.iter().map(|e| e.to_string()).collect(), ..Default::default() }
    }

    // spec: EXT-174
    #[test]
    fn ext_174_old_matrix_accounts_switch_the_add_on_on_once_and_no_accounts_do_not() {
        let with = TestDir::new("migrate-matrix-enable-with");
        old_install(&with, &["ena1"]);
        let mut cfg = available_cfg(&["zammad"]);
        assert!(enable_once(&mut cfg, &with, true));
        assert_eq!(cfg.enabled_addons, ["matrix", "zammad"]);
        assert!(is_done(&cfg));
        // the accounts in the add-on's own list count as well
        let moved = TestDir::new("migrate-matrix-enable-moved");
        std::fs::create_dir_all(new_root(&moved)).unwrap();
        write_list(&new_root(&moved).join("accounts.json"), &[record("ena2")]).unwrap();
        let mut cfg = available_cfg(&[]);
        assert!(enable_once(&mut cfg, &moved, true));
        assert_eq!(cfg.enabled_addons, ["matrix"]);
        // no accounts: the list stays, the mark is set so a later sign-in and switch-off are not overruled
        let none = TestDir::new("migrate-matrix-enable-none");
        let mut cfg = available_cfg(&[]);
        assert!(enable_once(&mut cfg, &none, true));
        assert!(cfg.enabled_addons.is_empty() && is_done(&cfg));
        // the add-on is not installed: nothing happens, no mark
        let mut cfg = available_cfg(&[]);
        assert!(!enable_once(&mut cfg, &with, false));
        assert!(cfg.enabled_addons.is_empty() && !is_done(&cfg));
    }

    // spec: EXT-174
    #[test]
    fn ext_174_a_profile_moved_before_without_the_switch_gets_it_once_and_a_later_switch_off_stays() {
        let data = TestDir::new("migrate-matrix-repair");
        // moved by the earlier build: accounts in the add-on's list, `matrix` not enabled, no mark
        std::fs::create_dir_all(new_root(&data)).unwrap();
        write_list(&new_root(&data).join("accounts.json"), &[record("rep1")]).unwrap();
        let mut cfg = available_cfg(&["caldav", "zammad"]);
        assert!(enable_once(&mut cfg, &data, true), "the repair enables it");
        assert_eq!(cfg.enabled_addons, ["caldav", "matrix", "zammad"]);
        // the person switches it off (Settings → Add-ons removes the id), and the next start leaves it off
        cfg.enabled_addons.retain(|e| e != "matrix");
        assert!(!enable_once(&mut cfg, &data, true));
        assert_eq!(cfg.enabled_addons, ["caldav", "zammad"]);
        // the mark survives the settings file
        let again: crate::config::Config = toml::from_str(&toml::to_string(&cfg).unwrap()).unwrap();
        assert!(is_done(&again));
    }

    // spec: EXT-174
    #[test]
    fn ext_174_a_damaged_account_list_sets_no_mark_and_the_next_start_with_a_repaired_one_enables_the_add_on() {
        let data = TestDir::new("migrate-matrix-enable-damaged");
        std::fs::create_dir_all(old_root(&data)).unwrap();
        let list = old_root(&data).join("accounts.json");
        std::fs::write(&list, b"not json").unwrap();
        let mut cfg = available_cfg(&["zammad"]);
        assert!(!enable_once(&mut cfg, &data, true), "nothing is decided while the list is damaged");
        assert!(!is_done(&cfg) && cfg.enabled_addons == ["zammad"] && !cfg.addons.contains_key(ADDON));
        // the list is repaired: the next call enables the add-on and sets the mark
        write_list(&list, &[record("dam1")]).unwrap();
        assert!(enable_once(&mut cfg, &data, true));
        assert_eq!(cfg.enabled_addons, ["matrix", "zammad"]);
        assert!(is_done(&cfg));
        // a damaged old list next to accounts in the add-on's own list: the accounts decide
        let both = TestDir::new("migrate-matrix-enable-damaged-both");
        std::fs::create_dir_all(old_root(&both)).unwrap();
        std::fs::write(old_root(&both).join("accounts.json"), b"{").unwrap();
        std::fs::create_dir_all(new_root(&both)).unwrap();
        write_list(&new_root(&both).join("accounts.json"), &[record("dam2")]).unwrap();
        let mut cfg = available_cfg(&[]);
        assert!(enable_once(&mut cfg, &both, true));
        assert_eq!(cfg.enabled_addons, ["matrix"]);
        assert!(is_done(&cfg));
        // a list that is not there is "no accounts": the mark is set
        let none = TestDir::new("migrate-matrix-enable-missing");
        let mut cfg = available_cfg(&[]);
        assert!(enable_once(&mut cfg, &none, true) && is_done(&cfg));
    }

    // spec: EXT-174
    #[test]
    fn ext_174_a_client_list_that_could_not_move_with_the_accounts_moves_in_a_later_run_and_nothing_to_move_makes_no_folder() {
        let data = TestDir::new("migrate-matrix-clients");
        old_install(&data, &["cli1"]);
        let failed = std::cell::Cell::new(false);
        let fail_once = |from: &Path, to: &Path| {
            if failed.replace(true) {
                crate::fsutil::rename_noreplace(from, to)
            } else {
                Err(std::io::Error::other("the first rename fails"))
            }
        };
        let report = run_with(&data, &|_| false, &Memory::default(), &fail_once).unwrap();
        assert_eq!(report.moved, ["cli1"], "the accounts are in the report");
        assert_eq!(report.problems.len(), 1);
        assert!(report.problems[0].contains("clients.json") && report.problems[0].contains("first rename fails"), "{:?}", report.problems);
        let (from, to) = (old_root(&data).join("clients.json"), new_root(&data).join("clients.json"));
        assert!(from.is_file() && !to.exists());
        // the old list is gone by now: the next run still moves the file
        assert!(!old_root(&data).join("accounts.json").exists());
        let report = run_with(&data, &|_| false, &Memory::default(), &fail_once).unwrap();
        assert!(report.moved.is_empty() && report.problems.is_empty(), "{report:?}");
        assert!(!from.exists() && to.is_file());
        // nothing left to move: no change, and a profile without any old file makes no folder
        assert_eq!(run(&data, &|_| false, &Memory::default()).unwrap(), Report::default());
        let none = TestDir::new("migrate-matrix-clients-none");
        assert_eq!(run(&none, &|_| false, &Memory::default()).unwrap(), Report::default());
        assert!(!new_root(&none).exists());
        super::super::session::clear(ADDON, "cli1");
    }

    // spec: EXT-174
    #[test]
    fn ext_174_a_list_without_an_accounts_array_is_damaged_and_the_run_changes_nothing() {
        for (n, shape) in ["{}", "{\"accounts\": null}", "\"text\"", "{\"accounts\": {}}"].into_iter().enumerate() {
            let data = TestDir::new(&format!("migrate-matrix-shape-{n}"));
            old_install(&data, &["sha1"]);
            std::fs::create_dir_all(new_root(&data)).unwrap();
            let (old_list, new_list) = (old_root(&data).join("accounts.json"), new_root(&data).join("accounts.json"));
            std::fs::write(&new_list, shape).unwrap();
            let before = std::fs::read(&old_list).unwrap();
            let why = run(&data, &|_| false, &Memory::default()).unwrap_err();
            assert!(why.contains("damaged"), "{shape}: {why}");
            assert_eq!(std::fs::read(&new_list).unwrap(), shape.as_bytes(), "{shape}");
            assert_eq!(std::fs::read(&old_list).unwrap(), before, "{shape}");
            assert!(old_root(&data).join("sha1").join("matrix-sdk-crypto.sqlite3").is_file(), "the store stays in the old folder");
            assert!(!new_root(&data).join("sha1").exists());
        }
        // an empty array is an empty list
        let data = TestDir::new("migrate-matrix-shape-empty");
        std::fs::create_dir_all(new_root(&data)).unwrap();
        std::fs::write(new_root(&data).join("accounts.json"), "{\"accounts\": []}").unwrap();
        assert!(read_list(&new_root(&data).join("accounts.json")).unwrap().is_empty());
    }
}
