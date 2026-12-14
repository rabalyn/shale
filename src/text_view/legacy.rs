//! A note (`.md`) that is not valid UTF-8 (DATA-008, EDIT-308, ADR-0078): it stays read-only and never changes by itself, but its text
//! is shown as the single-byte set that fits it (`Charset::detect_single`), and a button **Convert to UTF-8** writes it as UTF-8 once the
//! person clicks it: the bytes are read again (a file that changed since the note was opened is not written), the original is kept in
//! the vault's trash, and the note is written through the safe write. This is the only way a non-UTF-8 note changes.

use super::file;
use crate::app::{NoteDoc, ShaleApp};
use crate::encoding::Charset;
use crate::vault::{rel_to_string, Saved, Stamp, Vault};
use eframe::egui::{self, RichText, Ui};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The text of a note that is not UTF-8, read in the set that fits it.
pub struct Legacy {
    pub charset: Charset,
    pub text: String,
    /// the bytes this text was made from: a conversion writes nothing when the file holds others by then
    pub stamp: Stamp,
}

/// The note file `abs` as a [`Legacy`]: not valid UTF-8, no NUL byte, not UTF-16, at most 2 MiB, and no control character that is not a
/// line end or a tab when read in the set that fits it (what is shown must be what is converted, SEC-069).
pub fn read(abs: &Path) -> Option<Legacy> {
    let mut bytes = Vec::new();
    crate::fsutil::open_read(abs).ok()?.take(file::MAX_BYTES as u64 + 1).read_to_end(&mut bytes).ok()?;
    let binary = bytes.len() > file::MAX_BYTES || bytes[..bytes.len().min(file::SNIFF_BYTES)].contains(&0) || bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]);
    if binary || std::str::from_utf8(&bytes).is_ok() {
        return None;
    }
    let charset = Charset::detect_single(&bytes);
    let text = charset.decode_single(&bytes);
    (!text.chars().any(|c| c != '\r' && file::is_inert_char(c))).then(|| Legacy { charset, text, stamp: Stamp::of_bytes(&bytes) })
}

/// The reading of the unreadable note `doc` at `abs`, made once for each time the note was loaded.
pub fn of<'a>(doc: &'a mut NoteDoc, abs: &Path) -> Option<&'a Legacy> {
    if doc.legacy.as_ref().map(|(loads, _)| *loads) != Some(doc.reloads) {
        doc.legacy = Some((doc.reloads, read(abs)));
    }
    doc.legacy.as_ref().and_then(|(_, l)| l.as_ref())
}

/// The notice, the button and the text of a note read as another set; whether the button was clicked.
pub fn show(ui: &mut Ui, legacy: &Legacy) -> bool {
    let name = legacy.charset.name();
    ui.label(RichText::new(format!("Shale reads this note as {name} (detected). The file itself is not changed.")).small().color(crate::theme::palette().muted));
    let clicked = ui.button(format!("Convert to UTF-8 (read as {name})")).on_hover_text("Writes the note as UTF-8 and keeps the original file in the trash").clicked();
    ui.add_space(8.0);
    ui.add(egui::Label::new(legacy.text.as_str()).selectable(true));
    clicked
}

/// Convert the note `rel`, read as `legacy`, to UTF-8: the bytes must be the ones the text was made from, the original goes to the
/// trash, then the text is written as UTF-8. The trash path of the original, or why nothing was written.
fn convert(v: &mut Vault, rel: &Path, legacy: &Legacy) -> Result<PathBuf, String> {
    let name = rel_to_string(rel);
    let bytes = crate::fsutil::read(v.abs(rel)).map_err(|e| format!("“{name}” could not be read again ({e}), so nothing was written"))?;
    if Stamp::of_bytes(&bytes) != legacy.stamp {
        return Err(format!("“{name}” was changed on disk since it was opened, so nothing was written. It is read again."));
    }
    let kept = v.trash_bytes(rel, &format!("original, {}", legacy.charset.name()), &bytes).map_err(|e| format!("the original of “{name}” could not be kept ({e}), so nothing was written"))?;
    match v.save_bytes_checked(rel, legacy.text.as_bytes(), legacy.stamp) {
        Ok(Saved::Written(_)) => Ok(kept),
        Ok(Saved::Conflict { .. }) => Err(format!("“{name}” was changed on disk meanwhile, so nothing was written")),
        Err(e) => Err(format!("“{name}” could not be written ({e})")),
    }
}

impl ShaleApp {
    /// The button of a note read as another set was clicked (DATA-008, EDIT-308): the note becomes a normal UTF-8 note, its original is
    /// kept in the trash, and the person is told; or nothing is written and the reason is shown.
    pub(crate) fn convert_legacy_note(&mut self, rel: &Path) {
        let Some(legacy) = self.notes.get_mut(rel).and_then(|d| d.legacy.take()).and_then(|(_, l)| l) else { return };
        let Some(_tree) = self.hold_sync_tree() else { return };
        let Some(v) = self.vault.as_mut() else { return };
        match convert(v, rel, &legacy) {
            Ok(kept) => {
                if let Some(doc) = self.notes.get_mut(rel) {
                    doc.reload(legacy.text.clone(), None);
                }
                self.toast(format!("Converted “{}” to UTF-8 (it was read as {}). The original is kept as “{}” in the trash", rel_to_string(rel), legacy.charset.name(), rel_to_string(&kept)));
            }
            Err(why) => self.toast(why),
        }
    }
}
