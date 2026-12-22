//! Setting and unsetting a favourite repository (FRG-294, #1568): the account's `repos` value in the settings, written through the checked settings write. The view of step 2
//! calls [`ShaleApp::set_forge_favourite`]; until then the module is built for the tests only (its `mod` line says so).

use super::ShaleApp;
use crate::forge::ADDON;
use serde_json::{json, Value};

const READ_ONLY: &str = "the settings file of this computer cannot be written";

/// The `repos` value with `repo` in it or without it, in the form it was in (rows of `{"name"}` with what else they hold, names, or one text); none when nothing changes.
/// A value that was not there becomes rows, the form the account's settings page writes.
pub(super) fn with_favourite(value: Option<&Value>, repo: &str, on: bool) -> Option<Value> {
    let is = |name: &str| name.trim().eq_ignore_ascii_case(repo);
    match value {
        Some(Value::String(text)) => {
            let names = || text.split(|c: char| c == ',' || c.is_whitespace()).filter(|n| !n.is_empty());
            if names().any(is) == on {
                return None;
            }
            let mut kept: Vec<&str> = names().filter(|n| !is(n)).collect();
            if on {
                kept.push(repo);
            }
            Some(Value::String(kept.join(if text.contains(',') { ", " } else { "\n" })))
        }
        other => {
            let mut rows = other.and_then(Value::as_array).cloned().unwrap_or_default();
            let named = |row: &Value| row.get("name").and_then(Value::as_str).or_else(|| row.as_str()).is_some_and(is);
            if rows.iter().any(named) == on {
                return None;
            }
            if on {
                let plain = rows.first().is_some_and(Value::is_string);
                rows.push(if plain { json!(repo) } else { json!({ "name": repo }) });
            } else {
                rows.retain(|row| !named(row));
            }
            Some(Value::Array(rows))
        }
    }
}

impl ShaleApp {
    /// Makes `repo` of `account` a favourite, or takes it off. It is done when this returns: the settings file holds it, or the favourite is as it was and the person was told.
    /// A change another program made to the file is taken in first (#1534). The add-on keeps running: it is told the account's settings.
    pub(crate) fn set_forge_favourite(&mut self, account: &str, repo: &str, on: bool) -> bool {
        if self.forge.demo {
            let mut entries: Vec<_> = self.forge.accounts.iter().map(|a| a.entry.clone()).collect();
            let Some(e) = entries.iter_mut().find(|e| e.id == account) else { return false };
            e.repos.retain(|r| !r.eq_ignore_ascii_case(repo));
            if on {
                e.repos.push(repo.to_string());
            }
            self.forge.sync_accounts(&entries);
            return true;
        }
        self.check_settings_file();
        let refused = |app: &mut ShaleApp, why: String| {
            app.toast(format!("The favourite {repo} was not changed: {why}"));
            false
        };
        if self.cfg.read_only {
            return refused(self, READ_ONLY.to_string());
        }
        let Some(mut entry) = crate::extension::accounts::model::read(&self.cfg.addons, ADDON).into_iter().find(|a| a.id == account) else { return false };
        let before = entry.values.get("repos").cloned();
        let Some(after) = with_favourite(before.as_ref(), repo, on) else { return true };
        entry.values.insert("repos".into(), after.clone());
        crate::extension::accounts::model::upsert(&mut self.cfg.addons, ADDON, entry);
        let saved = if self.keeps_config_file() { self.save_settings_merged() } else { Ok(()) };
        if saved.is_err() || self.cfg.read_only {
            // nothing was written: the favourite is as it was, unless another change arrived meanwhile
            if let Some(mut entry) = crate::extension::accounts::model::read(&self.cfg.addons, ADDON).into_iter().find(|a| a.id == account) {
                if entry.values.get("repos") == Some(&after) {
                    match before {
                        Some(v) => entry.values.insert("repos".into(), v),
                        None => entry.values.remove("repos"),
                    };
                    crate::extension::accounts::model::upsert(&mut self.cfg.addons, ADDON, entry);
                }
            }
            return refused(self, saved.err().unwrap_or_else(|| READ_ONLY.to_string()));
        }
        self.settings_file_written();
        self.forge_records();
        let entries = super::forge::forge_accounts(&self.cfg.addons);
        self.forge.sync_accounts(&entries);
        true
    }
}

#[cfg(test)]
#[path = "forge_favourite_tests.rs"]
mod tests;
