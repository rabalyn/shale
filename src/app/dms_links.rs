//! The Paperless links that are in notes, in the window (DMS-057 to DMS-062, #972): the menu of a link (Open, Download, Copy
//! address), and the dialog "Rewrite Paperless links" that turns the links of an old address into links on the server's base
//! address. What recognises a link and what a preview reads is `dms::links`; the text work of the rewrite is `dms::rewrite`.

use super::{Action, Modal, ShaleApp, View};
use crate::dms::consent;
use crate::dms::links::{self, Choice, Recogniser};
use crate::dms::rewrite;
use eframe::egui::{self, Context};
use std::path::{Path, PathBuf};

/// The most notes the rewrite dialog lists by name.
const LISTED_NOTES: usize = 12;

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl ShaleApp {
    /// The text of a note as the window knows it: its open buffer, else the vault's index.
    fn dms_note_text(&self, rel: &Path) -> Option<String> {
        self.notes.get(rel).map(|d| d.text.clone()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(rel)).map(|n| n.text.clone()))
    }

    /// Every frame, at the end: the menu of a Paperless link and the dialog of the rewrite (DMS-058, DMS-060).
    pub(crate) fn dms_links_tick(&mut self, ctx: &Context) {
        if let Some(pick) = links::show_menu(ctx) {
            self.dms_link_pick(pick, ctx);
        }
        self.dms_rewrite_ui(ctx);
    }

    /// What an item of the menu of a link does (DMS-058): Open goes to the system browser (never a webview), Download is the
    /// download of a pick (DMS-040 to DMS-045) with the link as its placeholder, Copy address puts the address on the clipboard.
    pub(crate) fn dms_link_pick(&mut self, pick: links::Pick, ctx: &Context) {
        match pick.choice {
            Choice::Open => self.actions.push(Action::OpenUrl(pick.url)),
            Choice::Download => self.dms_download_link(&pick.rel, &pick.url, ctx),
            Choice::CopyAddress => {
                ctx.copy_text(pick.url);
                self.toast("Copied the address".to_string());
            }
        }
    }

    /// Download the document a link of `note` names (DMS-058): the link is the placeholder that becomes the file, as after a pick
    /// in download mode, and the first save in the vault asks for consent (DMS-043).
    pub(crate) fn dms_download_link(&mut self, note: &Path, url: &str, ctx: &Context) {
        let Some(doc) = Recogniser::of(&self.vdata.settings.paperless).and_then(|r| r.recognise(url)) else {
            self.toast("This is not a link to the Paperless server of this vault".to_string());
            return;
        };
        let text = self.dms_note_text(note).unwrap_or_default();
        let Some(w) = crate::lists::find_web_links(&text).into_iter().find(|w| w.url == url) else {
            self.toast("The link is not in the note any more".to_string());
            return;
        };
        let link = text[w.range.clone()].to_string();
        let title = if w.label == w.url { format!("Document {}", doc.id) } else { w.label.replace("\\|", "|") };
        if self.vault.as_ref().is_some_and(|v| consent::given(&v.root)) {
            self.dms_start_link(doc.id, &title, note, link, ctx);
        } else {
            self.open_modal(Modal::PaperlessConsent { id: doc.id, title, note: note.to_path_buf(), link });
        }
    }

    /// Open the dialog "Rewrite Paperless links" (DMS-060): the note that is open or the whole vault, and what would change. It
    /// needs aliases: the old address of a moved server is kept as one.
    pub(crate) fn dms_rewrite_open(&mut self) {
        let Some(rec) = Recogniser::of(&self.vdata.settings.paperless).filter(|r| !r.aliases().is_empty()) else {
            self.say(crate::messages::Message::new("Add the old address of the server as an alias first (Settings → Add-ons → Paperless)").open(crate::messages::Target::Setting("paperless.server")));
            return;
        };
        let note = self.tabbar.tabs.get(self.tabbar.active).and_then(|t| if let View::Note(rel) = &t.view { Some(rel.clone()) } else { None });
        let mut d = rewrite::Dialog { rec, whole_vault: note.is_none(), note, plan: Vec::new() };
        self.dms_rewrite_plan(&mut d);
        self.dms.rewrite = Some(d);
    }

    /// What the rewrite would change in the dialog's scope: the open buffers count before the vault's index.
    fn dms_rewrite_plan(&self, d: &mut rewrite::Dialog) {
        let Some(vault) = self.vault.as_ref() else { return };
        let texts: Vec<(PathBuf, String)> = match (&d.note, d.whole_vault) {
            (Some(rel), false) => self.dms_note_text(rel).map(|t| (rel.clone(), t)).into_iter().collect(),
            _ => vault.notes.iter().filter(|(_, n)| n.unreadable.is_none()).map(|(rel, n)| (rel.clone(), self.notes.get(rel).map_or_else(|| n.text.clone(), |open| open.text.clone()))).collect(),
        };
        d.plan = rewrite::plan(texts.iter().map(|(rel, t)| (rel, t.as_str())), &d.rec);
    }

    /// Draw the dialog of the rewrite and carry it out: each note is written the normal way (an undo step, an open buffer saved as
    /// the editor saves it), and a note that changed since the plan was made is left as it is (DMS-060).
    fn dms_rewrite_ui(&mut self, ctx: &Context) {
        let Some(mut d) = self.dms.rewrite.take() else { return };
        if self.vault.is_none() {
            return;
        }
        let (mut keep, mut apply) = (true, false);
        let scope = d.whole_vault;
        let links: usize = d.plan.iter().map(|i| i.links).sum();
        let resp = crate::dialog::Dialog::new("paperless-rewrite", "Rewrite Paperless links").width(560.0).show(ctx, |ui| {
            crate::theme::paragraph(ui, format!("Links to {} become links to {}.", d.rec.aliases().join(", "), d.rec.base()));
            crate::theme::hint(ui, "Only links to the server's addresses are changed, and nothing in code. The old address stays an alias until you remove it in Settings → Add-ons → Paperless.");
            ui.horizontal(|ui| {
                ui.add_enabled_ui(d.note.is_some(), |ui| ui.radio_value(&mut d.whole_vault, false, "This note"));
                ui.radio_value(&mut d.whole_vault, true, "The whole vault");
            });
            if d.plan.is_empty() {
                crate::theme::hint(ui, "No link to change here.");
            }
            for item in d.plan.iter().take(LISTED_NOTES) {
                ui.label(format!("{}: {}", crate::vault::rel_to_string(&item.rel), plural(item.links, "link", "links")));
            }
            if d.plan.len() > LISTED_NOTES {
                crate::theme::hint(ui, format!("and {} more", plural(d.plan.len() - LISTED_NOTES, "note", "notes")));
            }
            for (old, new) in d.plan.iter().flat_map(|i| i.examples.iter()).take(rewrite::MAX_EXAMPLES) {
                ui.label(egui::RichText::new(format!("{old}\n→ {new}")).small().monospace());
            }
            ui.horizontal(|ui| {
                let label = format!("Rewrite {} in {}", plural(links, "link", "links"), plural(d.plan.len(), "note", "notes"));
                if ui.add_enabled(links > 0, egui::Button::new(egui::RichText::new(label).strong())).clicked() {
                    apply = true;
                }
                if ui.button("Cancel").clicked() {
                    keep = false;
                }
            });
        });
        if resp.should_close() {
            keep = false;
        }
        if apply {
            self.dms_rewrite_apply(&d);
            return;
        }
        if !keep {
            return;
        }
        if d.whole_vault != scope {
            self.dms_rewrite_plan(&mut d);
        }
        self.dms.rewrite = Some(d);
    }

    /// Write the rewrite into the notes of the plan and say how many links in how many notes changed.
    pub(crate) fn dms_rewrite_apply(&mut self, d: &rewrite::Dialog) {
        let (mut links, mut notes, mut skipped) = (0, 0, 0);
        for item in &d.plan {
            let mut done = None;
            let written = self.edit_note_text(&item.rel, &item.text, |t| {
                let r = rewrite::rewrite(t, &d.rec);
                done = r.as_ref().map(|(_, n)| *n);
                r.map(|(text, _)| text)
            });
            // a rewrite that was made for a text that is gone and was not written is skipped, not counted
            match done.filter(|_| written) {
                Some(n) => {
                    links += n;
                    notes += 1;
                }
                None => skipped += 1,
            }
        }
        let said = format!("Paperless: rewrote {} in {}", plural(links, "link", "links"), plural(notes, "note", "notes"));
        self.toast(if skipped > 0 { format!("{said}; not rewritten because they changed meanwhile: {}", plural(skipped, "note", "notes")) } else { said });
    }
}
