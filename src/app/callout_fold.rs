//! Folding a callout in the reading view writes the fold mark into the note (EDIT-159).

use super::ShaleApp;
use crate::callout::{model::set_mark, Fold};
use std::path::Path;

/// The hint when the mark could not be written: the callout folds in the view only.
pub const NOT_SAVED: &str = "The fold was not saved: this note cannot be changed.";

impl ShaleApp {
    /// Write the fold mark `to` at byte `offset` of the note `rel`: one character, one undo step of the
    /// note, saved like any edit (DATA-003). A note that cannot be written (it could not be read, or
    /// has a conflict copy that is not settled) is left as it is and the hint says so.
    pub fn fold_callout(&mut self, rel: &Path, offset: usize, to: Fold) {
        let unreadable = self.notes.get(rel).is_some_and(|d| d.unreadable.is_some());
        let conflict = self.vault.as_ref().is_some_and(|v| super::conflict::notice(v, rel).is_some());
        if unreadable || conflict {
            self.toast(NOT_SAVED);
            return;
        }
        let shown = self.notes.get(rel).map(|d| d.text.clone()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(rel).map(|n| n.text.clone())));
        let Some(shown) = shown else { return };
        self.edit_note_text(rel, &shown, |text| {
            let mut changed = text.to_string();
            set_mark(&mut changed, offset, to).then_some(changed)
        });
    }

    /// "Add person" at the attendee list whose head line holds byte `offset` of `rel` (EDIT-468): the note goes to its editor, at
    /// that line, and the list of people opens there; the pick is written by the editor, as one step of undo.
    pub fn add_attendee(&mut self, rel: &Path, offset: usize) {
        let Some(text) = self.notes.get(rel).map(|d| d.text.clone()) else { return };
        let line = text.as_bytes().iter().take(offset).filter(|b| **b == b'\n').count();
        self.goto_line(rel, line);
        if let Some(tab) = self.tabbar.tabs.get_mut(self.tabbar.active) {
            tab.editor.open_attendee_list(offset);
        }
    }
}
