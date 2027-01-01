//! [`ProtocolChatBackend`]: the `RealBackend` of the accounts of a chat add-on (EXT-170, EXT-176, EXT-175, ADR-0072 fixed part 2). The settings' sign-in and the
//! accounts list talk to it with [`AccountCmd`] and hear [`AccountEvent`]s, exactly as they did with the client that was linked into `shale`; the source of
//! each account is a [`ProtocolChatSource`].
//!
//! * **Sign-in** is the flow of the add-on (EXT-176, EXT-012): the host **binds its loopback listener first** (matrix-sdk needs the redirect address to build the
//!   address of the sign-in) and asks for the first step with the action `sign_in` and the params `server` (what the person typed in Settings), `legacy` and
//!   `redirect_uri`; the first step is the browser step `open_url_and_give`, which the host opens and waits for on its listener; the redirect's `code` (or the
//!   single sign-on `loginToken`) goes to the add-on **once** (EXT-168) in the params `{"answer": ...}` of the next `sign_in`, whose result is `done` with the
//!   account (`id`, `user_id`, `device_id`, `homeserver`, `oauth`) or `failed`. Everything waits on a thread of its own; the window only polls.
//! * **Sign out and forget** are the actions `sign_out` and `forget`, then the session is cleared from the keyring (EXT-171) and the account from the list.
//! * **The media cache** of an account is the entry of the add-on's `usage` that has the account's id, cleared by `usage/clear` of that id (EXT-175).
//! * **Restore** brings the accounts back from the list and the keyring with no network and no browser; an account whose session is gone is told as failed.
//!
//! The list of accounts is the window's (`AccountBook`, the accounts of the add-on once per app for all vaults, #1142); the host never keeps a secret in it.

use super::hosts::{hosts_for, refresh_own, RunHosts};
use super::inbox::ChatInbox;
use super::session;
use super::source::{ChatLink, ProtocolChatSource, SourceEnv};
use crate::chat::backend::{AccountCmd, AccountCommand, AccountEvent, AccountRow, RealBackend, SignInStep};
use crate::chat::{ChatAccountEntry, ChatSource, SendPolicy, Waker};
use crate::extension::host::Status;
use crate::extension::services::sign_in::{Reserved, SignIn, View};
use crate::extension::services::spool::Spool;
use serde_json::{json, Value};
use shale_source_protocol::{methods, ChatCommandParams, FlowStep, InvokeParams, CHAT_COMMAND};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// How long the host waits for the add-on's answer to one request of a sign-in (a hang guard, not a limit of the work).
const ANSWER_WAIT: Duration = Duration::from_secs(60);
/// How long the host waits for the person in the browser during a sign-in (what the sign-in of the first client waited, `oauth_loopback::SIGN_IN_TIMEOUT`).
pub const BROWSER_WAIT: Duration = Duration::from_secs(300);
/// The most steps one sign-in goes through (a guard against an add-on that never ends it).
const MAX_STEPS: usize = 12;

/// The action that ends the device on the server.
pub const ACTION_SIGN_OUT: &str = "sign_out";
/// The action that drops the account here only.
pub const ACTION_FORGET: &str = "forget";
pub const ACTION_FORGOTTEN: &str = "forgotten";
/// The action of the sign-in.
pub const ACTION_SIGN_IN: &str = "sign_in";

/// The accounts of the add-on as the window keeps them.
pub trait AccountBook: Send + Sync {
    fn rows(&self) -> Vec<AccountRow>;
    /// The accounts whose removal is noted and not finished (CHAT-585).
    fn removing(&self) -> Vec<AccountRow> {
        Vec::new()
    }
    fn save(&self, row: &AccountRow);
    fn remove(&self, id: &str);
}

/// What the add-on tells about the account that just signed in (the `account` of its `done` step).
#[derive(serde::Deserialize)]
struct SignedIn {
    user_id: String,
    homeserver: String,
    #[serde(default)]
    device_id: String,
    #[serde(default = "yes")]
    oauth: bool,
}

fn yes() -> bool {
    true
}

/// Opens an address in the person's browser.
pub type OpenUrl = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

/// What the backend is made of.
pub struct BackendEnv {
    pub addon: String,
    pub link: Arc<dyn ChatLink>,
    pub inbox: Arc<ChatInbox>,
    pub spool: Arc<Spool>,
    pub book: Arc<dyn AccountBook>,
    pub open_url: OpenUrl,
    pub wake: Waker,
    pub browser_wait: Duration,
    /// The add-on's own folder (`<data>/shale/addons/<id>/`): the accounts it recorded, whose servers are the accounts' own hosts (EXT-181).
    pub dir: PathBuf,
}

struct Inner {
    env: BackendEnv,
    /// The hosts of the add-on's accounts; its flows are counted here (EXT-172).
    hosts: Arc<RunHosts>,
    events: Mutex<VecDeque<AccountEvent>>,
    policy: Arc<Mutex<Option<SendPolicy>>>,
    connected: Mutex<HashSet<String>>,
    cancel: Mutex<Option<Arc<AtomicBool>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Inner {
    fn push(&self, event: AccountEvent) {
        lock(&self.events).push_back(event);
        (self.env.wake)();
    }

    fn failed(&self, command: AccountCommand, message: impl Into<String>) {
        self.push(AccountEvent::Failed { command, message: message.into() });
    }

    /// A command panicked: it still ends with an answer, so that no wait of the settings lasts for ever (#1464). The window words it.
    fn panicked(&self, command: AccountCommand, account: Option<String>) {
        self.push(AccountEvent::Panicked { command, account });
    }

    /// A request of a worker thread, answered or not in time, as the words of an error.
    fn ask(&self, method: &str, params: impl serde::Serialize) -> Result<Value, String> {
        let params = serde_json::to_value(params).map_err(|e| e.to_string())?;
        match self.env.link.request(method, params).wait(ANSWER_WAIT) {
            Some(Ok(v)) => Ok(v),
            Some(Err(e)) => Err(e.message),
            None => Err("the add-on did not answer in time".to_string()),
        }
    }

    fn invoke(&self, account: &str, action: &str, params: Value) -> Result<Value, String> {
        // the helper is not stopped for a new grant while an `invoke` is open (EXT-172)
        let _flow = self.hosts.begin_flow();
        self.ask(methods::INVOKE, InvokeParams { account: account.to_string(), action: action.to_string(), items: vec![], params, record: None })
    }

    fn row_of(&self, account: &str) -> Option<AccountRow> {
        self.env.book.rows().into_iter().find(|r| r.id == account)
    }
}

pub struct ProtocolChatBackend {
    inner: Arc<Inner>,
}

impl ProtocolChatBackend {
    pub fn new(env: BackendEnv) -> ProtocolChatBackend {
        ProtocolChatBackend { inner: Arc::new(Inner { hosts: hosts_for(&env.addon), env, events: Mutex::new(VecDeque::new()), policy: Arc::default(), connected: Mutex::new(HashSet::new()), cancel: Mutex::new(None) }) }
    }

    /// Runs `work` on a thread of its own; the window never waits for an add-on. The command **always ends with an answer**: `work` gives its own, and a panic of `work` is caught
    /// (a report, no second notice: the settings show the failure, `Job::tells_itself`) and ends with the failure of the command's name, or for `account` the answer of
    /// the clear of its cache (#1464).
    fn spawn(&self, command: AccountCommand, account: Option<String>, work: impl FnOnce(&Inner) + Send + 'static) {
        let inner = Arc::clone(&self.inner);
        let name = command.clone();
        let started = std::thread::Builder::new().name("chat-account".into()).spawn(move || {
            if crate::jobs::catch_job(crate::job_failure::Job::ChatAccounts, || work(&inner)).is_err() {
                inner.panicked(command, account);
            }
        });
        if let Err(e) = started {
            self.inner.failed(name, format!("could not start the work: {e}"));
        }
    }
}

/// The server a sign-in target names, as host and port: of a user ID (`@anna:example.org:8448`), of an address, or of the name itself; 443 when an `https` address
/// or a name has no port. It is what the add-on contacts first. The first server of an account is the one the person typed, so it is on the account's list before the
/// helper starts, with this port and no other (EXT-172). A broken port or anything else that names no server is None.
pub(super) fn target_server(target: &str) -> Option<(String, u16)> {
    let t = target.trim();
    let url = if t.contains("://") {
        t.to_string()
    } else {
        // the server of a user ID follows the first colon (the name of the person has none); a server name has no path
        let name = match t.strip_prefix('@') {
            Some(user) => user.split_once(':')?.1,
            None => t,
        };
        if name.ends_with(':') || name.contains(['/', '?', '#']) {
            return None;
        }
        format!("https://{name}")
    };
    crate::http_curl::Origin::parse(&url).ok().filter(|o| o.port != 0).map(|o| (o.host, o.port))
}

/// The accounts a sign-in made. What is still here when it is dropped belongs to no signed-in account: its entry in the keyring goes, also after a panic (#1604).
struct Made<'a> {
    addon: &'a str,
    accounts: Vec<String>,
}

impl Drop for Made<'_> {
    fn drop(&mut self) {
        for account in &self.accounts {
            session::abandon(self.addon, account);
        }
    }
}

/// The sign-in of `target` as a flow of the add-on; the row of the account that signed in.
fn sign_in(inner: &Inner, target: &str, legacy: bool, cancel: &AtomicBool) -> Result<AccountRow, String> {
    // no restart for a new grant cuts this sign-in off: the flow is open until it ends, and the helper stops at the next safe point after it
    let _flow = inner.hosts.begin_flow();
    let mut made = Made { addon: &inner.env.addon, accounts: Vec::new() };
    let mut new_account = || {
        let account = format!("{}-{}", inner.env.addon, crate::random::random_hex(6));
        made.accounts.push(account.clone());
        inner.env.link.allow_account(&account);
        if let Some(server) = target_server(target) {
            inner.hosts.set_own(&account, vec![server]);
        }
        account
    };
    let mut account = new_account();
    // a sign-in that needs the server the person typed first starts the helper again **before** the flow, with the grant that has it
    if inner.hosts.grant_changed() && inner.env.link.status() == Status::Running {
        inner.env.link.restart();
    }
    inner.push(AccountEvent::Progress(SignInStep::Discovering));
    // the address the person comes back to is told in the first request: the add-on's client needs it to build the address of the sign-in (EXT-168)
    let reserved = Reserved::bind()?;
    // The add-on finds more servers while it looks at the first step (the delegation of the typed server, the account service) and asks the host for each (`net/allow`); the
    // broker of the run has only the grant the helper started with. A request that needed such a server fails at once, and one that is needed later (the token of the account
    // service, when the registration of the client was kept from an earlier sign-in and so asked nothing of it) would fail after the browser, when the flow cannot be started
    // again. Nothing the person sees has happened yet at the first step, so when a server came the helper starts again with the whole list and the first step is tried
    // again, as many times as a new server comes (EXT-172).
    let mut tries = 0;
    let step = loop {
        let asked = inner.invoke(&account, ACTION_SIGN_IN, json!({"server": target, "legacy": legacy, "redirect_uri": reserved.redirect_uri()}));
        if tries < MAX_STEPS && inner.hosts.grant_changed() && inner.env.link.status() == Status::Running {
            tries += 1;
            tracing::debug!("a new server was asked for at the first step of a sign-in: the helper starts again");
            inner.env.link.restart();
            // (the first step made the store of the account with a key of its own, in the helper that ends now: the next try is an account of its own, so that no store
            // is opened with the key of another; the servers that the first one asked for stay on the list)
            account = new_account();
            continue;
        }
        let first = asked?;
        break serde_json::from_value::<FlowStep>(first).map_err(|e| format!("the add-on's answer is not a sign-in step: {e}"))?;
    };
    let mut flow = SignIn::start_reserved(&inner.env.addon, &account, step, false, inner.env.link.support().session_secret, reserved)?;
    let mut done = Value::Null;
    for _ in 0..MAX_STEPS {
        if cancel.load(Ordering::SeqCst) {
            return Err("The sign-in was cancelled.".to_string());
        }
        let answer = match flow.view() {
            View::Browser { url } => {
                inner.push(AccountEvent::Progress(SignInStep::WaitingForBrowser { url: url.clone() }));
                (inner.env.open_url)(&url)?;
                let answer = flow.wait_redirect(cancel, inner.env.browser_wait).map_err(|e| e.to_string())?;
                inner.push(AccountEvent::Progress(SignInStep::Finishing));
                answer.send
            }
            View::Done => break,
            View::Failed(why) => return Err(why),
            View::Form(_) | View::Code { .. } | View::Qr(_) | View::Emoji(_) => return Err("The add-on asked for a sign-in step that Settings does not show.".to_string()),
        };
        // (the answer holds the redirect's code once, and is never printed: `loggable` hides it)
        tracing::debug!("sign-in answer: {}", flow.loggable(&answer));
        let next = inner.invoke(&account, ACTION_SIGN_IN, json!({"answer": answer}))?;
        flow.advance(&next)?;
        done = next;
    }
    if !matches!(flow.view(), View::Done) {
        return Err("The sign-in did not end.".to_string());
    }
    let who: SignedIn = serde_json::from_value(done["account"].clone()).map_err(|e| format!("the add-on did not say who signed in: {e}"))?;
    let row = AccountRow { id: account, user_id: who.user_id, device_id: who.device_id, homeserver: who.homeserver, oauth: who.oauth };
    // (before the row is saved: from here on nothing may take the entry of a signed-in account away)
    made.accounts.clear();
    inner.env.book.save(&row);
    // the add-on recorded the account: its homeserver and the account service it named are the account's own hosts from now on, which the helper has at its next start (EXT-181)
    refresh_own(&inner.hosts, &inner.env.dir);
    Ok(row)
}

/// Clears what the host keeps of a removed account and lets the add-on remove the rest (CHAT-585). The keyring entries go first: as long as
/// the add-on lists the removal, a next start comes here again.
fn finish_removal(inner: &Inner, account: &str) -> Result<(), String> {
    session::clear(&inner.env.addon, account);
    inner.hosts.forget(account);
    lock(&inner.connected).remove(account);
    if !inner.env.book.removing().iter().any(|r| r.id == account) {
        return Ok(());
    }
    inner.invoke(account, ACTION_FORGOTTEN, Value::Null).map(|_| ()).map_err(|why| format!("Some data of the removed account is still on this computer ({why}). Shale tries again when it starts next."))
}

/// What the person asked for is done: the account is gone, and what is left of it is told.
fn removed(inner: &Inner, row: AccountRow, command: AccountCommand, event: fn(AccountRow) -> AccountEvent) {
    let left = finish_removal(inner, &row.id);
    inner.env.book.remove(&row.id);
    inner.push(event(row));
    if let Err(why) = left {
        inner.failed(command, why);
    }
}

/// Ends the device on the server (`sign_out`) and takes the account away here; `server` false leaves the server alone (the account is forgotten here only).
fn remove_account(inner: &Inner, account: &str, server: bool) -> Result<AccountRow, String> {
    let row = inner.row_of(account).ok_or_else(|| "This account is not known any more.".to_string())?;
    // the server first (a failure keeps the account); then what the add-on kept of it goes (the notes stay, ZAM-010)
    inner.invoke(account, if server { ACTION_SIGN_OUT } else { ACTION_FORGET }, Value::Null)?;
    Ok(row)
}

/// The bytes of the account's store in the add-on's `usage` and the answer of the clear of that entry (EXT-175, `usage` then `usage/clear`): the add-on empties the
/// media cache of the account and nothing else of its store (CHAT-426).
fn clear_media(inner: &Inner, account: &str) -> Result<u64, String> {
    let list: Vec<shale_source_protocol::Usage> = serde_json::from_value(inner.ask(methods::USAGE, json!({}))?).map_err(|e| format!("the usage list is not a list of caches: {e}"))?;
    let bytes = list.iter().find(|u| u.id == account).map(|u| u.bytes).ok_or_else(|| "The add-on has no store for this account.".to_string())?;
    inner.ask(methods::USAGE_CLEAR, shale_source_protocol::UsageClear { id: account.to_string() })?;
    Ok(bytes)
}

#[cfg(test)]
impl ProtocolChatBackend {
    /// Tests: a command that panics at once, as a bug in one of the commands would.
    pub(super) fn run_panicking(&self, command: AccountCommand, account: Option<String>) {
        self.spawn(command, account, |_| panic!("the command broke"));
    }
}

impl RealBackend for ProtocolChatBackend {
    fn account(&self, cmd: AccountCmd) {
        match cmd {
            AccountCmd::SignIn { target, legacy } => {
                let cancel = Arc::new(AtomicBool::new(false));
                *lock(&self.inner.cancel) = Some(Arc::clone(&cancel));
                self.spawn(AccountCommand::SignIn, None, move |inner| match sign_in(inner, &target, legacy, &cancel) {
                    Ok(account) => inner.push(AccountEvent::SignedIn { account, restored: false }),
                    Err(why) => inner.failed(AccountCommand::SignIn, why),
                });
            }
            AccountCmd::CancelSignIn => {
                if let Some(cancel) = lock(&self.inner.cancel).take() {
                    cancel.store(true, Ordering::SeqCst);
                }
            }
            AccountCmd::Restore => self.spawn(AccountCommand::Restore, None, |inner| {
                let rows = inner.env.book.rows();
                for row in &rows {
                    match session::read(&inner.env.addon, &row.id) {
                        Ok(Some(_)) => inner.push(AccountEvent::SignedIn { account: row.clone(), restored: true }),
                        Ok(None) => inner.push(AccountEvent::RestoreFailed { account: row.clone(), message: "The sign-in of this account is not in the system keyring any more.".to_string() }),
                        // not signed out: the account stays, and its source tries the keyring again (CHAT-231)
                        Err(session::Unread::Silent) => inner.push(AccountEvent::KeyringSilent { account: row.clone() }),
                        Err(session::Unread::Unusable(message)) => inner.push(AccountEvent::RestoreFailed { account: row.clone(), message }),
                    }
                }
                inner.push(AccountEvent::Accounts(rows));
                // (removals that a quit cut short, after the accounts that stay are told)
                for row in inner.env.book.removing() {
                    removed(inner, row, AccountCommand::ForgetLocally, AccountEvent::Forgotten);
                }
            }),
            AccountCmd::SignOut { account } => self.spawn(AccountCommand::SignOut, None, move |inner| match remove_account(inner, &account, true) {
                Ok(row) => removed(inner, row, AccountCommand::SignOut, AccountEvent::SignedOut),
                Err(why) => inner.failed(AccountCommand::SignOut, why),
            }),
            AccountCmd::ForgetLocally { account } => self.spawn(AccountCommand::ForgetLocally, None, move |inner| match remove_account(inner, &account, false) {
                Ok(row) => removed(inner, row, AccountCommand::ForgetLocally, AccountEvent::Forgotten),
                Err(why) => inner.failed(AccountCommand::ForgetLocally, why),
            }),
            AccountCmd::ClearMediaCache { account } => self.spawn(AccountCommand::ClearMedia, Some(account.clone()), move |inner| {
                let result = clear_media(inner, &account);
                inner.push(AccountEvent::MediaCacheCleared { account, result });
            }),
            AccountCmd::Policy(policy) => {
                *lock(&self.inner.policy) = Some(policy);
                let accounts: Vec<String> = lock(&self.inner.connected).iter().cloned().collect();
                for account in accounts {
                    let params = ChatCommandParams { account, command: super::map::policy_cmd(policy), connection: None, send_id: None };
                    if let Ok(params) = serde_json::to_value(&params) {
                        // (no answer is waited for: an account that is not open takes the settings when it is opened)
                        let _ = self.inner.env.link.request(CHAT_COMMAND, params);
                    }
                }
            }
        }
    }

    fn poll_accounts(&self) -> Vec<AccountEvent> {
        lock(&self.inner.events).drain(..).collect()
    }

    fn connect(&self, entry: &ChatAccountEntry) -> Box<dyn ChatSource> {
        lock(&self.inner.connected).insert(entry.id.clone());
        let env = &self.inner.env;
        let device_id = self.inner.row_of(&entry.id).map(|r| r.device_id).filter(|d| !d.is_empty());
        env.link.allow_account(&entry.id);
        let ended = Arc::clone(&self.inner);
        let source = SourceEnv {
            addon: env.addon.clone(),
            link: Arc::clone(&env.link),
            inbox: Arc::clone(&env.inbox),
            spool: Arc::clone(&env.spool),
            policy: Arc::clone(&self.inner.policy),
            wake: Arc::clone(&env.wake),
            // the server ended the account's session: the settings hear it, and the person signs in again (CHAT-150)
            ended: Arc::new(move |account, message| ended.push(AccountEvent::SessionEnded { account, message })),
        };
        Box::new(ProtocolChatSource::new(source, entry.clone(), device_id))
    }
}
