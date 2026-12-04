//! The two global source settings, the chat archive folder and the web clipper's clip folder (ADDON-039, #1015).
//!
//! Before the addons folder (#890) both named a vault-relative folder; now both are **relative to the addons folder** of
//! the vault. They are global and the move of existing vaults runs per vault, so they are converted **once, at the first start
//! of a Shale that has this** (version 4 of the settings file, CFG-004), independent of any vault, and are never read as an old
//! vault folder again: a vault not moved yet finds its old chat and clip notes by their type ([`super::migrate`]).

use crate::gitsync::ignore::clean_folder;
use serde_json::{Map, Value};

/// An old vault-relative `value` as a folder below the addons folder: the last folder name of it (`Archive/Chat` is `Chat`,
/// ADDON-021). A value that is no usable folder (empty, with `..`, absolute) is left as it is: the checks on use refuse it (ADDON-006).
pub fn addons_relative(value: &str) -> String {
    match clean_folder(value) {
        Some(folder) => folder.rsplit('/').next().unwrap_or(&folder).to_string(),
        None => value.to_string(),
    }
}

/// Migration 3 → 4 of the settings file (ADDON-039): `chat_archive_folder` and `clipper.folder` become the last folder name
/// of their old value. It runs once, because the file then says version 4.
pub fn convert_json(json: &mut Map<String, Value>) {
    if let Some(Value::String(chat)) = json.get_mut("chat_archive_folder") {
        let converted = addons_relative(chat);
        *chat = converted;
    }
    if let Some(Value::String(clips)) = json.get_mut("clipper").and_then(Value::as_object_mut).and_then(|c| c.get_mut("folder")) {
        let converted = addons_relative(clips);
        *clips = converted;
    }
}
