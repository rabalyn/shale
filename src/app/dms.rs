//! A picked Paperless document in the window (DMS-037, DMS-039 to DMS-045): the link or the download, the stopgap consent to
//! write a fetched file into the vault, and the note's placeholder that becomes the file when it arrives. And the previews of
//! Paperless links that are in notes (DMS-059, #972): the window publishes what recognises a link and reads the documents the
//! views ask for; the menu and the rewrite are `dms_links.rs`.

use super::{Modal, ShaleApp};
use crate::dms::fetch::{self, Running};
use crate::dms::links::{self, Recogniser};
use crate::dms::settings::Pick;
use crate::dms::{consent, pick};
use eframe::egui::{self, Context};
use std::path::Path;
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

impl ShaleApp {
    /// A document is picked into the note `note` (DMS-039): `link` is the link to it in Paperless as the pick wrote it, which is
    /// also the placeholder of a download (DMS-069). The note's `paperless:` key and the vault's default decide between link and
    /// download, `flip` (Alt+Shift+L) takes the other one. A download needs the person's consent for this vault once (DMS-043): it
    /// is asked first, and a no leaves the link. Nothing without a server (DMS-030).
    pub(crate) fn dms_pick(&mut self, id: u64, title: &str, note: &Path, link: String, flip: bool, ctx: &Context) {
        let settings = &self.vdata.settings.paperless;
        if !settings.is_configured() {
            return;
        }
        let text = self.notes.get(note).map(|d| d.text.as_str()).unwrap_or_default();
        if pick::effective(text, settings.pick, flip) == Pick::Download {
            if self.vault.as_ref().is_some_and(|v| consent::given(&v.root)) {
                self.dms_start_link(id, title, note, link, ctx);
            } else {
                self.open_modal(Modal::PaperlessConsent { id, title: title.to_string(), note: note.to_path_buf(), link });
            }
        }
    }

    /// The question before the first Paperless document is saved into this vault (DMS-043); false once it is answered or closed.
    pub(crate) fn paperless_consent(&mut self, ctx: &Context, id: u64, title: &str, note: &Path, link: &str) -> bool {
        let mut keep = true;
        let resp = crate::dialog::Dialog::new("paperless-consent", "Save Paperless documents in this vault?").width(460.0).show(ctx, |ui| {
            crate::theme::paragraph(ui, "A document you pick from Paperless is to be saved as a PDF in the media folder of this vault, and its link in the note becomes the file.");
            crate::theme::hint(ui, "Where each copy came from is recorded in .shale/paperless.json, which git sync leaves out by default. You are asked once for this vault; Settings → Add-ons → Paperless works without it for plain links.");
            ui.horizontal(|ui| {
                if ui.button(egui::RichText::new("Allow").strong()).clicked() {
                    match self.vault.as_ref().map(|v| crate::dms::consent::give(&v.root)) {
                        Some(Ok(())) => self.dms_start_link(id, title, note, link.to_string(), ctx),
                        Some(Err(e)) => self.toast(format!("The answer could not be kept: {e}")),
                        None => {}
                    }
                    keep = false;
                }
                if ui.button("Not now").on_hover_text("The note keeps the link to the document in Paperless").clicked() {
                    keep = false;
                }
            });
        });
        if resp.should_close() {
            keep = false;
        }
        keep
    }

    /// Start the download of a document whose link waits in `note` (DMS-040, DMS-045, DMS-058): `link` is its text, which the file
    /// replaces.
    pub(crate) fn dms_start_link(&mut self, id: u64, title: &str, note: &Path, link: String, ctx: &Context) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        let base = self.vdata.settings.paperless.url.clone();
        let Some(token) = crate::secrets::paperless_secret(&base) else {
            self.say(crate::messages::Message::new("Paperless: there is no token on this computer yet (Settings → Add-ons → Paperless), so the document stays a link").open(crate::messages::Target::Setting("paperless.server")));
            return;
        };
        let c = ctx.clone();
        match fetch::start(&self.busy, &base, token, id, title, move || c.request_repaint()) {
            Some(job) => self.dms.downloads.push(Running { id, title: title.to_string(), note: note.to_path_buf(), vault: root, link, base, job }),
            None => self.toast("This document is being downloaded already".to_string()),
        }
    }

    /// Paperless is a link source of the registry while the vault has a server (EXT-434, DMS-030); the registry is touched only when that changes.
    pub(crate) fn list_paperless_source(&mut self) {
        use crate::dms::completion::{NAME, OWNER};
        let settings = &self.vdata.settings.paperless;
        let prefix = settings.is_configured().then(|| settings.prefix_or_default());
        if self.dms.listed.as_deref() == prefix {
            return;
        }
        let prefix = prefix.map(str::to_string);
        match &prefix {
            Some(p) => crate::link_prefix::register_own(OWNER, crate::link_prefix::Shown { name: NAME, icon: "paperless" }, p),
            None => {
                crate::link_prefix::unregister(OWNER);
            }
        }
        self.dms.listed = prefix;
    }

    /// Every frame: take in the downloads that have ended (DMS-040).
    pub(crate) fn dms_tick(&mut self, ctx: &Context) {
        // the views recognise Paperless links and ask for their previews through the context (DMS-057, DMS-059)
        self.dms.previews.follow(&self.vdata.settings.paperless);
        links::publish(ctx, Recogniser::of(&self.vdata.settings.paperless), &self.dms.previews.shared);
        self.dms.previews.pump(&self.busy, ctx);
        self.dms_upload_tick(ctx);
        // what arrived while the files of the vault were busy is written as soon as they are free (SYNC-147)
        for (r, blob) in std::mem::take(&mut self.dms.arrived) {
            self.dms_arrived(r, blob);
        }
        let mut waiting = Vec::new();
        for r in std::mem::take(&mut self.dms.downloads) {
            match r.job.try_recv() {
                Err(TryRecvError::Empty) => waiting.push(r),
                Err(TryRecvError::Disconnected) => self.toast("Paperless: the download stopped without an answer".to_string()),
                Ok(Err(panic)) => self.toast(format!("Paperless: {panic}")),
                Ok(Ok(Err(e))) => self.toast(format!("Paperless: {e}. The note keeps the link.")),
                Ok(Ok(Ok(blob))) => self.dms_arrived(r, blob),
            }
        }
        if !waiting.is_empty() || !self.dms.arrived.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        self.dms.downloads = waiting;
    }

    /// A file has arrived: into the media folder, its origin recorded, the placeholder of the note replaced (DMS-040 to DMS-042).
    ///
    /// The download ran without the lock on the vault's files. When the lock is busy the file is kept (its temporary file stays) with its
    /// download and tried again in the next frame; nothing that was downloaded is dropped (SYNC-147, #1367).
    fn dms_arrived(&mut self, r: Running, blob: crate::dms::seam::Blob) {
        let (name, len) = (blob.name.clone(), blob.len);
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()).filter(|root| *root == r.vault) else {
            // the vault was closed or changed: nothing is written into the one that is open now
            blob.discard();
            return;
        };
        let Some(tree) = self.try_hold_sync_tree() else {
            if self.dms.arrived.is_empty() {
                self.toast(crate::i18n::tr("paperless-tree-busy"));
            }
            self.dms.arrived.push((r, blob));
            return;
        };
        let saved = match fetch::save(&tree, &root, blob, &r.base, r.id, crate::time::now(), crate::media::local_date()) {
            Ok(s) => s,
            Err(e) => {
                self.toast(format!("Paperless: the file could not be saved ({e}). The note keeps the link."));
                return;
            }
        };
        let replacement = pick::arrived(&crate::media::link_for(&saved.rel), &r.base, r.id, &r.title);
        let seen = self.notes.get(&r.note).map(|d| d.text.clone()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(&r.note)).map(|n| n.text.clone())).unwrap_or_default();
        let mut found = 0;
        // the file and the change of the note are one hold: the lock is not taken again below it
        let failed = self
            .edit_note_text_held(&tree, &r.note, &seen, |t| {
                // (only when it is there exactly once: of two, the other one may be the one picked, DMS-069)
                found = t.matches(r.link.as_str()).count();
                let at = t.find(r.link.as_str()).filter(|_| found == 1)?;
                let put = crate::markdown::fit_to_row(t, at, &replacement);
                Some(format!("{}{put}{}", &t[..at], &t[at + r.link.len()..]))
            })
            .err();
        drop(tree);
        let file = crate::vault::rel_to_string(&saved.rel);
        self.toast_note(
            match (failed, saved.reused, found) {
                // the change was made for a text that is gone and was not written: the link is still the placeholder
                (Some(why), _, _) => format!("Paperless: saved “{name}” as {file}; its link in the note was not replaced: {why}"),
                (None, true, 1) => format!("Paperless: “{name}” is in the vault already: {file}"),
                (None, false, 1) => format!("Paperless: saved “{name}” ({} KB) as {file}", len.div_ceil(1024)),
                (None, _, 0) => format!("Paperless: saved “{name}” as {file}; its link is not in the note any more"),
                (None, _, _) => format!("Paperless: saved “{name}” as {file}; its link is in the note more than once, so none was changed"),
            },
            saved.rel.clone(),
        );
    }
}
