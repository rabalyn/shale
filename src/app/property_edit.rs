//! Editing a property in the card of the front matter writes it into the note (EDIT-180, ADR-0051).

use super::ShaleApp;
use crate::properties::{self, Value};
use std::path::Path;

/// The hint when the property could not be written.
pub const NOT_SAVED: &str = "The property was not saved: this note cannot be changed.";

/// `text` with `key` set to `value` and `modified:` set to now (VAULT-046: a change of the front matter alone does not
/// move it, a card edit is an edit of the note and does, EDIT-180). `None` when the value was the one the note has.
pub(crate) fn changed(text: &str, key: &str, value: &Value, now: i64) -> Option<String> {
    let new = properties::write(text, key, value);
    if new == text {
        return None;
    }
    if key.trim().eq_ignore_ascii_case("modified") {
        return Some(new);
    }
    Some(crate::note_props::set_property(&new, "modified", &crate::note_props::format_timestamp(now)))
}

/// `text` without the property `key` and with `modified:` set to now (EDIT-182); `None` when the note has no such property.
pub(crate) fn removed(text: &str, key: &str, now: i64) -> Option<String> {
    let new = crate::note_props::remove_property(text, key);
    (new != text).then(|| crate::note_props::set_property(&new, "modified", &crate::note_props::format_timestamp(now)))
}

impl ShaleApp {
    /// The person's decision about the possible matches of the Zammad contact `rel` with the own address book (ZAM-064):
    /// Confirm makes the link `manual`, Reject writes `own-contact: none`; a run of the sync never changes either (ZAM-065).
    /// One undo step of the note, saved like any edit; `modified:` is not touched, the note is the sync's.
    pub fn match_contact(&mut self, rel: &Path, decision: &crate::contacts::matching::Decision) {
        if !self.property_writable(rel) {
            return;
        }
        let shown = self.notes.get(rel).map(|d| d.text.clone()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(rel).map(|n| n.text.clone())));
        let Some(shown) = shown else { return };
        self.edit_note_text(rel, &shown, |text| Some(crate::contacts::matching::decide(text, decision)));
    }

    /// Take the property `key` out of the note `rel`, as [`ShaleApp::set_property`] changes one (EDIT-182).
    pub fn remove_property(&mut self, rel: &Path, key: &str) {
        if !self.property_writable(rel) {
            return;
        }
        let shown = self.notes.get(rel).map(|d| d.text.clone()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(rel).map(|n| n.text.clone())));
        let Some(shown) = shown else { return };
        let now = crate::time::now();
        self.edit_note_text(rel, &shown, |text| removed(text, key, now));
    }

    /// Add the property `key` to the note `rel` with no value (a box not ticked, an empty list), of the type `ty`: a
    /// type that the empty value does not show is declared in the vault's settings (EDIT-182, EDIT-183). A name that
    /// is no name, or is in the note already (case ignored), changes nothing.
    pub fn add_property(&mut self, rel: &Path, key: &str, ty: crate::properties::PropType) {
        use crate::properties::{infer, valid_name, PropType, Value};
        let text = self.notes.get(rel).map(|d| d.text.clone()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(rel).map(|n| n.text.clone())));
        let Some(text) = text else { return };
        let present: Vec<String> = crate::markdown::front_matter_entries(&text).into_iter().map(|(k, _, _)| k).collect();
        let name = key.trim();
        if !valid_name(name, &present.iter().map(String::as_str).collect::<Vec<_>>()) || !self.property_writable(rel) {
            return;
        }
        let (value, shown, plain) = match ty {
            PropType::Checkbox => (Value::Checkbox(false), vec!["false".to_string()], true),
            PropType::List => (Value::List(vec![]), vec![], false),
            _ => (Value::Raw(String::new()), vec![], true),
        };
        let declared = self.vault.as_ref().and_then(|v| v.prop_types.get(name));
        if declared != Some(ty) && infer(name, &shown, plain) != ty {
            self.declare_type(name, ty);
        }
        self.set_property(rel, name, &value);
    }

    /// The type button of a row (EDIT-182): declare the type of `key` (EDIT-183) and write the value of the note `rel` as
    /// that type where this loses nothing ([`properties::convert`]: `3` a number, `yes` a checkbox, one value a list of
    /// one, an ISO date a date); a value that does not read as the type stays as written and the row says so. One undo
    /// step of the note, `modified:` stamped as for every card edit. A name that `types.json` types is not changed.
    pub fn set_property_type(&mut self, rel: &Path, key: &str, ty: crate::properties::PropType) {
        self.declare_type(key, ty);
        if self.vault.as_ref().is_some_and(|v| v.prop_types.by_obsidian(key)) {
            return;
        }
        let text = self.notes.get(rel).map(|d| d.text.clone()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(rel).map(|n| n.text.clone())));
        let Some(text) = text else { return };
        let Some((name, values, plain)) = crate::markdown::front_matter_entries(&text).into_iter().find(|(k, _, _)| k.trim().eq_ignore_ascii_case(key.trim())) else { return };
        if let properties::Conversion::To(value) = properties::convert(&values, plain, ty) {
            self.set_property(rel, &name, &value);
        }
    }

    /// Declare the type of a property name in the vault's settings (EDIT-183). A name that `.obsidian/types.json` types is
    /// left as it is, and the user is told.
    pub fn declare_type(&mut self, key: &str, ty: crate::properties::PropType) {
        let name = key.trim().to_lowercase();
        if name.is_empty() {
            return;
        }
        if self.vault.as_ref().is_some_and(|v| v.prop_types.by_obsidian(&name)) {
            self.toast(format!("“{name}” is typed by .obsidian/types.json: Shale does not change that file"));
            return;
        }
        if self.vdata.settings.property_types.get(&name).map(String::as_str) == Some(ty.name()) {
            return;
        }
        self.vdata.settings.property_types.insert(name, ty.name().to_string());
        if let Some(v) = self.vault.as_mut() {
            v.prop_types.set_own(&self.vdata.settings.property_types);
        }
        if let Err(e) = self.vdata.save() {
            self.toast(e);
        }
    }

    /// Whether the note can be written; the hint when it cannot.
    fn property_writable(&mut self, rel: &Path) -> bool {
        let unreadable = self.notes.get(rel).is_some_and(|d| d.unreadable.is_some());
        let conflict = self.vault.as_ref().is_some_and(|v| super::conflict::notice(v, rel).is_some());
        if unreadable || conflict {
            self.toast(NOT_SAVED);
        }
        !(unreadable || conflict)
    }

    /// Set the property `key` of the note `rel` to `value`: one undo step of the note, `modified:` stamped, saved
    /// like any edit (DATA-003). A note that cannot be written (it could not be read, or has a conflict copy that
    /// is not settled) is left as it is and the hint says so.
    pub fn set_property(&mut self, rel: &Path, key: &str, value: &Value) {
        if !self.property_writable(rel) {
            return;
        }
        let shown = self.notes.get(rel).map(|d| d.text.clone()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(rel).map(|n| n.text.clone())));
        let Some(shown) = shown else { return };
        let now = crate::time::now();
        self.edit_note_text(rel, &shown, |text| changed(text, key, value, now));
    }
}
