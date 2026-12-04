//! The accounts of the add-ons in the window (EXT-104, EXT-105, EXT-094): what a started add-on is told about its accounts, the
//! form of the account being edited, the removal of an account, and the scheduler that runs the accounts' syncs on the one
//! computer that syncs the vault. [`AddonsApp`] owns the state; this file is its methods, so `mod.rs` stays what it was.

use super::device::{self, Devices};
use super::scheduler::{Done, Outcome, Target};
use super::AddonsApp;
use crate::chat::Waker;
use crate::extension::accounts::form::{secret_fields, Form};
use crate::extension::accounts::{self, credential, model, Account};
use serde_json::{json, Map, Value};
use shale_source_protocol::{methods, InvokeParams, Manifest, NeedsConfirm};
use std::io;
use std::path::Path;
use std::time::Instant;

/// The action of the `invoke` that tells an add-on an account was removed, so it drops what it kept for it (ZAM-010).
pub const ACCOUNT_REMOVED: &str = "account_removed";

/// One account as Settings → Add-ons lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct AccountRow {
    pub account: Account,
    /// A sync of it is running.
    pub syncing: bool,
    /// What the last sync found, in words (this session).
    pub result: Option<String>,
    /// The question of a first sync that waits for the person's yes.
    pub ask: Option<NeedsConfirm>,
}

/// An add-on that has accounts to show: its manifest says what an account is (EXT-104).
#[derive(Clone, Debug)]
pub struct AddonAccounts {
    pub id: String,
    pub manifest: Manifest,
    pub rows: Vec<AccountRow>,
    /// This computer syncs the add-on in the open vault (EXT-105); none: no vault is open.
    pub here: Option<bool>,
}

/// Whether a manifest describes accounts: a schema or a credential (an add-on without either has none to draw).
fn has_accounts(m: &Manifest) -> bool {
    m.account_schema.is_some() || m.credential.is_some()
}

impl AddonsApp {
    /// The manifest of add-on `id`, when it has one (a shipped helper has none yet).
    pub fn manifest(&self, id: &str) -> Option<Manifest> {
        self.env.installer.manifest(id)
    }

    /// Every frame: tells each started add-on which accounts it has and how a request for one is answered (EXT-005, EXT-062),
    /// when the accounts in `addons` (the settings file's table) are not the ones it was told last.
    pub fn sync_accounts(&mut self, addons: &Map<String, Value>) {
        for (id, running) in &mut self.hosts {
            let table = addons.get(id).and_then(|t| t.get(model::KEY));
            if running.registered.as_ref().map(Option::as_ref) == Some(table) {
                continue;
            }
            let manifest = self.env.installer.manifest(id);
            let reg = accounts::registration(addons, id, manifest.as_ref());
            running.host.set_accounts(reg.ids);
            running.net.set_built(reg.built);
            running.registered = Some(table.cloned());
        }
    }

    // ---------------------------------------------------------------- the form

    /// An account is on its way into the keyring or a sync runs (a test that settles the window waits for them, DEV-041).
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.form.as_ref().is_some_and(Form::busy) || self.scheduler.busy()
    }

    pub fn form(&self) -> Option<&Form> {
        self.form.as_ref()
    }

    pub fn form_mut(&mut self) -> Option<&mut Form> {
        self.form.as_mut()
    }

    /// Checks the form and starts keeping its secrets in the keyring; `notify` repaints the window when that has ended.
    pub fn save_form(&mut self, addons: &Map<String, Value>, notify: impl FnOnce() + Send + 'static) {
        let Some(form) = self.form.as_mut() else { return };
        let Some(manifest) = self.env.installer.manifest(&form.addon) else {
            form.problem = Some("This add-on is not installed any more.".to_string());
            return;
        };
        let others = model::read(addons, &form.addon);
        form.save(&manifest, &others, notify);
    }

    pub fn close_form(&mut self) {
        self.form = None;
    }

    /// A form for a new account of add-on `id`; false when the add-on has no manifest that describes accounts.
    pub fn add_account(&mut self, id: &str) -> bool {
        match self.manifest(id).filter(has_accounts) {
            Some(m) => {
                self.form = Some(Form::new_account(id, &m.account_schema.unwrap_or_default()));
                true
            }
            None => false,
        }
    }

    pub fn edit_account(&mut self, addons: &Map<String, Value>, id: &str, account: &str) {
        if let Some(a) = model::read(addons, id).into_iter().find(|a| a.id == account) {
            self.form = Some(Form::edit(id, &a));
        }
    }

    /// Every frame: takes in the end of the form's keyring step. The account that was saved goes into `addons` (the caller saves
    /// the settings), the window is told when this is the add-on's first account in the open vault (this computer then syncs it,
    /// EXT-105). Whether `addons` changed.
    pub fn poll_form(&mut self, addons: &mut Map<String, Value>, vault: Option<&Path>, me: &str) -> bool {
        let Some(form) = self.form.as_mut() else { return false };
        let Some(account) = form.poll() else { return false };
        let addon = form.addon.clone();
        self.form = None;
        let first = model::read(addons, &addon).is_empty();
        model::upsert(addons, &addon, account);
        if let (true, Some(root)) = (first, vault) {
            // (a vault whose folder cannot be written keeps no device: the scheduler then runs nothing there until it is claimed)
            let _ = self.claim_if_none(root, &addon, me);
        }
        true
    }

    // ---------------------------------------------------------------- removal

    /// Removes account `account` of add-on `id` (EXT-104, ZAM-010): it leaves the settings, its keyring entries are cleared (on a
    /// thread of its own: a keyring may ask for a password), a run of it is asked to stop, and the add-on is told to drop what it
    /// kept for it. Its notes, files and contacts stay in the vault. Whether `addons` changed.
    pub fn remove_account(&mut self, addons: &mut Map<String, Value>, id: &str, account: &str, enabled: &[String], waker: &Waker) -> bool {
        if !model::remove(addons, id, account) {
            return false;
        }
        self.scheduler.forget(id, account);
        if let Some(m) = self.manifest(id) {
            let fields: Vec<String> = secret_fields(&m).into_iter().map(|f| f.id).collect();
            let (addon, acct) = (id.to_string(), account.to_string());
            crate::jobs::run(move || credential::clear(&addon, &acct, &fields), |_| {});
        }
        if self.start(id, enabled, waker).is_ok() {
            if let (Some(r), Ok(params)) = (self.hosts.get(id), serde_json::to_value(InvokeParams { account: account.to_string(), action: ACCOUNT_REMOVED.to_string(), items: vec![], params: json!({}) })) {
                // (the answer is not waited for: an add-on that does not know the action says so and nothing is lost)
                let _ = r.host.request(methods::INVOKE, params);
            }
        }
        true
    }

    // ---------------------------------------------------------------- the scheduler

    fn devices_of(&mut self, root: &Path) -> &Devices {
        let stale = self.devices.as_ref().is_none_or(|(r, _)| r != root);
        let entry = self.devices.get_or_insert_with(|| (root.to_path_buf(), Devices::new()));
        if stale {
            *entry = (root.to_path_buf(), device::load(root));
        }
        &entry.1
    }

    /// Whether this computer (`me`) syncs add-on `id` in the vault at `root` (EXT-105).
    pub fn syncs_here(&mut self, root: &Path, id: &str, me: &str) -> bool {
        device::is_here(self.devices_of(root), id, me)
    }

    /// Makes this computer the one that syncs add-on `id` in the vault.
    pub fn claim(&mut self, root: &Path, id: &str, me: &str) -> io::Result<()> {
        let devices = device::claim(root, id, me)?;
        self.devices = Some((root.to_path_buf(), devices));
        Ok(())
    }

    fn claim_if_none(&mut self, root: &Path, id: &str, me: &str) -> io::Result<()> {
        if self.devices_of(root).get(id).is_some_and(|d| !d.is_empty()) {
            return Ok(());
        }
        self.claim(root, id, me)
    }

    /// Starts a sync of account `account` of add-on `id` into the vault at `vault` (by hand, or after a yes). The add-on is started
    /// first when it is not running. An error says why not: no such account, the add-on cannot start, or a run is going.
    pub fn sync_now(&mut self, addons: &Map<String, Value>, id: &str, account: &str, vault: &Path, confirmed: bool, enabled: &[String], waker: &Waker) -> Result<(), String> {
        if model::read(addons, id).iter().all(|a| a.id != account) {
            return Err("there is no such account".to_string());
        }
        self.start(id, enabled, waker)?;
        let requester = self.hosts.get(id).map(|r| r.host.requester()).ok_or("the add-on did not start")?;
        let waker = waker.clone();
        self.scheduler.start(requester, id, account, vault, &Target::default(), confirmed, move || waker())
    }

    /// Every frame: starts the syncs that are due (EXT-105): of the accounts of add-ons that are installed and switched on, in the
    /// open vault, only when this computer is the one that syncs it. The ids of the add-ons that were started for it are returned
    /// (the vault records that it uses them).
    pub fn schedule(&mut self, addons: &Map<String, Value>, enabled: &[String], vault: Option<&Path>, me: &str, waker: &Waker, now: Instant) -> Vec<String> {
        let Some(root) = vault else { return Vec::new() };
        let mut started = Vec::new();
        for id in enabled {
            if !self.is_installed(id) || !self.syncs_here(root, id, me) {
                continue;
            }
            for account in model::read(addons, id) {
                if self.scheduler.due(id, &account, root, now) && self.sync_now(addons, id, &account.id, root, false, enabled, waker).is_ok() && !started.contains(id) {
                    started.push(id.clone());
                }
            }
        }
        started
    }

    /// Every frame: the syncs that ended (the window tells a failure once, ZAM-035).
    pub fn poll_syncs(&mut self) -> Vec<Done> {
        self.scheduler.poll()
    }

    /// Cancel on an account's sync.
    pub fn cancel_sync(&self, id: &str, account: &str) {
        self.scheduler.cancel(id, account);
    }

    /// The person's answer to the question of a first sync that waits for a yes (EXT-105): a yes runs it again with `confirmed`, a
    /// no ends it and writes nothing.
    pub fn answer_sync(&mut self, addons: &Map<String, Value>, id: &str, account: &str, yes: bool, vault: Option<&Path>, enabled: &[String], waker: &Waker) -> Result<(), String> {
        if !self.scheduler.answer(id, account) || !yes {
            return Ok(());
        }
        let root = vault.ok_or("no vault is open")?;
        self.sync_now(addons, id, account, root, true, enabled, waker)
    }

    // ---------------------------------------------------------------- what the page lists

    /// The add-ons that have accounts to show, each with its accounts as the page lists them (EXT-104).
    pub fn accounts_view(&mut self, addons: &Map<String, Value>, vault: Option<&Path>, me: &str) -> Vec<AddonAccounts> {
        let mut out = Vec::new();
        for shipped in self.installed() {
            let Some(manifest) = self.manifest(&shipped.id).filter(has_accounts) else { continue };
            let rows = model::read(addons, &shipped.id)
                .into_iter()
                .map(|account| AccountRow {
                    syncing: self.scheduler.is_running(&shipped.id, &account.id),
                    result: self.scheduler.last(&shipped.id, &account.id).filter(|o| !matches!(o, Outcome::NeedsConfirm(_))).map(Outcome::text),
                    ask: self.scheduler.ask(&shipped.id, &account.id).cloned(),
                    account,
                })
                .collect();
            let here = vault.map(|root| self.syncs_here(root, &shipped.id, me));
            out.push(AddonAccounts { id: shipped.id, manifest, rows, here });
        }
        out
    }
}
