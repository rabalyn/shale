//! The banner of a note (`.md`) that is not UTF-8 (DATA-008, EDIT-315, ADR-0079): the note is read and edited as the single-byte set it is in and
//! written back in it by the vault's write path, whoever writes it; the banner names the encoding and asks whether to **convert it to UTF-8**
//! (the original goes to the trash) or to keep it. UTF-8 stays the default for every new file.

use super::ui::ask_convert_utf8;
use crate::app::ShaleApp;
use crate::vault::rel_to_string;
use eframe::egui::{RichText, Ui};
use std::path::Path;

impl ShaleApp {
    /// The reason a save of the note `rel` was refused (a character that the encoding cannot hold, a NUL character, with its line), for every note; and for a
    /// note that is not UTF-8 the banner with the question. Does what the answer says.
    pub(crate) fn note_encoding_bar(&mut self, ui: &mut Ui, rel: &Path) {
        if let Some(why) = self.notes.get(rel).and_then(|d| d.save_error.as_deref()) {
            ui.label(RichText::new(why).small().color(crate::theme::palette().link_missing));
        }
        self.unplaced_bar(ui, rel);
        let Some(set) = self.vault.as_ref().and_then(|v| v.note_charset(rel)) else { return };
        let key = rel_to_string(rel);
        if self.vdata.state.keep_encoding.contains(&key) {
            return;
        }
        match ask_convert_utf8(ui, "note", set.name(), true) {
            Some(true) => self.convert_note_to_utf8(rel),
            Some(false) => {
                self.vdata.state.keep_encoding.push(key);
                if let Err(e) = self.vdata.save() {
                    self.toast(e);
                }
            }
            None => {}
        }
    }

    /// Convert the note `rel` to UTF-8 on the person's click: the buffer is written as UTF-8 through the safe write, and the original
    /// bytes are kept in the trash first. Nothing is written when the file changed on disk since the note was opened.
    pub(crate) fn convert_note_to_utf8(&mut self, rel: &Path) {
        let Some(tree) = self.hold_sync_tree() else { return };
        let (Some(v), Some(doc)) = (self.vault.as_mut(), self.notes.get_mut(rel)) else { return };
        let name = rel_to_string(rel);
        let text = doc.text.to_string();
        match v.convert_note_to_utf8(&tree, rel, &text, doc.base) {
            Ok(kept) => {
                (doc.base, doc.dirty, doc.save_error) = (crate::vault::Stamp::of(&text), false, None);
                doc.retry.clear();
                // the note was written: the history keeps a version of it like of any save (SYNC-033)
                self.history.note_saved(rel);
                self.toast_note(format!("Converted “{name}” to UTF-8. The original is kept as “{}” in the trash", rel_to_string(&kept)), rel.to_path_buf());
            }
            Err(e) => self.toast_note(format!("“{name}” was not converted: {e}, so nothing was written"), rel.to_path_buf()),
        }
    }
}
