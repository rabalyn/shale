//! The vault's `requires` list and "needs add-on X" (EXT-088, EXT-029, ADR-0056 decision 9): a vault records the add-ons it
//! uses, so another device of the person offers them; where one is missing or switched off the vault says so with a button
//! and loses nothing (its notes are plain Markdown). Nothing installs or switches on without a click.

use super::page::title_of;
use crate::vault_state::VaultSettings;

/// Adds add-on `id` to the vault's `requires` list, which stays sorted and has no id twice; whether the list changed (then the
/// settings are saved).
pub fn record(settings: &mut VaultSettings, id: &str) -> bool {
    if settings.requires.iter().any(|r| r == id) {
        return false;
    }
    settings.requires.push(id.to_string());
    settings.requires.sort();
    true
}

/// What the person can do about a needed add-on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fix {
    /// It is installed and switched off: a button switches it on.
    Enable,
    /// It is not here and this system cannot get it (why, in words).
    Unavailable(String),
}

/// An add-on the open vault needs and cannot use right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needs {
    pub id: String,
    pub name: String,
    pub fix: Fix,
}

impl Needs {
    /// The note, in words.
    pub fn text(&self) -> String {
        match &self.fix {
            Fix::Enable => format!("This vault needs the add-on {}, which is switched off.", self.name),
            Fix::Unavailable(why) => format!("This vault needs the add-on {}, which is not installed. {why}", self.name),
        }
    }
}

/// The add-ons of `required` (the vault's list and what its saved tabs asked for) that are not usable: one that is not
/// among the `installed` ids gets [`Fix::Unavailable`] with `why_not`, one that is installed but not in `enabled` gets
/// [`Fix::Enable`]. In the order of `required`, no id twice.
pub fn needs<'a>(required: impl IntoIterator<Item = &'a str>, installed: &[String], enabled: &[String], why_not: &str) -> Vec<Needs> {
    let mut seen: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    for id in required {
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        let fix = if !installed.iter().any(|i| i == id) {
            Fix::Unavailable(why_not.to_string())
        } else if !enabled.iter().any(|e| e == id) {
            Fix::Enable
        } else {
            continue;
        };
        out.push(Needs { id: id.to_string(), name: title_of(id), fix });
    }
    out
}

/// The one notice when a vault opens that needs add-ons it cannot use, or none when it needs nothing (EXT-029).
pub fn notice(needs: &[Needs]) -> Option<String> {
    match needs {
        [] => None,
        [one] => Some(format!("{} Settings → Add-ons has what you can do about it.", one.text())),
        many => {
            let names: Vec<&str> = many.iter().map(|n| n.name.as_str()).collect();
            Some(format!("This vault needs the add-ons {}, which are switched off or not installed. Settings → Add-ons has what you can do about it.", names.join(", ")))
        }
    }
}
