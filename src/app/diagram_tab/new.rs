//! "New draw.io diagram" (EXT-513 to EXT-516): an empty diagram of a format whose manifest says how a new file is made (`new_suffix`, `menu_label`). The add-on
//! makes the bytes, which the worker checks ([`Diagrams::make`](crate::extension::diagram::Diagrams::make)); this writes them as a **new** file of the vault with
//! [`note_create::create_file`], which never replaces anything, and then opens it and, for "Insert … here", puts its embed into the note. The window does not wait
//! for the add-on: the answer is taken in by a later frame, and nothing is written into another vault than the one it was asked for in. No add-on is named here.

use super::{DiagramTabs, ShaleApp};
use crate::extension::diagram::{DiagramError, Format, Reply};
use crate::layout::{icon_button, Icon};
use crate::note_create;
use crate::vault::rel_to_string;
use eframe::egui::Ui;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The name of a new diagram before the date prefix (CFG-043) and the number of a taken name.
const STEM: &str = "Diagram";

/// A format of which a new file can be made, as its manifest says it (EXT-513).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Offer {
    /// The key of the format (`<addon-id>/<id>`).
    pub key: String,
    /// The text of the entry that makes one (`menu_label`).
    pub label: String,
    /// The name of the format (`name`), for "Insert new … diagram here".
    pub name: String,
}

impl Offer {
    fn of(f: &Format) -> Option<Offer> {
        Some(Offer { key: f.key(), label: f.decl.menu_label.clone()?, name: f.decl.name.clone() })
    }

    /// The entry of the menu of a note that puts the new diagram into it.
    pub fn insert_label(&self) -> String {
        format!("Insert new {} diagram here", self.name)
    }
}

/// A new diagram whose bytes the add-on is making.
pub(super) struct Making {
    reply: Reply<Arc<[u8]>>,
    key: String,
    addon_name: String,
    suffix: String,
    /// The folder of the vault the file was asked for in.
    root: PathBuf,
    folder: PathBuf,
    embed_into: Option<PathBuf>,
}

impl Drop for Making {
    fn drop(&mut self) {
        // (a reply that was taken is done already; one that is dropped unread is work nobody waits for)
        self.reply.cancel();
    }
}

impl DiagramTabs {
    /// The formats a new file can be made of, as the registry of the last frame has them (EXT-513).
    pub(crate) fn offers(&self) -> Vec<Offer> {
        self.registry.as_ref().map(|r| r.formats.creatable().filter_map(Offer::of).collect()).unwrap_or_default()
    }

    /// A new diagram that was not made yet goes with the vault (the person is told at the next frame).
    pub(super) fn drop_making(&mut self) {
        if self.making.take().is_some() {
            self.notices.push("The new diagram was not made: the vault was closed.".to_string());
        }
    }

    /// Whether the bytes of a new diagram are being made, for a test.
    #[cfg(test)]
    pub(crate) fn making(&self) -> bool {
        self.making.is_some()
    }
}

impl ShaleApp {
    /// Ask the add-on for an empty diagram of the format `key`, to be written into `folder` of the open vault (and, with `embed_into`, put into that note).
    pub(crate) fn new_diagram(&mut self, key: &str, folder: &Path, embed_into: Option<PathBuf>) {
        if self.diagram_tabs.making.is_some() {
            self.toast("A new diagram is being made already.");
            return;
        }
        let formats = self.diagram_formats();
        let Some(format) = formats.creatable().find(|f| f.key() == key) else {
            self.toast("The add-on that makes this diagram is not on. No file was made.");
            return;
        };
        let (Some(vault), Some(diagrams), Some(suffix)) = (self.vault.as_ref(), self.diagram_tabs.diagrams.as_ref(), format.decl.new_suffix.clone()) else {
            self.toast("The diagram cannot be made yet. No file was made.");
            return;
        };
        let reply = diagrams.make(format, &suffix);
        self.diagram_tabs.making = Some(Making { reply, key: key.to_string(), addon_name: format.addon_name.clone(), suffix, root: vault.root.clone(), folder: folder.to_path_buf(), embed_into });
    }

    /// The command "New draw.io diagram" (EXT-513): the first format that offers it, in the current folder.
    pub(crate) fn new_diagram_command(&mut self) {
        let Some(offer) = self.diagram_tabs.offers().into_iter().next() else {
            self.toast("No add-on that can make a diagram is on.");
            return;
        };
        let folder = self.current_folder();
        self.new_diagram(&offer.key, &folder, None);
    }

    /// The entries of a folder's menu: "New draw.io diagram", with `suffix` " here" for the folder that was clicked (EXT-513).
    pub(crate) fn diagram_menu_entries(&mut self, ui: &mut Ui, folder: &Path, suffix: &str) {
        for offer in self.diagram_tabs.offers() {
            if ui.button(format!("{}{suffix}", offer.label)).clicked() {
                self.new_diagram(&offer.key, folder, None);
                ui.close();
            }
        }
    }

    /// The buttons of the file list's header (EXT-513).
    pub(crate) fn diagram_header_buttons(&mut self, ui: &mut Ui, folder: &Path) {
        for offer in self.diagram_tabs.offers() {
            if icon_button(ui, Icon::Diagram, 26.0, false, &offer.label).clicked() {
                self.new_diagram(&offer.key, folder, None);
            }
        }
    }

    /// The links of the empty view (EXT-513).
    pub(crate) fn diagram_links(&mut self, ui: &mut Ui, folder: &Path) {
        for offer in self.diagram_tabs.offers() {
            if ui.link(&offer.label).clicked() {
                self.new_diagram(&offer.key, folder, None);
            }
        }
    }

    /// "Insert new … diagram here" in the menu of the note `note` (EXT-516).
    pub(crate) fn diagram_insert_entries(&mut self, ui: &mut Ui, note: &Path) {
        for offer in self.diagram_tabs.offers() {
            if ui.button(offer.insert_label()).clicked() {
                let folder = note.parent().map(Path::to_path_buf).unwrap_or_default();
                self.new_diagram(&offer.key, &folder, Some(note.to_path_buf()));
                ui.close();
            }
        }
    }

    /// Each frame: take the answer of the add-on when it is there and write the file.
    pub(super) fn diagram_new_tick(&mut self) {
        let Some(answer) = self.diagram_tabs.making.as_mut().and_then(|m| m.reply.poll()) else { return };
        let Some(making) = self.diagram_tabs.making.take() else { return };
        match answer {
            Ok(bytes) => self.write_new_diagram(&making, &bytes),
            Err(DiagramError::Cancelled) => self.toast("The new diagram was cancelled. No file was made."),
            Err(e) => self.toast(format!("{} could not make an empty diagram (an add-on that is older than Shale cannot): {e} No file was made.", making.addon_name)),
        }
    }

    fn write_new_diagram(&mut self, making: &Making, bytes: &[u8]) {
        let Some(vault) = self.vault.as_ref().filter(|v| v.root == making.root) else {
            self.toast("The new diagram was not made: another vault is open now.");
            return;
        };
        if !vault.root.join(&making.folder).is_dir() {
            self.toast(format!("The new diagram was not made: the folder “{}” is not there any more.", rel_to_string(&making.folder)));
            return;
        }
        if !self.diagram_formats().creatable().any(|f| f.key() == making.key) {
            self.toast("The new diagram was not made: its add-on is not on any more.");
            return;
        }
        let name = self.with_date_prefix(&format!("{STEM}{}", making.suffix));
        let Some(tree) = self.hold_for_new_note() else { return };
        let made = self.write_note(&tree, |root| note_create::create_file(&tree, root, &making.folder, &name, &making.suffix, bytes));
        let rel = match made {
            Ok(rel) => rel,
            Err(e) => {
                self.toast(format!("Could not create the diagram: {e}"));
                return;
            }
        };
        let link = self.vault.as_ref().and_then(|v| v.file(&rel)).map(|f| f.link_name.clone()).unwrap_or_default();
        self.say(crate::messages::Message::new(format!("Created “{link}”")).open(crate::messages::Target::Note(rel.clone())));
        if let Some(note) = &making.embed_into {
            self.embed_new_diagram(&tree, note, &link);
        }
        drop(tree);
        self.open(&rel, false);
    }

    /// `![[link]]` at the end of the note as it is now, as one undo step (EXT-516). A note that is gone or cannot be changed is left and the person told: the file stays.
    fn embed_new_diagram(&mut self, tree: &crate::git::TreeGuard, note: &Path, link: &str) {
        let before = self.notes.get(note).map(|d| d.text.clone());
        if let Some(text) = &before {
            self.undo.of(note).checkpoint(text);
        }
        let there = !link.is_empty() && self.vault.as_ref().is_some_and(|v| v.abs(note).is_file());
        let added = there
            && self.change_note_held(tree, note, &|text| {
                if !text.ends_with('\n') && !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&format!("![[{link}]]\n"));
                true
            });
        if !added {
            self.toast_note(format!("The diagram was made, but its link was not put into “{}”.", rel_to_string(note)), note.to_path_buf());
        } else if let Some(after) = self.notes.get(note).map(|d| d.text.clone()) {
            self.undo.of(note).checkpoint(&after);
        }
    }
}
