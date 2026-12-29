//! The question about a redirect to a server that is not on a connector's list (SEC-066, #994): a request of the calendar, the
//! feeds, Paperless, a git server or an extension was sent on to another server, and the person says what that means. The core
//! (`http_redirect::follow`) posts the question (`connector_hosts`); this asks it in a dialog and applies the answer. With no answer
//! the request has failed already, with words that say what to approve (a background sync never waits for this window).

use super::{redirect_ask_matrix, ShaleApp};
use crate::calendar::store::SourceKind;
use crate::connector_hosts::{self, Question};
use crate::http_curl::Origin;
use eframe::egui;

/// What the person answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// follow redirects to this host for this connector, without the login and without data
    AllowRedirects,
    /// the connector's server moved: its setting changes and the login goes there
    NewAddress,
    /// nothing changes (the default)
    Refuse,
}

impl ShaleApp {
    /// A question waits and no dialog of the window is in its way: the keyboard belongs to it.
    pub(crate) fn redirect_ask_shown(&self) -> bool {
        self.modal.is_none() && connector_hosts::pending().is_some()
    }

    /// Every frame: show the question that waits longest, apply the answer. Esc and Refuse are the same: nothing is stored, and the
    /// question is not asked again for that connector and host until Shale restarts (Settings, Data can bring it back).
    pub(crate) fn redirect_ask_tick(&mut self, ctx: &egui::Context) {
        if self.modal.is_some() {
            return;
        }
        let Some(q) = connector_hosts::pending() else { return };
        let movable = (!q.key.starts_with(connector_hosts::EXTENSION_KEY_PREFIX) || redirect_ask_matrix::is_account(&q.key)) && self.holds_server(&q.key, &q.from);
        let mut answer = None;
        let resp = crate::dialog::Dialog::new("redirect-ask", "A server sent the request on").width(520.0).show(ctx, |ui| answer = redirect_question(ui, &q, movable));
        if answer.is_none() && resp.should_close() {
            answer = Some(Answer::Refuse);
        }
        let Some(answer) = answer else { return };
        self.apply_redirect_answer(&q, answer);
        ctx.request_repaint();
    }

    /// Do what the answer says. "Allow redirects" never applies to a request that carries data.
    pub(crate) fn apply_redirect_answer(&mut self, q: &Question, answer: Answer) {
        connector_hosts::resolve(q);
        match answer {
            Answer::Refuse => connector_hosts::refuse(q),
            Answer::AllowRedirects if q.with_body => {}
            Answer::AllowRedirects => match connector_hosts::allow_redirects(&q.key, &q.to) {
                Ok(()) if redirect_ask_matrix::is_login(&q.key) => self.toast(format!("Sign in again: {} signs in through {} now.", q.connector, q.to.label())),
                Ok(()) => self.toast(format!("{} may be sent on to {} now, without your login.", q.connector, q.to.label())),
                Err(e) => self.toast(e),
            },
            Answer::NewAddress => {
                let moved = self.move_server(&q.key, &q.from, &q.to);
                if moved == 0 {
                    self.toast(format!("No setting of Shale holds {}: nothing was changed. Change the address where you typed it.", q.from.label()));
                } else {
                    // what was allowed for the old server means nothing for the new one
                    if let Err(e) = connector_hosts::forget(&q.key) {
                        self.toast(e);
                    }
                    self.toast(format!("{} now uses {}; your login goes there from now on.", q.connector, q.to.label()));
                }
            }
        }
    }

    /// Some setting of the window holds this server: a CalDAV calendar (of the old settings, or a login of the registry that the accounts of the CalDAV add-on
    /// name, EXT-194), a feed account or the Paperless server of the vault.
    fn holds_server(&self, key: &str, server: &Origin) -> bool {
        let on = |url: &str| connector_hosts::on_server(url, server);
        redirect_ask_matrix::holds_server(key, server)
            || self.cfg.calendars.iter().any(|s| matches!(&s.kind, SourceKind::Caldav { url, .. } if on(url)))
            || self.cfg.logins.iter().any(|l| on(&l.url))
            || self.cfg.social_accounts.iter().any(|e| on(&e.account.server))
            || (self.vdata.settings.paperless.is_configured() && on(&self.vdata.settings.paperless.url))
    }

    /// "This is the new address of my server": every setting that holds `from` holds `to` now, and the secret that was kept
    /// under the old address is kept under the new one. How many settings changed.
    pub(super) fn move_server(&mut self, key: &str, from: &Origin, to: &Origin) -> usize {
        // a Matrix account moves alone: its question is about its own homeserver, not about a calendar on the same host
        match redirect_ask_matrix::move_server(key, from, to) {
            Ok(0) => {}
            Ok(n) => return n,
            Err(e) => {
                self.toast(e);
                return 0;
            }
        }
        let mut moved = 0;
        for s in &mut self.cfg.calendars {
            if let SourceKind::Caldav { url, .. } = &mut s.kind {
                if let Some(new) = connector_hosts::rehost(url, from, to) {
                    *url = new;
                    moved += 1;
                }
            }
        }
        if moved > 0 {
            self.calendar.set_sources(self.cfg.calendars.clone());
        }
        // a login of the registry (EXT-194): the server of the accounts that name it; its password is kept under the login's id, so it goes along
        for l in &mut self.cfg.logins {
            if let Some(new) = connector_hosts::rehost(&l.url, from, to) {
                l.url = new;
                moved += 1;
            }
        }
        for e in &mut self.cfg.social_accounts {
            if let Some(new) = connector_hosts::rehost(&e.account.server, from, to) {
                let secret = crate::secrets::social_secret(&e.account.server, &e.account.handle, &e.secret);
                e.secret = crate::secrets::social_store_or_keep(&new, &e.account.handle, &secret);
                // the entry under the old address goes when the settings file holds the list with the new one, not before: a save that fails keeps the secret where the settings still look for it (CFG-096, #1547)
                self.leaving.note_social(&e.account.server, &e.account.handle);
                e.account.server = new;
                moved += 1;
            }
        }
        moved += self.move_paperless(from, to);
        if moved > 0 {
            self.save_config();
        }
        moved
    }

    /// The vault's Paperless server, when it is the one that moved; its token goes along.
    pub(super) fn move_paperless(&mut self, from: &Origin, to: &Origin) -> usize {
        let old = self.vdata.settings.paperless.url.clone();
        let Some(new) = connector_hosts::rehost(&old, from, to) else { return 0 };
        if let Some(token) = crate::secrets::paperless_secret(&old) {
            // the token under the old address goes when the vault's settings file holds the new one and no other vault uses the old one (DMS-064, #1549), not before; and only
            // when it is in the keyring under the new address (else it was kept for this run only, and the old entry is the one that stays)
            if crate::secrets::paperless_save(&new, &token) {
                let root = self.vdata.root.clone();
                self.leaving.note_paperless(&root, &old);
            }
        }
        self.vdata.settings.paperless.url = new;
        if let Err(e) = self.vdata.save() {
            self.toast(e);
        }
        self.dms.form = None;
        1
    }
}

/// The words of the question and its buttons; the answer when one was clicked.
fn redirect_question(ui: &mut egui::Ui, q: &Question, movable: bool) -> Option<Answer> {
    let (from, to) = (q.from.label(), q.to.label());
    let extension = q.key.starts_with(connector_hosts::EXTENSION_KEY_PREFIX) && !redirect_ask_matrix::is_account(&q.key);
    let mut answer = None;
    if redirect_ask_matrix::is_login(&q.key) {
        return login_question(ui, q);
    }
    crate::theme::paragraph(ui, format!("{} asked {from}, and {from} sent the request on to {to}. {to} is not on the list of servers of {}.", q.connector, q.connector));
    if q.with_body {
        crate::theme::paragraph(ui, "The request carries data. Shale does not send data again to another server, unless that server is the new address of yours.");
    } else {
        crate::theme::paragraph(ui, format!("Your login is not sent to {to}, whatever you answer, unless it is the new address of your server."));
    }
    ui.vertical(|ui| {
        if !q.with_body && ui.button(format!("Allow redirects to {to} for this connector")).on_hover_text("Shale follows such a redirect without your login and without sending data. You can take it away again in Settings, Data.").clicked()
        {
            answer = Some(Answer::AllowRedirects);
        }
        if !extension {
            let new_address = ui.add_enabled(movable, egui::Button::new("This is the new address of my server"));
            let hover = format!("The address of {} in Shale's settings changes to {to}, and your login goes there from now on. Only pick this when the server really moved.", q.connector);
            let off = format!("No setting of Shale holds {from}: change the address where you typed it.");
            if new_address.on_hover_text(hover).on_disabled_hover_text(off).clicked() {
                answer = Some(Answer::NewAddress);
            }
        }
        if ui.button(egui::RichText::new("Refuse").strong()).on_hover_text("Nothing is sent there. Shale does not ask again until it restarts; Settings, Data can bring the question back.").clicked() {
            answer = Some(Answer::Refuse);
        }
    });
    crate::theme::hint(ui, "Esc: refuse.");
    answer
}

/// The question of a sign-in: the server that was typed names another one as the homeserver, and the login would go there.
fn login_question(ui: &mut egui::Ui, q: &Question) -> Option<Answer> {
    let (typed, named) = (q.from.label(), q.to.label());
    let mut answer = None;
    crate::theme::paragraph(ui, format!("You asked to sign in to {typed}, and {typed} says its Matrix server is {named}, another server."));
    crate::theme::paragraph(ui, format!("If you go on, your sign-in goes to {named}. Only do that when {named} is really the server of {typed}."));
    ui.vertical(|ui| {
        if ui.button(format!("Sign in through {named}")).on_hover_text("Shale signs in at that server, and keeps it in the list of servers of the account. Sign in again after you answered.").clicked() {
            answer = Some(Answer::AllowRedirects);
        }
        if ui.button(egui::RichText::new("Refuse").strong()).on_hover_text("Nothing is sent there. Shale does not ask again until it restarts.").clicked() {
            answer = Some(Answer::Refuse);
        }
    });
    crate::theme::hint(ui, "Esc: refuse.");
    answer
}
