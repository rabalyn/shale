//! An upload to Paperless in the window (DMS-048 to DMS-056): the entries that start it, the questions it asks (consent, details,
//! the duplicate), the background job and what happens when it has ended (the record, the Paperless link next to the local one).

use super::{Action, Modal, ShaleApp, View};
use crate::clickable::ComboBoxPointer;
use crate::dms::seam::{UploadMeta, Uploaded};
use crate::dms::upload_ui::{self, Ask, Form, Request, Running, Stage};
use crate::dms::{consent, origin, pick};
use eframe::egui::{self, Context, Ui};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

/// What the dialog of an upload did in this frame.
enum Step {
    Keep,
    Close,
    /// the person allowed files to leave the vault (DMS-054)
    Allowed(bool),
    /// send it with these details
    Send(UploadMeta),
}

impl ShaleApp {
    /// An upload of the vault file `rel` is asked for (DMS-048): from the context menu of a file (`local` none) or from a link or a
    /// selection of a note (`local` is the text the Paperless link goes next to, DMS-052). It says why when nothing is sent, asks
    /// for the person's consent once per vault (DMS-054), and then uploads at once or opens the details dialog (DMS-049).
    pub(crate) fn dms_upload(&mut self, rel: &Path, details: bool, local: Option<(PathBuf, String)>, ctx: &Context) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        let settings = &self.vdata.settings.paperless;
        if !settings.is_configured() {
            self.toast_setting("Paperless: there is no server for this vault yet (Settings → Add-ons → Paperless)", "paperless.server");
            return;
        }
        let base = settings.url.clone();
        let abs = match upload_ui::check(&root, rel) {
            Ok(abs) => abs,
            Err(why) => {
                self.toast(format!("Paperless: {why}"));
                return;
            }
        };
        if crate::secrets::paperless_secret(&base).is_none() {
            self.toast_setting("Paperless: there is no token on this computer yet (Settings → Add-ons → Paperless), so nothing is sent", "paperless.server");
            return;
        }
        let request = Request { rel: rel.to_path_buf(), abs, local };
        if consent::given(&root) {
            self.dms_upload_next(request, details, ctx);
        } else {
            self.open_modal(Modal::PaperlessUpload(Box::new(Ask { request, stage: Stage::Consent { details } })));
        }
    }

    /// The command on the link under the cursor of `note`, or on its selection (DMS-048).
    pub(crate) fn dms_upload_at_cursor(&mut self, note: &Path, details: bool, ctx: &Context) {
        let Some(text) = self.notes.get(note).map(|d| d.text.clone()) else { return };
        let tab = self.tabbar.tabs.get(self.tabbar.active).filter(|t| t.view == View::Note(note.to_path_buf())).or_else(|| self.tabbar.tabs.iter().find(|t| t.view == View::Note(note.to_path_buf())));
        let sel = tab.map_or(text.len()..text.len(), |t| t.editor.selection_bytes(ctx, &text));
        let found = match self.vault.as_ref() {
            Some(v) => upload_ui::linked(v, &text, note, sel),
            None => return,
        };
        match found {
            Ok(l) => self.dms_upload(&l.rel, details, Some((note.to_path_buf(), l.text)), ctx),
            Err(why) => self.toast(format!("Paperless: {why}")),
        }
    }

    /// The consent is there: the details dialog, or the upload at once with the file's name as the title (DMS-049).
    fn dms_upload_next(&mut self, request: Request, details: bool, ctx: &Context) {
        // the details dialog is not opened over a dialog that holds something, and the list fetch is not started for it (#1519)
        if details && self.refuse_for_dialog() {
            return;
        }
        let title = upload_ui::default_title(&request.rel);
        if !details {
            self.dms_upload_go(request, UploadMeta { title: Some(title), ..UploadMeta::default() }, ctx);
            return;
        }
        let base = self.vdata.settings.paperless.url.clone();
        let mut form = Form::new(&title);
        match crate::secrets::paperless_secret(&base) {
            Some(token) => {
                let c = ctx.clone();
                form.fetch_lists(&self.busy, &base, token, move || c.request_repaint());
            }
            None => form.problem = Some("There is no token on this computer yet (Settings → Add-ons → Paperless)".to_string()),
        }
        self.open_modal(Modal::PaperlessUpload(Box::new(Ask { request, stage: Stage::Details(Box::new(form)) })));
    }

    /// Start the upload as a background job with Cancel (DMS-055).
    fn dms_upload_go(&mut self, request: Request, meta: UploadMeta, ctx: &Context) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        let base = self.vdata.settings.paperless.url.clone();
        let Some(token) = crate::secrets::paperless_secret(&base) else {
            self.toast_setting("Paperless: there is no token on this computer yet (Settings → Add-ons → Paperless), so nothing is sent", "paperless.server");
            return;
        };
        // text of the file that is only in memory is saved first, else nothing is sent (DATA-039)
        if let Err(why) = self.save_before_send(std::slice::from_ref(&request.rel)) {
            self.toast(format!("Paperless: {why}"));
            return;
        }
        let title = meta.title.clone().unwrap_or_else(|| upload_ui::default_title(&request.rel));
        let c = ctx.clone();
        match upload_ui::start(&self.busy, &base, token, root.clone(), request.abs.clone(), meta.clone(), move || c.request_repaint()) {
            Some(job) => self.dms.uploads.push(Running { request, vault: root, base, title, meta, job }),
            None => self.toast("This file is being uploaded already"),
        }
    }

    /// Every frame: take in the uploads that have ended (DMS-052, DMS-053) and show a question that waited for a free window.
    pub(crate) fn dms_upload_tick(&mut self, ctx: &Context) {
        // the origin and the link of an upload that is done are written as soon as the files of the vault are free (SYNC-147)
        for (r, id, sha256) in std::mem::take(&mut self.dms.uploaded) {
            self.dms_uploaded(r, id, sha256);
        }
        if !self.dms.uploaded.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        let mut waiting = Vec::new();
        for r in std::mem::take(&mut self.dms.uploads) {
            match r.job.try_recv() {
                Err(TryRecvError::Empty) => waiting.push(r),
                Err(TryRecvError::Disconnected) => self.toast("Paperless: the upload stopped without an answer"),
                Ok(Err(panic)) => self.toast(format!("Paperless: {panic}")),
                Ok(Ok(Err(e))) => self.toast_note(format!("Paperless: “{}” was not uploaded: {e}", r.title), r.request.rel.clone()),
                Ok(Ok(Ok((Uploaded::Duplicate { id, title }, _)))) => {
                    let meta = r.meta.clone();
                    self.dms.asks.push(Ask { request: r.request, stage: Stage::Duplicate { id, title, meta } });
                }
                Ok(Ok(Ok((Uploaded::Done { id }, sha256)))) => self.dms_uploaded(r, id, sha256),
            }
        }
        if !waiting.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        self.dms.uploads = waiting;
        if self.modal.is_none() && !self.dms.asks.is_empty() {
            let ask = self.dms.asks.remove(0);
            self.open_modal(Modal::PaperlessUpload(Box::new(ask)));
        }
    }

    /// The server has the file as document `id`: its origin is recorded and the Paperless link is put next to the local one, the local
    /// file stays (DMS-052); the toast says how it ended with the address of the document (DMS-053).
    ///
    /// The origin is a file of the vault and the link is a change of a note: both are written under the lock on the vault's files, tried
    /// once; when it is busy the upload waits here (it is done on the server) and is finished in a later frame (SYNC-147, #1367).
    fn dms_uploaded(&mut self, r: Running, id: u64, sha256: String) {
        let url = pick::document_url(&r.base, id);
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()).filter(|root| *root == r.vault) else {
            // the vault was closed or changed: nothing is written into the one that is open now
            let text = format!("Paperless: “{}” is uploaded as document {id}: {url}", r.title);
            self.say(crate::messages::Message::new(text).link(crate::i18n::tr("message-open-paperless"), crate::messages::Target::Web(url.to_string())));
            return;
        };
        let Some(tree) = self.try_hold_sync_tree() else {
            self.dms.uploaded.push((r, id, sha256));
            return;
        };
        let recorded = origin::record(&tree, &root, upload_ui::origin_of(&r.request.rel, &r.base, id, crate::time::now(), &sha256));
        let mut linked = false;
        let mut failed = None;
        if let Some((note, local)) = &r.request.local {
            let replacement = upload_ui::linked_text(local, &r.base, id, &r.title);
            let seen = self.notes.get(note).map(|d| d.text.clone()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(note)).map(|n| n.text.clone())).unwrap_or_default();
            failed = self
                .edit_note_text_held(&tree, note, &seen, |t| {
                    linked = t.contains(local.as_str());
                    linked.then(|| t.replacen(local.as_str(), &replacement, 1))
                })
                .err();
        }
        drop(tree);
        let mut said = format!("Paperless: “{}” is uploaded as document {id}: {url}", r.title);
        if let Some(why) = &failed {
            // the change was made for a text that is gone and was not written
            said.push_str(&format!(" (its link could not be put in the note: {why})"));
        } else if r.request.local.is_some() && !linked {
            said.push_str(" (its link is not in the note any more)");
        }
        if let Err(e) = recorded {
            said.push_str(&format!(" (its origin could not be recorded: {e})"));
        }
        self.say(crate::messages::Message::new(said).link(crate::i18n::tr("message-open-paperless"), crate::messages::Target::Web(url.to_string())));
    }

    /// The dialog of an upload (DMS-049, DMS-050, DMS-054). True while it stays open.
    pub(crate) fn paperless_upload_dialog(&mut self, ctx: &Context, ask: &mut Ask) -> bool {
        let name = ask.request.rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut step = Step::Keep;
        let mut open_url = None;
        let base = self.vdata.settings.paperless.url.clone();
        let host = base.split("://").nth(1).unwrap_or(&base).trim_end_matches('/').to_string();
        match &mut ask.stage {
            Stage::Consent { details } => {
                let resp = crate::dialog::Dialog::new("paperless-upload-consent", "Send files to Paperless?").width(460.0).show(ctx, |ui| {
                    crate::theme::paragraph(ui, format!("“{name}” is a file of this vault. It is to be sent to your Paperless server ({host}); the file stays in the vault and gets a link to the new document."));
                    crate::theme::hint(ui, "You are asked once for this vault, for sending files and for saving documents from Paperless. Nothing else of the vault is sent.");
                    ui.horizontal(|ui| {
                        if ui.button(egui::RichText::new("Allow").strong()).clicked() {
                            step = Step::Allowed(*details);
                        }
                        if ui.button("Not now").on_hover_text("Nothing is sent").clicked() {
                            step = Step::Close;
                        }
                    });
                });
                if resp.should_close() && matches!(step, Step::Keep) {
                    step = Step::Close;
                }
            }
            Stage::Details(form) => {
                if form.poll() || form.loading() {
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
                let resp = crate::dialog::Dialog::new("paperless-upload-details", format!("Upload “{name}” to Paperless")).width(480.0).show(ctx, |ui| {
                    details_form(ui, form);
                    ui.horizontal(|ui| {
                        if ui.button(egui::RichText::new("Upload").strong()).clicked() {
                            match form.meta() {
                                Ok(meta) => step = Step::Send(meta),
                                Err(why) => form.problem = Some(why),
                            }
                        }
                        if ui.button("Cancel").on_hover_text("Nothing is sent").clicked() {
                            step = Step::Close;
                        }
                    });
                });
                if resp.should_close() && matches!(step, Step::Keep) {
                    step = Step::Close;
                }
            }
            Stage::Duplicate { id, title, meta } => {
                let url = pick::document_url(&base, *id);
                let resp = crate::dialog::Dialog::new("paperless-upload-duplicate", "Paperless has this file already").width(460.0).show(ctx, |ui| {
                    crate::theme::paragraph(ui, format!("“{name}” is the same file as the document “{title}” on the server. Nothing was uploaded."));
                    if ui.link(format!("Open “{title}” in Paperless")).on_hover_text(url.clone()).clicked() {
                        open_url = Some(url.clone());
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Upload anyway").on_hover_text("The server then holds the file twice").clicked() {
                            step = Step::Send(UploadMeta { allow_duplicate: true, ..meta.clone() });
                        }
                        if ui.button(egui::RichText::new("Cancel").strong()).clicked() {
                            step = Step::Close;
                        }
                    });
                });
                if resp.should_close() && matches!(step, Step::Keep) {
                    step = Step::Close;
                }
            }
        }
        if let Some(url) = open_url {
            self.actions.push(Action::OpenUrl(url));
        }
        match step {
            Step::Keep => true,
            Step::Close => false,
            Step::Allowed(details) => {
                match self.vault.as_ref().map(|v| consent::give(&v.root)) {
                    Some(Ok(())) => self.dms_upload_next(ask.request.clone(), details, ctx),
                    Some(Err(e)) => self.toast(format!("The answer could not be kept: {e}")),
                    None => {}
                }
                false
            }
            Step::Send(meta) => {
                self.dms_upload_go(ask.request.clone(), meta, ctx);
                false
            }
        }
    }
}

/// The fields of the details dialog (DMS-049): title, date, then what the server's lists offer.
fn details_form(ui: &mut Ui, f: &mut Form) {
    let lists = f.lists.clone();
    egui::Grid::new("paperless-details").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
        ui.label("Title");
        ui.add(egui::TextEdit::singleline(&mut f.title).desired_width(320.0));
        ui.end_row();
        ui.label("Date");
        ui.add(egui::TextEdit::singleline(&mut f.created).hint_text("YYYY-MM-DD, empty: the server's").desired_width(320.0));
        ui.end_row();
        if let Some(l) = &lists {
            ui.label("Correspondent");
            name_box(ui, "paperless-correspondent", &mut f.correspondent, &l.correspondents);
            ui.end_row();
            ui.label("Document type");
            name_box(ui, "paperless-type", &mut f.document_type, &l.document_types);
            ui.end_row();
            if !l.users.is_empty() {
                ui.label("Owner");
                name_box(ui, "paperless-owner", &mut f.owner, &l.users);
                ui.end_row();
            }
        }
    });
    match &lists {
        Some(l) if !l.tags.is_empty() => {
            ui.label("Tags");
            egui::ScrollArea::vertical().id_salt("paperless-tags").max_height(110.0).show(ui, |ui| {
                for (id, name) in &l.tags {
                    let mut on = f.tags.contains(id);
                    if ui.checkbox(&mut on, name).changed() {
                        if on {
                            f.tags.insert(*id);
                        } else {
                            f.tags.remove(id);
                        }
                    }
                }
            });
        }
        Some(_) => {}
        None if f.loading() => {
            ui.horizontal(|ui| {
                ui.add(crate::spinner::Spinner::new());
                ui.label("Reading the lists of the server…");
            });
        }
        None => {}
    }
    crate::theme::hint(ui, "What you leave empty is what the server's own settings decide.");
    if let Some(why) = &f.problem {
        crate::theme::problem(ui, why.clone());
    }
}

/// A box that picks one of the server's names, or none (the server's default).
fn name_box(ui: &mut Ui, id: &str, current: &mut Option<u64>, names: &BTreeMap<u64, String>) {
    const DEFAULT: &str = "(the server's default)";
    let shown = current.and_then(|c| names.get(&c).cloned()).unwrap_or_else(|| DEFAULT.to_string());
    egui::ComboBox::from_id_salt(id).width(320.0).selected_text(shown).show_pointer(ui, |ui| {
        ui.selectable_value(current, None, DEFAULT);
        for (id, name) in names {
            ui.selectable_value(current, Some(*id), name);
        }
    });
}
