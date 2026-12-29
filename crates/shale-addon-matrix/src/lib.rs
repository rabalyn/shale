//! The Matrix add-on (CHAT, ADR-0045, #1021, ADR-0072, EXT-178, EXT-179): the Matrix backend as a library that the helper
//! `shale-source-matrix` serves over the protocol on stdio ([`server`]) and that Windows and macOS run in process.
//!
//! Shale has no async code anywhere else (ADR-0006), but `matrix-sdk` is async through and through. So
//! the whole client runs on **one background thread** with a tokio runtime of its own; the program that runs the crate never
//! touches it. The two sides talk through channels, the way `jobs.rs` hands results to the window:
//!
//! - program to thread: [`MatrixHandle::send`] puts a [`Command`] on an unbounded channel (it never blocks).
//! - thread to program: the thread puts an [`Event`] on a std channel and calls the `notify` function it was
//!   started with; the program collects them.
//!
//! The crate has no I/O of its own beyond its data folder, the exchange folder (EXT-481) and what the program gives it through [`Services`] (EXT-179): the secrets of an
//! account come from [`Sessions`], the browser of a sign-in is a [`Browser`], and the network is a [`Network`] (EXT-173). [`model`] holds the
//! plain types of the chat and [`wire`] turns them into the protocol's chat types (EXT-163 to EXT-169); [`service`] answers the protocol's
//! requests with them.
//!
//! **Accounts** (#759, CHAT-200 to CHAT-230): [`Command::SignIn`] signs in with the browser (OAuth 2.0 through the
//! server's account service, or the older single sign-on), [`Command::Restore`] brings the accounts of an earlier
//! run back without the browser, [`Command::SignOut`] ends a device on the server and removes it here,
//! [`Command::ForgetLocally`] removes it here only. The files are in [`accounts`], the running clients in [`hub`],
//! the browser flows in [`signin`]. Rooms, sync and the timeline (#760 to #762) join as more variants.
//!
//! No command or event carries a secret: a password is never typed into Shale (the browser has it), the tokens
//! and the store's passphrase stay between the SDK and [`Sessions`] (CHAT-005). The events print no address
//! with a query (their `Debug` shows the host only).
//!
//! The runtime is a **current-thread** one: the client's work is waiting for the network, and a second
//! worker thread would break "one thread" (CHAT-003) for nothing; `matrix-sdk` spawns its own tasks onto
//! whatever runtime it runs on.

pub mod accounts;
pub mod browser;
mod capped_media;
#[cfg(test)]
mod capped_media_tests;
mod chat_follow;
mod chat_ids;
mod chat_map;
mod chat_resend;
mod chat_rt;
#[cfg(test)]
mod chat_rt_tests;
mod chat_sdk;
mod chat_send;
mod chat_trust;
pub mod diag;
#[cfg(test)]
mod env_tests;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod files;
#[cfg(test)]
mod headless;
#[cfg(test)]
use matrix_sdk::reqwest::Url;
#[cfg(unix)]
pub mod forward;
#[cfg(test)]
mod hostile;
mod hub;
pub mod model;
pub mod net;
pub mod records;
pub mod server;
pub mod service;
pub mod sessions;
mod signin;
#[cfg(test)]
mod signin_tests;
mod target;
#[cfg(test)]
mod testkit;
#[cfg(test)]
mod tests;
pub mod text;
#[cfg(test)]
mod wakeup_tests;
pub mod wire;

pub use browser::Browser;
pub use hub::Services;
pub use matrix_sdk::SessionTokens;
pub use net::Network;
pub use sessions::{Session, Sessions};

use accounts::{Layout, Method, Record};
use hub::{Hub, Out};
use model::{ChatCommand, ChatUpdate, SendPolicy, Tag};
use shale_source_protocol::AccountCommand;
use std::fmt;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

/// The id of the add-on.
pub const ID: &str = "matrix";

/// The manifest the helper is built with (EXT-179): the file `manifest.toml` of the crate.
pub const MANIFEST: &str = include_str!("../manifest.toml");

/// The most bytes of a media file that are loaded to show it (SEC-059, SEC-B14): 32 MB.
pub const MAX_CHAT_MEDIA_BYTES: usize = 32 << 20;

/// What the window asks the Matrix thread to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Build a client for a server (a server name like `matrix.org`, or the address of a homeserver) and
    /// report the Matrix versions it speaks: [`Event::ServerVersions`] or [`Event::Failed`].
    ServerVersions { server: String, account: Option<String> },
    /// Sign in with the browser (CHAT-210). `target` is what the person typed: a user ID (`@alice:example.org`), a
    /// server name or the address of a homeserver. `legacy` asks for the older single sign-on of the homeserver
    /// even when the server has an account service (for a server whose account service does not work). The
    /// answer is a few [`Event::SignInProgress`] and then [`Event::SignedIn`] or [`Event::Failed`]. One sign-in at a time. `account` is the
    /// id the host gave the account (it names the account's folder, [`accounts::local_id`]); none: the crate makes one.
    SignIn { account: Option<String>, target: String, legacy: bool },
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
    /// The keyring entries of a removed account are gone: remove what is left of it (CHAT-585): [`Event::RemovalFinished`] or [`Event::Failed`].
    FinishRemoval { account: String },
    /// Start the chat of an account (CHAT-150): its sync, its room list and its spaces; the answers are
    /// [`Event::Chat`]. The account is restored first when it is not running (the keyring and the store, no browser).
    ChatStart { account: String },
    /// Stop the chat of an account (its sync and its timelines); the account stays signed in.
    ChatStop { account: String },
    /// Empty the SDK's cache of media of an account, and only that (CHAT-426): [`Event::MediaCacheCleared`].
    ClearMediaCache { account: String },
    /// A command of the chat view for an account's chat (CHAT-100, CHAT-501): it waits for [`Command::ChatStart`]
    /// to be through when that is still under way. `tag` is what the command came with (EXT-165, #1532, EXT-414): the number of the host's connection and the
    /// message's ID travel with the command, also while it waits for the start, and come back on the outcome of a message, an edit or a file ([`ChatUpdate::Outcome`]).
    Chat { account: String, command: ChatCommand, tag: Tag },
    /// The sending settings (CHAT-516, CHAT-517), sent before the first account starts and when they change: a changed
    /// key recipient strategy ends the running clients and builds them again; the chats say [`ChatUpdate::Restarted`].
    SetPolicy(SendPolicy),
    /// The host can ask the person about messages that waited too long (EXT-500): a chat that starts from now on holds its send queues (CHAT-584).
    /// Sent before [`Command::ChatStart`].
    AskAboutWaiting,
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
    Failed { command: AccountCommand, account: Option<String>, message: String },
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
    /// The answer to [`Command::FinishRemoval`].
    RemovalFinished { account: String },
    /// The server ended a running account's session (signed out elsewhere, or the server forgot it): the person has to sign in again.
    SessionEnded { account: String, message: String },
    /// The answer to [`Command::ClearMediaCache`]: the bytes the store gave back, or why the cache could not be emptied.
    MediaCacheCleared { account: String, result: Result<u64, String> },
    /// What an account's chat delivers (CHAT-150): a change of its connection, rooms, timelines, media.
    Chat { account: String, update: Box<ChatUpdate> },
}

impl Command {
    /// The name of a command in messages: the one value that the window knows too (`AccountCommand`, #1464).
    fn account_command(&self) -> AccountCommand {
        match self {
            Command::ServerVersions { .. } => AccountCommand::ServerVersions,
            Command::SignIn { .. } => AccountCommand::SignIn,
            Command::CancelSignIn => AccountCommand::CancelSignIn,
            Command::Restore => AccountCommand::Restore,
            Command::ListAccounts => AccountCommand::ListAccounts,
            Command::WhoAmI { .. } => AccountCommand::WhoAmI,
            Command::SignOut { .. } => AccountCommand::SignOut,
            Command::ForgetLocally { .. } | Command::FinishRemoval { .. } => AccountCommand::ForgetLocally,
            Command::ChatStart { .. } => AccountCommand::StartChat,
            Command::ChatStop { .. } => AccountCommand::StopChat,
            Command::Chat { .. } => AccountCommand::Chat,
            Command::ClearMediaCache { .. } => AccountCommand::ClearMedia,
            Command::SetPolicy(_) => AccountCommand::SendingSettings,
            Command::AskAboutWaiting => AccountCommand::StartChat,
        }
    }

    /// The account the command is for, when it is for one: its failure is told to it (#1604).
    fn account(&self) -> Option<&str> {
        match self {
            Command::ServerVersions { account, .. } | Command::SignIn { account, .. } => account.as_deref(),
            Command::WhoAmI { account }
            | Command::SignOut { account }
            | Command::ForgetLocally { account }
            | Command::FinishRemoval { account }
            | Command::ChatStart { account }
            | Command::ChatStop { account }
            | Command::ClearMediaCache { account } => Some(account),
            Command::Chat { account, .. } => Some(account),
            Command::CancelSignIn | Command::Restore | Command::ListAccounts | Command::SetPolicy(_) | Command::AskAboutWaiting => None,
        }
    }
}

/// What travels to the thread: a command, or the end.
enum Input {
    Command(Command),
    Shutdown,
}

/// Where the client keeps its files, what the program gives it and how patient it is. A test gives a folder of its own and a short patience.
#[derive(Clone)]
pub struct Config {
    /// The folder of the accounts' files (CHAT-230): the add-on's data folder, `<data>/shale/addons/matrix`.
    pub root: std::path::PathBuf,
    /// How long a sign-in waits for the person in the browser.
    pub signin_timeout: Duration,
    /// What the program gives the crate (EXT-179).
    pub services: Services,
    /// Whether `http` to this computer is taken as the address of a server (the pretend servers of the tests);
    /// always false in the window and on the command line (CHAT-201). Only [`Config::for_test`] sets it.
    allow_local_http: bool,
}

/// How long a sign-in waits for the person in the browser by default.
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

impl Config {
    /// The configuration of a program: the folder, and the services it gives. A sign-in waits [`SIGN_IN_TIMEOUT`].
    pub fn new(root: std::path::PathBuf, services: Services) -> Config {
        Config { root, signin_timeout: SIGN_IN_TIMEOUT, services, allow_local_http: false }
    }

    /// Tests: whether `http` to this computer is taken as the address of a server.
    #[cfg(test)]
    pub(crate) fn allow_local_http(&self) -> bool {
        self.allow_local_http
    }

    /// Tests (and the host's tests, feature `fake`): a short patience and pretend servers that speak `http` on this computer.
    #[cfg(any(test, feature = "fake"))]
    pub fn for_test(root: std::path::PathBuf, signin_timeout: Duration, services: Services) -> Config {
        Config { root, signin_timeout, services, allow_local_http: true }
    }
}

/// The most threads the Matrix runtime's pool for blocking work (the SDK's database queries) may have (PERF-026): the tokio
/// default is 512, and a thread is kept for ten seconds after its work.
const MAX_BLOCKING_THREADS: usize = 4;

/// The runtime of the Matrix thread: one thread, and a small pool for the SDK's blocking work (PERF-026), which starts its
/// threads when there is work and ends them again.
pub(crate) fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread().enable_all().max_blocking_threads(MAX_BLOCKING_THREADS).thread_name("shale-matrix-db").build().map_err(|e| format!("the Matrix runtime did not start: {e}"))
}

/// The window's side of the Matrix thread. Dropping it ends the thread (CHAT-004).
pub struct MatrixHandle {
    input: UnboundedSender<Input>,
    events: Receiver<Event>,
    thread: Option<JoinHandle<()>>,
}

impl MatrixHandle {
    /// Start the Matrix thread with a [`Config`]. `notify` is called from that thread after each event is queued (the program
    /// passes a repaint request or a wake-up). An error says why the thread or its runtime could not start.
    pub fn spawn(config: Config, notify: impl Fn() + Send + Sync + 'static) -> Result<MatrixHandle, String> {
        let runtime = runtime()?;
        let (input, commands) = unbounded_channel();
        let (events_out, events) = channel();
        let hub = Arc::new(Hub::new(Layout::new(config.root, config.services.records.clone()), Out { events: events_out, notify: Arc::new(notify) }, config.services, config.signin_timeout, config.allow_local_http));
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

impl MatrixHandle {
    /// Ends the thread and waits for it: the runtime ends with it, which lets the SDK's database work finish and closes the stores (EXT-491). Safe to repeat.
    pub fn stop(&mut self) {
        let _ = self.input.send(Input::Shutdown);
        if let Some(thread) = self.thread.take() {
            // a thread that panicked has nothing more to say; the join only waits for the end
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
impl MatrixHandle {
    /// Whether the thread has been ended and joined.
    pub(crate) fn stopped(&self) -> bool {
        self.thread.is_none()
    }
}

impl Drop for MatrixHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The loop of the Matrix thread: every command runs as a task of its own, so a slow request never holds
/// up the next command. It ends on [`Input::Shutdown`] (or when the handle is gone), and ending the runtime
/// cancels the tasks still running; a sign-in that waits for the browser is cancelled first, since its wait
/// blocks a thread of the runtime.
async fn serve(mut commands: UnboundedReceiver<Input>, hub: Arc<Hub>) {
    let mut removed = false;
    while let Some(Input::Command(command)) = commands.recv().await {
        // the stores that an earlier removal could not take away (Windows holds the files of a store that is open), before the
        // first command: the host answers only once the connection is open
        if !std::mem::replace(&mut removed, true) {
            for failed in hub.layout.finish_pending_removals() {
                tracing::debug!(failed, "a store that is to be removed could not be removed yet");
            }
        }
        let hub = hub.clone();
        if let Command::AskAboutWaiting = &command {
            hub.asks.store(true, std::sync::atomic::Ordering::SeqCst);
            continue;
        }
        // the settings are stored at once, before any command after them runs: a client that is built next has them
        if let Command::SetPolicy(new) = &command {
            let old = std::mem::replace(&mut *hub.policy.lock().unwrap_or_else(|e| e.into_inner()), *new);
            let new = *new;
            tokio::spawn(async move { hub.policy_changed(old, new).await });
            continue;
        }
        let (name, of) = (command.account_command(), command.account().map(str::to_string));
        tokio::spawn(async move {
            let inner = hub.clone();
            // (a command that panics ends its task and tells nothing: the window would wait for ever, so the end of the task is told as a failure, #1464)
            if tokio::spawn(async move { run(&inner, command).await }).await.is_err() {
                hub.out.failed(name, of.as_deref(), "The command stopped because of an error in the Matrix add-on.".to_string());
            }
        });
    }
    hub.cancel_signin();
}

/// One command: it tells its events to the window itself (a sign-in has several).
async fn run(hub: &Hub, command: Command) {
    let (name, of) = (command.account_command(), command.account().map(str::to_string));
    match command {
        Command::ServerVersions { server, account } => match server_versions(&account.map_or_else(|| hub.services.net.clone(), |a| hub.services.net.with_account(&a)), &server, true).await {
            Ok(versions) => hub.out.send(Event::ServerVersions { server, versions }),
            Err(message) => hub.out.failed(name, of.as_deref(), message),
        },
        Command::SignIn { account, target, legacy } => hub.sign_in(account.as_deref(), &target, legacy).await,
        Command::CancelSignIn => hub.cancel_signin(),
        Command::Restore => hub.restore_all().await,
        Command::ListAccounts => match hub.layout.accounts() {
            Ok(records) => hub.out.send(Event::Accounts(records.iter().map(AccountInfo::of).collect())),
            Err(message) => hub.out.failed(name, of.as_deref(), message),
        },
        Command::WhoAmI { account } => match hub.record(&account) {
            Ok(record) => match hub.whoami(&record).await {
                Ok((user_id, device_id)) => hub.out.send(Event::WhoAmI { account: record.id, user_id, device_id }),
                Err(message) => hub.out.failed(name, of.as_deref(), message),
            },
            Err(message) => hub.out.failed(name, of.as_deref(), message),
        },
        Command::SignOut { account } => match hub.record(&account) {
            Ok(record) => match hub.sign_out(&record).await {
                Ok(()) => hub.out.send(Event::SignedOut { account: AccountInfo::of(&record) }),
                Err(message) => hub.out.failed(name, of.as_deref(), message),
            },
            Err(message) => hub.out.failed(name, of.as_deref(), message),
        },
        Command::ChatStart { account } => hub.chat_start(&account).await,
        Command::ChatStop { account } => hub.chat_stop(&account).await,
        Command::Chat { account, command, tag } => hub.chat_command(&account, command, tag).await,
        Command::SetPolicy(_) | Command::AskAboutWaiting => {}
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
        Command::FinishRemoval { account } => match hub.finish_removal(&account).await {
            Ok(()) => hub.out.send(Event::RemovalFinished { account }),
            Err(message) => hub.out.failed(name, of.as_deref(), message),
        },
        Command::ForgetLocally { account } => match hub.record(&account) {
            Ok(record) => match hub.forget_with_chat(&record).await {
                Ok(()) => hub.out.send(Event::Forgotten { account: AccountInfo::of(&record) }),
                Err(message) => hub.out.failed(name, of.as_deref(), message),
            },
            Err(message) => hub.out.failed(name, of.as_deref(), message),
        },
    }
}

/// The Matrix versions a server speaks, found with a client that keeps nothing (no store, no account).
async fn server_versions(network: &Network, server: &str, allow_local_http: bool) -> Result<Vec<String>, String> {
    let (builder, _) = net::guarded(network, server, true, &[], allow_local_http).await?;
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
