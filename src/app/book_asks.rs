//! What the export dialog of a folder or of a note asks the window to write into the vault about its book (#1294, #1296):
//! `folder-note: true` into a note that is not its folder's note (BOOK-034), and the reading order into the `order:` of the folder's
//! note, or of a new one (BOOK-038).

use super::ShaleApp;
use crate::pdf::book;
use crate::pdf::book_dialog::{BookExport, OrderSave};
use crate::pdf::export_dialog::ExportDialog;
use crate::properties::Value;
use crate::vault::{rel_to_string, Stamp};
use std::path::{Path, PathBuf};

/// The property that makes a note the note of its folder (BOOK-002).
const FOLDER_NOTE: &str = "folder-note";
/// The property that holds the reading order (BOOK-003).
const ORDER: &str = "order";

impl ShaleApp {
    /// The button of a warning was pressed: the note `note` gets `folder-note: true` (BOOK-034). The dialog is made again, so the
    /// folder's book, its order and its warnings are those of the new folder note.
    pub(crate) fn mark_folder_note(&mut self, d: &mut ExportDialog, note: &Path) {
        if let Err(why) = self.set_note_property_checked(note, FOLDER_NOTE, Some("true")) {
            return self.toast(why);
        }
        let engine = d.engine;
        let rebuilt = match (&d.book, d.note_book.clone()) {
            (Some(b), Some(nb)) if !b.board => self.book_note_dialog(nb.book, false),
            (Some(b), None) if !b.board => self.folder_export_dialog(&b.folder.clone()),
            (Some(_), _) => None,
            (None, _) => self.vault.as_ref().and_then(|v| book::book_of_note(v, &d.rel)).and_then(|b| self.book_note_dialog(b, false)).or_else(|| self.note_export_dialog(&d.rel.clone())),
        };
        if let Some(mut new) = rebuilt {
            new.engine = engine;
            new.opts = d.opts.clone();
            new.path = std::mem::take(&mut d.path);
            *d = new;
        }
    }

    /// "Save as the folder's order" was pressed: every folder whose order was moved gets it in its folder note's `order:`, a folder
    /// without a note a new one named like it (BOOK-038). Nothing is left half done on a note that cannot be written: the message says
    /// which, and the dialog keeps the order.
    pub(crate) fn save_book_order(&mut self, d: &mut ExportDialog) {
        let Some(saves) = d.book.as_ref().map(|b| b.order_saves(d.opts.include_books)) else { return };
        for save in saves {
            if let Err(why) = self.write_order(&save) {
                return self.toast(why);
            }
        }
        // the folders say the new order now: the dialog shows it as its own, with the warnings that follow
        let Some(v) = self.vault.as_ref() else { return };
        let Some(folder) = d.book.as_ref().map(|b| b.folder.clone()) else { return };
        let busy = d.busy().clone();
        d.book = Some(Box::new(BookExport::new(v, &folder, &busy)));
        d.book_warnings = book::warnings(v, &folder, None);
    }

    /// The order of one folder written: into its folder note, or into a note made for it.
    fn write_order(&mut self, save: &OrderSave) -> Result<(), String> {
        let value = Value::List(save.names.clone());
        if let Some(note) = &save.note {
            return self.set_note_value_checked(note, ORDER, Some(&value));
        }
        // a note made for the folder is a new file in the vault: the window only tries the lock (SYNC-152); busy, nothing is made and the order stays to be saved again
        let tree = self.try_hold_sync_tree().ok_or_else(|| crate::i18n::tr("templates-tree-busy"))?;
        let v = self.vault.as_mut().ok_or("No vault is open")?;
        let name = save.dir.file_name().or_else(|| v.root.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Vault".to_string());
        let rel: PathBuf = save.dir.join(format!("{name}.md"));
        let text = crate::properties::write("", ORDER, &value);
        let saved = v.save_checked(&tree, &rel, &text, Stamp::of_bytes(&[]));
        drop(tree);
        match saved {
            Ok(crate::vault::Saved::Written(_)) => {
                v.rescan();
                Ok(())
            }
            Ok(crate::vault::Saved::Conflict { .. }) => Err(format!("“{}” exists already, so it is not changed", rel_to_string(&rel))),
            Err(e) => Err(format!("Could not make “{}”: {e}", rel_to_string(&rel))),
        }
    }
}
