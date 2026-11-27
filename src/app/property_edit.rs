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

impl ShaleApp {
    /// Set the property `key` of the note `rel` to `value`: one undo step of the note, `modified:` stamped, saved
    /// like any edit (DATA-003). A note that cannot be written (it could not be read, or has a conflict copy that
    /// is not settled) is left as it is and the hint says so.
    pub fn set_property(&mut self, rel: &Path, key: &str, value: &Value) {
        let unreadable = self.notes.get(rel).is_some_and(|d| d.unreadable.is_some());
        let conflict = self.vault.as_ref().is_some_and(|v| super::conflict::notice(v, rel).is_some());
        if unreadable || conflict {
            self.toast(NOT_SAVED);
            return;
        }
        let shown = self.notes.get(rel).map(|d| d.text.clone()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(rel).map(|n| n.text.clone())));
        let Some(shown) = shown else { return };
        let now = crate::calendar::time::now();
        self.edit_note_text(rel, &shown, |text| changed(text, key, value, now));
    }
}
