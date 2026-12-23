//! A call of an add-on that a job makes (EXT-195, #1023): the calendar store loads and writes the calendars of an add-on on job threads, where the window's
//! [`AddonsApp`](super::AddonsApp) is not. The window keeps a [`Table`] up to date (which add-ons are installed and on, their accounts, the logins), and a
//! [`Runner`] made from it, which is `Send` and `Sync`, makes a [`RunCall`] for one account on the window's thread: the add-on's own started host, its
//! connection service with the account's connection made as for the add-on that runs all the time (EXT-062, EXT-094, EXT-194), the account's record and a
//! folder for big answers (EXT-110). The helper is started when the call first asks, in the sandbox of EXT-031 like every helper, and ends with the call.
//!
//! A call knows two requests: [`RunCall::sync`], the add-on's `sync` of a collection with the `changes` it sent put together (EXT-011), and
//! [`RunCall::invoke`]. What the items mean is the caller's; nothing here knows a calendar.

use super::page::name_of;
use crate::busy::Cancel;
use crate::extension::accounts::{self, credential, logins, model};
use crate::extension::check::Incoming;
use crate::extension::host::{Config, Host};
use crate::extension::launch::Launcher;
use crate::extension::net::NetService;
use crate::extension::services::spool::Spool;
use crate::logins::Login;
use serde_json::{json, Map, Value};
use shale_source_protocol::{feature, methods, sync_task_key, AccountRecord, Capabilities, Family, InvokeParams, Item, Manifest, SyncParams, SyncResult, TaskCancel};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// An installed add-on, its settings and its logins.
type Looked = (Installed, Map<String, Value>, Vec<Login>);

/// What a call is ended with when the person stopped it.
pub const STOPPED: &str = "stopped";

/// How often a call looks at its host's notifications and at Cancel.
const TICK: Duration = Duration::from_millis(50);
/// How long a helper may take to answer its first request: a guard against a hang, not a rule.
const START_GUARD: Duration = Duration::from_secs(60);
/// How long a request of `invoke` may take: a guard against a hang, not a rule.
const INVOKE_GUARD: Duration = Duration::from_secs(600);
/// The most `sync` requests of one call (an add-on that always says `more` does not keep a call for ever).
const MAX_ROUNDS: usize = 1000;
/// The biggest answer of a server that the add-on may get through `http/read` (EXT-110, EXT-084).
const MAX_ANSWER: u64 = 52_428_800;

/// How the host of a call on add-on `addon` is set up, with the features `needs` beside the accounts': what a call says in its `ssp/hello`
/// ([`Config::hello`]) is made here and nowhere else, so a test that plays the host says the same (#1454).
pub fn call_config(addon: &str, needs: &[&'static str]) -> Config {
    let mut config = Config::new(addon, Arc::new(|| {}));
    config.features = accounts::FEATURES.iter().copied().chain([feature::HTTP_READ]).chain(needs.iter().copied()).map(str::to_string).collect();
    config
}

/// Makes the launcher of an add-on's helper: the same as the window's (EXT-107).
pub type Launch = Arc<dyn Fn(&str, PathBuf, Capabilities) -> io::Result<Box<dyn Launcher>> + Send + Sync>;

/// An add-on that is installed, as the table keeps it.
#[derive(Clone, Debug, PartialEq)]
struct Installed {
    helper: PathBuf,
    manifest: Manifest,
}

/// What the window tells the runner (every frame, when it changed).
#[derive(Debug, Default, PartialEq)]
pub struct Table {
    /// The generation of the installer's list the `installed` entries were made from (none: not yet).
    generation: Option<u64>,
    installed: BTreeMap<String, Installed>,
    /// The ids of the add-ons that are switched on.
    enabled: BTreeSet<String>,
    /// The settings file's table of add-ons (the accounts are in it, EXT-104).
    accounts: Map<String, Value>,
    logins: Vec<Login>,
}

impl Table {
    /// The add-ons the installer lists: the helper and the manifest of each. Built again only when `generation` changed.
    pub fn set_installed(&mut self, generation: u64, installed: impl FnOnce() -> BTreeMap<String, (PathBuf, Manifest)>) {
        if self.generation != Some(generation) {
            self.installed = installed().into_iter().map(|(id, (helper, manifest))| (id, Installed { helper, manifest })).collect();
            self.generation = Some(generation);
        }
    }

    pub fn set_enabled(&mut self, enabled: &[String]) {
        let now: BTreeSet<String> = enabled.iter().cloned().collect();
        if self.enabled != now {
            self.enabled = now;
        }
    }

    pub fn set_accounts(&mut self, addons: &Map<String, Value>, registry: &[Login]) {
        if self.accounts != *addons {
            self.accounts.clone_from(addons);
        }
        if self.logins != registry {
            self.logins = registry.to_vec();
        }
    }
}

/// Why an add-on cannot be used now (EXT-187).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Down {
    NotInstalled,
    Off,
}

/// Makes calls (see the module). Cheap to clone; it keeps nothing of a call.
#[derive(Clone)]
pub struct Runner {
    table: Arc<Mutex<Table>>,
    launch: Launch,
    data_root: PathBuf,
}

fn lock(t: &Mutex<Table>) -> std::sync::MutexGuard<'_, Table> {
    t.lock().unwrap_or_else(|e| e.into_inner())
}

impl Runner {
    pub fn new(table: Arc<Mutex<Table>>, launch: Launch, data_root: PathBuf) -> Runner {
        Runner { table, launch, data_root }
    }

    /// Why add-on `addon` cannot be used now: it is not installed, or it is switched off. None: it can.
    pub fn down(&self, addon: &str) -> Option<Down> {
        let t = lock(&self.table);
        if !t.installed.contains_key(addon) {
            Some(Down::NotInstalled)
        } else if !t.enabled.contains(addon) {
            Some(Down::Off)
        } else {
            None
        }
    }

    /// The accounts of the add-ons that are installed and on and offer items of `family`, as `(add-on id, account)` in the order of the add-ons' ids: what the
    /// settings of the calendars list to find calendars of (EXT-199).
    pub fn accounts_of(&self, family: Family) -> Vec<(String, model::Account)> {
        let t = lock(&self.table);
        let mut out = Vec::new();
        for (id, installed) in &t.installed {
            if t.enabled.contains(id) && installed.manifest.families.contains(&family) && installed.manifest.credential.is_some() {
                out.extend(model::read(&t.accounts, id).into_iter().map(|a| (id.clone(), a)));
            }
        }
        out
    }

    /// The add-on `addon`, as the table keeps it, with the settings' table of accounts and the logins; an error says why it cannot be used: it is not installed
    /// or it is switched off.
    fn look(&self, addon: &str) -> Result<Looked, String> {
        let name = name_of(addon);
        let t = lock(&self.table);
        match (t.installed.get(addon), t.enabled.contains(addon)) {
            (None, _) => Err(format!("{name} is not installed")),
            (Some(_), false) => Err(format!("{name} is switched off: turn it on in Settings \u{2192} Add-ons")),
            (Some(i), true) => Ok((i.clone(), t.accounts.clone(), t.logins.clone())),
        }
    }

    /// Whether add-on `addon` can be called now; the error says in words why not (not installed, switched off).
    pub fn up(&self, addon: &str) -> Result<(), String> {
        self.look(addon).map(|_| ())
    }

    /// A call for one job on account `account` of add-on `addon`, which must list the features `needs` in its hello (an older add-on that does not is
    /// refused in words when it is first asked). An error says why there is none: the add-on is not installed or is off, the account is gone, the add-on has
    /// no credential to make the connection from. Nothing is started yet.
    pub fn call(&self, addon: &str, account: &str, needs: &[&'static str]) -> Result<RunCall, String> {
        let (installed, accounts, registry) = self.look(addon)?;
        let account = model::read(&accounts, addon).into_iter().find(|a| a.id == account).ok_or_else(|| format!("the {} account of this calendar is not there any more: add it again in Settings \u{2192} Add-ons", name_of(addon)))?;
        self.assemble(Parts { addon, installed, account, registry, secret: None, needs }, &*self.launch)
    }

    /// A call for an account that the form of Settings → Add-ons holds (EXT-390): the account as the person typed it, not as the settings have it, with the secret
    /// the person typed for it (none: the secret of the keyring, which the caller has checked is for this address). Its own connection service and helper, which end
    /// with the call; nothing of the account is kept anywhere. The helper's launcher is made by `launch`, on this thread (the window's launchers, EXT-107).
    pub fn call_given(&self, addon: &str, given: Given, needs: &[&'static str], launch: LaunchNow<'_>) -> Result<RunCall, String> {
        let (installed, _, registry) = self.look(addon)?;
        self.assemble(Parts { addon, installed, account: given.account, registry, secret: given.secret, needs }, launch)
    }

    /// The call for `parts.account`, which both ways in share: its record, its connection (made from the typed secret when there is one) and its folder for big
    /// answers.
    fn assemble(&self, parts: Parts<'_>, launch: LaunchNow<'_>) -> Result<RunCall, String> {
        let Parts { addon, installed, account, registry, secret, needs } = parts;
        let name = name_of(addon);
        let decl = installed.manifest.credential.as_ref().ok_or_else(|| format!("{name} has no credential to connect with"))?;
        // the account as the add-on is told of it, and its connection from the login it names (EXT-194)
        let login = logins::login_of(&account, &registry).cloned();
        let told = logins::resolve(&account, &registry);
        let record = super::target::record_of(&told, Some(&installed.manifest));
        let net = Arc::new(NetService::new());
        net.limit_to_reads(Some(&installed.manifest));
        net.set_built(HashMap::from([(account.id.clone(), credential::run_builder(addon, decl, &told, login, secret))]));
        let launcher = launch(addon, installed.helper, installed.manifest.capabilities.clone()).map_err(|e| format!("{name} could not be started: {e}"))?;
        // an answer over one line of the add-on's request is kept in a folder of this call and read by the add-on in chunks (EXT-110)
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let dir = self.data_root.join("shale").join("runs").join(addon).join(format!("{}-{}", crate::time::now(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let spool = Spool::with_limit(&dir, MAX_ANSWER).map_err(|e| format!("{name} could not be started: its folder for big answers: {e}"))?;
        net.set_spool(Arc::new(spool), MAX_ANSWER);
        Ok(RunCall { addon: addon.to_string(), account: account.id, record, needs: needs.to_vec(), launcher: Some(launcher), net, dir, host: None })
    }
}

/// What [`Runner::assemble`] makes a call from.
struct Parts<'a> {
    addon: &'a str,
    installed: Installed,
    account: model::Account,
    registry: Vec<Login>,
    secret: Option<Zeroizing<String>>,
    needs: &'a [&'static str],
}

/// The account of a call of the form (EXT-390) and the secret typed for it: kept in memory only, zeroed when dropped, never given to the keyring, the settings, a log
/// or the add-on.
pub struct Given {
    pub account: model::Account,
    pub secret: Option<Zeroizing<String>>,
}

/// Makes the launcher of a helper on the thread that asks (`Launchers::launcher` of the window).
pub type LaunchNow<'a> = &'a dyn Fn(&str, PathBuf, Capabilities) -> io::Result<Box<dyn Launcher>>;

/// What a `sync` brought: the batches of `changes` of the collection put together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Collected {
    /// A batch said the host drops what it holds of the collection first: the whole collection is in `upserts`.
    pub reset: bool,
    pub upserts: Vec<Item>,
    pub deletes: Vec<String>,
    /// The token of the last batch, or the one the call started with when the add-on sent none.
    pub cursor: Option<String>,
}

impl Collected {
    /// Applies one batch (EXT-011): a reset first, then the upserts and the deletes, a later batch winning over an earlier one.
    fn absorb(&mut self, c: shale_source_protocol::Changes) {
        if c.reset {
            self.reset = true;
            self.upserts.clear();
            self.deletes.clear();
        }
        self.upserts.retain(|i| !c.upserts.iter().any(|u| u.id == i.id) && !c.deletes.contains(&i.id));
        self.upserts.extend(c.upserts);
        for id in c.deletes {
            if !self.deletes.contains(&id) {
                self.deletes.push(id);
            }
        }
        if let Some(t) = c.new_token {
            self.cursor = Some(t);
        }
    }
}

/// One call on one account (see the module): the add-on is started when it is first asked and ends when the call is dropped, with the folder of its big answers.
pub struct RunCall {
    addon: String,
    account: String,
    record: AccountRecord,
    needs: Vec<&'static str>,
    launcher: Option<Box<dyn Launcher>>,
    net: Arc<NetService>,
    dir: PathBuf,
    host: Option<Host>,
}

impl Drop for RunCall {
    fn drop(&mut self) {
        // (the host is ended with the call; the secret the run read goes with the connection maker, then what it kept for big answers)
        self.host = None;
        self.net.set_built(HashMap::new());
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl RunCall {
    /// The started host: the helper is started, has said hello and lists what the caller needs.
    fn start(&mut self, cancel: &Cancel) -> Result<&Host, String> {
        if self.host.is_none() {
            let launcher = self.launcher.take().ok_or("the add-on was ended")?;
            let mut config = call_config(&self.addon, &self.needs);
            config.net = Some(Arc::clone(&self.net));
            let host = Host::new(config, launcher).map_err(|e| format!("the add-on could not be started ({e})"))?;
            host.set_accounts(HashSet::from([self.account.clone()]));
            let ping = host.request(methods::PING, json!({}));
            let begun = Instant::now();
            loop {
                match ping.wait(TICK) {
                    Some(Ok(_)) => break,
                    Some(Err(e)) => return Err(format!("the add-on did not start: {}", e.message)),
                    None if cancel.is_cancelled() => return Err(STOPPED.to_string()),
                    None if begun.elapsed() > START_GUARD => return Err("the add-on did not answer in time".to_string()),
                    None => {}
                }
            }
            match host.negotiated() {
                Some(n) if self.needs.iter().all(|f| n.has(f)) => {}
                Some(_) => return Err("this add-on and this Shale do not fit: update the add-on and Shale together".to_string()),
                None => return Err("the add-on did not say hello".to_string()),
            }
            self.host = Some(host);
        }
        self.host.as_ref().ok_or_else(|| "the add-on was ended".to_string())
    }

    /// The add-on's `sync` of `collection` after `token` (none: from the start), with the `changes` it sent for it put together; again while it says there is more.
    /// A stop that came while it ran is the error [`STOPPED`]: the add-on is asked to cancel the task and the answer is dropped.
    pub fn sync(&mut self, collection: &str, token: Option<&str>, cancel: &Cancel) -> Result<Collected, String> {
        let (account, record) = (self.account.clone(), self.record.clone());
        let host = self.start(cancel)?;
        let mut got = Collected { cursor: token.map(str::to_string), ..Collected::default() };
        let mut asked = token.map(str::to_string);
        for _ in 0..MAX_ROUNDS {
            let params = SyncParams { account: account.clone(), collection: collection.to_string(), token: asked.clone(), record: Some(record.clone()), ..SyncParams::default() };
            let pending = host.request(methods::SYNC, serde_json::to_value(&params).map_err(|e| e.to_string())?);
            let mut cancel_sent = false;
            let take = |got: &mut Collected| {
                for incoming in host.drain() {
                    if let Incoming::Changes(c) = incoming {
                        if c.account == account && c.collection == collection {
                            got.absorb(c);
                        }
                    }
                }
            };
            let answer = loop {
                take(&mut got);
                if cancel.is_cancelled() && !cancel_sent {
                    cancel_sent = true;
                    if let Ok(c) = serde_json::to_value(TaskCancel { key: sync_task_key(&account) }) {
                        let _ = host.request(methods::TASKS_CANCEL, c);
                    }
                }
                if let Some(a) = pending.wait(TICK) {
                    // (what the add-on said before its answer is in the queue before the answer is)
                    take(&mut got);
                    break a;
                }
            };
            if cancel.is_cancelled() {
                return Err(STOPPED.to_string());
            }
            let result: SyncResult = serde_json::from_value(answer.map_err(|e| e.message)?).map_err(|e| format!("the add-on's answer to the sync is not a result: {e}"))?;
            if !result.more || got.cursor == asked {
                return Ok(got);
            }
            asked.clone_from(&got.cursor);
        }
        Err("the add-on kept asking for more".to_string())
    }

    /// `invoke` of `action` with `params`: the add-on's answer, or its error in its own words.
    pub fn invoke(&mut self, action: &str, params: Value) -> Result<Value, String> {
        let invoke = InvokeParams { account: self.account.clone(), action: action.to_string(), items: Vec::new(), params, record: Some(self.record.clone()) };
        let host = self.start(&Cancel::default())?;
        match host.request(methods::INVOKE, serde_json::to_value(&invoke).map_err(|e| e.to_string())?).wait(INVOKE_GUARD) {
            Some(Ok(v)) => Ok(v),
            Some(Err(e)) => Err(e.message),
            None => Err("the add-on did not answer in time".to_string()),
        }
    }
}
