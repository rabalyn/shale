//! "Open as diagram" (EXT-518): a plain `.xml` whose root element a format names in `xml_roots` stays a text file, and its tab offers to make a **copy** under the format's
//! new suffix and open that. The `.xml` is never renamed, moved or written. No add-on is named here.

use super::ShaleApp;
use crate::extension::diagram::{root_element, Format, Formats};
use crate::note_create;
use crate::vault::rel_to_string;
use eframe::egui::{RichText, Ui};
use std::path::Path;

/// How many bytes from the start of a file are looked at for its root element.
pub(crate) const HEAD: usize = 4096;

/// The format whose `xml_roots` hold the root element of the file that starts with `head`, when `rel` is a `.xml`.
fn offered<'a>(formats: &'a Formats, rel: &Path, head: &[u8]) -> Option<&'a Format> {
    if !rel.extension().is_some_and(|e| e.eq_ignore_ascii_case("xml")) || formats.format_for(rel).is_some() {
        return None;
    }
    let head = &head[..head.len().min(HEAD)];
    // (the cut may end inside a character: what is before it is looked at)
    let text = match std::str::from_utf8(head) {
        Ok(t) => t,
        Err(e) => std::str::from_utf8(&head[..e.valid_up_to()]).ok()?,
    };
    formats.for_xml_root(root_element(text)?)
}

impl ShaleApp {
    /// The line above the text of the `.xml` file `rel` that holds a diagram, with the button that opens a copy of it.
    pub(crate) fn xml_diagram_offer(&mut self, ui: &mut Ui, rel: &Path, text: &str) {
        if !rel.extension().is_some_and(|e| e.eq_ignore_ascii_case("xml")) {
            return;
        }
        let formats = self.diagram_formats();
        let Some(format) = offered(&formats, rel, text.as_bytes()) else { return };
        let mut open = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("This file holds a {} diagram.", format.decl.name)).small().color(crate::theme::palette().muted));
            open = crate::clickable::pointer(ui.small_button("Open as diagram")).on_hover_text("Makes a copy of the file that opens as a diagram. This file stays as it is.").clicked();
        });
        if open {
            self.open_xml_copy(rel);
        }
    }

    /// Copy the `.xml` file `rel` as it is on disk to a new file of the format and open it; nothing is written when the file is not that diagram any more.
    pub(crate) fn open_xml_copy(&mut self, rel: &Path) {
        let name = rel_to_string(rel);
        if self.is_dirty_at(rel) {
            return self.toast_note(format!("“{name}” has changes that are not saved: save them first, then open it as a diagram"), rel.to_path_buf());
        }
        let formats = self.diagram_formats();
        let Some(abs) = self.vault.as_ref().map(|v| v.abs(rel)) else { return };
        let limit = formats.all().iter().map(|f| f.decl.limits.max_bytes).max().unwrap_or(0);
        let bytes = match crate::limits::read_capped(&abs, limit) {
            Ok(b) => b,
            Err(e) => return self.toast_note(format!("“{name}” was not copied: {e}"), rel.to_path_buf()),
        };
        let Some((format, suffix)) = offered(&formats, rel, &bytes).and_then(|f| Some((f, f.decl.new_suffix.clone()?))) else {
            return self.toast_note(format!("“{name}” is not a diagram that can be opened now. No file was made."), rel.to_path_buf());
        };
        if bytes.len() as u64 > format.decl.limits.max_bytes {
            return self.toast_note(format!("“{name}” is too large for {}. No file was made.", format.decl.name), rel.to_path_buf());
        }
        let folder = rel.parent().map(Path::to_path_buf).unwrap_or_default();
        let copy = format!("{}{suffix}", rel.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
        let Some(tree) = self.hold_for_new_note() else { return };
        let made = self.write_note(&tree, |root| note_create::create_file(&tree, root, &folder, &copy, &suffix, &bytes));
        drop(tree);
        match made {
            Ok(new) => {
                let text = format!("Made the copy “{}”. “{name}” stays as it was.", rel_to_string(&new));
                self.say(crate::messages::Message::new(text).link(rel_to_string(&new), crate::messages::Target::Note(new.clone())).link(name.clone(), crate::messages::Target::Note(rel.to_path_buf())));
                self.open(&new, false);
            }
            Err(e) => self.toast_note(format!("Could not make the diagram: {e}"), rel.to_path_buf()),
        }
    }
}
