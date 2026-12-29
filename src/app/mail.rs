//! The mail view in the app: opening it, the account settings dialog, and what the view asks
//! for (Import to vault, saving an attachment). See `mail/ui.rs` and `mail/view.rs`.

use super::{Modal, ShaleApp, View};
use crate::mail::dialog::{MailDialog, MailDialogAction};
use crate::mail::ui::MailAction;
use crate::secrets;
use crate::vault::rel_to_string;
use eframe::egui;

impl ShaleApp {
    /// Every frame: let the mail work go on (store, syncs, timers) and wake the window for it.
    pub fn mail_tick(&mut self, ctx: &egui::Context) {
        self.mail.set_context(ctx);
        let wanted = self.tabbar.tabs.get(self.tabbar.active).is_some_and(|t| t.view == View::mail()) || self.modal.as_ref().is_some_and(Modal::is_mail_accounts);
        if self.mail.tick(&self.cfg, wanted) {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
        // what the mail view needs to know of the vault: only while something that reads it is there (PERF-050)
        if wanted || self.mail.compose.is_some() {
            self.ensure_mail_vault();
        } else if self.vault.is_none() {
            self.mail.vault = None;
        }
        self.tell_mail_unsaved();
        for n in std::mem::take(&mut self.mail.notices) {
            // Shale's own sentence (never text of a server): it sends the person to the accounts
            if n == crate::mail::ui::SIGN_IN_AGAIN {
                self.toast_setting(n, "mail.accounts");
            } else {
                self.toast(n);
            }
        }
    }

    /// What the mail view needs to know of the vault (files to attach, people to complete, MAIL-127, MAIL-128), made when it is
    /// asked for and kept while nothing it holds changed: the files and the addresses of the contact notes. A key typed into a
    /// note changes neither, unless the note is a contact note, so it does not make this again (`Vault::current_own_run`,
    /// PERF-050). Called by whatever reads `mail.vault`: the tick while the mail view, its account dialog or a mail being written is
    /// there, and the mail view itself before it is drawn (a split pane, a window of its own), so that it never sees an old list.
    pub(crate) fn ensure_mail_vault(&mut self) {
        let Some(v) = self.vault.as_ref() else {
            self.mail.vault = None;
            return;
        };
        let books = self.vdata.settings.book_folders();
        // the keys typed into a note (in whichever pane) change no file and, but in a contact note, no address
        let open = match v.current_own_run() {
            Some((rel, before)) if !crate::import::people::in_books(rel, &books) => before,
            _ => v.generation,
        };
        if self.mail.vault.as_ref().is_some_and(|i| i.generation == open && i.root == v.root && i.books == books) {
            return;
        }
        let (files, cut) = crate::mail::compose_ui::listed(v.files.iter().map(|f| (crate::vault::rel_to_string(&f.rel), f.kind == crate::vault::FileKind::Note)), crate::mail::compose_ui::VAULT_LIST_MAX);
        let people = crate::import::people::addresses(v, &books);
        #[cfg(test)]
        {
            self.mail.vault_builds += 1;
        }
        self.mail.vault = Some(crate::mail::compose_ui::VaultInfo { root: v.root.clone(), generation: open, books, files, cut, people, unsaved: Vec::new() });
    }

    /// Which vault files hold text that is only in memory: the mail view attaches none of them (DATA-041).
    fn tell_mail_unsaved(&mut self) {
        let unsaved = self.dirty_buffers();
        if let Some(v) = &mut self.mail.vault {
            v.unsaved = unsaved;
        }
    }

    /// Attach the files `rels` of the vault to the mail being written (a drop, the menu of the file list): typed text of one of them is saved first, and
    /// one that could not be saved is not attached (DATA-039, DATA-041).
    pub(crate) fn attach_vault_files(&mut self, rels: &[std::path::PathBuf]) {
        // what could not be saved is refused by the mail view, which says so
        let _ = self.save_before_send(rels);
        self.ensure_mail_vault();
        self.tell_mail_unsaved();
        for rel in rels {
            self.mail.attach_from_vault(&rel_to_string(rel));
        }
    }

    /// Open a mail the picker found (NAV-025): the mail view, its folder, the message.
    pub fn open_mail_hit(&mut self, msg: crate::mail::db::MessageSummary) {
        self.show_view(View::mail(), false);
        self.mail.show_hit(&self.cfg, msg);
    }

    /// Open a folder in the mail view (NOTIF-043).
    pub fn open_mail_folder(&mut self, account: &str, folder: &str) {
        self.show_view(View::mail(), false);
        self.mail.show_folder_named(&self.cfg, account, folder);
    }

    pub fn open_mail_settings(&mut self) {
        // another dialog that holds something stays, before the sign-ins are probed (#1519)
        if self.refuse_for_dialog() {
            return;
        }
        for a in self.cfg.mail_accounts.clone() {
            self.mail.probe_sign_in(&a);
        }
        self.mail.detect_gnupg();
        self.open_modal(Modal::mail_accounts(
            MailDialog::new(self.cfg.mail_accounts.clone(), self.cfg.mail_sync_minutes, secrets::keyring_available())
                .with_read_settings(self.cfg.mail_mark_read, self.cfg.mail_mark_read_secs)
                .with_undo_secs(self.cfg.mail_undo_secs)
                .with_consent(self.cfg.mail_encryption_consent.clone()),
        ));
    }

    /// Apply an action of the account settings. Returns true when the dialog should close.
    pub fn mail_dialog_action(&mut self, d: &mut MailDialog, a: MailDialogAction) -> bool {
        match a {
            MailDialogAction::Cancel => true,
            MailDialogAction::Test(i) => {
                if let Some(acct) = d.accounts.get(i).cloned() {
                    // for an OAuth2 account the typed value is the client secret
                    let typed = if acct.auth == crate::config::MailAuth::OAuth2 { d.client_secrets.get(&acct.id) } else { d.passwords.get(&acct.id) }.filter(|p| !p.is_empty()).cloned();
                    // use what is in the fields now, even if it is not valid yet to be saved
                    let mut acct = acct;
                    if let Ok(p) = d.ports.get(i).map(|p| p.trim()).unwrap_or("").parse::<u16>() {
                        acct.port = p;
                    }
                    if let Ok(p) = d.smtp_ports.get(i).map(|p| p.trim()).unwrap_or("").parse::<u16>() {
                        acct.smtp_port = p;
                    }
                    self.mail.test_connection(&acct, typed);
                }
                false
            }
            MailDialogAction::SignIn(i) => {
                if let Some(mut acct) = d.accounts.get(i).cloned() {
                    acct.oauth_client_id = acct.oauth_client_id.trim().to_string();
                    let typed = d.client_secrets.get(&acct.id).filter(|s| !s.is_empty()).cloned();
                    self.mail.start_sign_in(&acct, typed);
                }
                false
            }
            MailDialogAction::DetectGnupg => {
                self.mail.detect_gnupg();
                false
            }
            MailDialogAction::WriteAgentCache(choice) => {
                self.mail.write_agent(choice);
                false
            }
            MailDialogAction::CancelSignIn(i) => {
                if let Some(a) = d.accounts.get(i) {
                    self.mail.cancel_sign_in(&a.id);
                }
                false
            }
            MailDialogAction::ToggleFolder { folder, enabled } => {
                if let Err(e) = self.mail.set_folder_sync(folder, enabled) {
                    self.toast(format!("Could not change the folder: {e}"));
                }
                false
            }
            MailDialogAction::Done => {
                let minutes = match d.validate() {
                    Ok(m) => m,
                    Err(e) => {
                        d.error = Some(e);
                        return false;
                    }
                };
                // accounts the person removed that still have drafts or unsent mails: ask first, live counts (MAIL-255)
                if !std::mem::take(&mut d.remove_confirmed) {
                    if let Some(q) = self.remove_question(&d.removed) {
                        d.remove_ask = Some(q);
                        return false;
                    }
                }
                // what an account that gets a new id leaves behind, counted before the id changes
                let left: Vec<(String, crate::mail::ui::Unsent)> = d.changed_ids().into_iter().map(|id| (id.clone(), self.mail.unsent_of(&id))).collect();
                // every new id is found before anything changes; otherwise the dialog stays, with nothing removed and no password moved
                let moved = match d.split_changed_mailboxes(&self.mail.root) {
                    Ok(moved) => moved,
                    Err(e) => {
                        d.error = Some(e);
                        return false;
                    }
                };
                self.cfg.mail_accounts = d.accounts.clone();
                self.cfg.mail_sync_minutes = minutes;
                self.cfg.mail_mark_read = d.mark_read;
                self.cfg.mail_mark_read_secs = d.read_delay().unwrap_or(2);
                self.cfg.mail_undo_secs = d.undo_delay().unwrap_or(10);
                self.cfg.mail_encryption_consent = d.consent.clone();
                self.forget_removed(std::mem::take(&mut d.removed), &moved, &left);
                for (id, pw) in std::mem::take(&mut d.passwords) {
                    if !pw.is_empty() && self.cfg.mail_accounts.iter().any(|a| a.id == id) {
                        self.mail.save_password(&id, pw);
                    }
                }
                for (id, secret) in std::mem::take(&mut d.client_secrets) {
                    if !secret.is_empty() && self.cfg.mail_accounts.iter().any(|a| a.id == id && a.auth == crate::config::MailAuth::OAuth2) {
                        self.mail.save_client_secret(&id, secret);
                    }
                }
                self.save_config();
                // new accounts are synced right away
                if self.mail.ready_store().is_some() {
                    self.mail.mark_dirty();
                    let cfg = self.cfg.clone();
                    for a in &cfg.mail_accounts {
                        if !self.mail.syncs.contains_key(&a.id) {
                            self.mail.start_sync(&cfg, &a.id);
                        }
                    }
                }
                true
            }
        }
    }

    /// Forget the removed accounts and say, for each, what happened to its mail: a new mailbox for an id that changed, else the removal.
    fn forget_removed(&mut self, removed: Vec<String>, moved: &[(String, String)], left: &[(String, crate::mail::ui::Unsent)]) {
        for id in removed {
            self.mail.forget_account(&id);
            // its password, refresh token and client secret go when the settings file holds the list without it, not before (CFG-096, #1547)
            self.leaving.note_mail(&id);
            if let Some((_, new)) = moved.iter().find(|(old, _)| *old == id) {
                let a = self.cfg.mail_accounts.iter().find(|a| &a.id == new);
                let label = a.map(|a| if a.name.is_empty() { a.host.clone() } else { a.name.clone() }).unwrap_or_default();
                let again = if a.is_some_and(|a| a.auth == crate::config::MailAuth::OAuth2) { " Sign in again for the new mailbox." } else { " Enter the password again if it is not the same." };
                let kept = match left.iter().find(|(old, _)| *old == id) {
                    Some((_, u)) if u.any() => format!(" Its {} stay on this computer under “Not in the settings” in Mail; nothing is sent from them.", crate::mail::ui::unsent_words(u)),
                    _ => String::new(),
                };
                self.toast(format!("“{label}” now points to another mailbox, so it starts with an empty local copy; the mail already copied from the old one stays in {}.{kept}{again}", self.mail.root.join(&id).display()));
            } else {
                let u = self.mail.unsent_of(&id);
                let kept = if u.any() { format!(" Its {} stay there too, shown in Mail under “Not in the settings”; nothing is sent from them.", crate::mail::ui::unsent_words(&u)) } else { String::new() };
                self.toast(format!("The account was removed. Its mail already copied stays in {}.{kept}", self.mail.root.display()));
            }
        }
    }

    /// The question before an account with drafts or unsent mails is removed, or `None` when no removed account has any (MAIL-255).
    fn remove_question(&self, removed: &[String]) -> Option<String> {
        let mut parts = vec![];
        for id in removed {
            let u = self.mail.unsent_of(id);
            if !u.any() {
                continue;
            }
            let name = self.cfg.mail_accounts.iter().find(|a| &a.id == id).map_or(id.clone(), |a| if a.name.is_empty() { a.host.clone() } else { a.name.clone() });
            parts.push((name, crate::mail::ui::unsent_words(&u)));
        }
        let tail = "They stay on this computer and are shown in Mail under “Not in the settings”; nothing is sent from them.";
        match parts.as_slice() {
            [] => None,
            [(name, words)] => Some(format!("Remove the account “{name}”? It has {words}. {tail}")),
            many => {
                let each: Vec<String> = many.iter().map(|(n, w)| format!("“{n}” has {w}")).collect();
                Some(format!("Remove these accounts? {}. {tail}", each.join("; ")))
            }
        }
    }

    /// Do what the mail view asked for.
    pub fn mail_action(&mut self, a: MailAction) {
        match a {
            MailAction::OpenAccounts => self.open_mail_settings(),
            MailAction::Toast(t) => self.toast(t),
            MailAction::SaveAttachment { loaded, index } => {
                // the window's thread never waits for the files of the vault (SYNC-147): the mail stays as it is and can be saved again
                let Some(tree) = self.try_hold_sync_tree() else {
                    self.toast(crate::i18n::tr("mail-tree-busy"));
                    return;
                };
                let (Some(v), Some(att)) = (self.vault.as_ref(), loaded.mail.attachments.get(index)) else {
                    self.toast("Open a vault first to save the attachment into it.");
                    return;
                };
                match crate::media::save_bytes(&tree, &v.root, &crate::opener::remote_file_name(&att.name), &att.data, crate::media::local_date()) {
                    Ok(rel) => {
                        // marked as coming from outside, so the system asks before it runs anything (SEC-035)
                        let _ = crate::opener::mark_downloaded(&v.root.join(&rel), None);
                        self.toast_note(format!("Saved as {}", rel_to_string(&rel)), rel.to_path_buf());
                        self.actions.push(super::Action::Rescan);
                    }
                    Err(e) => self.toast(format!("Could not save the attachment: {e}")),
                }
            }
            MailAction::Import(msgs) => self.import_mails(msgs),
        }
    }

    /// Hand the stored `.eml` files to the Import dialog, as a dropped `.eml` would arrive
    /// (MAIL-070). Reading happens in a job; nothing is written to the vault here.
    pub fn import_mails(&mut self, msgs: Vec<crate::mail::db::MessageSummary>) {
        let Some(store) = self.mail.ready_store() else { return };
        if self.vault.is_none() {
            self.toast("Open a vault first to import into it.");
            return;
        }
        let ctx = self.ctx.clone();
        let rx = crate::jobs::spawn(
            move || {
                let mut items = Vec::new();
                let mut notes = Vec::new();
                let mut skipped = 0;
                for m in &msgs {
                    if m.state != crate::mail::db::STATE_FULL || m.path.is_empty() {
                        skipped += 1;
                        continue;
                    }
                    // a mail that was decrypted before is imported as the decrypted copy
                    match store.read_decrypted(m).map(|d| d.0).map(Ok).unwrap_or_else(|| store.read_raw(m)) {
                        Ok(raw) => items.push(crate::import::eml_item(raw, None)),
                        Err(e) => notes.push(format!("Could not read “{}”: {e}", if m.subject.trim().is_empty() { "(no subject)" } else { m.subject.as_str() })),
                    }
                }
                if skipped > 0 {
                    notes.push(format!("{skipped} message{} not downloaded, so left out (open {} and press “Load this message” first).", if skipped == 1 { " was" } else { "s were" }, if skipped == 1 { "it" } else { "them" }));
                }
                (items, notes)
            },
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        self.drag.read_started(&self.busy, "Reading the mails…", rx, None);
    }
}
