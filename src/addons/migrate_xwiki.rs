//! The move of an existing vault from the built-in XWiki export to the add-on (EXT-141, #1146): automatic, once, safe to repeat. It runs when a vault is
//! opened ([`run_vault`]) and takes over, in this order: the `xwiki` block of `.shale/settings.json` becomes the settings of the sink `xwiki/push`
//! (`sinks.xwiki.push`: the same keys `enabled`, `url`, `wiki`, `home`, `space`, `login`, `user` and `rules`; a vault whose target was left empty gets the
//! vault's name as its space, which the built-in export used as its default and the add-on, which does not know the name of the vault, no longer does);
//! the password and the session cookie move from the keyring entries `shale-xwiki` and `shale-xwiki-cookie` to `shale-addon/xwiki/push/password` and
//! `.../cookie` (the new entry is written and read back, and only then the old one is cleared, EXT-049); `.shale/xwiki-state.json` is taken as the first
//! state of the sink (EXT-138) and `.shale/xwiki-status.json` as its status, both copied, read back and **left where they are**. Only when every part is
//! done is the old block removed from the settings, so a start after a half-done move finishes the rest. A block that is there next to a sink block that
//! the person made is never read: the new settings win. The notes are never touched.

use crate::sinks::{settings, writeback};
use crate::vault_state::{PublishSettings, VaultData};
use serde_json::{Map, Value};
use std::path::Path;

/// The add-on's id and the id of its sink.
pub const ID: &str = "xwiki";
pub const SINK: &str = "push";
/// The old keyring entries: the app of their triple.
const OLD_PASSWORD_APP: &str = "shale-xwiki";
const OLD_COOKIE_APP: &str = "shale-xwiki-cookie";
/// The account name of the one cookie line an address had in the old keyring entry.
const OLD_COOKIE_ACCOUNT: &str = "session";
/// The old files below `.shale/`.
const OLD_STATE: &str = "xwiki-state.json";
const OLD_STATUS: &str = "xwiki-status.json";
/// The old key of the settings.
const OLD_BLOCK: &str = "xwiki";

/// What a run of the move did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The settings of the vault changed (they are saved here already).
    pub changed: bool,
    /// What could not be moved yet, in words; it is tried again at the next opening.
    pub problems: Vec<String>,
}

fn text(m: &Map<String, Value>, key: &str) -> String {
    m.get(key).and_then(Value::as_str).unwrap_or_default().trim().to_string()
}

/// Whether the name is a clean name of a page (no character of a reference of the XWiki, no control character): the name of the vault may be the target.
fn page_name_ok(name: &str) -> bool {
    !name.is_empty() && name.trim() == name && name.chars().count() <= 250 && !name.chars().any(|c| c.is_control() || ".:\\/@^%?#\"'<>|*;&[]{}".contains(c))
}

/// The settings of the sink as the old block said them: the keys the add-on's schema has, and the rules the host keeps.
fn sink_settings(old: &Map<String, Value>, root: &Path) -> settings::SinkSettings {
    let mut values = Map::new();
    for key in ["url", "wiki", "home", "space", "login", "user"] {
        let v = text(old, key);
        if !v.is_empty() {
            values.insert(key.to_string(), Value::String(v));
        }
    }
    if !values.contains_key("space") {
        // (the built-in export wrote below a space of the vault's name when the target was empty, XWIKI-002)
        if let Some(name) = root.file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| page_name_ok(n)) {
            values.insert("space".to_string(), Value::String(name));
        }
    }
    let rules: PublishSettings = old.get("rules").and_then(|r| serde_json::from_value(r.clone()).ok()).unwrap_or_default();
    settings::SinkSettings { enabled: old.get("enabled").and_then(Value::as_bool).unwrap_or(false), rules, all_confirmed: false, values }
}

/// Moves the password and the cookie of the address `url`. `Err` says why the old block stays for the next opening.
fn move_secrets(old: &Map<String, Value>) -> Result<(), String> {
    let url = text(old, "url").trim_end_matches('/').to_string();
    if url.is_empty() {
        return Ok(());
    }
    let user = text(old, "user");
    if !user.is_empty() {
        crate::secrets::move_legacy_addon_secret(ID, SINK, "password", OLD_PASSWORD_APP, &url, &user, "")?;
    }
    crate::secrets::move_legacy_addon_secret(ID, SINK, "cookie", OLD_COOKIE_APP, &url, OLD_COOKIE_ACCOUNT, "")
}

/// Copies the old file `old` of `.shale/` to `new` when `new` is not there; the old one stays. Whether the new one is there now, read back the same.
fn take_file(root: &Path, old: &Path, new: &Path, problems: &mut Vec<String>) -> bool {
    if !old.is_file() || new.exists() {
        return new.exists() || !old.is_file();
    }
    let Ok(bytes) = crate::fsutil::read(old) else {
        problems.push(format!("{} could not be read", old.display()));
        return false;
    };
    let written = crate::vault::write_path(root, new).map_err(|e| e.to_string()).and_then(|p| {
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        crate::fsutil::write_atomic(&p, &bytes).map_err(|e| e.to_string())
    });
    match written {
        Ok(()) if crate::fsutil::read(new).ok().as_deref() == Some(bytes.as_slice()) => true,
        Ok(()) => {
            problems.push(format!("the copy of {} did not read back the same", old.display()));
            false
        }
        Err(e) => {
            problems.push(format!("{} could not be copied: {e}", old.display()));
            false
        }
    }
}

/// Whether there is something of the built-in export to move in this vault.
fn is_old(root: &Path, data: &VaultData) -> bool {
    let shale = root.join(".shale");
    let (state, status) = (writeback::state_path(root, ID, SINK), writeback::status_path(root, ID, SINK));
    data.settings.other.contains_key(OLD_BLOCK) || (shale.join(OLD_STATE).is_file() && !state.exists()) || (shale.join(OLD_STATUS).is_file() && !status.exists())
}

/// The move of one vault (see the module), when it is opened. What stays undone is told.
pub fn run_vault(root: &Path, data: &mut VaultData) -> Report {
    let mut report = Report::default();
    if root.as_os_str().is_empty() || !is_old(root, data) {
        return report;
    }
    if !data.settings_writable() {
        report.problems.push("the settings of this vault were written by a newer Shale, so its XWiki export is not moved".to_string());
        return report;
    }
    let old = data.settings.other.get(OLD_BLOCK).and_then(Value::as_object).cloned();
    let mut done = true;
    if let Some(old) = &old {
        // (a block of the sink that is there already, made by the person or by a first run that stopped halfway, is left as it is)
        let made = data.settings.other.get("sinks").and_then(|s| s.get(ID)).and_then(|a| a.get(SINK)).is_some();
        if !made {
            settings::write(&mut data.settings, ID, SINK, &sink_settings(old, root));
        }
        if let Err(why) = move_secrets(old) {
            report.problems.push(format!("{why}; Shale tries again the next time the vault is opened"));
            done = false;
        }
    }
    let shale = root.join(".shale");
    done &= take_file(root, &shale.join(OLD_STATE), &writeback::state_path(root, ID, SINK), &mut report.problems);
    done &= take_file(root, &shale.join(OLD_STATUS), &writeback::status_path(root, ID, SINK), &mut report.problems);
    if done && old.is_some() {
        data.settings.other.remove(OLD_BLOCK);
    }
    report.changed = old.is_some();
    if report.changed {
        if let Err(e) = data.save() {
            report.problems.push(format!("the settings of the XWiki export could not be moved: {e}"));
            data.reload_settings();
            report.changed = false;
        }
    }
    report
}

#[cfg(test)]
#[path = "migrate_xwiki_tests.rs"]
mod tests;
