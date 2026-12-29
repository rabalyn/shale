//! The move of an existing install from the built-in Zammad to the add-on (EXT-108, ADDON-024, #1020): automatic, once, safe to repeat.
//!
//! [`run_config`] runs at the start with the loaded settings, in this order: the accounts of `zammad_accounts` become
//! `[[addons.zammad.accounts]]` (the account id is the old account name, so the notes' `zammad-account` and the keyring entries keep
//! their name, and the folder is the account's own, so its notes stay where they are); the token of each account moves from the keyring
//! entry `shale-zammad` (or, without a keyring, from the settings file) to `shale-addon/zammad/<account>/token` (the new entry is written
//! and read back, and only then the old one is cleared, EXT-049); the data files `<data>/shale/zammad/` move to
//! `<data>/shale/addons/zammad/` (copied, read back, then the old file is removed); `caches.zammad_*` become the table of the cache
//! `zammad/tickets`; the add-on is switched on. The marker `addons.zammad.migrated` is set only when every part is done, so a start
//! after a half-done move finishes the rest: an account whose token could not be moved stays in the old list (and keeps its old data)
//! and is tried again, and nothing is removed before its copy is read back. [`run_vault`] runs when a vault is opened: the keys of its
//! `.shale/settings.json` (`zammad.sync-device`, `zammad.last-sync`) and the salt file `.shale/zammad-salt` move to
//! `addons.zammad.*` (EXT-103), and the vault write grant is stored as given (EXT-033), since the person allowed the sync before.
//! The notes are never touched: they are found by their identity keys (EXT-099).

use crate::config::{AddonRetention, Config};
use crate::extension::accounts::{model, Account};
use crate::git::TreeLock;
use crate::vault_state::{VaultData, ZammadVault};
use serde_json::{json, Map, Value};
use std::path::Path;

/// The add-on's id.
pub const ID: &str = "zammad";
/// The version of the move that ran: the value of `addons.zammad.migrated`.
pub const VERSION: u64 = 1;
/// The old key of the account list in `config.toml`.
const OLD_ACCOUNTS: &str = "zammad_accounts";
/// The key of the Zammad tickets cache in the table of the retention settings (`<add-on id>/<cache id>`).
pub const TICKETS_CACHE: &str = "zammad/tickets";
/// The file of the vault-local salt of the pseudonyms that the built-in Zammad kept in `.shale/`.
const SALT_FILE: &str = "zammad-salt";
/// The name of the secret of an account (the credential field of the manifest).
const TOKEN: &str = "token";
/// The keyring entry of the tokens of the built-in Zammad: the app of its triple.
const OLD_APP: &str = "shale-zammad";
/// The folder of the ticket notes when an account named none, below the addons folder.
const DEFAULT_FOLDER: &str = crate::git::ignore::ZAMMAD_TICKETS;

/// What a run of the move did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The settings changed: the caller saves them.
    pub changed: bool,
    /// What could not be moved yet, in words; it is tried again at the next start.
    pub problems: Vec<String>,
}

/// Whether the move of the settings is done.
pub fn is_done(cfg: &Config) -> bool {
    cfg.addons.get(ID).and_then(|t| t.get("migrated")).and_then(Value::as_u64).is_some_and(|v| v >= VERSION)
}

fn text(m: &Map<String, Value>, key: &str) -> String {
    m.get(key).and_then(Value::as_str).unwrap_or_default().trim().to_string()
}

fn number(m: &Map<String, Value>, key: &str, default: u64) -> u64 {
    m.get(key).and_then(Value::as_u64).unwrap_or(default)
}

/// The account of an old entry of `zammad_accounts`, as the add-on's account model has it (EXT-104); none for an entry without a name.
fn account_of(entry: &Map<String, Value>) -> Option<Account> {
    let name = text(entry, "name");
    if name.is_empty() {
        return None;
    }
    let folder = Some(text(entry, "folder").trim_matches('/').to_string()).filter(|f| !f.is_empty()).unwrap_or_else(|| DEFAULT_FOLDER.to_string());
    let queries: Vec<Value> = entry.get("queries").and_then(Value::as_array).map(|a| a.iter().filter(|q| q.is_object()).cloned().collect()).unwrap_or_default();
    let extra: Vec<&str> = entry.get("extra_fields").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let mut values = Map::new();
    values.insert("queries".into(), Value::Array(queries));
    values.insert("max_file_mb".into(), json!(number(entry, "max_file_mb", 25)));
    values.insert("ask_above".into(), json!(number(entry, "ask_above", 2000)));
    values.insert("extra_fields".into(), json!(extra.join(", ")));
    Some(Account {
        id: name.clone(),
        name,
        url: text(entry, "url"),
        folder,
        sync_on_start: entry.get("sync_on_start").and_then(Value::as_bool).unwrap_or(true),
        sync_hours: number(entry, "sync_hours", 1).min(u64::from(model::MAX_SYNC_HOURS)) as u32,
        values,
    })
}

/// Moves the token of the account `account` to its new keyring entry `shale-addon/zammad/<account>/token` (see
/// `secrets::move_legacy_addon_secret`). `Err` says why the account stays in the old list for the next start.
fn move_token(account: &str, url: &str, in_file: &str) -> Result<(), String> {
    crate::secrets::move_legacy_addon_secret(ID, account, TOKEN, OLD_APP, url, account, in_file).map_err(|why| format!("{why}; Shale tries again at the next start"))
}

/// Moves the data files of the built-in sync to the add-on's folder. A file whose copy reads back the same is removed; a file the add-on
/// has a different version of is left where it is (the add-on's wins) and said. Whether everything moved.
fn move_data_files(data_root: &Path, problems: &mut Vec<String>) -> bool {
    let old = data_root.join("shale").join(ID);
    let new = crate::extension::launch::work_dir(data_root, ID);
    let Ok(entries) = std::fs::read_dir(&old) else { return true };
    let mut ok = true;
    if let Err(e) = std::fs::create_dir_all(&new) {
        problems.push(format!("the folder {} could not be made: {e}", new.display()));
        return false;
    }
    for e in entries.flatten() {
        let from = e.path();
        let Some(name) = from.file_name().map(|n| n.to_os_string()) else { continue };
        if !from.is_file() || !name.to_string_lossy().ends_with(".json") {
            continue;
        }
        let to = new.join(&name);
        let Ok(bytes) = crate::fsutil::read(&from) else {
            ok = false;
            continue;
        };
        if to.exists() {
            if crate::fsutil::read(&to).ok().as_deref() == Some(bytes.as_slice()) {
                let _ = std::fs::remove_file(&from);
            } else {
                problems.push(format!("{} stays where it is: the add-on has a different file of that name", from.display()));
                ok = false;
            }
            continue;
        }
        match crate::fsutil::write_atomic(&to, &bytes) {
            Ok(()) if crate::fsutil::read(&to).ok().as_deref() == Some(bytes.as_slice()) => {
                let _ = std::fs::remove_file(&from);
            }
            Ok(()) => {
                problems.push(format!("the copy of {} did not read back the same", from.display()));
                let _ = std::fs::remove_file(&to);
                ok = false;
            }
            Err(e) => {
                problems.push(format!("{} could not be copied: {e}", from.display()));
                ok = false;
            }
        }
    }
    // (what is left of the old folder, if it is empty now)
    let _ = std::fs::remove_dir(&old);
    ok
}

/// The retention settings of the built-in Zammad as the table of the cache `zammad/tickets`; none when it had none.
fn move_retention(cfg: &mut Config) -> bool {
    let c = &mut cfg.caches;
    let any = c.legacy_zammad_months.is_some() || c.legacy_zammad_action.is_some() || c.legacy_zammad_confirmed.is_some() || c.legacy_zammad_fetch_months.is_some();
    if !any {
        return false;
    }
    let entry = AddonRetention { months: c.legacy_zammad_months, action: c.legacy_zammad_action.unwrap_or_default(), confirmed: c.legacy_zammad_confirmed.unwrap_or(false), fetch_months: c.legacy_zammad_fetch_months };
    // (a table the person already made for the add-on wins)
    c.addons.entry(TICKETS_CACHE.to_string()).or_insert(entry);
    c.legacy_zammad_months = None;
    c.legacy_zammad_action = None;
    c.legacy_zammad_confirmed = None;
    c.legacy_zammad_fetch_months = None;
    true
}

/// The move of the settings of this computer (see the module): `data_root` is the data folder (`userdirs::data_dir()`; none: no data
/// files to move).
pub fn run_config(cfg: &mut Config, data_root: Option<&Path>) -> Report {
    let mut report = Report::default();
    if is_done(cfg) {
        return report;
    }
    let old: Vec<Value> = cfg.other.get(OLD_ACCOUNTS).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut keep: Vec<Value> = Vec::new();
    let mut moved = 0usize;
    for entry in &old {
        let Some(map) = entry.as_object() else { continue };
        let Some(account) = account_of(map) else { continue };
        // (an account that is there already, made by a first run that stopped halfway, is left as it is)
        if !model::read(&cfg.addons, ID).iter().any(|a| a.id == account.id) {
            model::upsert(&mut cfg.addons, ID, account.clone());
        }
        moved += 1;
        if let Err(why) = move_token(&account.id, &account.base(), &text(map, "secret")) {
            report.problems.push(why);
            keep.push(entry.clone());
        }
    }
    let had_accounts = moved > 0;
    if had_accounts && !cfg.enabled_addons.iter().any(|e| e == ID) {
        cfg.enabled_addons.push(ID.to_string());
        cfg.enabled_addons.sort();
    }
    let data_done = data_root.is_none_or(|root| move_data_files(root, &mut report.problems));
    let retention = move_retention(cfg);
    if keep.is_empty() && data_done {
        cfg.other.remove(OLD_ACCOUNTS);
        let table = cfg.addons.entry(ID.to_string()).or_insert_with(|| Value::Object(Map::new()));
        if let Some(t) = table.as_object_mut() {
            t.insert("migrated".into(), json!(VERSION));
        }
        report.changed = true;
    } else if !old.is_empty() {
        cfg.other.insert(OLD_ACCOUNTS.to_string(), Value::Array(keep));
        report.changed = true;
    }
    report.changed |= had_accounts | retention;
    report
}

/// Whether the move found something of the built-in Zammad in this vault's settings or `.shale/` folder.
fn is_old(root: &Path, data: &VaultData) -> bool {
    data.settings.legacy_zammad != ZammadVault::default() || root.join(".shale").join(SALT_FILE).is_file()
}

/// The move of the state of one vault (see the module), when it is opened: the keys of its settings and the salt file go to
/// `addons.zammad.*`, and the vault write grant of the add-on is stored as given. What stays undone is told. Whether the vault's
/// settings changed (they are saved here already).
pub fn run_vault(root: &Path, data: &mut VaultData) -> Report {
    let mut report = Report::default();
    if root.as_os_str().is_empty() || !is_old(root, data) {
        return report;
    }
    if !data.settings_writable() {
        report.problems.push("the settings of this vault were written by a newer Shale, so its Zammad state is not moved".to_string());
        return report;
    }
    let salt_path = root.join(".shale").join(SALT_FILE);
    let salt = crate::fsutil::read_small_to_string(&salt_path, 4096).map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit()));
    let old = std::mem::take(&mut data.settings.legacy_zammad);
    {
        let all = data.settings.other.entry("addons".to_string()).or_insert_with(|| Value::Object(Map::new()));
        let Some(all) = all.as_object_mut() else {
            report.problems.push("addons in the settings of this vault is not a table, so its Zammad state is not moved".to_string());
            data.settings.legacy_zammad = old;
            return report;
        };
        let mine = all.entry(ID.to_string()).or_insert_with(|| Value::Object(Map::new()));
        if let Some(mine) = mine.as_object_mut() {
            if !old.sync_device.is_empty() {
                mine.entry("sync-device".to_string()).or_insert_with(|| json!(old.sync_device));
            }
            if old.last_sync != 0 {
                mine.entry("last-sync".to_string()).or_insert_with(|| json!(old.last_sync));
            }
            if let Some(salt) = &salt {
                mine.entry("salt".to_string()).or_insert_with(|| json!(salt));
            }
        }
    }
    data.settings.addon_grants.entry(ID.to_string()).or_default();
    if let Err(e) = data.save() {
        report.problems.push(format!("the Zammad state of this vault could not be moved: {e}"));
        data.reload_settings();
        return report;
    }
    // (the salt file goes only when the settings read back with it)
    if salt.is_some() {
        let (back, _) = VaultData::load(root);
        let kept = back.settings.other.get("addons").and_then(|a| a.get(ID)).and_then(|m| m.get("salt")).is_some();
        if kept {
            // under the vault's lock, tried once; busy, the old file stays (its value is in the settings already)
            if let Some(_held) = TreeLock::for_vault(root).try_hold() {
                let _ = std::fs::remove_file(&salt_path);
            }
        } else {
            report.problems.push("the salt of the pseudonyms of this vault did not read back from its settings, so the old file stays".to_string());
        }
    }
    report.changed = true;
    report
}
