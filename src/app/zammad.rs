//! The Zammad accounts in the window (ZAM-010, ZAM-030, ZAM-033, ZAM-035, ZAM-044): the syncs that
//! start by themselves on the one computer that syncs the vault, what a finished sync tells, and what
//! the settings page asks for (add, edit, check, preview, sync, remove).

use super::ShaleApp;
use crate::zammad::account::{ZammadAccount, ZammadAccountEntry};
use crate::zammad::account_ui::{Action, Form};
use crate::zammad::job::{self, Auth, Done, Saving, Target};
use crate::zammad::query::Query;
use crate::zammad::{query, state};
use eframe::egui::Context;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const ZAMMAD_SAVE: crate::busy::Key = crate::busy::Key::new("zammad-save");
/// How long the notes of the own address book must stay as they are before the contacts are matched with them again (ZAM-065).
const REMATCH_AFTER: Duration = Duration::from_secs(1);

/// A number for the text of the notes in the folders of the own address books: it changes when one of them is made, changed,
/// moved or removed, and not with any other note.
fn own_print(v: &crate::vault::Vault, folders: &[String]) -> u64 {
    use std::hash::{Hash, Hasher};
    let prefixes: Vec<String> = folders.iter().map(|f| format!("{}/", f.to_lowercase())).collect();
    let hash = |x: &dyn Fn(&mut std::collections::hash_map::DefaultHasher)| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        x(&mut h);
        h.finish()
    };
    // the sum does not depend on the order of the notes
    let mut sum = hash(&|h| prefixes.hash(h));
    for (p, n) in &v.notes {
        if prefixes.iter().any(|x| crate::vault::rel_to_string(p).to_lowercase().starts_with(x)) {
            sum = sum.wrapping_add(hash(&|h| (p, &n.text).hash(h)));
        }
    }
    sum
}

/// Remove the state files of exactly this account, in every vault (ZAM-010): `state::is_state_of` says which files.
pub(super) fn remove_state_files(dir: &std::path::Path, account: &str) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for f in rd.flatten().filter(|f| state::is_state_of(&f.file_name().to_string_lossy(), account)) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

impl ShaleApp {
    /// This computer syncs the open vault (ZAM-044).
    pub(crate) fn zammad_here(&self) -> bool {
        let d = &self.vdata.settings.zammad.sync_device;
        !d.is_empty() && *d == crate::gitsync::host_name()
    }

    fn vault_root(&self) -> Option<PathBuf> {
        self.vault.as_ref().map(|v| v.root.clone())
    }

    /// Every frame: take in the finished tasks, and start the syncs that are due (ZAM-033).
    pub(crate) fn zammad_tick(&mut self, ctx: &Context) {
        if let Some(f) = &mut self.zammad.form {
            if f.poll() {
                ctx.request_repaint();
            }
            if f.busy() {
                ctx.request_repaint_after(Duration::from_millis(150));
            }
        }
        self.zammad_saved(ctx);
        for d in self.zammad.poll() {
            self.zammad_done(d);
            ctx.request_repaint();
        }
        let Some(root) = self.vault_root() else {
            self.zammad.rematch.since = None;
            return;
        };
        if !self.zammad_here() {
            self.zammad.rematch.since = None;
            return;
        }
        self.zammad_rematch(ctx);
        // a sync does not start while the matching writes the contacts, so that one does not overwrite the other (ZAM-065)
        if self.zammad.rematch.job.is_some() {
            return;
        }
        // the retention of the tickets rewrites notes: a sync waits until it has ended (ZAM-049)
        if self.usage.running(crate::data_usage::CacheId::ZAMMAD_TICKETS) {
            return;
        }
        let now = std::time::Instant::now();
        let horizon = crate::zammad::retention::horizon(&self.cfg.caches, crate::time::now());
        for i in 0..self.cfg.zammad_accounts.len() {
            let account = &self.cfg.zammad_accounts[i].account;
            // an account without a query has nothing to run; one that waits for a yes is not started again
            if self.zammad.is_running(&account.name) || self.zammad.asks.iter().any(|(a, _)| *a == account.name) || query::runnable(&account.queries).is_err() {
                continue;
            }
            if self.zammad.due(account, &root, now) {
                let (entry, c) = (self.cfg.zammad_accounts[i].clone(), ctx.clone());
                self.zammad.start(&self.busy, &entry, Target { root: &root, settings: &self.vdata.settings, confirmed: false, horizon }, move || c.request_repaint());
            }
        }
        if self.cfg.zammad_accounts.iter().any(|e| self.zammad.is_running(&e.account.name)) {
            ctx.request_repaint_after(Duration::from_millis(300));
        }
    }

    /// The contacts are matched with the own address book again when a note of it changed (ZAM-065), on the computer that syncs
    /// (the other computers never write the Zammad notes, ZAM-044). A sync does this itself at its end, so one that runs is not
    /// followed; the change must stay for a moment first, so that typing in a note matches once.
    fn zammad_rematch(&mut self, ctx: &Context) {
        if let Some(job) = self.zammad.rematch.job.take() {
            match job.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.zammad.rematch.job = Some(job);
                    ctx.request_repaint_after(Duration::from_millis(200));
                    return;
                }
                Ok(Ok(errors)) => {
                    if let Some(e) = errors.first() {
                        self.toast(format!("Zammad: the matching with your address book: {e}"));
                    }
                }
                Ok(Err(panic)) => self.toast(format!("The matching of the Zammad contacts stopped: {panic}")),
                Err(_) => {}
            }
        }
        if self.cfg.zammad_accounts.is_empty() || self.zammad.any_running() {
            self.zammad.rematch.since = None;
            return;
        }
        let Some(v) = self.vault.as_ref() else { return };
        let r = &mut self.zammad.rematch;
        if r.vault != Some(v.uid) {
            *r = job::Rematch { vault: Some(v.uid), ..Default::default() };
        }
        if r.generation != v.generation {
            r.generation = v.generation;
            r.since = Some(Instant::now());
        }
        let Some(since) = r.since else { return };
        if since.elapsed() < REMATCH_AFTER {
            ctx.request_repaint_after(REMATCH_AFTER);
            return;
        }
        r.since = None;
        let folders = crate::zammad::matching::own_folders(&self.vdata.settings);
        let print = own_print(v, &folders);
        if r.seen.replace(print) == Some(print) {
            return;
        }
        let accounts: Vec<ZammadAccount> = self.cfg.zammad_accounts.iter().map(|e| e.account.clone()).collect();
        let (root, settings, c) = (v.root.clone(), self.vdata.settings.clone(), ctx.clone());
        let work = move || accounts.iter().filter_map(|a| crate::zammad::sync::rematch(&root, &settings, a).err().map(|e| e.to_string())).collect::<Vec<_>>();
        r.job = self.busy.spawn_quiet(job::ZAMMAD_MATCH, "Matching the Zammad contacts with your address book…", work, move || c.request_repaint());
    }

    /// What a finished sync changes: the time of the last good run goes into the vault's settings (ZAM-044), a failure is told once (ZAM-035).
    fn zammad_done(&mut self, d: Done) {
        let name = d.account;
        match d.result {
            Err(panic) => self.toast(format!("The Zammad sync of “{name}” stopped: {panic}")),
            Ok(r) => {
                if r.ask.is_some() {
                    self.toast(format!("Zammad “{name}”: the first sync is big and waits for your yes in Settings → Zammad"));
                }
                if r.clean && !r.cancelled && self.vault_root().as_deref() == Some(d.root.as_path()) && self.zammad_here() {
                    self.vdata.settings.zammad.last_sync = crate::time::now();
                    self.save_config();
                }
                // the contacts book the sync wrote into is an address book of the vault from now on (ZAM-060)
                if r.new_book && self.vault_root().as_deref() == Some(d.root.as_path()) && self.vdata.settings.add_zammad_book() {
                    self.save_config();
                }
                if r.failed_run() {
                    let why = r.stopped.clone().or_else(|| r.errors.first().cloned()).unwrap_or_default();
                    self.toast(format!("Zammad “{name}”: {why}"));
                }
            }
        }
    }

    /// An account whose token reached the keyring: it is in the settings now.
    fn zammad_saved(&mut self, ctx: &Context) {
        let Some(saving) = self.zammad.saving.take() else { return };
        match saving.job.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                self.zammad.saving = Some(saving);
            }
            Ok(Ok(entry)) => {
                let name = entry.account.name.clone();
                if let Some(old) = &saving.replaces {
                    self.cfg.zammad_accounts.retain(|e| e.account.name != *old);
                }
                self.cfg.zammad_accounts.push(entry);
                self.zammad.form = None;
                // the first account makes this computer the one that syncs, unless another one was chosen
                if self.vdata.settings.zammad.sync_device.is_empty() && self.vault.is_some() {
                    self.vdata.settings.zammad.sync_device = crate::gitsync::host_name();
                }
                self.save_config();
                self.toast(format!("Saved the Zammad account “{name}”"));
            }
            Ok(Err(e)) => {
                if let Some(f) = &mut self.zammad.form {
                    f.problem = Some(format!("The account could not be saved: {e}"));
                }
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                if let Some(f) = &mut self.zammad.form {
                    f.problem = Some("The account could not be saved.".into());
                }
            }
        }
    }

    /// The auth of the check and the preview in the form: the typed token, else the saved one of the account being edited.
    fn zammad_auth(&self, f: &Form) -> Result<Auth, String> {
        if !f.token.is_empty() {
            return Ok(Auth::Typed(f.token.clone()));
        }
        let saved = f.editing.as_ref().and_then(|n| self.cfg.zammad_accounts.iter().find(|e| e.account.name == *n));
        match saved {
            Some(e) if e.account.base() == f.built().base() => Ok(Auth::Saved(Box::new(e.clone()))),
            Some(_) => Err("The address changed: type the token again.".into()),
            None => Err("Type the token first.".into()),
        }
    }

    /// Do what the settings page asked for. True when the settings changed (the caller saves).
    pub(crate) fn zammad_apply(&mut self, ctx: &Context, actions: Vec<Action>) -> bool {
        let mut changed = false;
        for a in actions {
            match a {
                Action::Add => self.zammad.form = Some(Form::new_account()),
                Action::Edit(name) => {
                    if let Some(e) = self.cfg.zammad_accounts.iter().find(|e| e.account.name == name) {
                        self.zammad.form = Some(Form::edit(e));
                    }
                }
                Action::CancelForm => self.zammad.form = None,
                Action::Remove(name) => changed |= self.zammad_remove(&name),
                Action::SyncNow(name) => self.zammad_start(ctx, &name, false),
                Action::CancelSync(name) => self.zammad.cancel(&name),
                Action::Answer(name, yes) => {
                    self.zammad.asks.retain(|(a, _)| *a != name);
                    if yes {
                        self.zammad_start(ctx, &name, true);
                    }
                }
                Action::SyncHere => changed |= self.zammad_sync_here(),
                Action::OpenRetention => {
                    self.open_settings(super::SettingsTab::Data);
                    crate::settings::anchor::start(ctx, "data.retention");
                }
                Action::Save => self.zammad_save(ctx),
                Action::Check => {
                    let Some(f) = &self.zammad.form else { continue };
                    let (account, auth) = (f.built(), self.zammad_auth(f));
                    let c = ctx.clone();
                    let started = auth.and_then(|auth| job::start_check(&self.busy, &account, auth, move || c.request_repaint()).ok_or_else(|| "A check is running already.".to_string()));
                    if let Some(f) = &mut self.zammad.form {
                        f.checked = None;
                        match started {
                            Ok(job) => f.check = Some(job),
                            Err(e) => f.checked = Some(Err(e)),
                        }
                    }
                }
                Action::Preview(i) => {
                    let Some(f) = &self.zammad.form else { continue };
                    let (account, auth) = (f.built(), self.zammad_auth(f));
                    let text = f.account.queries.get(i).map(|q| q.text.clone()).unwrap_or_default();
                    let c = ctx.clone();
                    let started = auth.and_then(|auth| job::start_preview(&self.busy, &account, auth, text, i, move || c.request_repaint()).ok_or_else(|| "The preview is running already.".to_string()));
                    if let Some(f) = &mut self.zammad.form {
                        f.preview_out.remove(&i);
                        match started {
                            Ok(job) => f.previews.push((i, job)),
                            Err(e) => {
                                f.preview_out.insert(i, Err(e));
                            }
                        }
                    }
                }
            }
        }
        changed
    }

    pub(super) fn zammad_start(&mut self, ctx: &Context, name: &str, confirmed: bool) {
        let (Some(root), Some(e)) = (self.vault_root(), self.cfg.zammad_accounts.iter().find(|e| e.account.name == name).cloned()) else { return };
        let c = ctx.clone();
        if self.usage.running(crate::data_usage::CacheId::ZAMMAD_TICKETS) {
            self.toast("The retention of the Zammad tickets is running: try again in a moment".to_string());
            return;
        }
        let horizon = crate::zammad::retention::horizon(&self.cfg.caches, crate::time::now());
        if !self.zammad.start(&self.busy, &e, Target { root: &root, settings: &self.vdata.settings, confirmed, horizon }, move || c.request_repaint()) {
            self.toast(format!("The sync of “{name}” is running already"));
        }
    }

    /// "Sync on this computer" (ZAM-044): only a computer that has the token of every account.
    fn zammad_sync_here(&mut self) -> bool {
        let lacking: Vec<String> = self.cfg.zammad_accounts.iter().filter(|e| e.secret.is_empty() && crate::secrets::zammad_lookup(&e.account.base(), &e.account.name).is_none()).map(|e| e.account.name.clone()).collect();
        if !lacking.is_empty() {
            self.toast(format!("This computer has no token for {}: edit the account and type it, then try again", lacking.join(", ")));
            return false;
        }
        self.vdata.settings.zammad.sync_device = crate::gitsync::host_name();
        true
    }

    /// `--view zammad-settings` (a screenshot run only): Settings → Zammad with a made-up account, its last result, the
    /// one computer that syncs and the form of the account with a check and a preview that came back.
    pub(crate) fn show_zammad_demo(&mut self) {
        let now = crate::time::now();
        let queries = vec![Query { name: "VPN".into(), text: "tags:vpn".into(), paused: false }, Query { name: "Open at 2nd level".into(), text: "group.name:\"2nd Level\" AND state.name:open".into(), paused: false }];
        let account = ZammadAccount { name: "Support".into(), url: "https://helpdesk.example.com".into(), queries, ..ZammadAccount::default() };
        let entry = ZammadAccountEntry { account, secret: crate::secret::Secret::new("demo") };
        let mut form = Form::edit(&entry);
        form.checked = Some(Ok(vec!["Signed in as Julia Agent (julia), roles: Agent.".into(), "The token may read tickets (ticket.agent).".into()]));
        form.preview_out.insert(0, Ok(query::Preview { total: 42, titles: vec!["VPN bricht nach 5 Minuten ab".into(), "VPN-Zertifikat läuft ab".into(), "Kein Zugriff auf das Laufwerk über VPN".into()] }));
        self.cfg.zammad_accounts = vec![entry];
        self.zammad.form = Some(form);
        self.zammad.results.insert("Support".into(), crate::zammad::sync::RunResult { new: 3, changed: 12, unchanged: 487, files: 5, logos: 2, ..Default::default() });
        self.vdata.settings.zammad = crate::vault_state::ZammadVault { sync_device: crate::gitsync::host_name(), last_sync: now - 900 };
        self.open_settings(super::SettingsTab::Zammad);
    }

    /// Validate the form and put the account into the settings (the token goes into the keyring first).
    fn zammad_save(&mut self, ctx: &Context) {
        let Some(f) = &self.zammad.form else { return };
        let account: ZammadAccount = f.built();
        let others: Vec<&str> = self.cfg.zammad_accounts.iter().map(|e| e.account.name.as_str()).filter(|n| Some(*n) != f.editing.as_deref()).collect();
        let problem = account.problem(&others).or_else(|| {
            if f.editing.is_none() && f.token.is_empty() {
                Some("Type the token of the account.".into())
            } else if f.editing.is_some() && f.token.is_empty() && f.editing.as_ref().and_then(|n| self.cfg.zammad_accounts.iter().find(|e| e.account.name == *n)).is_some_and(|e| e.account.base() != account.base()) {
                Some("The address changed: type the token again.".into())
            } else {
                None
            }
        });
        if let Some(p) = problem {
            if let Some(f) = &mut self.zammad.form {
                f.problem = Some(p);
            }
            return;
        }
        let (token, replaces) = (f.token.clone(), f.editing.clone());
        let old = replaces.as_ref().and_then(|n| self.cfg.zammad_accounts.iter().find(|e| e.account.name == *n)).cloned();
        let c = ctx.clone();
        let task = self.busy.begin(ZAMMAD_SAVE.with(&account.name), "Saving the Zammad token…");
        let Some(task) = task else { return };
        let job = task.run(
            move || match old {
                // only the settings changed: the token stays where it is
                Some(old) if token.is_empty() => ZammadAccountEntry { account, secret: old.secret },
                _ => ZammadAccountEntry::new(account, &token),
            },
            move || c.request_repaint(),
        );
        if let Some(f) = &mut self.zammad.form {
            f.problem = None;
        }
        self.zammad.saving = Some(Saving { job, replaces });
    }

    /// Remove an account (ZAM-010): its token and its device-local state go, every note, attachment and contact it made stays.
    fn zammad_remove(&mut self, name: &str) -> bool {
        let Some(e) = self.cfg.zammad_accounts.iter().find(|e| e.account.name == name).cloned() else { return false };
        self.cfg.zammad_accounts.retain(|x| x.account.name != name);
        let (server, account) = (e.account.base(), e.account.name.clone());
        crate::jobs::run(move || crate::secrets::zammad_clear(&server, &account), |_| {});
        remove_state_files(&state::dir(), name);
        self.zammad.results.remove(name);
        self.zammad.asks.retain(|(a, _)| a != name);
        self.toast(format!("Removed the Zammad account “{name}”. Its notes, attachments and contacts stay in the vault; its token is gone from the keyring."));
        true
    }
}
