//! The Paperless tab (DMS-003, DMS-025 to DMS-030): the vault's one server with its address, aliases and token, the prefix of the
//! `[[` completion, what a pick does, and the test of the connection. The typed values are a form (`dms::form`) that Save checks.

use super::anchor::anchor;
use crate::app::ShaleApp;
use crate::clickable::ComboBoxPointer;
use crate::dms::client::Client;
use crate::dms::form::{Form, PAPERLESS_CHECK};
use crate::dms::settings::{self, PaperlessVault, Pick};
use crate::theme;
use eframe::egui::{self, RichText, Ui};

/// What the person clicked.
#[derive(Debug, PartialEq, Eq)]
enum Action {
    Save,
    Test,
    Remove,
    Rewrite,
}

impl ShaleApp {
    pub(super) fn paperless_tab(&mut self, ui: &mut Ui) -> bool {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else {
            theme::hint(ui, "Open a vault first: the Paperless server belongs to a vault and is saved with it.");
            return false;
        };
        if self.dms.form.as_ref().is_none_or(|f| f.vault != root) {
            self.dms.form = Some(Form::from_saved(&root, &self.vdata.settings.paperless));
        }
        let Some(mut form) = self.dms.form.take() else { return false };
        if form.poll() {
            ui.ctx().request_repaint();
        }
        let saved_url = self.vdata.settings.paperless.url.clone();
        let configured = self.vdata.settings.paperless.is_configured();
        let has_token = configured && crate::secrets::paperless_secret(&saved_url).is_some();
        let testing = form.check.is_some();
        let mut action = None;
        theme::section(ui, "Paperless-ngx server");
        anchor(ui, "paperless.server", |ui| {
            ui.horizontal(|ui| {
                ui.label("Address");
                ui.add(egui::TextEdit::singleline(&mut form.url).hint_text("https://paperless.example").desired_width(300.0))
                    .on_hover_text("The address of the server, as you open it in the browser. https (http only for this computer); no user name or password in it.");
            });
            ui.horizontal(|ui| {
                ui.label("Token");
                let hint = if has_token { "saved in the keyring; type a new one to change it" } else { "the API token of your Paperless user" };
                crate::secrets::password_edit(ui, &mut form.token, hint, 300.0).on_hover_text("Paperless: your user's menu, My Profile, API Auth Token. Shale keeps it in the system keyring of this computer, never in the vault.");
            });
            ui.label("Other addresses of the same server (one per line)");
            ui.add(egui::TextEdit::multiline(&mut form.aliases).desired_rows(2).desired_width(300.0).hint_text("https://paperless.lan"))
                .on_hover_text("Links to these addresses are Paperless links too: they open, preview and are rewritten like the first one.");
        });
        theme::section(ui, "Completion and picks");
        anchor(ui, "paperless.completion", |ui| {
            ui.horizontal(|ui| {
                ui.label("Prefix");
                ui.add(egui::TextEdit::singleline(&mut form.prefix).desired_width(60.0)).on_hover_text("One to three letters or digits. Shale asks the server only after [[ and this prefix.");
                ui.label(RichText::new(format!("type [[{} and a space, then words of the title", form.prefix.trim())).weak());
            });
        });
        anchor(ui, "paperless.pick", |ui| {
            ui.horizontal(|ui| {
                ui.label("A picked document");
                egui::ComboBox::from_id_salt("paperless-pick").selected_text(form.pick.label()).show_pointer(ui, |ui| {
                    for p in Pick::ALL {
                        ui.selectable_value(&mut form.pick, p, p.label());
                    }
                });
            });
        });
        theme::hint(ui, "A note can choose the other one with the front matter key paperless: link or download.");
        if let Some(p) = &form.problem {
            theme::problem(ui, p.clone());
        }
        match &form.checked {
            Some(Ok(lines)) => {
                for l in lines {
                    ui.label(RichText::new(l).color(theme::palette().good));
                }
            }
            Some(Err(e)) => {
                theme::problem(ui, e.clone());
            }
            None => {}
        }
        ui.horizontal(|ui| {
            if ui.button("Save").clicked() {
                action = Some(Action::Save);
            }
            if testing {
                ui.add(crate::spinner::Spinner::new());
                ui.label("Testing the connection…");
            } else if ui.button("Test connection").on_hover_text("Asks the server with the address and token above, without saving them").clicked() {
                action = Some(Action::Test);
            }
            if configured && ui.button("Remove the server").on_hover_text(crate::i18n::tr("paperless-remove-hover")).clicked() {
                action = Some(Action::Remove);
            }
        });
        // after a server move: the links of the old address become links on the new one (DMS-060)
        if configured && !self.vdata.settings.paperless.aliases.is_empty() {
            theme::hint(ui, "The server moved? Keep its old address under Other addresses above and save, then rewrite the links that use it.");
            if ui.button("Rewrite Paperless links…").on_hover_text("Shows which links in this note or in the whole vault change to the saved address, and changes nothing until you confirm").clicked() {
                action = Some(Action::Rewrite);
            }
        }
        let changed = match action {
            Some(Action::Save) => self.paperless_save(&mut form),
            Some(Action::Test) => {
                self.paperless_test(ui.ctx(), &mut form);
                false
            }
            Some(Action::Remove) => {
                self.paperless_remove(&root, &mut form);
                true
            }
            Some(Action::Rewrite) => {
                self.dms_rewrite_open();
                false
            }
            None => false,
        };
        self.dms.form = Some(form);
        changed
    }

    /// Check what is typed and keep it: the settings go to the vault, the token to the keyring (DMS-011, DMS-025).
    pub(crate) fn paperless_save(&mut self, form: &mut Form) -> bool {
        let built = match form.built() {
            Ok(b) => b,
            Err(e) => {
                form.problem = Some(e);
                return false;
            }
        };
        form.problem = None;
        let old = self.vdata.settings.paperless.url.clone();
        // a typed token that the keyring refuses is kept for this run only: the old entry is then left where it is
        let stored = built.url.is_empty() || form.token.is_empty() || crate::secrets::paperless_save(&built.url, &form.token);
        if stored && !old.is_empty() && old != built.url {
            // the old server's token goes when the vault's settings file holds the new address and no other vault uses the old one (DMS-064, #1549), not before
            let root = self.vdata.root.clone();
            self.leaving.note_paperless(&root, &old);
        }
        form.token = crate::secret::Secret::default();
        form.url = built.url.clone();
        form.aliases = built.aliases.join("\n");
        form.prefix = built.prefix.clone();
        self.vdata.settings.paperless = built;
        true
    }

    /// The test of the connection with what is typed (DMS-028): the typed token, else the saved one.
    fn paperless_test(&mut self, ctx: &egui::Context, form: &mut Form) {
        form.checked = None;
        let url = match settings::clean_address(&form.url) {
            Ok(u) => u,
            Err(e) => {
                form.checked = Some(Err(e));
                return;
            }
        };
        let token = if form.token.is_empty() { crate::secrets::paperless_secret(&url) } else { Some(form.token.clone()) };
        let Some(token) = token else {
            form.checked = Some(Err("Type the token first (Paperless: your user's menu, My Profile, API Auth Token).".into()));
            return;
        };
        let c = ctx.clone();
        let job = self.busy.spawn(PAPERLESS_CHECK, "Testing the Paperless connection…", move || Client::new(&url, token)?.check(), move || c.request_repaint());
        match job {
            Some(j) => form.check = Some(j),
            None => form.checked = Some(Err("A test is running already.".into())),
        }
    }

    /// Forget the server of this vault: its settings now, its token once the vault's settings file holds them (DMS-030, #1549).
    pub(crate) fn paperless_remove(&mut self, root: &std::path::Path, form: &mut Form) {
        let url = std::mem::take(&mut self.vdata.settings.paperless.url);
        if !url.is_empty() {
            // the token goes when the vault's settings file holds the settings without the server and no other vault uses it (DMS-030, DMS-064, #1549), not before
            self.leaving.note_paperless(&self.vdata.root.clone(), &url);
        }
        self.vdata.settings.paperless = PaperlessVault::default();
        *form = Form::from_saved(root, &self.vdata.settings.paperless);
    }
}
