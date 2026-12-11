//! The embedded Matrix client (CHAT, ADR-0045): the one place where an async runtime lives.
//!
//! Shale has no async code anywhere else (ADR-0006), but `matrix-sdk` is async through and through. So
//! the whole client runs on **one background thread** with a tokio runtime of its own; the window never
//! touches it. The two sides talk through channels, the way `jobs.rs` hands results to the window:
//!
//! - UI to thread: [`MatrixHandle::send`] puts a [`Command`] on an unbounded channel (it never blocks).
//! - Thread to UI: the thread puts an [`Event`] on a std channel and calls the `notify` function it was
//!   started with (the window passes one that requests a repaint); the window collects them in its frame
//!   the way it polls a `jobs::spawn` receiver (a `try_recv` next to `recv_timeout`, with the Chat view, #761).
//!
//! **Accounts** (#759, CHAT-200 to CHAT-230): [`Command::SignIn`] signs in with the browser (OAuth 2.0 through the
//! server's account service, or the older single sign-on), [`Command::Restore`] brings the accounts of an earlier
//! run back without the browser, [`Command::SignOut`] ends a device on the server and removes it here,
//! [`Command::ForgetLocally`] removes it here only. The files are in [`accounts`], the running clients in [`hub`],
//! the browser flows in [`signin`]. Rooms, sync and the timeline (#760 to #762) join as more variants.
//!
//! No command or event carries a secret: a password is never typed into Shale (the browser has it), the tokens
//! and the store's passphrase stay between the SDK and the keyring (CHAT-005). The events print no address
//! with a query (their `Debug` shows the host only).
//!
//! The runtime is a **current-thread** one: the client's work is waiting for the network, and a second
//! worker thread would break "one thread" (CHAT-003) for nothing; `matrix-sdk` spawns its own tasks onto
//! whatever runtime it runs on. The one wait that blocks (the loopback listener of a sign-in) runs on the
//! runtime's blocking pool and is cancelled when the handle is dropped.

pub mod accounts;
pub mod backend;
#[cfg(test)]
mod browser_tests;
mod capped_media;
#[cfg(test)]
mod capped_media_tests;
mod chat_follow;
mod chat_map;
mod chat_rt;
mod chat_sdk;
mod chat_send;
mod chat_trust;
pub mod cli;
#[cfg(test)]
mod env_tests;
mod hub;
mod net;
pub mod redirects;
mod signin;
#[cfg(test)]
mod signin_tests;
mod target;
#[cfg(test)]
mod tests;
pub mod usage;
#[cfg(test)]
mod wakeup_tests;

use crate::chat::{ChatCommand, ChatUpdate, SendPolicy};
use accounts::{Layout, Method, Record};
use hub::{Hub, Out};
use std::fmt;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

/// What the window asks the Matrix thread to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Build a client for a server (a server name like `matrix.org`, or the address of a homeserver) and
    /// report the Matrix versions it speaks: [`Event::ServerVersions`] or [`Event::Failed`].
    ServerVersions { server: String },
    /// Sign in with the browser (CHAT-210). `target` is what the person typed: a user ID (`@alice:example.org`), a
    /// server name or the address of a homeserver. `legacy` asks for the older single sign-on of the homeserver
    /// even when the server has an account service (for a server whose account service does not work). The
    /// answer is a few [`Event::SignInProgress`] and then [`Event::SignedIn`] or [`Event::Failed`]. One sign-in at a time.
    SignIn { target: String, legacy: bool },
    /// Give up the sign-in that waits for the browser (the wait ends with a [`Event::Failed`] "cancelled").
    CancelSignIn,
    /// Bring back the accounts of earlier runs from the keyring and the stores, without the browser and without the
    /// network (CHAT-224): an [`Event::SignedIn`] with `restored` or an [`Event::RestoreFailed`] for each, then [`Event::Accounts`].
    Restore,
    /// The accounts that are on this computer: [`Event::Accounts`].
    ListAccounts,
    /// Ask the server who an account is (`account`: Shale's id or the user ID): [`Event::WhoAmI`] or [`Event::Failed`].
    WhoAmI { account: String },
    /// End an account's device on the server and remove it here (CHAT-226): [`Event::SignedOut`] or [`Event::Failed`]
    /// (when the server cannot be reached nothing is removed).
    SignOut { account: String },
    /// Remove an account here only, when the server cannot be asked (CHAT-227): [`Event::Forgotten`].
    ForgetLocally { account: String },
    /// Start the chat of an account (CHAT-150): its sync, its room list and its spaces; the answers are
    /// [`Event::Chat`]. The account is restored first when it is not running (the keyring and the store, no browser).
    ChatStart { account: String },
    /// Stop the chat of an account (its sync and its timelines); the account stays signed in.
    ChatStop { account: String },
    /// Empty the SDK's cache of media of an account, and only that (CHAT-426): [`Event::MediaCacheCleared`].
    ClearMediaCache { account: String },
    /// A command of the chat view for an account's chat (CHAT-100, CHAT-501): it waits for [`Command::ChatStart`]
    /// to be through when that is still under way.
    Chat { account: String, command: ChatCommand },
    /// The sending settings (CHAT-516, CHAT-517), sent before the first account starts and when they change: a changed
    /// key recipient strategy ends the running clients and builds them again; the chats say [`ChatUpdate::Restarted`].
    SetPolicy(SendPolicy),
}

/// An account as the window shows it: no secret in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountInfo {
    /// Shale's id of the account (names its folder and keyring entries); what the other commands take.
    pub id: String,
    pub user_id: String,
    pub device_id: String,
    pub homeserver: String,
    /// `true` when the account signed in with OAuth 2.0, `false` with the older single sign-on.
    pub oauth: bool,
}

impl AccountInfo {
    fn of(record: &Record) -> AccountInfo {
        AccountInfo { id: record.id.clone(), user_id: record.user_id.clone(), device_id: record.device_id.clone(), homeserver: record.homeserver.clone(), oauth: record.method == Method::OAuth }
    }
}

/// How far a sign-in is.
#[derive(Clone, PartialEq, Eq)]
pub enum SignInStep {
    /// The server is being looked up.
    Discovering,
    /// OAuth: Shale is known to the account service (`reused`: from an earlier sign-in; else it was registered now).
    ClientRegistered { reused: bool },
    /// The browser was asked to open `url`; the sign-in waits for the person (the window can show the address as a link).
    WaitingForBrowser { url: String },
    /// The browser answered; the tokens are fetched.
    Finishing,
}

impl fmt::Debug for SignInStep {
    /// The address of a sign-in carries a `state` and a PKCE challenge: not secrets, but nothing for a log either.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SignInStep::WaitingForBrowser { url } => {
                let host = matrix_sdk::reqwest::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
                f.debug_struct("WaitingForBrowser").field("host", &host).finish_non_exhaustive()
            }
            SignInStep::Discovering => f.write_str("Discovering"),
            SignInStep::ClientRegistered { reused } => f.debug_struct("ClientRegistered").field("reused", reused).finish(),
            SignInStep::Finishing => f.write_str("Finishing"),
        }
    }
}

/// What the Matrix thread tells the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The answer to [`Command::ServerVersions`]: the versions as the server names them (`v1.5`), oldest first.
    ServerVersions { server: String, versions: Vec<String> },
    /// A command did not work: which one and why, in words.
    Failed { command: &'static str, message: String },
    /// A step of [`Command::SignIn`].
    SignInProgress { step: SignInStep },
    /// An account is signed in: it just signed in (`restored` false) or came back from the keyring and the store.
    SignedIn { account: AccountInfo, restored: bool },
    /// An account on this computer could not be restored (its keyring entry is gone, its store is damaged …). The
    /// window offers "Sign in again": [`Command::ForgetLocally`] and [`Command::SignIn`].
    RestoreFailed { account: AccountInfo, message: String },
    /// The accounts on this computer (the end of [`Command::Restore`], the answer to [`Command::ListAccounts`]).
    Accounts(Vec<AccountInfo>),
    /// The answer to [`Command::WhoAmI`]: what the server says the sign-in is.
    WhoAmI { account: String, user_id: String, device_id: String },
    /// The answer to [`Command::SignOut`].
    SignedOut { account: AccountInfo },
    /// The answer to [`Command::ForgetLocally`].
    Forgotten { account: AccountInfo },
    /// The server ended a running account's session (signed out elsewhere, or the server forgot it): the person has to sign in again.
    SessionEnded { account: String, message: String },
    /// The answer to [`Command::ClearMediaCache`]: the bytes the store gave back, or why the cache could not be emptied.
    MediaCacheCleared { account: String, result: Result<u64, String> },
    /// What an account's chat delivers (CHAT-150): a change of its connection, rooms, timelines, media.
    Chat { account: String, update: Box<ChatUpdate> },
}

impl Command {
    /// The name of a command in messages.
    fn name(&self) -> &'static str {
        match self {
            Command::ServerVersions { .. } => "server versions",
            Command::SignIn { .. } => "sign in",
            Command::CancelSignIn => "cancel sign-in",
            Command::Restore => "restore",
            Command::ListAccounts => "list accounts",
            Command::WhoAmI { .. } => "who am I",
            Command::SignOut { .. } => "sign out",
            Command::ForgetLocally { .. } => "forget locally",
            Command::ChatStart { .. } => "start chat",
            Command::ChatStop { .. } => "stop chat",
            Command::Chat { .. } => "chat",
            Command::ClearMediaCache { .. } => "clear media cache",
            Command::SetPolicy(_) => "sending settings",
        }
    }
}

/// What travels to the thread: a command, or the end.
enum Input {
    Command(Command),
    Shutdown,
}

/// Where the client keeps its files and how patient it is. The window uses [`Config::default`]; a test gives a
/// folder of its own and a short patience.
#[derive(Debug, Clone)]
pub struct Config {
    /// The folder of the accounts' files (CHAT-230); `<data>/shale/matrix` by default.
    pub root: std::path::PathBuf,
    /// How long a sign-in waits for the person in the browser.
    pub signin_timeout: Duration,
    /// Whether `http` to this computer is taken as the address of a server (the pretend servers of the tests);
    /// always false in the window and on the command line (CHAT-201). Only [`Config::for_test`] sets it.
    allow_local_http: bool,
}

impl Config {
    /// Tests: whether `http` to this computer is taken as the address of a server.
    #[cfg(test)]
    pub(crate) fn allow_local_http(&self) -> bool {
        self.allow_local_http
    }

    /// Tests: a folder of their own, a short patience and pretend servers that speak `http` on this computer.
    #[cfg(test)]
    pub(crate) fn for_test(root: std::path::PathBuf, signin_timeout: Duration) -> Config {
        Config { root, signin_timeout, allow_local_http: true }
    }
}

impl Default for Config {
    fn default() -> Config {
        Config { root: Layout::default_root(), signin_timeout: crate::oauth_loopback::SIGN_IN_TIMEOUT, allow_local_http: false }
    }
}

/// The most threads the Matrix runtime's pool for blocking work (the SDK's database queries) may have (PERF-026): the tokio
/// default is 512, and a thread is kept for ten seconds after its work.
const MAX_BLOCKING_THREADS: usize = 4;

/// The runtime of the Matrix thread: one thread, and a small pool for the SDK's blocking work (PERF-026), which starts its
/// threads when there is work and ends them again.
pub(super) fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread().enable_all().max_blocking_threads(MAX_BLOCKING_THREADS).thread_name("shale-matrix-db").build().map_err(|e| format!("the Matrix runtime did not start: {e}"))
}

/// The window's side of the Matrix thread. Dropping it ends the thread (CHAT-004).
pub struct MatrixHandle {
    input: UnboundedSender<Input>,
    events: Receiver<Event>,
    thread: Option<JoinHandle<()>>,
}

impl MatrixHandle {
    /// Start the Matrix thread with the default files. `notify` is called from that thread after each event is queued (the window
    /// passes a repaint request). An error says why the thread or its runtime could not start.
    pub fn spawn(notify: impl Fn() + Send + Sync + 'static) -> Result<MatrixHandle, String> {
        Self::spawn_with(Config::default(), notify)
    }

    /// [`spawn`](Self::spawn) with a [`Config`].
    pub fn spawn_with(config: Config, notify: impl Fn() + Send + Sync + 'static) -> Result<MatrixHandle, String> {
        let runtime = runtime()?;
        let (input, commands) = unbounded_channel();
        let (events_out, events) = channel();
        let hub = Arc::new(Hub::new(Layout::new(config.root), Out { events: events_out, notify: Arc::new(notify) }, config.signin_timeout, config.allow_local_http));
        let thread = std::thread::Builder::new().name("shale-matrix".into()).spawn(move || runtime.block_on(serve(commands, hub))).map_err(|e| format!("the Matrix thread did not start: {e}"))?;
        Ok(MatrixHandle { input, events, thread: Some(thread) })
    }

    /// Queue a command. It never blocks; a command sent after the thread has ended is dropped.
    pub fn send(&self, command: Command) {
        let _ = self.input.send(Input::Command(command));
    }

    /// The next event if there is one now: the window collects them in its frame and never waits.
    pub fn try_recv(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    /// The next event, waiting at most `timeout` (the way a program without a window waits for an answer).
    pub fn recv_timeout(&self, timeout: Duration) -> Option<Event> {
        self.events.recv_timeout(timeout).ok()
    }
}

impl Drop for MatrixHandle {
    fn drop(&mut self) {
        let _ = self.input.send(Input::Shutdown);
        if let Some(thread) = self.thread.take() {
            // a thread that panicked has nothing more to say; the join only waits for the end
            let _ = thread.join();
        }
    }
}

/// The loop of the Matrix thread: every command runs as a task of its own, so a slow request never holds
/// up the next command. It ends on [`Input::Shutdown`] (or when the handle is gone), and ending the runtime
/// cancels the tasks still running; a sign-in that waits for the browser is cancelled first, since its wait
/// blocks a thread of the runtime.
async fn serve(mut commands: UnboundedReceiver<Input>, hub: Arc<Hub>) {
    // the stores that an earlier removal could not take away (Windows holds the files of a store that is open)
    for failed in hub.layout.finish_pending_removals() {
        tracing::debug!(failed, "a store that is to be removed could not be removed yet");
    }
    while let Some(Input::Command(command)) = commands.recv().await {
        let hub = hub.clone();
        // the settings are stored at once, before any command after them runs: a client that is built next has them
        if let Command::SetPolicy(new) = &command {
            let old = std::mem::replace(&mut *hub.policy.lock().unwrap_or_else(|e| e.into_inner()), *new);
            let new = *new;
            tokio::spawn(async move { hub.policy_changed(old, new).await });
            continue;
        }
        tokio::spawn(async move { run(&hub, command).await });
    }
    hub.cancel_signin();
}

/// One command: it tells its events to the window itself (a sign-in has several).
async fn run(hub: &Hub, command: Command) {
    let name = command.name();
    match command {
        Command::ServerVersions { server } => match server_versions(&server).await {
            Ok(versions) => hub.out.send(Event::ServerVersions { server, versions }),
            Err(message) => hub.out.failed(name, message),
        },
        Command::SignIn { target, legacy } => hub.sign_in(&target, legacy).await,
        Command::CancelSignIn => hub.cancel_signin(),
        Command::Restore => hub.restore_all().await,
        Command::ListAccounts => match hub.layout.accounts() {
            Ok(records) => hub.out.send(Event::Accounts(records.iter().map(AccountInfo::of).collect())),
            Err(message) => hub.out.failed(name, message),
        },
        Command::WhoAmI { account } => match hub.record(&account) {
            Ok(record) => match hub.whoami(&record).await {
                Ok((user_id, device_id)) => hub.out.send(Event::WhoAmI { account: record.id, user_id, device_id }),
                Err(message) => hub.out.failed(name, message),
            },
            Err(message) => hub.out.failed(name, message),
        },
        Command::SignOut { account } => match hub.record(&account) {
            Ok(record) => match hub.sign_out(&record).await {
                Ok(()) => hub.out.send(Event::SignedOut { account: AccountInfo::of(&record) }),
                Err(message) => hub.out.failed(name, message),
            },
            Err(message) => hub.out.failed(name, message),
        },
        Command::ChatStart { account } => hub.chat_start(&account).await,
        Command::ChatStop { account } => hub.chat_stop(&account).await,
        Command::Chat { account, command } => hub.chat_command(&account, command).await,
        Command::SetPolicy(_) => {}
        Command::ClearMediaCache { account } => {
            let result = match hub.record(&account) {
                Ok(record) => hub.clear_media(&record).await.map(|freed| (record.id, freed)),
                Err(message) => Err(message),
            };
            hub.out.send(match result {
                Ok((account, freed)) => Event::MediaCacheCleared { account, result: Ok(freed) },
                Err(message) => Event::MediaCacheCleared { account, result: Err(message) },
            });
        }
        Command::ForgetLocally { account } => match hub.record(&account) {
            Ok(record) => match hub.forget_with_chat(&record).await {
                Ok(()) => hub.out.send(Event::Forgotten { account: AccountInfo::of(&record) }),
                Err(message) => hub.out.failed(name, message),
            },
            Err(message) => hub.out.failed(name, message),
        },
    }
}

/// The Matrix versions a server speaks, found with a client that keeps nothing (no store, no account).
async fn server_versions(server: &str) -> Result<Vec<String>, String> {
    let (builder, _) = net::guarded(server, true, &[], None).await?;
    let client = builder.server_name_or_homeserver_url(server).build().await.map_err(|e| e.to_string())?;
    let versions = client.server_versions().await.map_err(|e| e.to_string())?;
    Ok(versions.iter().map(|v| v.as_str().map_or_else(|| format!("{v:?}"), str::to_string)).collect())
}

impl Hub {
    /// The record of an account named by Shale's id or by its user ID.
    fn record(&self, account: &str) -> Result<Record, String> {
        self.layout.find(account)?.ok_or_else(|| format!("There is no Matrix account “{account}” on this computer."))
    }
}
