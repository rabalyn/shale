//! The "go check, then allow" dialog of the personal-data check (SITE-092): the findings per note
//! (what, where, a preview), and three ways on: open the note, exclude the note or its folder from
//! publishing, or publish anyway because the person checked.

use super::personal::SCOPE;
use crate::app::ShaleApp;
use crate::personal_data::{Finding, Memory};
use crate::publish_rules::lists::Lists;
use eframe::egui;
use std::path::Path;

/// How many findings of one note the dialog lists before it says how many more there are.
const SHOWN: usize = 5;

/// What the check does not do, said in the dialog (SITE-102): so that nobody relies on it.
pub(crate) const NOT_LOOKED_INTO: &str = "This check helps, and it does not find everything. It reads notes and text files and looks at file names. It does not look into pictures, PDFs or other files.";

/// What the person chose in one frame.
enum Choice {
    Open(String),
    ExcludeNote(String),
    ExcludeFolder(String),
    PublishAnyway,
    Cancel,
}

/// The findings grouped by note, in the order of the notes.
fn grouped(found: &[Finding]) -> Vec<(&str, Vec<&Finding>)> {
    let mut out: Vec<(&str, Vec<&Finding>)> = Vec::new();
    for f in found {
        match out.last_mut() {
            Some((path, list)) if *path == f.path => list.push(f),
            _ => out.push((&f.path, vec![f])),
        }
    }
    out
}

impl ShaleApp {
    /// The dialog, while the publish waits for the person (SITE-092).
    pub(crate) fn publish_personal_dialog(&mut self, ctx: &egui::Context) {
        let Some(found) = self.publishing.personal.clone() else { return };
        let mut choice = None;
        let resp = crate::dialog::Dialog::new("site-personal-data", "Check for personal data before publishing").width(640.0).show(ctx, |ui| {
            crate::theme::paragraph(ui, "These notes would be published, and they hold what looks like personal data. Check them, then allow: the site is public, and a published note cannot be taken back from copies.");
            crate::theme::hint(ui, NOT_LOOKED_INTO);
            egui::ScrollArea::vertical().id_salt("personal-findings").max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
                for (path, list) in grouped(&found) {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(path).strong());
                        if path == crate::personal_data::VAULT_WIDE {
                            return;
                        }
                        if ui.small_button("Open the note").clicked() {
                            choice = Some(Choice::Open(path.to_string()));
                        }
                        if ui.small_button("Exclude this note").on_hover_text("Never publish this note, not even with publish: true").clicked() {
                            choice = Some(Choice::ExcludeNote(path.to_string()));
                        }
                        if let Some((folder, _)) = path.rsplit_once('/') {
                            if ui.small_button(format!("Exclude the folder {folder}")).on_hover_text("Never publish the notes of this folder").clicked() {
                                choice = Some(Choice::ExcludeFolder(folder.to_string()));
                            }
                        }
                    });
                    // (the numbers the editor shows, EDIT-334; a file that is not a note has no front matter)
                    let front = self.vault.as_ref().and_then(|v| v.notes.get(Path::new(path))).map_or(0, |n| crate::markdown::front_matter_lines(&n.text));
                    for f in list.iter().take(SHOWN) {
                        let at = if f.line > 0 { format!(" ({})", crate::markdown::line_numbers::label(front, f.line - 1)) } else { String::new() };
                        ui.label(format!("{}{at}", f.kind.label()));
                        ui.label(egui::RichText::new(&f.preview).color(crate::theme::palette().muted));
                    }
                    if list.len() > SHOWN {
                        crate::theme::hint(ui, format!("and {} more in this note", list.len() - SHOWN));
                    }
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(egui::RichText::new("Publish anyway (I checked)").strong()).on_hover_text("Publishes these notes; Shale does not ask again until a note changes").clicked() {
                    choice = Some(Choice::PublishAnyway);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(Choice::Cancel);
                }
            });
        });
        if choice.is_none() && resp.should_close() {
            choice = Some(Choice::Cancel);
        }
        match choice {
            Some(Choice::Open(rel)) => {
                self.publishing.personal = None;
                self.open(Path::new(&rel), true);
            }
            Some(Choice::ExcludeNote(rel)) => self.publish_exclude(&rel, false),
            Some(Choice::ExcludeFolder(dir)) => self.publish_exclude(&dir, true),
            Some(Choice::PublishAnyway) => self.publish_allow(&found),
            Some(Choice::Cancel) => {
                self.publishing.personal = None;
            }
            None => {}
        }
    }

    /// "Exclude": the note or the folder joins the exclusions of the vault (SITE-091), its findings leave the list.
    fn publish_exclude(&mut self, what: &str, folder: bool) {
        let s = &mut self.vdata.settings.publish;
        let list = if folder { &mut s.exclude_folders } else { &mut s.exclude_notes };
        if !list.iter().any(|x| x == what) {
            list.push(what.to_string());
        }
        if let Some(v) = self.vault.as_ref() {
            self.publishing.lists = Lists::of(v.uid, &self.vdata.settings.publish);
        }
        if let Err(e) = self.vdata.save() {
            self.toast(e);
        }
        let inside = |path: &str| if folder { path.starts_with(&format!("{what}/")) } else { path == what };
        if let Some(found) = self.publishing.personal.as_mut() {
            found.retain(|f| !inside(&f.path));
            if found.is_empty() {
                self.publishing.personal = None;
                self.toast_note(format!("{what} is left out of publishing. Publish again."), std::path::PathBuf::from(&what));
            }
        }
    }

    /// "Publish anyway (I checked)": the findings are remembered until their notes change (SITE-093), and the publish starts again.
    fn publish_allow(&mut self, found: &[Finding]) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        // the list is a file of the vault: read, changed and written under one hold, tried once; busy, the findings stay to be allowed again (SYNC-160)
        let Some(tree) = self.try_hold_sync_tree() else {
            self.toast(crate::i18n::tr("templates-tree-busy"));
            return;
        };
        let mut memory = Memory::load(&root);
        memory.allow(SCOPE, found);
        let saved = memory.save(&tree, &root);
        drop(tree);
        if let Err(e) = saved {
            self.toast(e);
            return;
        }
        self.publishing.personal = None;
        self.start_publish(Default::default());
    }
}
