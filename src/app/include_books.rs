//! The box "Include the books of their own as parts" of the export dialog writes its answer into the book's top folder note
//! (BOOK-026, #781): `print-include-books: true`, removed again when the box goes back to its default. So the numbers on the
//! screen (BOOK-025) and the next export always say the same.

use super::ShaleApp;
use crate::note_props;
use crate::pdf::export_dialog::ExportDialog;
use crate::properties::Value;
use crate::vault::{rel_to_string, Saved, Stamp};
use std::path::Path;

/// The property the box writes.
pub(crate) const KEY: &str = "print-include-books";

impl ShaleApp {
    /// What the boxes of a folder's or book note's export dialog asked for in the frame: the box "Include the books of their own" is written into the
    /// top folder note (BOOK-026), the box "Only this note" makes the dialog again as the other kind (BOOK-030).
    pub(crate) fn book_dialog_asks(&mut self, d: &mut ExportDialog) {
        if let Some(on) = d.include_books_asked.take() {
            self.write_include_books(d, on);
        }
        if let Some(only) = d.only_note_asked.take() {
            self.switch_book_note(d, only);
        }
        if let Some(note) = d.folder_note_asked.take() {
            self.mark_folder_note(d, &note);
        }
        if d.book.as_mut().is_some_and(|b| std::mem::take(&mut b.save_order_asked)) {
            self.save_book_order(d);
        }
    }

    /// The box of `d` was set to `on`: write it into the top folder note of the folder being exported. When the note cannot be
    /// saved, nothing changes: the box goes back and a message says why.
    pub(crate) fn write_include_books(&mut self, d: &mut ExportDialog, on: bool) {
        let Some(note) = d.book.as_ref().and_then(|b| b.plan.as_ref().ok()).and_then(|p| p.note.clone()) else { return };
        if let Err(why) = self.set_note_property_checked(&note, KEY, on.then_some("true")) {
            d.opts.include_books = !on;
            self.toast(why);
        }
    }

    /// The note `rel` with the property `key` set to `value`, or without it for `None`; the rest of its text stays as it is. An
    /// open buffer is changed and saved as the editor saves it, a note without one through [`crate::vault::Vault::save_checked`]
    /// (DATA-003): a file that another program changed in between is not overwritten.
    pub(crate) fn set_note_property_checked(&mut self, rel: &Path, key: &str, value: Option<&str>) -> Result<(), String> {
        self.set_note_value_checked(rel, key, value.map(|v| Value::Raw(v.to_string())).as_ref())
    }

    /// [`Self::set_note_property_checked`] for a value of any kind: the front matter writer keeps the other properties, and a list
    /// that is written as a block stays one.
    pub(crate) fn set_note_value_checked(&mut self, rel: &Path, key: &str, value: Option<&Value>) -> Result<(), String> {
        // an open note waits for the lock as it always did; a closed note, which was written without a lock before, only tries it once, so the window waits no longer than before (SYNC-013, SYNC-145)
        let tree = if self.notes.contains_key(rel) { self.hold_sync_tree() } else { self.try_hold_sync_tree() };
        let Some(tree) = tree else { return Err("The sync is still changing files in the vault; try again in a moment, so the choice is not kept".to_string()) };
        self.set_note_value_held(&tree, rel, key, value)
    }

    /// [`Self::set_note_value_checked`] for a caller that has the lock on the vault's files already (`tree`): it takes none (#1540, SYNC-145).
    pub(crate) fn set_note_value_held(&mut self, tree: &crate::git::TreeGuard, rel: &Path, key: &str, value: Option<&Value>) -> Result<(), String> {
        let name = rel_to_string(rel);
        let change = |text: &str| match value {
            Some(v) => crate::properties::write(text, key, v),
            None => note_props::remove_property(text, key),
        };
        if let Some(doc) = self.notes.get(rel) {
            if doc.unreadable.is_some() {
                return Err(format!("“{name}” could not be read, so it is not changed"));
            }
            let (seen, was_dirty, was_error) = (doc.text.clone(), doc.dirty, doc.save_error.clone());
            if let Err(why) = self.edit_note_text_held(tree, rel, &seen, |t| Some(change(t))) {
                return Err(format!("{why}, so the choice is not kept"));
            }
            // a note that could not be saved goes back to what it was: the choice is kept nowhere. What was typed before stays unsaved as it was (#1372, DATA-009)
            if self.notes.get(rel).is_some_and(|d| d.dirty && d.text != seen) {
                if let Some(doc) = self.notes.get_mut(rel) {
                    doc.text = seen.clone().into();
                    doc.dirty = was_dirty;
                    doc.save_error = was_error;
                }
                if let Some(v) = self.vault.as_mut() {
                    v.set_note_text(rel, &seen);
                }
                return Err(format!("“{name}” could not be saved, so the choice is not kept"));
            }
            return Ok(());
        }
        let Some(v) = self.vault.as_mut() else { return Err("No vault is open".into()) };
        // read as the vault reads a note: the text has no byte order mark, and the stamp is over that text (#1479)
        let (text, _) = crate::vault::read_note_file(&v.abs(rel)).map_err(|_| format!("“{name}” is not readable text, so it is not changed"))?;
        let new = change(&text);
        if new == text {
            return Ok(());
        }
        match v.save_checked(tree, rel, &new, Stamp::of(&text)) {
            Ok(Saved::Written(_)) => Ok(()),
            Ok(Saved::Conflict { copy, .. }) => Err(format!("“{name}” was changed by another program, so it is not changed; the choice is in “{}”", rel_to_string(&copy))),
            Err(e) => Err(format!("Could not change “{name}”: {e}")),
        }
    }
}
