//! The accounts of the Matrix thread (CHAT-220 to CHAT-229): the clients that are signed in, restored from the
//! keyring and the store, kept alive, asked who they are, signed out or forgotten.
//!
//! Everything here runs on the Matrix thread. The [`Hub`] is shared by the tasks of the commands, so it only
//! holds a lock for a moment and never across an `await`.

use super::accounts::{Layout, Method, Record};
use super::{AccountInfo, Event};
use crate::browser::Browser;
use crate::files as fsutil;
use crate::model::{ChatUpdate, SendPolicy};
use crate::net::Network;
use crate::sessions::{keep_renewals, Session, Sessions, RETRY_PAUSES};
use matrix_sdk::authentication::matrix::MatrixSession;
use matrix_sdk::authentication::oauth::{ClientId, OAuthSession, UserSession};
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::UserId;
use matrix_sdk::{AuthSession, Client, SessionMeta};
use shale_source_protocol::AccountCommand;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::task::JoinHandle;

/// How the thread tells the window that an event is waiting.
pub(super) type Notify = Arc<dyn Fn() + Send + Sync>;

/// Where events go: the window's channel, and the repaint request after each.
#[derive(Clone)]
pub(super) struct Out {
    pub(super) events: Sender<Event>,
    pub(super) notify: Notify,
}

impl Out {
    pub(super) fn send(&self, event: Event) {
        // the window may be gone already: nobody is left to tell
        let _ = self.events.send(event);
        (self.notify)();
    }

    pub(super) fn failed(&self, command: AccountCommand, account: Option<&str>, message: String) {
        self.send(Event::Failed { command, account: account.map(str::to_string), message });
    }
}

/// A client that is signed in, and the task that hands its refreshed tokens back to the host (EXT-171).
struct Live {
    client: Client,
    watcher: JoinHandle<()>,
}

impl Drop for Live {
    fn drop(&mut self) {
        self.watcher.abort();
    }
}

/// What the program that runs the crate gives it (EXT-179): where the secrets are, the browser and the network.
#[derive(Clone)]
pub struct Services {
    pub sessions: Arc<dyn Sessions>,
    pub browser: Arc<dyn Browser>,
    pub net: Network,
    /// The host's store of the two small lists (EXT-485).
    pub records: Arc<dyn crate::records::Records>,
}

/// What the Matrix thread holds: the files, the signed-in clients and the sign-in that waits for the browser.
pub(super) struct Hub {
    pub(super) layout: Layout,
    pub(super) out: Out,
    pub(super) services: Services,
    /// How long a sign-in waits for the browser (a test shortens it).
    pub(super) signin_timeout: Duration,
    /// Whether an address with `http` to this computer is taken (only a test sets it, CHAT-201).
    pub(super) allow_local_http: bool,
    live: Mutex<HashMap<String, Live>>,
    signin: Mutex<Option<Arc<AtomicBool>>>,
    /// One restore at a time: the chat and `Restore` both ask for the same account's client at start, and two
    /// clients on one store would fight over it.
    restoring: tokio::sync::Mutex<()>,
    /// The chat of each account that has one (CHAT-150).
    pub(super) chats: Mutex<HashMap<String, super::chat_rt::Slot>>,
    /// The sending settings (CHAT-516, CHAT-517): shared with every account's chat, read wherever a client is built.
    pub(super) policy: Arc<Mutex<SendPolicy>>,
    /// Whether the host can ask about messages that waited too long (EXT-500): only then the add-on holds its send queues.
    pub(super) asks: AtomicBool,
}

/// How often and how far apart the removal of an account's store is tried ([`Hub::remove_store`]).
const STORE_REMOVE_TRIES: u32 = 30;
/// How many connections each of the account's databases may have open at once (PERF-026): the SDK's own default is four
/// per physical core, which on a large machine lets a pool of threads grow for queries that never run together.
const STORE_CONNECTIONS: usize = 4;

const STORE_REMOVE_WAIT: Duration = Duration::from_millis(100);

/// Where a client finds its homeserver.
pub(super) enum Source<'a> {
    /// A server name (`.well-known` is looked up) or the address of a homeserver (checked).
    Discover(&'a str),
    /// The address found at sign-in: nothing is looked up (a start without the network).
    Homeserver(&'a str),
}

/// What a person reads when an SDK error comes up: the SDK's own text.
pub(super) fn words(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// What the SDK's cache of media (in the account's encrypted store) keeps (CHAT-423): 1 GiB in all, no file above
/// 64 MiB, nothing that was not looked at for 30 days, a cleanup once a day. The pictures and files that the
/// window shows go through it; the files of the automatic archive do not (CHAT-420).
pub(super) fn media_policy() -> matrix_sdk::media::MediaRetentionPolicy {
    const DAY: Duration = Duration::from_secs(24 * 60 * 60);
    matrix_sdk::media::MediaRetentionPolicy::empty().with_max_cache_size(Some(1024 * 1024 * 1024)).with_max_file_size(Some(64 * 1024 * 1024)).with_last_access_expiry(Some(30 * DAY)).with_cleanup_frequency(Some(DAY))
}

/// Empty the SDK's cache of media of one account and give the disk back (CHAT-426): every cached file goes (the ones
/// the SDK must keep for its send queue stay), the policy of [`media_policy`] is set again whatever happened, and
/// the file of the cache is vacuumed so that its size on disk falls. Nothing else is touched: not the crypto store
/// (the keys), not the state, not the event cache, not the session. Returns the bytes the store gave back.
pub(super) async fn clear_media_cache(client: &Client) -> Result<u64, String> {
    async fn size(client: &Client) -> u64 {
        client.get_store_sizes().await.ok().and_then(|s| s.media_store).unwrap_or(0) as u64
    }
    let before = size(client).await;
    let media = client.media();
    // "nothing was looked at for longer than no time": every file has expired
    let everything = matrix_sdk::media::MediaRetentionPolicy::empty().with_last_access_expiry(Some(Duration::ZERO));
    media.set_media_retention_policy(everything).await.map_err(|e| format!("The cache of media could not be emptied: {}", words(e)))?;
    let cleaned = media.clean().await;
    let restored = media.set_media_retention_policy(media_policy()).await;
    cleaned.map_err(|e| format!("The cache of media could not be emptied: {}", words(e)))?;
    restored.map_err(|e| format!("The cache of media could not be set up again: {}", words(e)))?;
    let vacuumed: Result<(), String> = async { client.media_store().lock().await.map_err(words)?.optimize().await.map_err(words) }.await;
    vacuumed.map_err(|e| format!("The cache of media is empty, but its file could not be made smaller: {e}"))?;
    Ok(before.saturating_sub(size(client).await))
}

/// A client for one account with its encrypted store in `dir`. The folder is owner-only (DATA-014). Its cache of
/// media follows [`media_policy`].
#[cfg(test)]
pub(super) async fn build_client(net: &Network, source: Source<'_>, dir: &std::path::Path, key: &str, exclude_insecure: bool) -> Result<Client, String> {
    build_client_with(net, source, &[], dir, key, exclude_insecure, true).await.map(|(client, _)| client)
}

/// [`build_client`] with the servers of the account service that were kept from an earlier start (`known`: allowed with no
/// lookup, replaced by what the homeserver answers now; each is asked of the host program first, EXT-172); also returns the servers of the
/// account service that are on the list at the end, for the record of the account. `local_http`: `http` to this computer is an address (tests only).
pub(super) async fn build_client_with(net: &Network, source: Source<'_>, known: &[String], dir: &std::path::Path, key: &str, exclude_insecure: bool, local_http: bool) -> Result<(Client, Vec<String>), String> {
    fsutil::ensure_private_dir(dir).map_err(|e| format!("the folder of the account's local data cannot be made: {e}"))?;
    // who gets the keys of a message, and whom is read (CHAT-516): Element X's, set wherever a client is built
    let (strategy, decryption) = super::chat_send::strategies(exclude_insecure);
    let store = matrix_sdk::SqliteStoreConfig::new(dir).passphrase(Some(key)).pool_max_size(STORE_CONNECTIONS);
    // the client of the SDK is Shale's own: only the servers of this account, redirects by the core's rules, checked addresses (SEC-065, SEC-066)
    let (what, discover) = match source {
        Source::Discover(server) => (server, true),
        Source::Homeserver(url) => (url, false),
    };
    let (builder, guarded) = crate::net::guarded(net, what, discover, known, local_http).await?;
    let builder = builder.sqlite_store_with_config_and_cache_path(store, None::<&std::path::Path>).handle_refresh_tokens().with_room_key_recipient_strategy(strategy).with_decryption_settings(decryption);
    let builder = if discover { builder.server_name_or_homeserver_url(what) } else { builder.homeserver_url(what) };
    let client = builder.build().await.map_err(|e| format!("Could not reach a Matrix server at “{what}”: {}", words(e)))?;
    guarded.learn_account_service(&client.homeserver()).await;
    // a name that `.well-known` answers with a plain http address is not followed (SEC-052): the sign-in and the messages would go unencrypted
    crate::net::check_url(client.homeserver().as_str(), local_http).map(|_| ()).map_err(|e| format!("The Matrix server at “{what}” names {} as its address: {e}", client.homeserver().host_str().unwrap_or("?")))?;
    let media = client.media();
    // The SDK starts a cleanup in the background when a policy with a cleanup frequency is set on a store that was never
    // cleaned, and a `clean()` while one runs does nothing and says Ok. Under load that made the Clear of CHAT-426 free
    // nothing (#860). So the first cleanup is done here, with the frequency off while it runs, and only then the real
    // policy is set: the store has been cleaned a moment ago, so the SDK has nothing to start.
    let setup_error = |e| format!("The cache of media could not be set up: {}", words(e));
    media.set_media_retention_policy(media_policy().with_cleanup_frequency(None)).await.map_err(setup_error)?;
    media.clean().await.map_err(setup_error)?;
    media.set_media_retention_policy(media_policy()).await.map_err(setup_error)?;
    // (the SDK makes its databases with the plain mode; their later companions take it from them, EXT-490)
    fsutil::make_files_private(dir).map_err(|e| format!("the account's local data cannot be kept private: {e}"))?;
    Ok((client, guarded.service_urls()))
}

impl Hub {
    pub(super) fn new(layout: Layout, out: Out, services: Services, signin_timeout: Duration, allow_local_http: bool) -> Hub {
        Hub {
            layout,
            out,
            services,
            signin_timeout,
            allow_local_http,
            live: Mutex::new(HashMap::new()),
            signin: Mutex::new(None),
            restoring: tokio::sync::Mutex::new(()),
            chats: Mutex::new(HashMap::new()),
            policy: Arc::default(),
            asks: AtomicBool::new(false),
        }
    }

    fn live(&self) -> std::sync::MutexGuard<'_, HashMap<String, Live>> {
        self.live.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The sign-in that waits for the browser starts: only one at a time.
    pub(super) fn begin_signin(&self) -> Result<Arc<AtomicBool>, String> {
        let mut slot = self.signin.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return Err("A sign-in is already waiting for the browser. Finish or cancel it first.".to_string());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *slot = Some(cancel.clone());
        Ok(cancel)
    }

    pub(super) fn end_signin(&self) {
        *self.signin.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Cancel the sign-in that waits for the browser (if any): its wait ends within a moment.
    pub(super) fn cancel_signin(&self) {
        if let Some(cancel) = self.signin.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            cancel.store(true, Ordering::SeqCst);
        }
    }

    /// Keep a client: its refreshed tokens go back to the host as they change (the SDK rotates the refresh token with each refresh, so a token
    /// that is not kept is a sign-in lost, EXT-171), and the end of the session by the server is told to the window. `store_key` is the
    /// passphrase of the account's store, which goes back with the tokens.
    pub(super) fn adopt(&self, id: &str, client: Client, store_key: String) {
        let changes = client.subscribe_to_session_changes();
        let (out, watched, account, sessions) = (self.out.clone(), client.clone(), id.to_string(), self.services.sessions.clone());
        let watcher = tokio::spawn(async move {
            let (saved, failed, gone) = (account.clone(), account.clone(), account);
            let (told, ending) = (out.clone(), out);
            keep_renewals(
                changes,
                move || watched.session_tokens().map(|tokens| sessions.save(&saved, None, &Session { tokens, store_key: store_key.clone() })),
                &RETRY_PAUSES,
                move |why| {
                    let message = format!("The renewed sign-in could not be saved yet, so a restart of Shale may ask for a new sign-in. Shale tries again. {why}");
                    told.send(Event::Chat { account: failed.clone(), update: Box::new(ChatUpdate::Error(message)) });
                },
                move || ending.send(Event::SessionEnded { account: gone.clone(), message: "The server ended this sign-in (it was signed out from another place, or the server forgot it). Sign in again.".to_string() }),
            )
            .await;
        });
        self.live().insert(id.to_string(), Live { client, watcher });
    }

    /// The sending settings as they are now (CHAT-516, CHAT-517).
    pub(super) fn send_policy(&self) -> SendPolicy {
        *self.policy.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The sending settings changed (CHAT-516, c): the strategy is set where a client is built, so every running
    /// client ends and is built again, and the chats that ran start again. Messages that wait in the SDK's send queue
    /// are in the account's store and wait there; messages that the window holds (CHAT-509) are not here at all. The window
    /// is told, so that it opens its timelines again.
    pub(super) async fn policy_changed(&self, old: SendPolicy, new: SendPolicy) {
        if old.exclude_insecure == new.exclude_insecure {
            return;
        }
        let ids: Vec<String> = self.live().keys().cloned().collect();
        for id in ids {
            let chat = self.chats.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&id);
            if chat {
                self.chat_stop(&id).await;
            }
            self.release(&id);
            if chat {
                self.chat_start(&id).await;
                self.out.send(Event::Chat { account: id, update: Box::new(ChatUpdate::Restarted) });
            }
        }
    }

    /// Stop keeping a client: the task ends and the client is dropped, which closes its store.
    fn release(&self, id: &str) {
        self.chats.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
        self.live().remove(id);
    }

    /// The signed-in client of an account, restored from the keyring and the store when it is not running yet.
    pub(super) async fn client_of(&self, record: &Record) -> Result<Client, String> {
        if let Some(live) = self.live().get(&record.id) {
            return Ok(live.client.clone());
        }
        let _one_at_a_time = self.restoring.lock().await;
        if let Some(live) = self.live().get(&record.id) {
            return Ok(live.client.clone());
        }
        let (client, store_key) = self.restore(record).await?;
        self.adopt(&record.id, client.clone(), store_key);
        Ok(client)
    }

    /// Empty the cache of media of an account (CHAT-426), with its client (restored from the store when it is not running).
    pub(super) async fn clear_media(&self, record: &Record) -> Result<u64, String> {
        let client = self.client_of(record).await?;
        clear_media_cache(&client).await
    }

    /// Restore an account from the session the host handed over and the store, without the browser and without the network (CHAT-224).
    /// Returns the client and the passphrase of its store.
    async fn restore(&self, record: &Record) -> Result<(Client, String), String> {
        let Session { tokens, store_key } = self.services.sessions.load(&record.id)?;
        let (client, hosts) =
            build_client_with(&self.services.net.with_account(&record.id), Source::Homeserver(&record.homeserver), &record.hosts, &self.layout.store_dir(&record.id), &store_key, self.send_policy().exclude_insecure, self.allow_local_http)
                .await?;
        if hosts != record.hosts {
            // a fresh answer of the homeserver replaced the kept servers of the account service: keep the new ones
            self.layout.save(&Record { hosts, ..record.clone() })?;
        }
        let user_id = UserId::parse(&record.user_id).map_err(|_| "The user ID of this account is damaged.".to_string())?;
        let meta = SessionMeta { user_id, device_id: record.device_id.as_str().into() };
        let session = match (record.method, &record.client_id) {
            (Method::OAuth, Some(client_id)) => AuthSession::OAuth(Box::new(OAuthSession { client_id: ClientId::new(client_id.clone()), user: UserSession { meta, tokens } })),
            (Method::OAuth, None) => return Err("The record of this account lacks its client ID.".to_string()),
            (Method::Sso, _) => AuthSession::Matrix(MatrixSession { meta, tokens }),
        };
        client.restore_session(session).await.map_err(|e| format!("The saved session could not be restored: {}", words(e)))?;
        Ok((client, store_key))
    }

    /// Restore every account of the list that is not running yet: a [`Event::SignedIn`] for each that works, a
    /// [`Event::RestoreFailed`] for each that does not; then [`Event::Accounts`].
    pub(super) async fn restore_all(&self) {
        let records = match self.layout.accounts() {
            Ok(records) => records,
            Err(message) => return self.out.failed(AccountCommand::Restore, None, message),
        };
        for record in &records {
            match self.client_of(record).await {
                Ok(_) => self.out.send(Event::SignedIn { account: AccountInfo::of(record), restored: true }),
                Err(message) => self.out.send(Event::RestoreFailed { account: AccountInfo::of(record), message }),
            }
        }
        self.out.send(Event::Accounts(records.iter().map(AccountInfo::of).collect()));
    }

    /// Ask the server who the account is (the token is checked by it).
    pub(super) async fn whoami(&self, record: &Record) -> Result<(String, String), String> {
        let client = self.client_of(record).await?;
        let me = client.whoami().await.map_err(|e| format!("The server did not accept the sign-in: {}", words(e)))?;
        Ok((me.user_id.to_string(), me.device_id.map(|d| d.to_string()).unwrap_or_default()))
    }

    /// Sign the account out: its device is ended on the server (the token is revoked, so no other copy of it works
    /// either), then the local data and the keyring entries go (CHAT-226). When the server cannot be reached nothing
    /// is removed and the message names "Forget locally".
    pub(super) async fn sign_out(&self, record: &Record) -> Result<(), String> {
        self.chat_stop(&record.id).await;
        let client = self.client_of(record).await?;
        if let Err(e) = client.logout().await {
            // a token the server no longer knows is a session that is over already
            let gone = matches!(e.client_api_error_kind(), Some(ErrorKind::UnknownToken(_)));
            if !gone {
                return Err(format!("The server could not end this sign-in ({}). Nothing was removed; if the server is gone for good, use “Forget locally”.", words(e)));
            }
        }
        drop(client);
        self.forget(record).await
    }

    /// Remove an account here only; the device stays on the server (the person can end it in the account service). The removal is noted
    /// on the disk first (CHAT-585): from then on the account is none any more, and a quit at any later step is finished at the next
    /// start. The list entry stays until the host has cleared the keyring entries ([`Hub::finish_removal`]).
    pub(super) async fn forget(&self, record: &Record) -> Result<(), String> {
        self.release_and_wait(&record.id).await;
        self.layout.mark_store_for_removal(&record.id)?;
        self.services.sessions.clear(&record.id);
        // (a store that stays is tried again by `finish_removal`, which says why)
        let _ = self.remove_store(&record.id).await;
        Ok(())
    }

    /// The host has cleared the keyring entries of a removed account: what is left of its store goes, then its list entry. An account
    /// that is not noted for removal is never touched.
    pub(super) async fn finish_removal(&self, id: &str) -> Result<(), String> {
        match self.layout.removal_of(id)? {
            None => Ok(()),
            Some(false) => Err("This account is not being removed.".to_string()),
            Some(true) if super::accounts::local_id(id) != id => Err("The list of accounts names a store that is none.".to_string()),
            Some(true) => {
                self.remove_store(id).await?;
                self.layout.remove(id)
            }
        }
    }

    /// [`Hub::release`], and the task that watches the client has ended when this returns: `abort` only asks for it, and the
    /// task holds a clone of the client (so its store's files are open) until the runtime has dropped it. The Matrix thread has
    /// one thread, so that happens at a turn that this wait gives.
    async fn release_and_wait(&self, id: &str) {
        self.chats.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
        let live = self.live().remove(id);
        if let Some(mut live) = live {
            live.watcher.abort();
            // the answer is "cancelled" (or the end of a task that was over already): either way its client is gone
            let _ = (&mut live.watcher).await;
        }
    }

    /// Remove the folder of an account's store (the files of the SDK, which Windows does not let go while one is open). The
    /// SDK's own tasks and the ones of the chat end at their next turn on this runtime, so the wait between the tries is a
    /// sleep of the runtime and not of the thread. A folder that is still there after the tries is noted for the next start
    /// ([`Layout::finish_pending_removals`]) and the error says so.
    pub(super) async fn remove_store(&self, id: &str) -> Result<(), String> {
        let mut last = None;
        for _ in 0..STORE_REMOVE_TRIES {
            match self.layout.try_remove_store(id) {
                Ok(()) => return Ok(()),
                Err(e) => last = Some(e),
            }
            tokio::time::sleep(STORE_REMOVE_WAIT).await;
        }
        let why = last.map(|e| e.to_string()).unwrap_or_default();
        let dir = self.layout.store_dir(id);
        Err(match self.layout.mark_store_for_removal(id) {
            Ok(()) => format!("the local data of the account could not be removed now ({}): {why}. Shale tries again when it starts next.", dir.display()),
            Err(noted) => format!("the local data of the account could not be removed ({}): {why}. It stays there until it is removed by hand ({noted}).", dir.display()),
        })
    }
}
