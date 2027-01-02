//! The accounts of the add-ons in the window (EXT-104, EXT-105, EXT-094): what a started add-on is told about its accounts, the
//! form of the account being edited, the removal of an account, and the scheduler that runs the accounts' syncs on the one
//! computer that syncs the vault. [`AddonsApp`] owns the state; this file is its methods, so `mod.rs` stays what it was.

use super::device::{self, Devices};
use super::grant::WriteGrant;
use super::page::name_of;
use super::queue::{Entry, Work};
use super::runs::{Given, RunCall};
use super::scheduler::{Done, Outcome, Target};
use super::target::target_of;
use super::AddonsApp;
use crate::chat::Waker;
use crate::extension::accounts::form::{secret_fields, Answer, CallSecret, Form, RowState};
use crate::extension::accounts::login_form::LoginForm;
use crate::extension::accounts::{self, credential, model, Account};
use crate::extension::services::device_state::DeviceStore;
use crate::extension::services::propose::{Grant, Outcome as Written};
use crate::logins::Login;
use crate::vault::Vault;
use crate::vault_state::VaultSettings;
use serde_json::{json, Map, Value};
use shale_source_protocol::{methods, InvokeParams, Manifest, NeedsConfirm};
use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// How old the last run of an account may be before a view that is on screen asks for another (FRG-201).
const STALE_AFTER: Duration = Duration::from_secs(60);

/// What a scheduled cleanup asks of an add-on's cache (USE-029, EXT-102): which cache, how old a note may be and what happens to an older one.
pub struct Prune<'a> {
    pub addon: &'a str,
    pub cache: &'a str,
    pub months: u32,
    pub action: shale_source_protocol::PruneAction,
}

/// One account as Settings → Add-ons lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct AccountRow {
    pub account: Account,
    /// A sync of it is running.
    pub syncing: bool,
    /// A sync of it waits for the add-on to be free (EXT-412).
    pub waiting: bool,
    /// What the last sync found, in words (this session).
    pub result: Option<String>,
    /// The question of a first sync that waits for the person's yes.
    pub ask: Option<NeedsConfirm>,
}

/// What the window hands to a sync it starts: the ids of the add-ons that are switched on and the way to wake the window when a run ends.
#[derive(Clone, Copy)]
pub struct RunEnv<'a> {
    pub enabled: &'a [String],
    pub waker: &'a Waker,
}

/// An add-on that has accounts to show: its manifest says what an account is (EXT-104).
#[derive(Clone, Debug)]
pub struct AddonAccounts {
    pub id: String,
    pub manifest: Manifest,
    pub rows: Vec<AccountRow>,
    /// This computer syncs the add-on in the open vault (EXT-105); none: no vault is open.
    pub here: Option<bool>,
    /// A chat add-on (EXT-284): its accounts are the chat's (its accounts file and the account book), not the `[addons.<id>.accounts]` of the settings this page lists.
    pub chat: bool,
}

/// Whether a run ended cleanly (EXT-289): it ended well and had no more pages (the scheduler says `Done` only then), was not cancelled, had no error, no
/// item that failed and **no right that the token lacked** (`counts.lacked`): an item that could not be read is not an item that is gone, so the entries of
/// the ledger stay.
fn run_was_clean(done: &Done) -> bool {
    done.outcome == Outcome::Done && done.counts.as_ref().is_none_or(|c| c.failed == 0 && c.lacked.is_empty())
}

/// Whether a manifest describes accounts: a schema or a credential (an add-on without either has none to draw).
fn has_accounts(m: &Manifest) -> bool {
    m.account_schema.is_some() || m.credential.is_some()
}

/// The features a call of the form needs the add-on to speak (EXT-390): none for most add-ons; a calendar add-on's `invoke` asks the host for the versions of items,
/// writes and the discovery of collections (EXT-192, CalDAV's `NEEDED`). They are the shared list of the calendar family (`accounts::family_features`, #1478), the one
/// the other calls of the host announce.
pub(super) fn form_needs(m: &Manifest) -> Vec<&'static str> {
    accounts::family_features(Some(m)).to_vec()
}

/// The account `account` of add-on `addon` is gone: the answers about its redirects go too (SEC-066, #1455). A list that cannot be written keeps them, which
/// opens nothing: the id of an account is never used again.
fn forget_redirects(addon: &str, account: &str) {
    let _ = crate::connector_hosts::account_gone(&credential::redirect_key(addon, account));
}

/// Makes the entries of the busy list for the notes the writers write (`writing`, by add-on) say what `reports` (the finished and the handed over
/// of each add-on, none: it writes nothing) say: "Writing the notes of Zammad: 40 of 134", and none for an add-on that is done (EXT-118).
pub(super) fn sync_writing(busy: &crate::busy::Busy, writing: &mut BTreeMap<String, crate::busy::Task>, reports: &[(String, Option<(usize, usize)>)]) {
    for (id, progress) in reports {
        let Some((done, total)) = progress else {
            writing.remove(id);
            continue;
        };
        let label = format!("Writing the notes of {}: {done} of {total}", name_of(id));
        match writing.get(id) {
            Some(task) => task.relabel(label),
            None => {
                if let Some(task) = busy.begin(crate::busy::Key::new("addon-write").with(id), label) {
                    writing.insert(id.clone(), task);
                }
            }
        }
    }
    writing.retain(|id, _| reports.iter().any(|(r, _)| r == id));
}

impl AddonsApp {
    /// The manifest of add-on `id`, when it has one (a shipped helper has none yet).
    pub fn manifest(&self, id: &str) -> Option<Manifest> {
        self.env.installer.manifest(id)
    }

    /// [`AddonsApp::manifest`] with its labels in English, for a search that finds them in both languages; none for an
    /// add-on without texts of its own (LANG-028).
    pub fn english_manifest(&self, id: &str) -> Option<Manifest> {
        self.env.installer.english_manifest(id)
    }

    /// Why the note layouts of add-on `id` cannot be used, or none: a family of an address book that owns a key of the matching (EXT-114),
    /// two of its families that cannot live together (EXT-111), or a family that collides with one of another installed add-on (EXT-095,
    /// EXT-111, for every pair of families, one of each). The host's check of a declaration, made when an add-on is to be started.
    pub fn layout_collision(&self, id: &str) -> Option<String> {
        use crate::addons::layout_note::{check, collide};
        let manifest = self.env.installer.manifest(id)?;
        let own: Vec<_> = manifest.layouts().into_iter().cloned().collect();
        if let Some(why) = own.iter().find_map(|l| check::check_declaration(l).err()).or_else(|| collide::within_all(&own)) {
            return Some(format!("its note layouts cannot be used: {why}"));
        }
        // a family folder inside or holding the folder of another add-on or of a core source (EXT-120)
        if let Some(why) = self.claims.family_overlap(id) {
            return Some(format!("its note layouts cannot be used: {why}"));
        }
        self.installed().into_iter().filter(|s| s.id != id).find_map(|s| {
            let other = self.env.installer.manifest(&s.id)?;
            collide::between(&own, other.layouts()).map(|why| format!("its note layout collides with the one of {}: {why}", name_of(&s.id)))
        })
    }

    /// Every frame: tells each started add-on which accounts it has and how a request for one is answered (EXT-005, EXT-062),
    /// when the accounts in `addons` (the settings file's table) are not the ones it was told last.
    pub fn sync_accounts(&mut self, addons: &Map<String, Value>, registry: &[crate::logins::Login], settings: &VaultSettings) {
        // the logins registry (EXT-194): an account that names a login is told its address and name, and its connection is made from it
        if self.logins != registry {
            self.logins = registry.to_vec();
        }
        self.runs.lock().unwrap_or_else(|e| e.into_inner()).set_accounts(addons, registry);
        for (id, running) in &mut self.hosts {
            // (the folders of the families are a table of their own, and an address-book family goes to the folder of the vault's book: a rename must
            // reach the services whatever the accounts say, EXT-114)
            running.services.set_family_folders(super::matching::family_folders(addons, id, &running.services.address_books(), settings));
            let table = addons.get(id).and_then(|t| t.get(model::KEY));
            if running.registered.as_ref().map(Option::as_ref) == Some(table) && running.registered_logins == registry {
                continue;
            }
            let manifest = self.env.installer.manifest(id);
            let reg = accounts::registration(addons, registry, id, manifest.as_ref());
            running.host.set_accounts(reg.ids);
            running.net.set_built(reg.built);
            running.services.set_account_folders(model::read(addons, id).into_iter().map(|a| (a.id, a.folder)).collect());
            running.registered = Some(table.cloned());
            running.registered_logins = registry.to_vec();
        }
    }

    // ---------------------------------------------------------------- the vault the services are bound to

    /// The window's lock on the vault's files (SYNC-013): the notes of the add-ons are written inside a hold of it (#1377). Told once, by the window,
    /// before an add-on writes; the services of the add-ons started already get it too.
    pub fn set_tree(&mut self, tree: &crate::git::TreeLock) {
        self.tree = tree.clone();
        self.matching.set_tree(tree.clone());
        for running in self.hosts.values() {
            running.services.set_tree(tree.clone());
        }
    }

    /// Every frame: whether the source folders are being moved or were moved by a newer Shale (ADDON-028, #1389). While they are, no sync starts, the
    /// proposals wait (they are not refused), and a retirement answers an error that the add-on can repeat; they go on when it is over.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        // (the matching of the contacts writes notes too: none starts while paused, the due ones wait, #1389)
        self.matching.set_paused(paused);
        for running in self.hosts.values() {
            running.services.set_paused(paused);
        }
    }

    /// Every frame: the open vault (none: no vault is open) and its addons folder setting, which the services of every started add-on
    /// are bound to (EXT-057, EXT-102, EXT-103); nothing changes while they stay the same.
    ///
    /// A run or a retention that was started for an earlier binding is told to leave (EXT-410): the question of a big first sync that waited in the vault
    /// that was left goes with it, and every account whose work belongs to an earlier binding is asked to stop, at every frame until it has ended. What waits for
    /// the add-on to be free (EXT-412) never starts in another vault: an entry that is not for the vault now bound goes, every one when only the addons folder changed.
    pub fn bind_vault(&mut self, root: Option<&Path>, addons_folder: &str) {
        if let Some((old, _)) = self.vault.as_ref().filter(|(old, _)| Some(old.as_path()) != root) {
            self.scheduler.leave_asks(old);
        }
        let now = root.map(|r| (r.to_path_buf(), addons_folder.to_string()));
        if self.vault != now {
            let same_root = self.vault.as_ref().is_some_and(|(old, _)| Some(old.as_path()) == root);
            self.drop_waiting_for_switch(root, same_root);
        }
        self.vault = now;
        for (id, running) in &self.hosts {
            running.services.bind(root, addons_folder);
            for account in running.services.left() {
                self.scheduler.leave(id, &account);
            }
        }
    }

    /// The addons folder setting of the vault at `vault` as the services are bound to it: the open vault's, else the default.
    pub(super) fn addons_folder_for(&self, vault: &Path) -> String {
        self.vault.as_ref().filter(|(root, _)| root == vault).map_or(crate::addons::DEFAULT_FOLDER.to_string(), |(_, f)| f.clone())
    }

    /// Every frame, on the UI thread that owns `vault`, without waiting for a note to be written (EXT-118): hands the notes the started add-ons
    /// proposed to their background writers, each add-on within what the person granted it (`grants` is the vault's `addon_grants`, EXT-033; an
    /// add-on writes only into the folders its entry names, EXT-120, and a proposal into any other folder is held), writes the whole notes that fit
    /// in the frame, and takes what the writers have finished. What the writes counted (conflict copies, repeated files left out) is added to the
    /// account's last result (ZAM-035); every outcome is returned, so the window can say why a note was refused. The busy list says how far each
    /// writer is.
    pub fn apply_proposals(&mut self, vault: &mut Vault, grants: &BTreeMap<String, WriteGrant>) -> Vec<(String, Written)> {
        let mut out = Vec::new();
        let mut idle = true;
        for (id, running) in &self.hosts {
            let grant = grants.get(id).map(|g| Grant { folders: g.folders.clone() }).unwrap_or_default();
            let pumped = running.services.pump(vault, grant);
            self.batch_done |= pumped.batch_done;
            idle &= pumped.idle;
            for outcome in pumped.outcomes {
                if let Written::Layout { account, conflicts, files_skipped, change, .. } = &outcome {
                    self.scheduler.wrote(id, account, *conflicts, *files_skipped, u32::from(*change == crate::addons::layout_note::write::Change::Foreign));
                }
                out.push((id.clone(), outcome));
            }
        }
        self.pending = !idle;
        self.show_writing();
        out
    }

    /// [`AddonsApp::apply_proposals`] until everything the grants cover is written (tests only: they have no frames, DEV-041).
    #[cfg(test)]
    pub fn settle_proposals(&mut self, vault: &mut Vault, grants: &BTreeMap<String, WriteGrant>) -> Vec<(String, Written)> {
        let mut out = Vec::new();
        for (id, running) in &self.hosts {
            let grant = grants.get(id).map(|g| Grant { folders: g.folders.clone() }).unwrap_or_default();
            for outcome in running.services.apply(vault, grant) {
                if let Written::Layout { account, conflicts, files_skipped, change, .. } = &outcome {
                    self.scheduler.wrote(id, account, *conflicts, *files_skipped, u32::from(*change == crate::addons::layout_note::write::Change::Foreign));
                }
                out.push((id.clone(), outcome));
            }
        }
        out
    }

    /// The busy list has one entry per add-on whose writer has notes to write, "Writing the notes of Zammad: 40 of 134"; it goes away when the
    /// queue is empty (EXT-118).
    fn show_writing(&mut self) {
        let reports: Vec<(String, Option<(usize, usize)>)> = self.hosts.iter().map(|(id, r)| (id.clone(), r.services.progress())).collect();
        sync_writing(&self.busy, &mut self.writing, &reports);
    }

    /// Notes the grant covers wait to be written or taken (a writer at work, whole notes waiting for the next frame): the window comes back soon
    /// (EXT-118).
    pub fn writing(&self) -> bool {
        // (while the source folders move the proposals wait, and that can last a whole session: no repaint is asked for them, #1389)
        self.pending && !self.paused
    }

    /// Notes were written since the last call and nothing covered waits any more: the window asks for the background scan of the vault (EXT-118).
    pub fn take_batch_done(&mut self) -> bool {
        std::mem::take(&mut self.batch_done)
    }

    /// What the person is to be told about the ledgers of the add-ons' accepted notes (a damaged one that was set aside, one that cannot be
    /// read), once (EXT-289).
    pub fn take_ledger_notices(&mut self) -> Vec<String> {
        self.hosts.values().flat_map(|r| r.services.take_notices()).collect()
    }

    /// An add-on wrote a value of its per-vault state since the last call: the window reads the vault's settings again, so it does
    /// not write the old values back with its own next change.
    pub fn take_state_changed(&mut self) -> bool {
        self.hosts.values().fold(false, |any, r| r.services.take_changed() | any)
    }

    // ---------------------------------------------------------------- the form

    /// An account is on its way into the keyring or a sync runs (a test that settles the window waits for them, DEV-041).
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.form.as_ref().is_some_and(Form::busy) || self.scheduler.busy() || self.matching.busy() || self.pending || (!self.paused && !self.queue.is_empty())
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

    /// The form is closed without saving. A new account that a button of the form already asked a redirect question for leaves nothing of the answers (#1455).
    pub fn close_form(&mut self) {
        if let Some(form) = self.form.take().filter(|f| !f.editing) {
            forget_redirects(&form.addon, &form.account.id);
        }
    }

    /// The request that a press of the row action of list `list` makes for row `row` of the open form (EXT-104): the id of the manifest action, its parameters
    /// (the row's columns, and the global fetch window as `horizon_months`, ZAM-049) and what the form remembers of the question (`Form::asked`). None: no
    /// such row action.
    pub fn row_request(&self, list: &str, row: usize) -> Option<(String, Value, Value)> {
        let form = self.form.as_ref()?;
        let manifest = self.manifest(&form.addon)?;
        let action = manifest.account_schema.as_ref()?.fields.iter().find(|f| f.id == list)?.row_action.as_ref()?;
        let asked = form.asked(action, list, row)?;
        let mut params = asked["params"].clone();
        if let (Some(months), Some(object)) = (self.horizons.get(&form.addon), params.as_object_mut()) {
            object.insert("horizon_months".into(), json!(months));
        }
        Some((action.action.clone(), params, asked))
    }

    /// The row action of list `list` was pressed for row `row` of the open form (EXT-104, ZAM-015, EXT-390): a call of its own is made from the account as the
    /// form holds it, and runs on a job; its answer comes to [`Form::poll_calls`] and `notify` repaints the window when it is there. A row whose call is
    /// running starts no second one.
    pub fn press_row(&mut self, list: &str, row: usize, notify: impl FnOnce() + Send + 'static) {
        let Some((action, params, asked)) = self.row_request(list, row) else { return };
        if self.form.as_ref().is_some_and(|f| f.row_running(list, row)) {
            return;
        }
        let started = self.start_form_call(&action, params, notify);
        let Some(form) = self.form.as_mut() else { return };
        match started {
            Ok(answer) => form.start_call(list, row, asked, answer),
            Err(why) => form.fail_call(list, row, asked, why),
        }
    }

    /// The button of account action `action` of the open form was pressed (EXT-104, #1101, EXT-390): like [`AddonsApp::press_row`], with the account as the
    /// parameters-less `invoke` of the manifest action (one with `account` set). No form, no such account action, or one that is running: nothing happens.
    pub fn press_action(&mut self, action: &str, notify: impl FnOnce() + Send + 'static) {
        let Some(form) = self.form.as_ref() else { return };
        let declared = self.manifest(&form.addon).is_some_and(|m| m.actions.iter().any(|a| a.account && a.id == action));
        if !declared || form.action_state(action) == RowState::Running {
            return;
        }
        let started = self.start_form_call(action, json!({}), notify);
        let Some(form) = self.form.as_mut() else { return };
        match started {
            Ok(answer) => form.start_action(action, answer),
            Err(why) => form.fail_action(action, why),
        }
    }

    /// Makes the call of the open form (see [`AddonsApp::form_call`]) and runs `invoke` of `action` on a job of its own; the answer comes through the result.
    fn start_form_call(&self, action: &str, params: Value, notify: impl FnOnce() + Send + 'static) -> Result<Answer, String> {
        let mut call = self.form_call()?;
        let action = action.to_string();
        Ok(crate::jobs::spawn(move || call.invoke(&action, params), notify))
    }

    /// The call a button of the open form makes (EXT-390): a short-lived helper of its own, made from the account as the form holds it now (never from the
    /// settings) with its own connection service. Nothing is started, and the reason is in words, when the add-on is off or not installed, the address is
    /// wrong, or there is no secret to use ([`Form::call_secret`]); nothing about the account stays behind, and nothing goes to the running add-on.
    pub(super) fn form_call(&self) -> Result<RunCall, String> {
        let form = self.form.as_ref().ok_or("There is no form.")?;
        let manifest = self.manifest(&form.addon).ok_or_else(|| format!("{} is not installed any more.", name_of(&form.addon)))?;
        let runner = self.runner();
        runner.up(&form.addon)?;
        if let Some(why) = form.call_problem(&manifest) {
            return Err(why);
        }
        let secret = match form.call_secret(&manifest, &self.logins)? {
            CallSecret::Typed(typed) => Some(Zeroizing::new(typed.expose().to_string())),
            CallSecret::Stored | CallSecret::Login => None,
        };
        let given = Given { account: form.account.clone(), secret };
        runner.call_given(&form.addon, given, &form_needs(&manifest), &|id, helper, caps| self.env.launchers.launcher(id, helper, caps))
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
        // (no computer syncs what is never synced, EXT-456)
        if let (true, Some(root), true) = (first, vault, self.syncs_accounts(&addon)) {
            // (a vault whose folder cannot be written keeps no device: the scheduler then runs nothing there until it is claimed)
            let _ = self.claim_if_none(root, &addon, me);
        }
        true
    }

    // ---------------------------------------------------------------- the logins registry (EXT-194)

    pub fn login_form(&self) -> Option<&LoginForm> {
        self.login_form.as_ref()
    }

    pub fn login_form_mut(&mut self) -> Option<&mut LoginForm> {
        self.login_form.as_mut()
    }

    /// A form for a new login.
    pub fn new_login(&mut self) {
        self.login_form = Some(LoginForm::new_login());
    }

    /// A form to edit the login `id` of `registry`.
    pub fn edit_login(&mut self, registry: &[Login], id: &str) {
        if let Some(l) = crate::logins::find(registry, id) {
            self.login_form = Some(LoginForm::edit(l));
        }
    }

    pub fn close_login_form(&mut self) {
        self.login_form = None;
    }

    /// Checks the form of the login and starts keeping its password in the keyring; `notify` repaints the window when that has ended.
    pub fn save_login(&mut self, registry: &[Login], notify: impl FnOnce() + Send + 'static) {
        if let Some(form) = self.login_form.as_mut() {
            form.save(registry, notify);
        }
    }

    /// Every frame: takes in the end of the login form's keyring step. The login that was saved goes into `registry` (the caller saves the settings),
    /// and an account form that is open and has no login yet takes a new one. Whether `registry` changed.
    pub fn poll_login(&mut self, registry: &mut Vec<Login>) -> bool {
        let Some(saved) = self.login_form.as_mut().and_then(LoginForm::poll) else { return false };
        let new = !self.login_form.as_ref().is_some_and(|f| f.editing);
        self.login_form = None;
        match registry.iter_mut().find(|l| l.id == saved.id) {
            Some(old) => *old = saved.clone(),
            None => registry.push(saved.clone()),
        }
        if let Some(form) = self.form.as_mut().filter(|_| new) {
            let blank = form.account.values.get(crate::logins::FIELD).and_then(Value::as_str).is_some_and(str::is_empty);
            if blank {
                form.account.values.insert(crate::logins::FIELD.to_string(), json!(saved.id));
            }
        }
        true
    }

    /// Removes the login `id` from `registry`, unless an account uses it: then the reason names the accounts. Whether `registry` changed. Its password is **not** removed from the
    /// keyring here: the caller notes it (`Leaving::note_login`), and it goes once the settings file holds the registry without the login (CFG-096, #1547).
    pub fn remove_login(&mut self, addons: &Map<String, Value>, registry: &mut Vec<Login>, id: &str) -> Result<bool, String> {
        if let Some(why) = accounts::logins::removal_blocked(addons, id) {
            return Err(why);
        }
        let before = registry.len();
        registry.retain(|l| l.id != id);
        Ok(registry.len() != before)
    }

    // ---------------------------------------------------------------- removal

    /// The names of the secret fields of add-on `id`'s accounts (its manifest's; none when it is not installed): the entries `shale-addon/<id>/<account>/<field>` that the removal of
    /// an account leaves to be deleted (`Leaving::note_addon_account`).
    pub fn account_secret_fields(&self, id: &str) -> Vec<String> {
        self.manifest(id).map(|m| secret_fields(&m).into_iter().map(|f| f.id).collect()).unwrap_or_default()
    }

    /// Removes account `account` of add-on `id` (EXT-104, ZAM-010): it leaves the settings, what the person allowed for its redirects is forgotten (SEC-066), a run of it is asked to
    /// stop, and the add-on is told to drop what it kept for it. Its notes, files and contacts stay in the vault. Whether `addons` changed. Its keyring entries are **not** cleared
    /// here: the caller notes them (`Leaving::note_addon_account` with [`account_secret_fields`](Self::account_secret_fields)), and they go once the settings file holds the accounts
    /// without it (CFG-096, #1547).
    pub fn remove_account(&mut self, addons: &mut Map<String, Value>, id: &str, account: &str, enabled: &[String], waker: &Waker) -> bool {
        if !model::remove(addons, id, account) {
            return false;
        }
        self.scheduler.forget(id, account);
        self.drop_waiting_of_account(id, account);
        forget_redirects(id, account);
        if let Err(e) = crate::extension::lists::kept::forget(&self.env.data_root, id, account) {
            tracing::warn!(extension = %id, "the kept lists of the removed account could not be removed: {e}");
        }
        // the account's rows and its token leave the index, whether or not the helper runs (FRG-010): a wired add-on drops them from its index in memory and saves it, one
        // that is not wired (switched off) has them taken out of its index file and of the index in memory that its next wiring takes up again
        match self.wired.get_mut(id) {
            Some(w) => w.forget_account(account),
            None => {
                crate::extension::launch::retire_old_places(&self.env.data_root, id);
                let file = crate::extension::launch::host_dir(&self.env.data_root, id).join("index.json");
                super::wired::Wired::forget_detached_account(id, &file, account);
            }
        }
        let started = self.start(id, enabled, waker).is_ok();
        if self.is_preparing(id) {
            self.remember_removed(id, account);
        } else if started {
            self.tell_removed(id, account);
        }
        true
    }

    /// Tells the running add-on that the account was removed. The answer is not waited for: an add-on that does not know the action
    /// says so and nothing is lost; [`Self::removal_notices`] reads it later.
    pub(super) fn tell_removed(&mut self, id: &str, account: &str) {
        if let (Some(r), Ok(params)) = (self.hosts.get(id), serde_json::to_value(InvokeParams { account: account.to_string(), action: methods::ACCOUNT_REMOVED.to_string(), items: vec![], params: json!({}), record: None })) {
            let answer = r.host.request(methods::INVOKE, params);
            self.removals.push((id.to_string(), account.to_string(), answer));
        }
    }

    /// What the person is told about the removed accounts whose old files an add-on could not remove: the store has noted them and tries again.
    pub(super) fn removal_notices(&mut self) -> Vec<String> {
        let data_root = &self.env.data_root;
        let mut notices = Vec::new();
        self.removals.retain(|(id, account, answer)| match answer.wait(Duration::ZERO) {
            None => true,
            Some(Err(e)) if DeviceStore::new(data_root, id, &[]).is_forgotten(account) => {
                notices.push(format!("{}: some files of the removed account are still on this computer ({}); Shale tries again when the add-on starts", name_of(id), e.message));
                false
            }
            Some(_) => false,
        });
        notices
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
    pub fn sync_now(&mut self, addons: &Map<String, Value>, id: &str, account: &str, vault: &Path, confirmed: bool, env: &RunEnv) -> Result<(), String> {
        self.sync_with(addons, id, account, vault, (confirmed, false), env)
    }

    /// A sync that the person asked for ("Sync now"): the run says so (`manual`), so an add-on may ask again a question that a scheduled
    /// run does not put twice (ZAM-059).
    pub fn sync_by_hand(&mut self, addons: &Map<String, Value>, id: &str, account: &str, vault: &Path, env: &RunEnv) -> Result<(), String> {
        self.sync_with(addons, id, account, vault, (false, true), env)
    }

    fn sync_with(&mut self, addons: &Map<String, Value>, id: &str, account: &str, vault: &Path, (confirmed, manual): (bool, bool), env: &RunEnv) -> Result<(), String> {
        let record = self.prepare_sync(addons, id, account, vault, env)?;
        // the add-on does one run at a time (EXT-412): while it has a run or a retention going, or others wait for it, this one waits too, in the order of asking
        if self.waits_for_others(id) {
            self.same_account_refusal(id, account)?;
            if !self.queue.merge_sync(id, account, vault, (confirmed, manual)) {
                self.queue.push(Entry { addon: id.to_string(), account: account.to_string(), vault: vault.to_path_buf(), work: Work::Sync { confirmed, manual } });
            }
            return Ok(());
        }
        self.begin_sync(id, account, vault, (confirmed, manual), &record, env)
    }

    /// Starts the sync of an entry that waited (EXT-412): everything that a sync that did not wait does, with what is true now.
    pub(super) fn start_sync(&mut self, addons: &Map<String, Value>, id: &str, account: &str, vault: &Path, flags: (bool, bool), env: &RunEnv) -> Result<(), String> {
        let record = self.prepare_sync(addons, id, account, vault, env)?;
        self.begin_sync(id, account, vault, flags, &record, env)
    }

    /// The name of add-on `id` in the texts of its page (EXT-232).
    pub fn shown_name(&self, id: &str) -> String {
        crate::addon_settings::shown_name(self.manifest(id).and_then(|m| m.name).as_deref(), id)
    }

    /// Whether the accounts of add-on `id` have something to sync (EXT-456); one without a manifest has.
    fn syncs_accounts(&self, id: &str) -> bool {
        self.manifest(id).is_none_or(|m| m.syncs_accounts())
    }

    /// What a sync needs before anything is started or put in the line: it may run, the account is there (with its login resolved), nothing writes its notes, its
    /// folder is below the addons folder, and the add-on is started.
    fn prepare_sync(&mut self, addons: &Map<String, Value>, id: &str, account: &str, vault: &Path, env: &RunEnv) -> Result<Account, String> {
        // the source folders are being moved, or were moved by a newer Shale: nothing is fetched or written, the next due run goes on (ADDON-028, #1389)
        if self.paused {
            return Err("the source folders are being moved into the addons folder, or were moved by a newer Shale: no sync starts until that is done".to_string());
        }
        // an add-on that only answers is never asked to sync, whoever asks (EXT-456)
        if !self.syncs_accounts(id) {
            return Err(format!("{} has nothing to sync: it only answers when you ask it", self.shown_name(id)));
        }
        let Some(record) = model::read(addons, id).into_iter().find(|a| a.id == account) else { return Err("there is no such account".to_string()) };
        // (an account that names a login is told the login's address and name, EXT-194)
        let record = accounts::logins::resolve(&record, &self.logins);
        // the matching of the add-on's contacts writes notes the run would write: a run waits for it (EXT-115)
        if self.matching.running(id) {
            return Err("the matching of the contacts with your address book is running: a sync waits for it".to_string());
        }
        // the folder of the account's notes is below the addons folder and is checked on every run, on the resolved path: a folder that
        // escapes it (a name with `..`, a link that leads out) stops the run, names the setting and writes nothing (ZAM-045, ADDON-006)
        let addons_folder = self.addons_folder_for(vault);
        let folder = Some(record.folder.trim()).filter(|f| !f.is_empty()).map_or_else(|| name_of(id), str::to_string);
        crate::addons::path::addon_path(vault, &addons_folder, "Account folder", &folder).map_err(|e| e.to_string())?;
        self.start(id, env.enabled, env.waker)?;
        Ok(record)
    }

    /// The add-on has a run or a retention going, something waits for it, or a request that a run has to wait for is still open: what is asked for now waits
    /// behind it (EXT-412).
    pub(super) fn waits_for_others(&self, id: &str) -> bool {
        self.is_preparing(id) || self.scheduler.busy_for(id) || self.queue.has_any(id) || self.request_in_the_way(id)
    }

    /// A request of add-on `id` that was sent under an earlier binding of its services than the bound one has not ended (EXT-411, EXT-412): its `vault/*` requests of
    /// a run that starts now would be refused, and the interval of the run lost. The same for a request about its caches, of any binding: the window asks for them
    /// when the add-on has started and when the data usage is opened, and the add-on answers a run `busy` until it has asked the host for their size.
    pub(super) fn request_in_the_way(&self, id: &str) -> bool {
        self.hosts.get(id).is_some_and(|r| r.services.earlier_open() || r.services.caches_open())
    }

    /// The refusals of a sync of an account that has a run or a retention of its own going: they hold whether or not the sync would have to wait.
    fn same_account_refusal(&self, id: &str, account: &str) -> Result<(), String> {
        if self.scheduler.is_running(id, account) {
            return Err("a sync of this account is running already".to_string());
        }
        // (the same refusal as the scheduler's: a run that is begun below always has a request, EXT-410)
        if self.scheduler.is_pruning(id, account) {
            return Err("the retention of this account's notes is running: a sync waits for it".to_string());
        }
        Ok(())
    }

    /// The run itself: the services are bound to `vault`, the proposals the host accepted and has not written are named to it and the scheduler asks the add-on.
    fn begin_sync(&mut self, id: &str, account: &str, vault: &Path, (confirmed, manual): (bool, bool), record: &Account, env: &RunEnv) -> Result<(), String> {
        // no run starts while the folder of the vault is gone (DATA-050)
        crate::vault::place::check(vault).map_err(|e| e.to_string())?;
        let addons_folder = self.addons_folder_for(vault);
        let running = self.hosts.get(id).ok_or("the add-on did not start")?;
        running.services.bind(Some(vault), &addons_folder);
        let requester = running.host.requester();
        // the run asks for the cursors the index holds for `*` (EXT-310); an account that runs again takes its batches again (FRG-010)
        if let Some(w) = self.wired.get(id) {
            w.readmit_account(account);
        }
        let index_token = self.index(id).and_then(|handle| handle.with(|index| index.token(account, super::scheduler::COLLECTION).map(str::to_string)));
        // the proposals the host accepted and has not written (EXT-289): named to the run; never while a run of the account is going, whose
        // own list this would replace
        self.same_account_refusal(id, account)?;
        let pending = running.services.pending(account);
        let target = Target { confirmed, manual, pending, index_token, ..target_of(vault, record, self.env.installer.manifest(id).as_ref(), self.horizons.get(id).copied()) };
        let waker = env.waker.clone();
        self.scheduler.start(requester, id, account, vault, &target, move || waker())
    }

    /// Every frame: starts the syncs that are due (EXT-105): of the accounts of add-ons that are installed and switched on, in the
    /// open vault, only when this computer is the one that syncs it. The ids of the add-ons that were started for it are returned
    /// (the vault records that it uses them). What waits for an add-on to be free goes first, in the order of asking (EXT-412).
    pub fn schedule(&mut self, addons: &Map<String, Value>, enabled: &[String], vault: Option<&Path>, me: &str, waker: &Waker, now: Instant) -> Vec<String> {
        let Some(root) = vault else {
            // (nothing waits for a vault that is not there: the switch to none dropped it already, this is for what was asked for since)
            self.drop_waiting_for_switch(None, false);
            return Vec::new();
        };
        // (a run of the line that starts now counts its interval from this frame, not from the one it was asked for in)
        self.scheduler.tell_time(now);
        let mut started = self.run_queue(addons, enabled, root, me, waker);
        for id in enabled {
            if !self.is_installed(id) || self.is_stopped_by_person(id) || !self.syncs_accounts(id) || !self.syncs_here(root, id, me) {
                continue;
            }
            // (an account saved before the add-on declared `poll_minutes` has the field's default, EXT-310)
            let schema = self.manifest(id).and_then(|m| m.account_schema);
            for account in model::read(addons, id) {
                let account = super::scheduler::with_poll_default(account, schema.as_ref());
                // (a sync that waits is not due again: it starts when its turn comes, and its interval counts from then, EXT-412)
                if self.queue.has_sync(id, &account.id) || !self.scheduler.due(id, &account, root, now) {
                    continue;
                }
                match self.sync_now(addons, id, &account.id, root, false, &RunEnv { enabled, waker }) {
                    Ok(()) if !started.contains(id) => started.push(id.clone()),
                    Ok(()) => {}
                    // (a start that fails before the run begins is not tried again for a minute, whatever the interval; one that waits in the line did not fail, EXT-412)
                    Err(_) => self.scheduler.tried(id, &account.id, root, now),
                }
            }
        }
        started
    }

    /// A view of add-on `id` is on screen: its accounts whose last run started a minute ago or more (or none in this session) are run again (FRG-201), like any run: one per
    /// account, only on the computer that syncs the vault, and never while one goes or waits for a yes. The add-on is named by the caller; nothing here knows it.
    pub fn refresh_when_stale(&mut self, addons: &Map<String, Value>, enabled: &[String], vault: Option<&Path>, me: &str, waker: &Waker, (now, id): (Instant, &str)) {
        let Some(root) = vault else { return };
        if !enabled.iter().any(|e| e == id) || !self.is_installed(id) || self.is_stopped_by_person(id) || !self.syncs_here(root, id, me) {
            return;
        }
        self.scheduler.tell_time(now);
        for account in model::read(addons, id) {
            // (a run that waits for the add-on to be free is asked for already: it starts when its turn comes, EXT-412)
            if self.queue.has_sync(id, &account.id) || !self.scheduler.stale(id, &account.id, root, now, STALE_AFTER) {
                continue;
            }
            // (a run that cannot start says why in the account's row at the next try; the view does not tell the person, and the try is not made again for a minute)
            if self.sync_now(addons, id, &account.id, root, false, &RunEnv { enabled, waker }).is_err() {
                self.scheduler.tried(id, &account.id, root, now);
            }
        }
    }

    /// The index of add-on `id` for the comparison of its followed notes with it (FRG-203): only while the add-on is installed, switched on, not stopped by the person and wired, and
    /// only on the computer that syncs the vault at `vault` (`me`); none otherwise, so the notes are left as they are. It reads nothing and starts nothing.
    pub fn index_for_updates(&mut self, enabled: &[String], vault: Option<&Path>, me: &str, id: &str) -> Option<&'static super::IndexHandle> {
        let root = vault?;
        if !enabled.iter().any(|e| e == id) || !self.is_installed(id) || self.is_stopped_by_person(id) || !self.syncs_here(root, id, me) {
            return None;
        }
        self.index(id)
    }

    /// Every frame: the syncs that ended (the window tells a failure once, ZAM-035).
    pub fn poll_syncs(&mut self) -> Vec<Done> {
        let mut done = self.scheduler.poll();
        // the add-on has no message that ends a task: the run that was answered ends its own, so the busy list does not show a run
        // that found nothing for 120 more seconds (EXT-058)
        for d in &done {
            if let Some(w) = self.wired.get_mut(&d.addon) {
                w.end_task(&super::scheduler::cancel_key(&d.account));
            }
            // the entries of the ledger that the run was told to propose again and did not are dropped after a clean run only: one that ended well, with no
            // more pages and no failed item, and an add-on that negotiated `sync-pending` and so was told them (EXT-289)
            if let Some(r) = self.hosts.get(&d.addon) {
                r.services.run_ended(&d.account, run_was_clean(d) && r.host.negotiated().is_some_and(|n| n.has(shale_source_protocol::feature::SYNC_PENDING)));
            }
        }
        // a run that ended (no failure, no cancel, no question) is followed by the matching of its add-on's contacts (EXT-115)
        self.matching.runs_ended(&done);
        // a sync that the person asked for and that could not start is told like one that failed; it never was a run (no end of a task, no ledger, no matching, EXT-412)
        done.extend(self.queue.take_sync_answers());
        done
    }

    /// The age limit of the fetch of add-on `id` in months (ZAM-049): the narrower of the data-collection window and a confirmed
    /// retention, as the data usage settings say; none: no limit.
    pub fn set_horizon(&mut self, id: &str, months: Option<u32>) {
        match months {
            Some(m) => self.horizons.insert(id.to_string(), m),
            None => self.horizons.remove(id),
        };
    }

    /// The scheduled cleanup of add-on `id`'s cache `cache` (USE-029, EXT-102): one `usage/prune` for each account of the add-on, with the
    /// account, the opaque vault id and the account's record, so the add-on decides which notes are older than `months` and carries it
    /// out through `vault/retire`. It never runs together with a sync of the account (`Scheduler::is_running`, ZAM-049): an account whose
    /// run is going is told so and the next cleanup tries again. Each account's start result is returned; how many notes were retired
    /// comes to [`AddonsApp::poll_prunes`].
    pub fn prune(&mut self, addons: &Map<String, Value>, job: &Prune, vault: &Path, enabled: &[String], waker: &Waker) -> Vec<(String, Result<(), String>)> {
        let id = job.addon;
        if self.matching.running(id) {
            // the matching writes the contact notes the retention retires: it waits for the matching (EXT-115)
            return model::read(addons, id).into_iter().map(|a| (a.id, Err("the matching of the contacts with your address book is running: the retention waits for it".to_string()))).collect();
        }
        // a failed start is told with each account below, in place of the bare "is not running"
        let start_error = if self.is_stopped_by_person(id) { Some(self.why_stopped(id)) } else { self.start(id, enabled, waker).err() };
        let mut out = Vec::new();
        for account in model::read(addons, id) {
            let started = self.prune_account(&account, job, vault, start_error.as_deref(), waker);
            out.push((account.id, started));
        }
        out
    }

    /// The retention of one account: it begins now, or it waits for the add-on to be free (EXT-412), or it is refused with the words.
    fn prune_account(&mut self, account: &Account, job: &Prune, vault: &Path, start_error: Option<&str>, waker: &Waker) -> Result<(), String> {
        let id = job.addon;
        if !self.hosts.contains_key(id) && !self.is_preparing(id) {
            return Err(start_error.map_or_else(|| format!("{} is not running", name_of(id)), str::to_string));
        }
        if let Some(why) = self.scheduler.prune_refusal(id, &account.id) {
            return Err(why.to_string());
        }
        if self.waits_for_others(id) {
            if self.queue.has_retention(id, &account.id, job.cache) {
                return Err("the retention of this account is waiting already".to_string());
            }
            let work = Work::Retention { cache: job.cache.to_string() };
            self.queue.push(Entry { addon: id.to_string(), account: account.id.clone(), vault: vault.to_path_buf(), work });
            return Ok(());
        }
        self.begin_prune(account, job, vault, waker)
    }

    /// The retention itself: the services are bound to `vault` before the request leaves, as a sync does (EXT-410), and the scheduler asks the add-on.
    pub(super) fn begin_prune(&mut self, account: &Account, job: &Prune, vault: &Path, waker: &Waker) -> Result<(), String> {
        let id = job.addon;
        let addons_folder = self.addons_folder_for(vault);
        let running = self.hosts.get(id).ok_or_else(|| format!("{} is not running", name_of(id)))?;
        running.services.bind(Some(vault), &addons_folder);
        let requester = running.host.requester();
        let manifest = self.env.installer.manifest(id);
        let params = shale_source_protocol::UsagePrune {
            id: job.cache.to_string(),
            months: job.months,
            action: job.action.clone(),
            account: Some(account.id.clone()),
            vault: Some(super::target::vault_id(vault)),
            record: Some(super::target::record_of(&accounts::logins::resolve(account, &self.logins), manifest.as_ref())),
        };
        let waker = waker.clone();
        // the binding it starts with is remembered before the request leaves on its thread (EXT-410)
        let begun = self.begin_retention(id, &account.id);
        let started = self.scheduler.prune(requester, id, params, move || waker());
        if begun && started.is_err() {
            self.retention_ended(id, &account.id);
        }
        started
    }

    /// The services of add-on `id` remember the binding the retention of `account` starts with (EXT-410), unless the scheduler holds a run, a question or
    /// a retention of the account (it refuses the start, and that work's own binding stays). Whether it was remembered.
    fn begin_retention(&self, id: &str, account: &str) -> bool {
        if self.scheduler.is_running(id, account) || self.scheduler.ask(id, account).is_some() || self.scheduler.is_pruning(id, account) {
            return false;
        }
        let Some(running) = self.hosts.get(id) else { return false };
        running.services.begin_retention(account);
        true
    }

    /// The retention of `account` of add-on `id` is over, or did not start (EXT-410).
    fn retention_ended(&self, id: &str, account: &str) {
        if let Some(r) = self.hosts.get(id) {
            r.services.retention_ended(account);
        }
    }

    /// The cleanups that ended, with how many notes each retired (or why it stopped).
    pub fn poll_prunes(&mut self) -> Vec<super::scheduler::PruneDone> {
        let mut done = self.scheduler.poll_prunes();
        for d in &done {
            self.retention_ended(&d.addon, &d.account);
        }
        // a retention that did not begin is answered too, or the job of the data usage that counts the accounts never ends; it has no work to end, so it is
        // not told to the services: that would end the remembered work of a sync of the same account (EXT-412)
        done.extend(self.queue.take_prune_answers());
        done
    }

    /// Cancel on an account's sync. A sync that waits for the add-on to be free is taken out of the line; an account that is due then counts as started now, so
    /// it is not asked for again in the same second (EXT-412).
    pub fn cancel_sync(&mut self, addons: &Map<String, Value>, id: &str, account: &str) {
        let taken = self.queue.take_where(|e| e.addon == id && e.account == account && matches!(e.work, Work::Sync { .. }));
        if taken.is_empty() {
            self.scheduler.cancel(id, account);
            return;
        }
        let Some(record) = model::read(addons, id).into_iter().find(|a| a.id == account) else { return };
        // (the interval is the one `schedule` counts with, the default of `poll_minutes` included, EXT-310)
        let record = super::scheduler::with_poll_default(record, self.manifest(id).and_then(|m| m.account_schema).as_ref());
        for entry in taken {
            self.scheduler.counts_as_started(id, &record, &entry.vault);
        }
    }

    /// The person's answer to the question of a first sync that waits for a yes (EXT-105): a yes runs it again with `confirmed`, a
    /// no ends it and writes nothing.
    pub fn answer_sync(&mut self, addons: &Map<String, Value>, id: &str, account: &str, yes: bool, vault: Option<&Path>, env: &RunEnv) -> Result<(), String> {
        if !self.scheduler.answer(id, account) || !yes {
            return Ok(());
        }
        let root = vault.ok_or("no vault is open")?;
        self.sync_now(addons, id, account, root, true, env)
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
                    waiting: self.queue.has_sync(&shipped.id, &account.id),
                    result: self.scheduler.last(&shipped.id, &account.id).filter(|o| !matches!(o, Outcome::NeedsConfirm(_))).and_then(|_| self.scheduler.last_text(&shipped.id, &account.id)),
                    ask: self.scheduler.ask(&shipped.id, &account.id).cloned(),
                    account,
                })
                .collect();
            // (no computer syncs what is never synced: no "Sync now" and no device line, EXT-456)
            let here = vault.filter(|_| manifest.syncs_accounts()).map(|root| self.syncs_here(root, &shipped.id, me));
            let chat = !crate::extension::chat::services::features(&shipped.id, Some(&manifest)).is_empty();
            out.push(AddonAccounts { id: shipped.id, manifest, rows, here, chat });
        }
        out
    }
}

#[cfg(test)]
mod clean_tests {
    use super::*;
    use shale_source_protocol::SyncCounts;

    fn done(outcome: Outcome, counts: Option<SyncCounts>) -> Done {
        Done { addon: "a".into(), account: "w".into(), outcome, counts }
    }

    // spec: EXT-289
    #[test]
    fn ext_289_a_run_that_lacked_a_right_or_failed_an_item_or_did_not_end_well_is_not_clean() {
        assert!(run_was_clean(&done(Outcome::Done, None)));
        assert!(run_was_clean(&done(Outcome::Done, Some(SyncCounts { new: 3, ..SyncCounts::default() }))));
        assert!(!run_was_clean(&done(Outcome::Done, Some(SyncCounts { lacked: vec!["users".into()], ..SyncCounts::default() }))), "a right the token lacked");
        assert!(!run_was_clean(&done(Outcome::Done, Some(SyncCounts { failed: 1, ..SyncCounts::default() }))));
        for o in [Outcome::Cancelled, Outcome::Failed("x".into())] {
            assert!(!run_was_clean(&done(o, None)));
        }
    }
}
