//! The XWiki part of the Publishing tab (XWIKI-044 to XWIKI-046): the vault's switch for pushing notes to an XWiki, the server, wiki, space
//! and user, the password that goes into the keyring only (XWIKI-011), the rules that choose the notes (XWIKI-001), the check of the
//! connection and the push. Everything but the password is the vault's own setting (`.shale/settings.json`, XWIKI-040); the page only
//! draws it and starts the tasks of `xwiki_export/job.rs`.

use super::anchor::anchor;
use super::publishing::{list_edit, plural, PRIVATE};
use crate::app::ShaleApp;
use crate::busy;
use crate::publish_rules::lists::Lists;
use crate::theme;
use crate::xwiki_export::job::{XWIKI_CHECK, XWIKI_PUSH};
use eframe::egui::{self, Ui};

impl ShaleApp {
    pub(super) fn xwiki_ui(&mut self, ui: &mut Ui) -> bool {
        let Some(uid) = self.vault.as_ref().map(|v| v.uid) else { return false };
        if self.xwiki.lists.vault != uid {
            self.xwiki.lists = Lists::of(uid, &self.vdata.settings.xwiki.rules);
            self.xwiki.url_text = None;
            self.xwiki.stored = None;
        }
        let mut changed = anchor(ui, "xwiki.enabled", |ui| crate::clickable::pointer(ui.checkbox(&mut self.vdata.settings.xwiki.enabled, "Push notes of this vault to an XWiki")).changed());
        theme::hint(ui, "Off by default. Only the notes chosen below, with the pictures and files they show, are written as XWiki pages in one space of the server; the rest of the vault never leaves this computer. What is changed in the XWiki is never read back.");
        if !self.vdata.settings.xwiki.enabled {
            theme::hint(ui, "The XWiki export is off for this vault: no note is pushed.");
            return changed;
        }
        changed |= self.xwiki_server_ui(ui);
        self.xwiki_password_ui(ui);
        changed |= self.xwiki_rules_ui(ui);
        self.xwiki_run_ui(ui);
        changed
    }

    /// Where: the address, the wiki, the space and the user (XWIKI-002, XWIKI-040).
    fn xwiki_server_ui(&mut self, ui: &mut Ui) -> bool {
        theme::section(ui, "Server");
        let mut changed = false;
        let space_hint = self.vault.as_ref().map(crate::publish_rules::choice::vault_name).unwrap_or_default();
        let s = &mut self.vdata.settings.xwiki;
        // what is typed is kept apart: an address with a password in it never reaches the settings file, which travels with the vault
        let typed = self.xwiki.url_text.get_or_insert_with(|| s.url.clone());
        anchor(ui, "xwiki.url", |ui| {
            ui.label("Address of the XWiki");
            let r = ui.add(egui::TextEdit::singleline(typed).hint_text("https://wiki.example.org").desired_width(420.0));
            if r.changed() && (typed.trim().is_empty() || crate::http_curl::check_url(typed.trim()).is_ok()) {
                s.url = typed.trim().to_string();
                changed = true;
            }
        });
        match crate::http_curl::check_url(typed.trim()) {
            Err(e) if !typed.trim().is_empty() => {
                theme::problem(ui, format!("The address is not usable: {e}."));
            }
            Err(_) | Ok(_) => {
                theme::hint(ui, "https:// (http:// only for a server on this computer), without /rest and without a user name or password in it.");
            }
        }
        anchor(ui, "xwiki.wiki", |ui| {
            ui.horizontal(|ui| {
                ui.label("Wiki");
                changed |= ui.add(egui::TextEdit::singleline(&mut s.wiki).hint_text("xwiki").desired_width(160.0)).changed();
            });
        });
        anchor(ui, "xwiki.space", |ui| {
            ui.horizontal(|ui| {
                ui.label("Space");
                changed |= ui.add(egui::TextEdit::singleline(&mut s.space).hint_text(space_hint).desired_width(240.0)).changed();
            });
        });
        let clean = crate::xwiki_export::names::page_name(&s.space);
        if !s.space.trim().is_empty() && clean != s.space.trim() {
            theme::problem(ui, format!("The space holds a character that XWiki cannot take in a name (. : \\ / @ ^ % ? # and others): use “{clean}” or another name."));
        } else {
            theme::hint(ui, "One space holds the whole vault, its folders as nested pages. Empty: the vault's name. Shale never writes outside this space.");
        }
        anchor(ui, "xwiki.user", |ui| {
            ui.horizontal(|ui| {
                ui.label("User name");
                changed |= ui.add(egui::TextEdit::singleline(&mut s.user).desired_width(240.0)).changed();
            });
        });
        changed
    }

    /// Whether the keyring holds a password for this server and user, looked at when neither field is being typed in.
    fn xwiki_stored(&mut self, ui: &Ui) -> Option<bool> {
        let xw = &self.vdata.settings.xwiki;
        let key = (xw.url.trim().trim_end_matches('/').to_string(), xw.user.trim().to_string());
        if key.0.is_empty() || key.1.is_empty() {
            return None;
        }
        if self.xwiki.stored.as_ref().is_none_or(|(k, _)| *k != key) && !ui.memory(|m| m.focused().is_some()) {
            let found = crate::secrets::xwiki_lookup(&key.0, &key.1).is_some_and(|s| !s.is_empty());
            self.xwiki.stored = Some((key.clone(), found));
        }
        self.xwiki.stored.as_ref().filter(|(k, _)| *k == key).map(|(_, found)| *found)
    }

    /// The password: typed here, put into the keyring and gone from the field (XWIKI-011, XWIKI-044).
    fn xwiki_password_ui(&mut self, ui: &mut Ui) {
        theme::section(ui, "Password");
        let key = {
            let xw = &self.vdata.settings.xwiki;
            (xw.url.trim().trim_end_matches('/').to_string(), xw.user.trim().to_string())
        };
        let ready = !key.0.is_empty() && !key.1.is_empty() && crate::http_curl::check_url(&key.0).is_ok();
        let stored = self.xwiki_stored(ui);
        anchor(ui, "xwiki.password", |ui| {
            ui.horizontal(|ui| {
                crate::secrets::password_edit(ui, &mut self.xwiki.password, if stored == Some(true) { "(unchanged)" } else { "Password of this user" }, 280.0);
                let can = ready && !self.xwiki.password.is_empty();
                if ui.add_enabled(can, egui::Button::new("Save the password")).on_hover_text("Put it into the system's keyring; the field is emptied").clicked() {
                    let saved = crate::secrets::xwiki_store(&key.0, &key.1, self.xwiki.password.expose());
                    if saved {
                        self.xwiki.password.clear();
                        self.xwiki.stored = Some((key.clone(), true));
                        self.toast("The password is in the keyring".to_string());
                    } else {
                        self.toast("The password could not be put into the keyring (is one running?)".to_string());
                    }
                }
            });
        });
        let line = match stored {
            Some(true) => "A password for this server and user is in the keyring.".to_string(),
            Some(false) => "No password is stored for this server and user yet.".to_string(),
            None => "Set the address and the user name to store a password.".to_string(),
        };
        theme::hint(ui, format!("{line} It goes into the system's keyring only, never into the vault's settings, which travel with the vault; without a keyring set SHALE_XWIKI_PASSWORD for a run of the command."));
    }

    /// Which notes: all notes, folders, tags, the private types, and what they choose (XWIKI-001, XWIKI-044).
    fn xwiki_rules_ui(&mut self, ui: &mut Ui) -> bool {
        theme::section(ui, "Notes to push");
        let mut changed = false;
        let s = &mut self.vdata.settings.xwiki.rules;
        changed |= anchor(ui, "xwiki.all_notes", |ui| crate::clickable::pointer(ui.checkbox(&mut s.all_notes, "All notes (not e-mails, events, posts and contacts, unless ticked below)")).changed());
        anchor(ui, "xwiki.private_types", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Also push");
                for (kind, label) in PRIVATE {
                    let mut on = s.private_types.iter().any(|t| crate::publish_rules::rules::kind_of(&t.trim().to_lowercase()) == kind);
                    if crate::clickable::pointer(ui.checkbox(&mut on, label)).changed() {
                        s.private_types.retain(|t| crate::publish_rules::rules::kind_of(&t.trim().to_lowercase()) != kind);
                        if on {
                            s.private_types.push(kind.to_string());
                        }
                        changed = true;
                    }
                }
            });
        });
        let lists = &mut self.xwiki.lists;
        let mut edited = false;
        edited |= anchor(ui, "xwiki.include", |ui| list_edit(ui, "Push the notes in these folders (one per line)", &mut lists.include_folders, "Handbook"));
        edited |= anchor(ui, "xwiki.include_tags", |ui| list_edit(ui, "Push the notes with these tags (one per line)", &mut lists.include_tags, "#wiki"));
        edited |= anchor(ui, "xwiki.exclude", |ui| list_edit(ui, "Never push the notes in these folders", &mut lists.exclude_folders, "Handbook/Drafts"));
        edited |= anchor(ui, "xwiki.exclude_tags", |ui| list_edit(ui, "Never push the notes with these tags", &mut lists.exclude_tags, "#private"));
        if edited && self.xwiki.lists.apply(&mut self.vdata.settings.xwiki.rules) {
            changed = true;
        }
        theme::hint(ui, "A note's own property xwiki: true or xwiki: false wins over every rule. A rule of exclusion wins over a rule of inclusion.");
        self.xwiki_count_ui(ui);
        changed
    }

    /// How many notes the rules choose, and the button that lists them (XWIKI-044, as SITE-058).
    fn xwiki_count_ui(&mut self, ui: &mut Ui) {
        let (n, held) = {
            let c = self.xwiki_choice();
            (c.chosen.len(), c.held_back.len())
        };
        anchor(ui, "xwiki.count", |ui| {
            ui.horizontal(|ui| {
                ui.label(if n == 1 { "1 note is chosen by these rules.".to_string() } else { format!("{n} notes are chosen by these rules.") });
                let open = self.xwiki.list_open;
                if ui.add_enabled(n > 0, egui::Button::new(if open { "Hide the list of the XWiki notes" } else { "List the XWiki notes" }).small()).clicked() {
                    self.xwiki.list_open = !open;
                }
            });
        });
        if held > 0 {
            theme::hint(
                ui,
                format!(
                    "{} held back: private notes (e-mails, events, posts, chats, contacts, tickets) that the rules would choose, but their type is not ticked above and they do not say xwiki: true.",
                    plural(held, "note is", "notes are")
                ),
            );
        }
        if self.xwiki.list_open && n > 0 {
            let notes: Vec<String> = self.xwiki_choice().chosen.iter().map(|p| crate::vault::rel_to_string(p)).collect();
            egui::ScrollArea::vertical().id_salt("xwiki-list").max_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
                for note in &notes {
                    ui.label(note);
                }
            });
        }
    }

    /// Check the connection and push, their progress and results (XWIKI-045, XWIKI-046).
    fn xwiki_run_ui(&mut self, ui: &mut Ui) {
        theme::section(ui, "Check and push");
        let xw = &self.vdata.settings.xwiki;
        let typed_is_kept = self.xwiki.url_text.as_deref().is_none_or(|t| t.trim() == xw.url);
        let ready = typed_is_kept && !xw.url.trim().is_empty() && !xw.user.trim().is_empty() && crate::http_curl::check_url(xw.url.trim()).is_ok();
        anchor(ui, "xwiki.check", |ui| {
            ui.horizontal(|ui| {
                let b = ui.add_enabled_ui(ready, |ui| busy::ui::button(ui, &self.busy, &[&XWIKI_CHECK, &XWIKI_PUSH], egui::Button::new("Check the connection"))).inner;
                if b.on_hover_text("Ask the server for its version with the stored login").clicked() {
                    self.xwiki.checked = None;
                    self.start_xwiki_check();
                }
                busy::ui::status(ui, &self.busy, &XWIKI_CHECK);
            });
        });
        if !self.busy.is_running(&XWIKI_CHECK) {
            match self.xwiki.checked.clone() {
                Some((when, Ok(answer))) => {
                    theme::hint(ui, format!("Checked at {when}: {answer}."));
                }
                Some((when, Err(e))) => {
                    theme::problem(ui, format!("Checking at {when} did not work: {e}"));
                }
                None => {}
            }
        }
        anchor(ui, "xwiki.push", |ui| {
            ui.horizontal(|ui| {
                let b = ui.add_enabled_ui(ready, |ui| busy::ui::button(ui, &self.busy, &[&XWIKI_CHECK, &XWIKI_PUSH], egui::Button::new("Push to the XWiki"))).inner;
                if b.on_hover_text("Send the chosen notes as pages; a page that was changed in the XWiki is not overwritten").clicked() {
                    self.start_xwiki_push();
                }
                if busy::ui::status(ui, &self.busy, &XWIKI_PUSH) {
                    let step = self.xwiki.step.lock().map(|s| s.clone()).unwrap_or_default();
                    theme::hint(ui, step);
                }
            });
        });
        if !self.busy.is_running(&XWIKI_PUSH) {
            self.xwiki_result_ui(ui);
        }
        theme::hint(
            ui,
            "A page that someone changed in the XWiki since the last push is refused and listed here, never overwritten; a note that is deleted or no longer chosen leaves its page in the XWiki, which is listed. The user guide note \"Publishing a vault\" tells more.",
        );
    }

    /// How the last push of this session ended: the summary, every refused page and every warning, or the reason.
    fn xwiki_result_ui(&mut self, ui: &mut Ui) {
        let Some((when, result)) = self.xwiki.last.clone() else { return };
        match result {
            Ok(s) => {
                theme::hint(ui, format!("{} at {when}: {}", if s.cancelled { "Cancelled" } else { "Pushed" }, s.line));
                for (heading, lines) in [("not pushed", &s.problems), ("stay in the XWiki, their note is gone", &s.orphans), ("warning", &s.warnings)] {
                    if lines.is_empty() {
                        continue;
                    }
                    if heading == "warning" {
                        theme::hint(ui, format!("{}:", plural(lines.len(), "warning", "warnings")));
                    } else {
                        theme::hint(ui, format!("{} {heading}:", lines.len()));
                    }
                    for l in lines {
                        if heading == "not pushed" {
                            theme::problem(ui, format!("• {l}"));
                        } else {
                            theme::hint(ui, format!("• {l}"));
                        }
                    }
                }
            }
            Err(e) => {
                theme::problem(ui, format!("Pushing at {when} did not work: {e}"));
            }
        }
    }
}
