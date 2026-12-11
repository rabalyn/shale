//! The XWiki part of the Publishing tab (XWIKI-044 to XWIKI-046): the vault's switch for pushing notes to an XWiki, the server, wiki, space
//! and the login (a user name and password, or the cookies of a browser session; both secrets go into the keyring only, XWIKI-011, XWIKI-048), the rules that choose the notes (XWIKI-001), the check of the
//! connection and the push. Everything but the password is the vault's own setting (`.shale/settings.json`, XWIKI-040); the page only
//! draws it and starts the tasks of `xwiki_export/job.rs`.

use super::anchor::anchor;
use super::publishing::{list_edit, plural, PRIVATE};
use crate::app::ShaleApp;
use crate::busy;
use crate::file_picker::Request;
use crate::publish_rules::lists::Lists;
use crate::theme;
use crate::vault_state::XwikiSettings;
use crate::xwiki_export::job::{XWIKI_CHECK, XWIKI_DRYRUN, XWIKI_PUSH};
use crate::xwiki_export::login::{self, LoginKind};
use crate::xwiki_export::{address, plan};
use eframe::egui::{self, Ui};

/// The key under which the home folder's **Choose…** asks the file picker (XWIKI-053, PICK-001).
const HOME_PICK: &str = "xwiki.home";

/// What a typed target, or a pasted page address, does to the settings (XWIKI-054 to XWIKI-056): typed names are the target; a page address
/// fills the address, the wiki and the target, and then the answer is `true`. Nothing changes when something is refused, and the answer
/// says why without repeating what was typed (SEC-010).
fn take_target(xw: &mut XwikiSettings, text: &str) -> Result<bool, String> {
    if text.contains("://") {
        let split = address::split(text)?;
        let space = address::check_parts(&split.space)?;
        (xw.url, xw.wiki, xw.space) = (split.server, split.wiki, space);
        return Ok(true);
    }
    // a name that is still being typed ends in a slash: that is no empty part yet
    let parts = address::parse_typed(text.trim_end().trim_end_matches('/'));
    xw.space = if parts.is_empty() { Vec::new() } else { address::check_parts(&parts)? };
    Ok(false)
}

impl ShaleApp {
    pub(super) fn xwiki_ui(&mut self, ui: &mut Ui) -> bool {
        let Some(uid) = self.vault.as_ref().map(|v| v.uid) else { return false };
        if self.xwiki.lists.vault != uid {
            self.xwiki.lists = Lists::of(uid, &self.vdata.settings.xwiki.rules);
            self.xwiki.url_text = None;
            (self.xwiki.space_text, self.xwiki.space_problem, self.xwiki.home_problem) = (None, None, None);
            self.xwiki.stored = None;
            self.xwiki.cookie_stored = None;
        }
        let mut changed = anchor(ui, "xwiki.enabled", |ui| crate::clickable::pointer(ui.checkbox(&mut self.vdata.settings.xwiki.enabled, "Push notes of this vault to an XWiki")).changed());
        theme::hint(ui, "Off by default. Only the notes chosen below that are in the home folder, with the pictures and files they show, are written as XWiki pages below the target you name; the rest of the vault never leaves this computer. What is changed in the XWiki is never read back.");
        if !self.vdata.settings.xwiki.enabled {
            theme::hint(ui, "The XWiki export is off for this vault: no note is pushed.");
            return changed;
        }
        changed |= self.xwiki_server_ui(ui);
        changed |= self.xwiki_where_ui(ui);
        changed |= self.xwiki_login_ui(ui);
        match self.vdata.settings.xwiki.login {
            LoginKind::Basic => self.xwiki_password_ui(ui),
            LoginKind::Cookie => self.xwiki_cookie_ui(ui),
        }
        changed |= self.xwiki_rules_ui(ui);
        self.xwiki_run_ui(ui);
        changed
    }

    /// Where: the address, the wiki and the space (XWIKI-002, XWIKI-040).
    fn xwiki_server_ui(&mut self, ui: &mut Ui) -> bool {
        theme::section(ui, "Server");
        let mut changed = false;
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
        changed
    }

    /// Where the notes land: the home folder of the vault and the target in the XWiki, with the line that shows an example (XWIKI-053, XWIKI-054,
    /// XWIKI-055, XWIKI-057).
    fn xwiki_where_ui(&mut self, ui: &mut Ui) -> bool {
        theme::section(ui, "Where the notes go");
        let mut changed = false;
        let space_hint = self.vault.as_ref().map(crate::publish_rules::choice::vault_name).unwrap_or_default();
        let root = self.vault.as_ref().map(|v| v.root.clone());
        anchor(ui, "xwiki.home", |ui| {
            ui.horizontal(|ui| {
                ui.label("Home folder");
                changed |= ui.add(egui::TextEdit::singleline(&mut self.vdata.settings.xwiki.home).hint_text("(the whole vault)").desired_width(300.0)).changed();
                if ui.button("Choose…").on_hover_text("Pick the folder of this vault that is the target in the XWiki").clicked() {
                    let mut req = Request::folder("Choose the XWiki home folder").button("Choose");
                    if let Some(dir) = root.as_ref().map(|r| r.join(&self.vdata.settings.xwiki.home)).filter(|d| d.is_dir()).or_else(|| root.clone()) {
                        req = req.start(dir);
                    }
                    self.pick.ask(HOME_PICK, req);
                }
                if ui.add_enabled(!self.vdata.settings.xwiki.home.is_empty(), egui::Button::new("Whole vault")).on_hover_text("No home folder: every chosen note of the vault").clicked() {
                    self.vdata.settings.xwiki.home.clear();
                    self.xwiki.home_problem = None;
                    changed = true;
                }
            });
        });
        if let (Some(picked), Some(root)) = (self.pick.take(HOME_PICK).and_then(|p| p.paths.into_iter().next()), root.as_ref()) {
            match plan::home_from_pick(root, &picked) {
                Ok(home) => {
                    self.vdata.settings.xwiki.home = home;
                    self.xwiki.home_problem = None;
                    changed = true;
                }
                Err(e) => self.xwiki.home_problem = Some(e),
            }
        }
        let home = plan::home_of(&self.vdata.settings.xwiki);
        match (&home, &self.xwiki.home_problem) {
            (_, Some(e)) => {
                theme::problem(ui, format!("The folder was not kept: {e}."));
            }
            (Err(e), None) => {
                theme::problem(ui, format!("{e}."));
            }
            (Ok(h), None) if !h.as_os_str().is_empty() && !root.as_ref().is_some_and(|r| r.join(h).is_dir()) => {
                theme::hint(ui, "This folder is not in the vault yet: no note is pushed until it is.");
            }
            _ => {
                theme::hint(ui, "Only the notes in this folder are pushed, and a note at <home folder>/Infra/Note.md becomes the page <target>/Infra/Note. Empty: the whole vault.");
            }
        }
        let s = &mut self.vdata.settings.xwiki;
        let typed = self.xwiki.space_text.get_or_insert_with(|| address::show(&s.space));
        anchor(ui, "xwiki.space", |ui| {
            ui.label("Target in the XWiki");
            let r = ui.add(egui::TextEdit::singleline(typed).hint_text(format!("{space_hint} (the vault's name)  ·  Main / Departments / Team X")).desired_width(520.0));
            if r.changed() {
                match take_target(s, typed) {
                    Ok(pasted) => {
                        if pasted {
                            *typed = address::show(&s.space);
                            self.xwiki.url_text = Some(s.url.clone());
                        }
                        self.xwiki.space_problem = None;
                        changed = true;
                    }
                    Err(e) => self.xwiki.space_problem = Some(e),
                }
            }
        });
        match &self.xwiki.space_problem {
            Some(e) => {
                theme::problem(ui, format!("Not kept: {e}."));
            }
            None => {
                theme::hint(ui, "The names from the wiki's top down, with / between them: the first is a space of the wiki, every other a page below it. Or paste the address of the page in your browser: it fills the address, the wiki and this target. Empty: the vault's name. Shale never writes outside this target.");
            }
        }
        let target = self.vault.as_ref().map(|v| plan::target_of(v, &self.vdata.settings.xwiki)).unwrap_or_else(|| Err("no vault is open".into()));
        match (&target, &home) {
            (Ok(t), Ok(h)) => {
                let example = plan::example_of(t, h, &self.xwiki_choice().chosen);
                theme::hint(ui, format!("Example: {example}"));
            }
            (Err(e), _) => {
                theme::problem(ui, format!("The target is not usable: {e}."));
            }
            _ => {}
        }
        changed
    }

    /// How to sign in: a user name and password, or the cookies of a browser session (XWIKI-044, XWIKI-047).
    fn xwiki_login_ui(&mut self, ui: &mut Ui) -> bool {
        theme::section(ui, "Login");
        let mut changed = false;
        let s = &mut self.vdata.settings.xwiki;
        anchor(ui, "xwiki.login", |ui| {
            ui.horizontal_wrapped(|ui| {
                changed |= crate::clickable::pointer(ui.radio_value(&mut s.login, LoginKind::Basic, "User name and password")).changed();
                changed |= crate::clickable::pointer(ui.radio_value(&mut s.login, LoginKind::Cookie, "Browser session cookie")).changed();
            });
        });
        match s.login {
            LoginKind::Basic => {
                anchor(ui, "xwiki.user", |ui| {
                    ui.horizontal(|ui| {
                        ui.label("User name");
                        changed |= ui.add(egui::TextEdit::singleline(&mut s.user).desired_width(240.0)).changed();
                    });
                });
                theme::hint(ui, "For a wiki with XWiki's own login form. A wiki that sends you to a company sign-in page does not take a password: use the browser session cookie.");
            }
            LoginKind::Cookie => {
                theme::hint(ui, "For a wiki that sends you to a company sign-in page (an identity provider). You sign in in the browser, and Shale uses that session, as your browser does; no user name and no password is stored.");
            }
        }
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

    /// The names of the cookies the keyring holds for this server, looked at when no field is being typed in.
    fn xwiki_cookie_stored(&mut self, ui: &Ui) -> Option<Vec<String>> {
        let key = self.vdata.settings.xwiki.url.trim().trim_end_matches('/').to_string();
        if key.is_empty() {
            return None;
        }
        if self.xwiki.cookie_stored.as_ref().is_none_or(|(k, _)| *k != key) && !ui.memory(|m| m.focused().is_some()) {
            let names = crate::secrets::xwiki_cookie_lookup(&key).filter(|s| !s.is_empty()).map(|s| login::cookie_names(s.expose()).into_iter().map(String::from).collect());
            self.xwiki.cookie_stored = Some((key.clone(), names));
        }
        self.xwiki.cookie_stored.as_ref().filter(|(k, _)| *k == key).and_then(|(_, n)| n.clone())
    }

    /// The session cookies: pasted here, cleaned, put into the keyring and gone from the field (XWIKI-048, XWIKI-044).
    fn xwiki_cookie_ui(&mut self, ui: &mut Ui) {
        theme::section(ui, "Browser session");
        theme::hint(
            ui,
            "How to: sign in to the wiki in your browser. Open the developer tools (F12), the tab Storage (Firefox) or Application (Chrome), then Cookies and the address of the wiki. Copy the value of JSESSIONID, and of the cookies username, password, validation and rememberme if they are there, and paste them here as name=value; name=value. A whole Cookie: line copied from the Network tab works too.",
        );
        let key = self.vdata.settings.xwiki.url.trim().trim_end_matches('/').to_string();
        let ready = !key.is_empty() && crate::http_curl::check_url(&key).is_ok();
        let stored = self.xwiki_cookie_stored(ui);
        anchor(ui, "xwiki.cookie", |ui| {
            ui.horizontal(|ui| {
                crate::secrets::password_edit(ui, &mut self.xwiki.cookie, if stored.is_some() { "(unchanged)" } else { "Paste the cookies here" }, 360.0);
                let can = ready && !self.xwiki.cookie.is_empty();
                if ui.add_enabled(can, egui::Button::new("Save the cookie")).on_hover_text("Put it into the system's keyring; the field is emptied").clicked() {
                    match login::cookie_line(self.xwiki.cookie.expose()) {
                        Err(e) => self.xwiki.cookie_problem = Some(e),
                        Ok(line) => {
                            let line = zeroize::Zeroizing::new(line);
                            if crate::secrets::xwiki_cookie_store(&key, &line) {
                                self.xwiki.cookie_stored = Some((key.clone(), Some(login::cookie_names(&line).into_iter().map(String::from).collect())));
                                self.xwiki.cookie.clear();
                                self.xwiki.cookie_problem = None;
                                self.toast("The session cookie is in the keyring".to_string());
                            } else {
                                self.xwiki.cookie_problem = Some("the cookie could not be put into the keyring (is one running?)".to_string());
                            }
                        }
                    }
                }
                // one paste of the JSESSIONID, stored and checked at once (XWIKI-107)
                self.update_cookie_button(ui);
            });
        });
        if let Some(e) = self.xwiki.cookie_problem.clone() {
            theme::problem(ui, format!("The cookie was not kept: {e}."));
        }
        let line = match (&stored, ready) {
            (Some(names), _) => format!("A session for this server is in the keyring ({}).", names.join(", ")),
            (None, true) => "No session is stored for this server yet.".to_string(),
            (None, false) => "Set the address to store a session.".to_string(),
        };
        theme::hint(
            ui,
            format!("{line} It goes into the system's keyring only, never into the vault's settings, which travel with the vault; without a keyring set SHALE_XWIKI_COOKIE for a run of the command. The session ends after a while (the wiki decides when): when a check or a push says that it has expired, sign in again in the browser and paste the new cookies. Anyone who has the cookies can act as you in the wiki until the session ends, so share them with nobody."),
        );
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
        let ready = typed_is_kept && !xw.url.trim().is_empty() && (xw.login == LoginKind::Cookie || !xw.user.trim().is_empty()) && crate::http_curl::check_url(xw.url.trim()).is_ok();
        anchor(ui, "xwiki.check", |ui| {
            ui.horizontal(|ui| {
                let b = ui.add_enabled_ui(ready, |ui| busy::ui::button(ui, &self.busy, &[&XWIKI_CHECK, &XWIKI_PUSH, &XWIKI_DRYRUN], egui::Button::new("Check the connection"))).inner;
                if b.on_hover_text("Ask the server for its version with the stored login (a browser session: also whether it is still signed in), and whether the target page is there and may be edited").clicked() {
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
                    // an expired session: the way out is next to the words (XWIKI-109)
                    if crate::xwiki_export::update_cookie::is_expired(&e) {
                        self.update_cookie_button(ui);
                    }
                }
                None => {}
            }
        }
        anchor(ui, "xwiki.push", |ui| {
            ui.horizontal(|ui| {
                let b = ui.add_enabled_ui(ready, |ui| busy::ui::button(ui, &self.busy, &[&XWIKI_CHECK, &XWIKI_PUSH, &XWIKI_DRYRUN], egui::Button::new("Push to the XWiki"))).inner;
                if b.on_hover_text("Send the chosen notes as pages; a page that was changed in the XWiki is not overwritten").clicked() {
                    self.start_xwiki_push();
                }
                if busy::ui::status(ui, &self.busy, &XWIKI_PUSH) {
                    let step = self.xwiki.step.lock().map(|s| s.clone()).unwrap_or_default();
                    theme::hint(ui, step);
                }
            });
        });
        anchor(ui, "xwiki.dryrun", |ui| {
            ui.horizontal(|ui| {
                let b = ui.add_enabled_ui(ready, |ui| busy::ui::button(ui, &self.busy, &[&XWIKI_CHECK, &XWIKI_PUSH, &XWIKI_DRYRUN], egui::Button::new("Dry run"))).inner;
                if b.on_hover_text("Ask the server and list what a push would create, change, leave alone and refuse; nothing is sent").clicked() {
                    self.start_xwiki_dry_run();
                }
                if busy::ui::status(ui, &self.busy, &XWIKI_DRYRUN) {
                    let step = self.xwiki.step.lock().map(|s| s.clone()).unwrap_or_default();
                    theme::hint(ui, step);
                }
            });
        });
        if !self.busy.is_running(&XWIKI_PUSH) && !self.busy.is_running(&XWIKI_DRYRUN) {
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
                let what = match (s.dry_run, s.cancelled) {
                    (true, true) => "Dry run, cancelled",
                    (true, false) => "Dry run",
                    (false, true) => "Cancelled",
                    (false, false) => "Pushed",
                };
                theme::hint(ui, format!("{what} at {when}: {}", s.line));
                // a push says what it made in its line; the lists of the pages are the dry run's
                let gone = if s.dry_run { "attachments that no note uses would be deleted" } else { "attachments that no note uses were deleted" };
                let none: Vec<String> = Vec::new();
                let (made, changed) = if s.dry_run { (&s.created, &s.changed) } else { (&none, &none) };
                for (heading, lines) in [
                    ("would be created", made),
                    ("would be changed", changed),
                    ("not pushed", &s.problems),
                    (gone, &s.deleted),
                    ("attachments that no note uses stay, not deleted", &s.not_deleted),
                    ("stay in the XWiki, their note is gone", &s.orphans),
                    ("not pushed, outside the home folder", &s.outside),
                    ("warning", &s.warnings),
                ] {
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
                if crate::xwiki_export::update_cookie::is_expired(&e) {
                    self.update_cookie_button(ui);
                }
            }
        }
    }
}
