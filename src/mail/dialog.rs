//! The mail account settings (MAIL-040…MAIL-043): add, edit and remove accounts, enter the
//! password, test the connection and choose which folders are synced.

use crate::app::muted;
use crate::clickable::CollapsingPointer;
use crate::clickable::ComboBoxPointer;
use crate::config::{MailAccount, MailAuth, MailSecurity, OAuthProvider};
use crate::mail::imap_sync::{kind_of, FolderKind};
use crate::mail::ui::{MailView, SignInState, TestState};
use crate::theme;
use eframe::egui::{self, Rect, RichText, Ui};
use std::collections::HashMap;
use std::path::Path;

pub struct MailDialog {
    pub accounts: Vec<MailAccount>,
    /// The port of each account as typed.
    pub ports: Vec<String>,
    /// The SMTP port of each account as typed (MAIL-120).
    pub smtp_ports: Vec<String>,
    /// Seconds a sent mail waits in the outbox, as typed (MAIL-134).
    pub undo_secs: String,
    pub sel: Option<usize>,
    /// Passwords typed this time, by account id; saved when the dialog is closed with Done.
    pub passwords: HashMap<String, crate::secret::Secret>,
    /// Client secrets typed this time, by account id; saved to the keyring with Done.
    pub client_secrets: HashMap<String, crate::secret::Secret>,
    /// Ids of accounts that were removed (their keyring entries are noted with Done and go after the save that holds the list without them in the settings file, CFG-096).
    pub removed: Vec<String>,
    /// The question asked before accounts with drafts or unsent mails are removed (MAIL-255); `Some` while it is open.
    pub remove_ask: Option<String>,
    /// The person answered Remove: the next Done does not ask again.
    pub remove_confirmed: bool,
    /// Id, server and user of each account as the dialog opened (MAIL-199).
    originals: Vec<(String, String, String)>,
    pub minutes: String,
    /// "Mark as read when opened" and its delay in seconds as typed (MAIL-109).
    pub mark_read: bool,
    pub mark_read_secs: String,
    /// The consent to decrypted local storage as it will be saved with Done: the date it was typed, or None (MAIL-180).
    pub consent: Option<String>,
    /// What is typed in the consent field.
    pub consent_phrase: String,
    /// The Encryption section was just opened: scroll it into view.
    scroll_enc: bool,
    /// The same for the key pickers of an account.
    scroll_keys: bool,
    pub error: Option<String>,
    /// Is there a system keyring to keep passwords in?
    pub keyring: bool,
    /// The choice and the plan of "Keep the key unlocked" (MAIL-236).
    pub agent: crate::mail::agent_cache::AgentDialog,
    pub rects: Vec<(String, Rect)>,
}

#[derive(Debug, PartialEq)]
pub enum MailDialogAction {
    Done,
    Cancel,
    /// Test the connection of account `i` (with the password typed, if any).
    Test(usize),
    /// "Sign in in the browser" for account `i`.
    SignIn(usize),
    /// Stop waiting for the browser of account `i`.
    CancelSignIn(usize),
    /// Look again for GnuPG and its keys (MAIL-191).
    DetectGnupg,
    /// "Write with gpgconf": change the agent's cache times (MAIL-236).
    WriteAgentCache(crate::mail::agent_cache::Choice),
    /// Tick or untick a folder.
    ToggleFolder {
        folder: i64,
        enabled: bool,
    },
}

impl MailDialog {
    pub fn new(accounts: Vec<MailAccount>, minutes: u32, keyring: bool) -> MailDialog {
        let ports = accounts.iter().map(|a| a.port.to_string()).collect();
        let smtp_ports = accounts.iter().map(|a| a.smtp_port.to_string()).collect();
        let sel = if accounts.is_empty() { None } else { Some(0) };
        let originals = accounts.iter().map(|a| (a.id.clone(), a.host.clone(), a.user.clone())).collect();
        MailDialog {
            accounts,
            ports,
            smtp_ports,
            undo_secs: "10".into(),
            sel,
            passwords: HashMap::new(),
            client_secrets: HashMap::new(),
            removed: vec![],
            remove_ask: None,
            remove_confirmed: false,
            originals,
            minutes: minutes.to_string(),
            mark_read: true,
            mark_read_secs: "2".into(),
            consent: None,
            consent_phrase: String::new(),
            scroll_enc: false,
            scroll_keys: false,
            error: None,
            keyring,
            agent: Default::default(),
            rects: vec![],
        }
    }

    /// The "mark as read when opened" settings the dialog starts with.
    pub fn with_read_settings(mut self, on: bool, secs: u32) -> MailDialog {
        self.mark_read = on;
        self.mark_read_secs = secs.to_string();
        self
    }

    /// The consent that is stored in the settings now.
    pub fn with_consent(mut self, consent: Option<String>) -> MailDialog {
        self.consent = consent;
        self
    }

    /// Does what is typed equal the consent phrase exactly (case, spaces and all)?
    pub fn phrase_ok(&self) -> bool {
        self.consent_phrase == crate::config::CONSENT_PHRASE
    }

    /// The "Enable encryption" button: only with the exact phrase (MAIL-180). Returns whether it was switched on.
    pub fn give_consent(&mut self, now: i64) -> bool {
        if !self.phrase_ok() {
            return false;
        }
        self.consent = Some(crate::time::full_date(now));
        self.consent_phrase.clear();
        true
    }

    /// Withdraw the consent: decryption stops, nothing already decrypted is deleted (MAIL-184).
    pub fn withdraw_consent(&mut self) {
        self.consent = None;
        self.consent_phrase.clear();
    }

    /// The undo-send time the dialog starts with.
    pub fn with_undo_secs(mut self, secs: u32) -> MailDialog {
        self.undo_secs = secs.to_string();
        self
    }

    /// The undo-send time in seconds, if it is a number.
    pub fn undo_delay(&self) -> Result<u32, String> {
        self.undo_secs.trim().parse::<u32>().ok().filter(|s| *s <= 600).ok_or_else(|| "“Undo send” must be a whole number of seconds (0 = send at once, at most 600).".to_string())
    }

    /// The delay as a number of seconds, if it is one.
    pub fn read_delay(&self) -> Result<u32, String> {
        self.mark_read_secs.trim().parse::<u32>().ok().filter(|s| *s <= 3600).ok_or_else(|| "“Mark as read after” must be a whole number of seconds (0 = at once, at most 3600).".to_string())
    }

    /// An id for a new account: letters and digits, not used by an account that exists or was
    /// removed in this dialog, and with no folder of local mail, drafts or outbox (its mail would be mixed up with the new
    /// account's, and a queued mail of the old one would be sent through the new one, MAIL-255). A folder that cannot be told
    /// to be absent (any error but "not found") counts as there. The search ends after 10000 ids and gives `None` then: no account may get an
    /// empty id, its folders would be the store folder itself.
    pub fn fresh_id(&self, store_root: &Path) -> Option<String> {
        self.fresh_id_avoiding(store_root, &[])
    }

    /// The same, and not one of `also` (ids that were chosen for other accounts and are not in the dialog yet).
    fn fresh_id_avoiding(&self, store_root: &Path, also: &[String]) -> Option<String> {
        (1..10_000)
            .map(|n| format!("mail{n}"))
            .find(|id| !self.accounts.iter().any(|a| &a.id == id) && !self.removed.contains(id) && !also.contains(id) && ["", "drafts", "outbox"].iter().all(|kind| !folder_taken(&store_root.join(kind).join(id))))
    }

    /// Add an empty account. When no id can be chosen (the folder with the local mail cannot be read) nothing is added and the dialog says why.
    pub fn add(&mut self, store_root: &Path) {
        let Some(id) = self.fresh_id(store_root) else {
            self.error = Some(NO_FRESH_ID.into());
            return;
        };
        self.accounts.push(MailAccount { id, ..MailAccount::default() });
        self.ports.push("993".into());
        self.smtp_ports.push("465".into());
        self.sel = Some(self.accounts.len() - 1);
    }

    /// Choosing OAuth2 or a provider: the server and port of the preset, unless the account
    /// already has a server of its own.
    pub fn use_preset_server(&mut self, i: usize) {
        let a = &mut self.accounts[i];
        let presets = [OAuthProvider::Google, OAuthProvider::Microsoft].map(crate::mail::oauth::preset_server);
        let is_preset_host = a.host.trim().is_empty() || presets.iter().flatten().any(|(h, _)| *h == a.host.trim());
        if let (true, Some((host, port))) = (is_preset_host, crate::mail::oauth::preset_server(a.oauth_provider)) {
            a.host = host.to_string();
            a.port = port;
            a.security = MailSecurity::ImplicitTls;
            self.ports[i] = port.to_string();
        }
        // sending: the preset's SMTP server, unless the account has one of its own (MAIL-120)
        let smtp_presets = [OAuthProvider::Google, OAuthProvider::Microsoft].map(crate::mail::oauth::preset_smtp);
        let a = &mut self.accounts[i];
        let is_preset_smtp = a.smtp_host.trim().is_empty() || smtp_presets.iter().flatten().any(|(h, ..)| *h == a.smtp_host.trim());
        if let (true, Some((host, port, sec, stores))) = (is_preset_smtp, crate::mail::oauth::preset_smtp(a.oauth_provider)) {
            a.smtp_host = host.to_string();
            a.smtp_port = port;
            a.smtp_security = sec;
            a.server_stores_sent = stores;
            self.smtp_ports[i] = port.to_string();
        }
    }

    pub fn remove(&mut self, i: usize) {
        if i < self.accounts.len() {
            let a = self.accounts.remove(i);
            self.ports.remove(i);
            self.smtp_ports.remove(i);
            self.removed.push(a.id);
            self.sel = if self.accounts.is_empty() { None } else { Some(i.min(self.accounts.len() - 1)) };
        }
    }

    /// The ids of the accounts that `split_changed_mailboxes` would give a new id (their server or user was changed).
    pub fn changed_ids(&self) -> Vec<String> {
        self.accounts.iter().filter(|a| self.originals.iter().find(|o| o.0 == a.id).is_some_and(|(_, host, user)| !(a.host.trim().eq_ignore_ascii_case(host.trim()) && a.user.trim() == user.trim()))).map(|a| a.id.clone()).collect()
    }

    /// An existing account that now has another server or user is another mailbox: it gets a new id and the old id
    /// is treated as removed, so the old local copy and queued actions are never applied to the new mailbox (MAIL-199).
    /// Typed passwords and secrets move to the new id. Call after `validate`. Returns (old id, new id) of each such account.
    /// Every new id is found before anything is changed: when one cannot be, `Err` says why and the dialog, its passwords and its lists are as they were.
    pub fn split_changed_mailboxes(&mut self, store_root: &Path) -> Result<Vec<(String, String)>, String> {
        let mut fresh: Vec<String> = vec![];
        for _ in self.changed_ids() {
            fresh.push(self.fresh_id_avoiding(store_root, &fresh).ok_or_else(|| NO_FRESH_ID.to_string())?);
        }
        let mut fresh = fresh.into_iter();
        let mut changed = vec![];
        for i in 0..self.accounts.len() {
            let Some((_, host, user)) = self.originals.iter().find(|o| o.0 == self.accounts[i].id).cloned() else { continue };
            let a = &self.accounts[i];
            if a.host.trim().eq_ignore_ascii_case(host.trim()) && a.user.trim() == user.trim() {
                continue;
            }
            let old = a.id.clone();
            self.removed.push(old.clone());
            let Some(new) = fresh.next() else { continue };
            self.accounts[i].id = new.clone();
            if let Some(p) = self.passwords.remove(&old) {
                self.passwords.insert(new.clone(), p);
            }
            if let Some(p) = self.client_secrets.remove(&old) {
                self.client_secrets.insert(new.clone(), p);
            }
            self.originals.push((new.clone(), self.accounts[i].host.clone(), self.accounts[i].user.clone()));
            changed.push((old, new));
        }
        Ok(changed)
    }

    /// Check what was typed and put the ports into the accounts; the reason if something is wrong.
    pub fn validate(&mut self) -> Result<u32, String> {
        for ((a, p), sp) in self.accounts.iter_mut().zip(&self.ports).zip(&self.smtp_ports) {
            let label = if a.name.trim().is_empty() { a.host.clone() } else { a.name.clone() };
            if a.host.trim().is_empty() {
                return Err("Every account needs a server (host name).".into());
            }
            if a.user.trim().is_empty() {
                return Err(format!("“{label}” needs a user name."));
            }
            if a.auth == MailAuth::OAuth2 {
                if a.oauth_client_id.trim().is_empty() {
                    return Err(format!("“{label}” needs the client ID of your OAuth2 app."));
                }
                if a.oauth_provider == OAuthProvider::Custom {
                    crate::mail::oauth::OAuthConfig::for_account(a, None).map_err(|e| format!("“{label}”: {e}"))?;
                }
            }
            a.port = p.trim().parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(|| format!("“{label}”: the port must be a number between 1 and 65535."))?;
            a.host = a.host.trim().to_string();
            a.user = a.user.trim().to_string();
            a.name = a.name.trim().to_string();
            // sending: optional, but what is typed must make sense
            a.smtp_host = a.smtp_host.trim().to_string();
            a.smtp_port = sp.trim().parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(|| format!("“{label}”: the SMTP port must be a number between 1 and 65535."))?;
            a.from_name = a.from_name.trim().to_string();
            a.from_address = a.from_address.trim().to_string();
            if !a.from_address.is_empty() {
                crate::mail::compose::sender(&a.from_name, &a.from_address).map_err(|e| format!("“{label}”: {e}"))?;
            }
            if a.from_name.contains(['\r', '\n']) {
                return Err(format!("“{label}”: the sender name may not contain a line break."));
            }
        }
        self.read_delay()?;
        self.undo_delay()?;
        self.minutes.trim().parse::<u32>().map_err(|_| "“Sync every” must be a whole number of minutes (0 = never).".to_string())
    }
}

/// Said when no new account id can be chosen (`fresh_id` is `None`): the folders that hold the local mail cannot be looked at.
const NO_FRESH_ID: &str = "The folder with the local mail cannot be read, so no new account can be set up now. Nothing was changed. Check the folder and try again.";

/// Is there something at `path`, or can that not be told? Only "not found" means it is free (MAIL-255).
fn folder_taken(path: &Path) -> bool {
    !matches!(std::fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

/// The dialog's content.
pub fn show(ui: &mut Ui, d: &mut MailDialog, mail: &MailView) -> Option<MailDialogAction> {
    let mut rects: Vec<(String, Rect)> = Vec::new();
    let mut out = None;
    crate::theme::prose(
        ui,
        muted(
            "Shale reads your mail over IMAP and keeps a local copy. Syncing never changes anything on the server; only what you do yourself does (mark read, flag, move, delete). The local copy is not encrypted: use full-disk encryption.",
        )
        .size(12.5),
    );
    ui.horizontal_top(|ui| {
        // the list of accounts
        ui.vertical(|ui| {
            ui.set_width(170.0);
            for i in 0..d.accounts.len() {
                let a = &d.accounts[i];
                let label = if !a.name.trim().is_empty() {
                    a.name.clone()
                } else if !a.host.is_empty() {
                    a.host.clone()
                } else {
                    "New account".to_string()
                };
                let r = ui.selectable_label(d.sel == Some(i), label);
                rects.push((format!("md:acct:{i}"), r.rect));
                if r.clicked() {
                    d.sel = Some(i);
                }
            }
            let r = ui.button("Add account");
            rects.push(("md:add".into(), r.rect));
            if r.clicked() {
                d.add(&mail.root);
            }
            if let Some(i) = d.sel {
                let r = ui.button("Remove account");
                rects.push(("md:remove".into(), r.rect));
                if r.on_hover_text("The settings and the saved password go. The mail already copied, the drafts and the mails not yet sent stay on this computer; Mail shows them under “Not in the settings”, and nothing is sent from them.")
                    .clicked()
                {
                    d.remove(i);
                }
            }
        });
        ui.add_space(12.0);
        ui.vertical(|ui| {
            ui.set_width((ui.available_width()).max(360.0));
            let Some(i) = d.sel.filter(|i| *i < d.accounts.len()) else {
                ui.label(muted("Add an account to read your mail here."));
                return;
            };
            account_form(ui, d, i, mail, &mut rects, &mut out);
        });
    });
    theme::section_break(ui);
    ui.horizontal(|ui| {
        ui.label("Fetch new mail every");
        let r = ui.add(egui::TextEdit::singleline(&mut d.minutes).desired_width(36.0));
        rects.push(("md:minutes".into(), r.rect));
        ui.label("minutes while Shale runs (0 = only with the Sync button)");
    });
    ui.horizontal(|ui| {
        let r = crate::clickable::pointer(ui.checkbox(&mut d.mark_read, "Mark as read when opened, after"));
        rects.push(("md:mark-read".into(), r.rect));
        let r = ui.add_enabled(d.mark_read, egui::TextEdit::singleline(&mut d.mark_read_secs).desired_width(36.0));
        rects.push(("md:mark-read-secs".into(), r.rect));
        ui.label("seconds (the server is told; 0 = at once)");
    });
    ui.horizontal(|ui| {
        ui.label("Undo send: a sent mail waits");
        let r = ui.add(egui::TextEdit::singleline(&mut d.undo_secs).desired_width(36.0));
        rects.push(("md:undo-secs".into(), r.rect));
        ui.label("seconds in the outbox, where you can take it back (0 = send at once)");
    });
    theme::section_break(ui);
    encryption_section(ui, d, mail, &mut rects, &mut out);
    d.rects = rects;
    out
}

/// The dialog's footer: the error of the last try, and the buttons. Kept below the scrolling
/// content (NAV-028); call it after [`show`] in the same frame.
pub fn footer(ui: &mut Ui, d: &mut MailDialog) -> Option<MailDialogAction> {
    let mut out = None;
    // accounts with drafts or unsent mails are removed only after the person says so; Cancel changes nothing and leaves everything typed
    if let Some(q) = d.remove_ask.clone() {
        ui.label(RichText::new(q).color(theme::palette().text));
        ui.horizontal(|ui| {
            let r = ui.button("Remove");
            d.rects.push(("md:remove-yes".into(), r.rect));
            if r.clicked() {
                d.remove_ask = None;
                d.remove_confirmed = true;
                out = Some(MailDialogAction::Done);
            }
            let r = ui.button("Cancel");
            d.rects.push(("md:remove-no".into(), r.rect));
            if r.clicked() {
                d.remove_ask = None;
            }
        });
        return out;
    }
    if let Some(e) = &d.error {
        ui.label(RichText::new(e.as_str()).color(theme::palette().link_missing));
    }
    ui.horizontal(|ui| {
        let r = ui.button("Done");
        d.rects.push(("md:done".into(), r.rect));
        if r.clicked() {
            out = Some(MailDialogAction::Done);
        }
        let r = ui.button("Cancel");
        d.rects.push(("md:cancel".into(), r.rect));
        if r.clicked() {
            out = Some(MailDialogAction::Cancel);
        }
    });
    out
}

fn account_form(ui: &mut Ui, d: &mut MailDialog, i: usize, mail: &MailView, rects: &mut Vec<(String, Rect)>, out: &mut Option<MailDialogAction>) {
    let id = d.accounts[i].id.clone();
    egui::Grid::new(("mail-form", i)).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
        ui.label("Name");
        let r = ui.add(egui::TextEdit::singleline(&mut d.accounts[i].name).hint_text("shown in the folder list").desired_width(300.0));
        rects.push(("md:name".into(), r.rect));
        ui.end_row();
        ui.label("Server");
        let r = ui.add(egui::TextEdit::singleline(&mut d.accounts[i].host).hint_text("imap.example.com").desired_width(300.0));
        rects.push(("md:host".into(), r.rect));
        ui.end_row();
        ui.label("Security");
        ui.horizontal(|ui| {
            for (sec, text) in [(MailSecurity::ImplicitTls, "TLS (usually port 993)"), (MailSecurity::StartTls, "STARTTLS (usually port 143)")] {
                let r = crate::clickable::pointer(ui.radio(d.accounts[i].security == sec, text));
                rects.push((format!("md:sec:{sec:?}"), r.rect));
                if r.clicked() && d.accounts[i].security != sec {
                    // the port follows the mode as long as it is still the usual one of the old mode
                    if d.ports[i].trim() == d.accounts[i].security.default_port().to_string() {
                        d.ports[i] = sec.default_port().to_string();
                    }
                    d.accounts[i].security = sec;
                }
            }
        });
        ui.end_row();
        ui.label("Port");
        let r = ui.add(egui::TextEdit::singleline(&mut d.ports[i]).desired_width(70.0));
        rects.push(("md:port".into(), r.rect));
        ui.end_row();
        ui.label("User name");
        let r = ui.add(egui::TextEdit::singleline(&mut d.accounts[i].user).desired_width(300.0));
        rects.push(("md:user".into(), r.rect));
        ui.end_row();
        ui.label("Sign in with");
        ui.horizontal(|ui| {
            let r = crate::clickable::pointer(ui.radio(d.accounts[i].auth == MailAuth::Password, "Password"));
            rects.push(("md:auth-password".into(), r.rect));
            if r.clicked() {
                d.accounts[i].auth = MailAuth::Password;
            }
            let r = crate::clickable::pointer(ui.radio(d.accounts[i].auth == MailAuth::OAuth2, "OAuth2 (in the browser)"));
            rects.push(("md:auth-oauth2".into(), r.rect));
            if r.clicked() {
                d.accounts[i].auth = MailAuth::OAuth2;
                d.use_preset_server(i);
            }
        });
        ui.end_row();
        if d.accounts[i].auth == MailAuth::Password {
            ui.label("Password");
            let pw = d.passwords.entry(id.clone()).or_default();
            let r = crate::secrets::password_edit(ui, pw, "leave empty to keep the saved one", 300.0);
            rects.push(("md:password".into(), r.rect));
            ui.end_row();
        } else {
            oauth_rows(ui, d, i, &id, rects);
        }
    });
    // sending (MAIL-120): folded away until it is needed, so the form stays short
    theme::section_break(ui);
    let open_now = !d.accounts[i].smtp_host.trim().is_empty();
    let head = egui::CollapsingHeader::new(RichText::new("Sending (SMTP)").color(theme::palette().text)).id_salt(("mail-smtp", i)).default_open(open_now).show_pointer(ui, |ui| {
        egui::Grid::new(("mail-smtp-form", i)).num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            ui.label("SMTP server");
            let r = ui.add(egui::TextEdit::singleline(&mut d.accounts[i].smtp_host).hint_text("smtp.example.com (empty: this account does not send)").desired_width(300.0));
            rects.push(("md:smtp-host".into(), r.rect));
            ui.end_row();
            ui.label("Security");
            ui.horizontal(|ui| {
                for (sec, text) in [(MailSecurity::ImplicitTls, "TLS (usually port 465)"), (MailSecurity::StartTls, "STARTTLS (usually port 587)")] {
                    let r = crate::clickable::pointer(ui.radio(d.accounts[i].smtp_security == sec, text));
                    rects.push((format!("md:smtp-sec:{sec:?}"), r.rect));
                    if r.clicked() && d.accounts[i].smtp_security != sec {
                        if d.smtp_ports[i].trim() == d.accounts[i].smtp_security.smtp_default_port().to_string() {
                            d.smtp_ports[i] = sec.smtp_default_port().to_string();
                        }
                        d.accounts[i].smtp_security = sec;
                    }
                }
            });
            ui.end_row();
            ui.label("Port");
            let r = ui.add(egui::TextEdit::singleline(&mut d.smtp_ports[i]).desired_width(70.0));
            rects.push(("md:smtp-port".into(), r.rect));
            ui.end_row();
            ui.label("Your name");
            let r = ui.add(egui::TextEdit::singleline(&mut d.accounts[i].from_name).hint_text("as the recipient sees it").desired_width(300.0));
            rects.push(("md:from-name".into(), r.rect));
            ui.end_row();
            ui.label("Your address");
            let r = ui.add(egui::TextEdit::singleline(&mut d.accounts[i].from_address).hint_text("empty: the user name, if it is an address").desired_width(300.0));
            rects.push(("md:from-addr".into(), r.rect));
            ui.end_row();
            ui.label("Signature");
            let r = ui.add(egui::TextEdit::multiline(&mut d.accounts[i].signature).desired_rows(3).desired_width(300.0));
            rects.push(("md:signature".into(), r.rect));
            ui.end_row();
        });
        let r = crate::clickable::pointer(ui.checkbox(&mut d.accounts[i].server_stores_sent, "The server saves sent mail in Sent by itself (Gmail does): Shale then does not add a copy"));
        rects.push(("md:server-stores".into(), r.rect));
        let r = crate::clickable::pointer(ui.checkbox(&mut d.accounts[i].user_agent_header, "Add a User-Agent header (tells the recipient this was written with Shale; off for privacy)"));
        rects.push(("md:user-agent".into(), r.rect));
        crate::theme::prose(
            ui,
            muted("Sending always uses an encrypted connection and the sign-in above (the same password, or the same OAuth2 sign-in). “Test connection” also signs in to the SMTP server; it never sends a mail.").size(12.0),
        );
    });
    rects.push(("md:smtp-header".into(), head.header_response.rect));
    if d.accounts[i].auth == MailAuth::OAuth2 {
        crate::theme::prose(
            ui,
            muted("Shale needs an OAuth2 client ID that you register yourself with Google or Microsoft (see the README). Shale opens your browser for the sign-in and keeps only a refresh token, in the system keyring.").size(12.0),
        );
        sign_in_row(ui, i, &id, mail, rects, out);
    }
    crate::theme::prose(
        ui,
        muted(if d.keyring {
            "Passwords, client secrets and sign-in tokens are kept in the system keyring, never in the settings file."
        } else {
            "No system keyring was found (install libsecret / secret-tool to use one). A password is not saved anywhere: Shale asks for it again each time it starts and keeps it in memory only. An OAuth2 sign-in lasts until Shale quits."
        })
        .size(12.0),
    );
    ui.horizontal(|ui| {
        let running = matches!(mail.tests.get(&id), Some(TestState::Running));
        let r = ui.add_enabled(!running, egui::Button::new("Test connection"));
        rects.push(("md:test".into(), r.rect));
        if r.clicked() {
            *out = Some(MailDialogAction::Test(i));
        }
        match mail.tests.get(&id) {
            Some(TestState::Running) => {
                ui.label(muted("Connecting…"));
            }
            Some(TestState::Ok(t)) => {
                ui.label(RichText::new(t.as_str()).color(theme::palette().tag));
            }
            Some(TestState::Failed(e)) => {
                ui.label(RichText::new(e.as_str()).color(theme::palette().link_missing));
            }
            None => {}
        }
    });
    // signing and encrypting (MAIL-190): which key of GnuPG belongs to this account
    theme::section_break(ui);
    let have_key = !d.accounts[i].pgp_key.is_empty() || !d.accounts[i].smime_key.is_empty();
    let head = egui::CollapsingHeader::new(RichText::new("Signing and encrypting").color(theme::palette().text)).id_salt(("mail-keys", i)).default_open(have_key).show_pointer(ui, |ui| key_rows(ui, d, i, mail, rects));
    rects.push(("md:keys-header".into(), head.header_response.rect));
    if head.header_response.clicked() {
        d.scroll_keys = true;
    }
    if let (true, Some(body)) = (d.scroll_keys, &head.body_response) {
        ui.scroll_to_rect(body.rect, Some(egui::Align::Min));
        d.scroll_keys = false;
    }
    // which folders are synced
    let folders = mail.account_folders(&id);
    theme::section(ui, "Folders to sync");
    if folders.is_empty() {
        crate::theme::prose(ui, muted("The folders appear after “Test connection” or the first sync.").size(12.0));
        return;
    }
    egui::ScrollArea::vertical().id_salt(("mail-folder-boxes", i)).max_height(170.0).auto_shrink([false, true]).show(ui, |ui| {
        for f in &folders {
            let kind = kind_of(f);
            let never = matches!(kind, FolderKind::Trash | FolderKind::Junk);
            let mut on = f.sync_enabled && !never;
            ui.horizontal(|ui| {
                let (depth, label) = mail.tree_entry(f);
                ui.add_space(depth as f32 * 14.0);
                let r = crate::clickable::pointer(ui.add_enabled(!never, egui::Checkbox::new(&mut on, label)));
                rects.push((format!("md:folder:{}", f.id), r.rect));
                if r.changed() {
                    *out = Some(MailDialogAction::ToggleFolder { folder: f.id, enabled: on });
                }
                // whether new mail of the folder is announced by the bell (NOTIF-098)
                let mut notify = crate::mail::notice::chosen(&d.accounts[i], f);
                let r = crate::clickable::pointer(ui.checkbox(&mut notify, "Notify"));
                rects.push((format!("md:notify:{}", f.id), r.rect));
                if r.changed() {
                    crate::mail::notice::set_chosen(&mut d.accounts[i], f, notify);
                }
                match kind {
                    FolderKind::Trash | FolderKind::Junk => {
                        crate::theme::prose(ui, muted("never synced automatically; loaded when you open it").size(12.0));
                    }
                    FolderKind::All => {
                        crate::theme::prose(ui, muted("every message again: off by default; loaded when you open it").size(12.0));
                    }
                    FolderKind::Normal => {}
                }
            });
        }
    });
}

/// The OAuth2 rows of the form: provider, endpoints (Custom), client ID and secret.
fn oauth_rows(ui: &mut Ui, d: &mut MailDialog, i: usize, id: &str, rects: &mut Vec<(String, Rect)>) {
    ui.label("Provider");
    ui.horizontal(|ui| {
        for p in [OAuthProvider::Google, OAuthProvider::Microsoft, OAuthProvider::Custom] {
            let r = crate::clickable::pointer(ui.radio(d.accounts[i].oauth_provider == p, p.label()));
            rects.push((format!("md:provider:{}", p.label()), r.rect));
            if r.clicked() && d.accounts[i].oauth_provider != p {
                d.accounts[i].oauth_provider = p;
                d.use_preset_server(i);
            }
        }
    });
    ui.end_row();
    if d.accounts[i].oauth_provider == OAuthProvider::Custom {
        ui.label("Authorization address");
        let r = ui.add(egui::TextEdit::singleline(&mut d.accounts[i].oauth_auth_url).hint_text("https://id.example.com/authorize").desired_width(300.0));
        rects.push(("md:oauth-auth-url".into(), r.rect));
        ui.end_row();
        ui.label("Token address");
        let r = ui.add(egui::TextEdit::singleline(&mut d.accounts[i].oauth_token_url).hint_text("https://id.example.com/token").desired_width(300.0));
        rects.push(("md:oauth-token-url".into(), r.rect));
        ui.end_row();
        ui.label("Scope");
        let r = ui.add(egui::TextEdit::singleline(&mut d.accounts[i].oauth_scope).hint_text("mail").desired_width(300.0));
        rects.push(("md:oauth-scope".into(), r.rect));
        ui.end_row();
    }
    ui.label("Client ID");
    let r = ui.add(egui::TextEdit::singleline(&mut d.accounts[i].oauth_client_id).hint_text("from your Google or Microsoft app registration").desired_width(300.0));
    rects.push(("md:oauth-client-id".into(), r.rect));
    ui.end_row();
    ui.label("Client secret");
    let sec = d.client_secrets.entry(id.to_string()).or_default();
    let r = crate::secrets::password_edit(ui, sec, "only if the provider asks for one (Google does); empty keeps the saved one", 300.0);
    rects.push(("md:oauth-client-secret".into(), r.rect));
    ui.end_row();
}

/// The sign-in button with its waiting note, Cancel and the result.
fn sign_in_row(ui: &mut Ui, i: usize, id: &str, mail: &MailView, rects: &mut Vec<(String, Rect)>, out: &mut Option<MailDialogAction>) {
    ui.horizontal_wrapped(|ui| {
        let state = mail.signins.get(id);
        let waiting = matches!(state, Some(SignInState::Waiting { .. }));
        let known_in = matches!(state, Some(SignInState::Done { .. })) || mail.signed_in.get(id) == Some(&true);
        let r = ui.add_enabled(!waiting, egui::Button::new(if known_in { "Sign in again" } else { crate::mail::oauth::SIGN_IN_BUTTON }));
        rects.push(("md:signin".into(), r.rect));
        if r.clicked() {
            *out = Some(MailDialogAction::SignIn(i));
        }
        match state {
            Some(SignInState::Waiting { url, .. }) => {
                crate::theme::prose(ui, muted("Waiting for the browser… (it is given up after 5 minutes)"));
                let r = ui.button("Cancel");
                rects.push(("md:signin-cancel".into(), r.rect));
                if r.clicked() {
                    *out = Some(MailDialogAction::CancelSignIn(i));
                }
                if let Some(u) = url {
                    let r = ui.button("Copy the sign-in address").on_hover_text("If no browser opened, paste this into one");
                    rects.push(("md:signin-copy".into(), r.rect));
                    if r.clicked() {
                        ui.ctx().copy_text(u.clone());
                    }
                }
            }
            Some(SignInState::Done { user, kept }) => {
                let who = user.as_ref().map(|u| format!(" as {u}")).unwrap_or_default();
                ui.label(RichText::new(format!("Signed in{who}.")).color(theme::palette().tag));
                if !kept {
                    ui.label(muted("(not saved: no keyring)"));
                }
            }
            Some(SignInState::Failed(e)) => {
                ui.label(RichText::new(e.as_str()).color(theme::palette().link_missing));
            }
            None => match mail.signed_in.get(id) {
                Some(true) => {
                    crate::theme::prose(ui, muted("Signed in. The refresh token is in the keyring."));
                }
                Some(false) => {
                    ui.label(muted("Not signed in."));
                }
                None => {}
            },
        }
    });
}

/// The Encryption section (MAIL-180, MAIL-184, MAIL-191): what GnuPG there is, the red warning and the consent
/// field, the keys, and how to bring keys over from Thunderbird.
fn encryption_section(ui: &mut Ui, d: &mut MailDialog, mail: &MailView, rects: &mut Vec<(String, Rect)>, out: &mut Option<MailDialogAction>) {
    use crate::config::CryptoStandard;
    let head = egui::CollapsingHeader::new(RichText::new("Encryption (OpenPGP and S/MIME)").color(theme::palette().text)).id_salt("mail-encryption").default_open(d.consent.is_some()).show_pointer(ui, |ui| {
        crate::theme::prose(ui, muted("Shale signs, verifies, encrypts and decrypts with the GnuPG on this computer (gpg for OpenPGP, gpgsm for S/MIME). It never sees your keys or passphrases: GnuPG and its passphrase dialog do that. Verifying a signature needs no setting; decrypting does.").size(12.0));
        // the red warning, always visible when the section is open
        let red = egui::Color32::from_rgb(200, 40, 40);
        let r = egui::Frame::new().fill(egui::Color32::from_rgb(90, 20, 20)).stroke(egui::Stroke::new(2.0, red)).corner_radius(egui::CornerRadius::same(4)).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("ENCRYPTED MAILS WILL ALWAYS BE STORED DECRYPTED LOCALLY").strong().size(15.0).color(egui::Color32::from_rgb(255, 150, 150)));
            ui.label(RichText::new("Once a mail is decrypted, its decrypted copy and its text for the search are kept on this computer, unencrypted, in the mail folder (only you can enter it; full-disk encryption is what protects it). The encrypted original stays as it is. Mails are decrypted when you open them, not before.").color(theme::palette().text).size(12.5));
        });
        rects.push(("md:enc-banner".into(), r.response.rect));
        if let Some(when) = d.consent.clone() {
            ui.label(RichText::new(format!("Encryption is on (agreed {when}).")).color(theme::palette().tag));
            let r = ui.button("Withdraw consent");
            rects.push(("md:enc-withdraw".into(), r.rect));
            if r.clicked() {
                d.withdraw_consent();
            }
            crate::theme::prose(ui, muted("Withdrawing stops decrypting new mails. It deletes nothing: mails that were already decrypted keep their decrypted copies and search text on this computer, and are still shown. Click Done to save.").size(12.0));
        } else {
            ui.label("To switch encryption on, type exactly:");
            ui.label(RichText::new(crate::config::CONSENT_PHRASE).strong().color(theme::palette().text_strong));
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut d.consent_phrase).desired_width(300.0).hint_text("type the sentence above"));
                rects.push(("md:enc-phrase".into(), r.rect));
                let ok = d.phrase_ok();
                let r = ui.add_enabled(ok, egui::Button::new("Enable encryption"));
                rects.push(("md:enc-enable".into(), r.rect));
                if r.clicked() {
                    d.give_consent(crate::time::now());
                }
            });
            crate::theme::prose(ui, muted("Without it, encrypted mail shows “Encrypted — enable encryption in the settings” and nothing is decrypted or stored. Click Done to save.").size(12.0));
        }
        theme::section_break(ui);
        ui.horizontal(|ui| {
            ui.label(RichText::new("GnuPG on this computer").color(theme::palette().muted));
            let r = ui.small_button("Check again");
            rects.push(("md:enc-detect".into(), r.rect));
            if r.clicked() {
                *out = Some(MailDialogAction::DetectGnupg);
            }
        });
        // the answer has a fixed height, whether it is still on its way, short or long: nothing around it moves when it arrives or
        // changes, and a long list scrolls inside (MAIL-191)
        let room = GNUPG_RESULT_LINES * (ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y);
        egui::ScrollArea::vertical().id_salt("gnupg-answer").max_height(room).min_scrolled_height(room).auto_shrink([false, false]).show(ui, |ui| {
            match &mail.gnupg_info {
                None => {
                    ui.label(muted("Looking…"));
                }
                Some(info) => {
                    for std in [CryptoStandard::OpenPgp, CryptoStandard::Smime] {
                        match info.version(std) {
                            Some(Ok(v)) => {
                                ui.label(RichText::new(format!("{} ({}): {v}", std.label(), std.program())).color(theme::palette().text).size(12.5));
                                let keys = info.keys(std);
                                if keys.is_empty() {
                                    crate::theme::prose(ui, muted("  no secret keys found: signing and decrypting need one; see below to import yours").size(12.0));
                                }
                                for k in keys {
                                    let note = if k.usable() { "" } else { " (expired, revoked or disabled)" };
                                    crate::theme::prose(ui, muted(format!("  {} · {}{note}", k.label(), crate::mail::ui::short_fingerprint(&k.fingerprint))).size(12.0));
                                    if let Some(hint) = crate::mail::ui::weak_key_hint(k) {
                                        crate::theme::prose(ui, muted(format!("    {hint}")).size(12.0));
                                    }
                                }
                            }
                            Some(Err(e)) => {
                                ui.label(RichText::new(format!("{}: {e}", std.label())).color(theme::palette().link_missing).size(12.5));
                            }
                            None => {}
                        }
                    }
                }
            }
        });
        agent_block(ui, d, mail, rects, out);
        theme::section(ui, "Bringing your keys here");
        crate::theme::prose(
            ui,
            muted(
                "Thunderbird keeps its OpenPGP keys in its own store, not in GnuPG's. To use the same keys: in Thunderbird open Account settings → End-to-End Encryption, choose your key, “Backup secret key to file”, then run   gpg --import backup.asc   (and import the public keys of your correspondents the same way). S/MIME certificates: Thunderbird → Settings → Privacy & Security → Manage S/MIME Certificates → Backup, then   gpgsm --import backup.p12   and add the issuer's fingerprint to ~/.gnupg/trustlist.txt. Shale never fetches keys from the network by itself; to look one up by hand use   gpg --locate-keys name@example.org   (WKD).",
            )
            .size(12.0),
        );
    });
    rects.push(("md:enc-header".into(), head.header_response.rect));
    if head.header_response.clicked() {
        d.scroll_enc = true;
    }
    // only when the section is fully open: its body grows while it opens, and a scroll to a short body is cut off
    if let (true, Some(body), true) = (d.scroll_enc, &head.body_response, head.openness >= 1.0) {
        // the form scrolls; bring the opened section to the top of what is visible
        ui.scroll_to_rect(body.rect, Some(egui::Align::Min));
        d.scroll_enc = false;
    }
}

/// "Keep the key unlocked" (MAIL-235, MAIL-236, MAIL-237): how long the agent keeps a passphrase, a change with gpgconf that
/// is shown first and written only by the second click, the same by hand, and the keyring tip. Shale never sees a passphrase.
fn agent_block(ui: &mut Ui, d: &mut MailDialog, mail: &MailView, rects: &mut Vec<(String, Rect)>, out: &mut Option<MailDialogAction>) {
    use crate::mail::agent_cache::{keyring_tip, manual_lines, Choice, Os, Plan, RELOAD_COMMAND};
    theme::section(ui, "Keeping the key unlocked");
    ui.label(muted("GnuPG's agent asks for the passphrase again after a while, and always after it is restarted. Shale never sees the passphrase: the times are GnuPG's own setting.").size(12.0));
    // fixed height like the answer above, so nothing moves when the times arrive
    let room = AGENT_STATUS_LINES * (ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y);
    egui::ScrollArea::vertical().id_salt("agent-status").max_height(room).min_scrolled_height(room).auto_shrink([false, false]).show(ui, |ui| match &mail.agent.info {
        None => {
            ui.label(muted("Looking…"));
        }
        Some(Err(e)) => {
            ui.label(RichText::new(format!("The cache times could not be read: {e}")).color(theme::palette().link_missing).size(12.5));
        }
        Some(Ok(info)) => {
            ui.label(RichText::new(info.words()).color(theme::palette().text).size(12.5));
            if let Some(note) = info.external_cache_note() {
                ui.label(RichText::new(note).color(theme::palette().link_missing).size(12.0));
            }
        }
    });
    let info = mail.agent.info.as_ref().and_then(|i| i.as_ref().ok());
    ui.horizontal(|ui| {
        ui.label("Ask for the passphrase again after:");
        let r = egui::ComboBox::from_id_salt("agent-choice").selected_text(d.agent.choice.label()).show_pointer(ui, |ui| {
            for c in Choice::ALL {
                let r = ui.selectable_label(d.agent.choice == c, c.label());
                rects.push((format!("md:agent-choice:{}", c.key()), r.rect));
                if r.clicked() {
                    d.agent.choice = c;
                }
            }
        });
        rects.push(("md:agent-choice".into(), r.response.rect));
        let r = ui.add_enabled(info.is_some() && !mail.agent.writing && !d.agent.plan_open, egui::Button::new("Change with gpgconf…"));
        rects.push(("md:agent-change".into(), r.rect));
        if r.clicked() {
            d.agent.plan_open = true;
        }
    });
    if let (true, Some(info)) = (d.agent.plan_open, info) {
        let plan = Plan::new(&info.homedir, d.agent.choice);
        let r = egui::Frame::new().stroke(egui::Stroke::new(1.0, theme::palette().text)).corner_radius(egui::CornerRadius::same(4)).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(plan.describe()).color(theme::palette().text).size(12.5));
            ui.horizontal(|ui| {
                let r = ui.button("Write with gpgconf");
                rects.push(("md:agent-write".into(), r.rect));
                if r.clicked() {
                    d.agent.plan_open = false;
                    *out = Some(MailDialogAction::WriteAgentCache(d.agent.choice));
                }
                let r = ui.button("Cancel");
                rects.push(("md:agent-cancel".into(), r.rect));
                if r.clicked() {
                    d.agent.plan_open = false;
                }
            });
        });
        rects.push(("md:agent-plan".into(), r.response.rect));
    }
    if mail.agent.writing {
        ui.label(muted("Writing…").size(12.0));
    }
    match &mail.agent.written {
        Some(Ok(())) => {
            ui.label(RichText::new("Written, and the agent was told to reload. The times above are read again from GnuPG.").color(theme::palette().tag).size(12.5));
        }
        Some(Err(e)) => {
            ui.label(RichText::new(format!("Not changed: {e}")).color(theme::palette().link_missing).size(12.5));
        }
        None => {}
    }
    theme::section(ui, "The same by hand");
    let file = info.map(|i| i.homedir.join("gpg-agent.conf").display().to_string()).unwrap_or_else(|| "gpg-agent.conf in GnuPG's home folder (gpgconf --list-dirs)".into());
    let lines = manual_lines(d.agent.choice.seconds());
    ui.label(muted(format!("Put these lines into {file}, then run   {RELOAD_COMMAND}")).size(12.0));
    ui.label(RichText::new(lines.trim_end()).monospace().size(12.0).color(theme::palette().text));
    let r = ui.small_button("Copy lines");
    rects.push(("md:agent-copy".into(), r.rect));
    if r.clicked() {
        ui.ctx().copy_text(lines);
    }
    ui.label(muted(format!("Keep it in the keyring instead: {}", keyring_tip(Os::current()))).size(12.0));
}

const AGENT_STATUS_LINES: f32 = 3.0;

/// Lines of height of GnuPG's answer in the Encryption section: the two versions and a few keys; more scroll.
const GNUPG_RESULT_LINES: f32 = 5.0;

/// The key pickers of an account (MAIL-190): the OpenPGP key and the S/MIME certificate, sign by default, the preferred standard.
fn key_rows(ui: &mut Ui, d: &mut MailDialog, i: usize, mail: &MailView, rects: &mut Vec<(String, Rect)>) {
    use crate::config::CryptoStandard;
    let Some(info) = &mail.gnupg_info else {
        crate::theme::prose(ui, muted("Looking for GnuPG…").size(12.0));
        return;
    };
    for std in [CryptoStandard::OpenPgp, CryptoStandard::Smime] {
        let tag = if std == CryptoStandard::OpenPgp { "pgp" } else { "smime" };
        ui.horizontal(|ui| {
            ui.label(if std == CryptoStandard::OpenPgp { "OpenPGP key" } else { "S/MIME certificate" });
            match info.version(std) {
                Some(Ok(_)) => {
                    let keys: Vec<_> = info.keys(std).iter().filter(|k| k.usable() && k.can_sign).collect();
                    let cur = match std {
                        CryptoStandard::OpenPgp => d.accounts[i].pgp_key.clone(),
                        CryptoStandard::Smime => d.accounts[i].smime_key.clone(),
                    };
                    let shown = if cur.is_empty() {
                        "(none)".to_string()
                    } else {
                        keys.iter()
                            .find(|k| k.fingerprint.eq_ignore_ascii_case(&cur))
                            .map(|k| format!("{} · {}", k.label(), crate::mail::ui::short_fingerprint(&k.fingerprint)))
                            .unwrap_or_else(|| format!("{} (not in the keyring)", crate::mail::ui::short_fingerprint(&cur)))
                    };
                    let r = egui::ComboBox::from_id_salt(("mail-key", tag, i)).width(360.0).selected_text(shown).show_pointer(ui, |ui| {
                        let r = ui.selectable_label(cur.is_empty(), "(none)");
                        rects.push((format!("md:{tag}-key:none"), r.rect));
                        let mut pick: Option<String> = r.clicked().then(String::new);
                        for k in &keys {
                            let r = ui.selectable_label(k.fingerprint.eq_ignore_ascii_case(&cur), format!("{} · {}", k.label(), crate::mail::ui::short_fingerprint(&k.fingerprint)));
                            rects.push((format!("md:{tag}-key:{}", k.fingerprint), r.rect));
                            if r.clicked() {
                                pick = Some(k.fingerprint.clone());
                            }
                        }
                        pick
                    });
                    rects.push((format!("md:{tag}-key"), r.response.rect));
                    if let Some(Some(p)) = r.inner {
                        match std {
                            CryptoStandard::OpenPgp => d.accounts[i].pgp_key = p,
                            CryptoStandard::Smime => d.accounts[i].smime_key = p,
                        }
                    }
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e.as_str()).color(theme::palette().link_missing).size(12.5));
                }
                None => {
                    crate::theme::prose(ui, muted("Looking…").size(12.0));
                }
            }
        });
    }
    ui.horizontal(|ui| {
        let r = crate::clickable::pointer(ui.checkbox(&mut d.accounts[i].sign_by_default, "Sign new mail by default"));
        rects.push(("md:sign-default".into(), r.rect));
        ui.label("Standard:");
        for std in [CryptoStandard::OpenPgp, CryptoStandard::Smime] {
            let r = crate::clickable::pointer(ui.radio(d.accounts[i].preferred_standard == std, std.label()));
            rects.push((format!("md:std:{std:?}"), r.rect));
            if r.clicked() {
                d.accounts[i].preferred_standard = std;
            }
        }
    });
    crate::theme::prose(ui, muted("Shale uses the key from your GnuPG; the passphrase is asked by GnuPG's own dialog. Encrypted mail is always also encrypted to this key, so the copy in Sent stays readable. Import keys with gpg --import / gpgsm --import (see Encryption below).").size(12.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: &str, host: &str, user: &str) -> MailAccount {
        MailAccount { id: id.into(), name: "Work".into(), host: host.into(), user: user.into(), port: 993, ..MailAccount::default() }
    }

    fn done(d: &mut MailDialog) -> Vec<(String, String)> {
        d.validate().unwrap();
        d.split_changed_mailboxes(Path::new("/nonexistent-shale-store")).unwrap()
    }

    // spec: MAIL-199
    #[test]
    fn another_user_or_server_is_another_mailbox_with_a_new_id_and_the_old_one_is_removed() {
        for (host, user) in [("imap.example.org", "ada"), ("imap.example.com", "bob")] {
            let mut d = MailDialog::new(vec![account("mail1", "imap.example.com", "ada")], 5, false);
            d.passwords.insert("mail1".into(), "typed".into());
            d.accounts[0].host = host.into();
            d.accounts[0].user = user.into();
            let changed = done(&mut d);
            assert_eq!(changed, vec![("mail1".to_string(), "mail2".to_string())], "{host} {user}");
            assert_eq!(d.accounts[0].id, "mail2");
            assert_eq!(d.removed, vec!["mail1".to_string()]);
            assert_eq!(d.passwords.get("mail2").map(|s| s.expose()), Some("typed"), "the typed password moves along");
            assert!(!d.passwords.contains_key("mail1"));
            // done again with nothing new changes nothing
            assert!(done(&mut d).is_empty());
        }
    }

    // spec: MAIL-199
    #[test]
    fn spaces_and_upper_case_in_the_host_and_other_settings_do_not_make_a_new_mailbox() {
        let mut d = MailDialog::new(vec![account("mail1", "imap.example.com", "ada")], 5, false);
        d.accounts[0].host = "  IMAP.Example.COM ".into();
        d.accounts[0].user = " ada ".into();
        d.accounts[0].name = "Other name".into();
        d.ports[0] = "143".into();
        d.accounts[0].security = MailSecurity::StartTls;
        d.accounts[0].smtp_host = "smtp.example.com".into();
        assert!(done(&mut d).is_empty());
        assert_eq!(d.accounts[0].id, "mail1");
        assert!(d.removed.is_empty());
    }

    // spec: MAIL-199
    #[test]
    fn a_new_account_and_two_changed_ones_get_different_ids() {
        let mut d = MailDialog::new(vec![account("mail1", "a.example.com", "ada"), account("mail2", "b.example.com", "ada")], 5, false);
        d.accounts[0].user = "x".into();
        d.accounts[1].user = "y".into();
        let changed = done(&mut d);
        assert_eq!(changed.len(), 2);
        let ids: Vec<&str> = d.accounts.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, vec!["mail3", "mail4"]);
        assert_eq!(d.removed.len(), 2);
    }

    // spec: MAIL-255, #1510
    // Take out `"drafts", "outbox"` from the list in `fresh_id` (leave `[""]`): `mail1` and `mail2` are given again although their drafts and outbox are there.
    #[test]
    fn mail_255_a_new_account_never_gets_the_id_of_an_account_that_has_a_drafts_or_outbox_folder() {
        let root = test_dir::TestDir::new("fresh-id-away");
        let d = MailDialog::new(vec![], 5, false);
        assert_eq!(d.fresh_id(&root).as_deref(), Some("mail1"));
        // only a drafts folder, only an outbox folder, only the mail copy
        std::fs::create_dir_all(root.join("drafts").join("mail1")).unwrap();
        assert_eq!(d.fresh_id(&root).as_deref(), Some("mail2"));
        std::fs::create_dir_all(root.join("outbox").join("mail2")).unwrap();
        assert_eq!(d.fresh_id(&root).as_deref(), Some("mail3"));
        std::fs::create_dir_all(root.join("mail3")).unwrap();
        assert_eq!(d.fresh_id(&root).as_deref(), Some("mail4"));
        // an account of the dialog or one removed in it is skipped as before
        let mut d = MailDialog::new(vec![account("mail4", "a.example.com", "ada")], 5, false);
        d.removed.push("mail5".into());
        assert_eq!(d.fresh_id(&root).as_deref(), Some("mail6"));
    }

    // spec: MAIL-255, #1510
    // Make `folder_taken` say "free" for every error (`Err(_)`): the search finds `mail1` although it cannot be told whether it is there.
    // Unix only: a file in place of `drafts` makes every `drafts/<id>` "not a directory" there; Windows reports that as "not found".
    #[cfg(unix)]
    #[test]
    fn mail_255_an_id_that_cannot_be_told_to_be_free_is_taken_and_the_search_ends() {
        let root = test_dir::TestDir::new("fresh-id-cannot-tell");
        std::fs::write(root.join("drafts"), b"a file, not a folder").unwrap();
        let d = MailDialog::new(vec![], 5, false);
        assert_eq!(d.fresh_id(&root), None, "no id is free, and the search came to an end");
    }

    // spec: MAIL-255, #1510
    // Make `add` push the account with `unwrap_or_default()` of the id: an account with an empty id is added and `d.accounts` has one entry.
    #[cfg(unix)]
    #[test]
    fn mail_255_adding_an_account_when_no_id_can_be_chosen_adds_nothing_and_says_why() {
        let root = test_dir::TestDir::new("add-no-id");
        std::fs::write(root.join("drafts"), b"a file, not a folder").unwrap();
        let mut d = MailDialog::new(vec![account("mail1", "imap.example.com", "ada")], 5, false);
        d.add(&root);
        assert_eq!(d.accounts.len(), 1);
        assert_eq!((d.ports.len(), d.smtp_ports.len()), (1, 1));
        assert!(d.error.as_deref().is_some_and(|e| e.contains("cannot be read") && e.contains("no new account")), "{:?}", d.error);
    }

    // spec: MAIL-255, #1510
    // Move the `fresh` loop of `split_changed_mailboxes` into the apply loop (find each id when its account is changed): the first account is changed (id, removed list and
    // password moved) before the second finds no id, and the "nothing changed" assertions fail.
    #[cfg(unix)]
    #[test]
    fn mail_255_a_changed_mailbox_that_finds_no_new_id_changes_nothing_and_says_why() {
        let root = test_dir::TestDir::new("split-no-id");
        let mut d = MailDialog::new(vec![account("mail1", "a.example.com", "ada"), account("mail2", "b.example.com", "ada")], 5, false);
        d.passwords.insert("mail1".into(), "typed".into());
        d.accounts[0].user = "x".into();
        d.accounts[1].user = "y".into();
        d.validate().unwrap();
        std::fs::write(root.join("drafts"), b"a file, not a folder").unwrap();
        let err = d.split_changed_mailboxes(&root).unwrap_err();
        assert!(err.contains("cannot be read") && err.contains("Nothing was changed"), "{err}");
        let ids: Vec<&str> = d.accounts.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["mail1", "mail2"]);
        assert!(d.removed.is_empty());
        assert!(d.passwords.contains_key("mail1") && d.passwords.len() == 1, "no password moved");
    }
}
