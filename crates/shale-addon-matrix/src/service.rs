//! The helper's answers to the host's chat requests (EXT-164 to EXT-169, EXT-171, EXT-172, EXT-176): the protocol on one side, the Matrix thread
//! ([`MatrixHandle`]) on the other. [`wire`] does the mapping of the types; this file does the bookkeeping that a request/answer protocol needs
//! of a thread that answers by events: which timelines are open (and open again when the client was built again), the batches of a timeline
//! ([`TimelineBuilder`]), who waits for which media file, the sign-in that is a step machine over `invoke`, and the ids of the host's accounts.
//!
//! Everything is told to the host through the [`Outbox`] of the SDK (re-exported by [`crate::server`]); nothing here reads or writes a file but the blobs of the exchange folder.

use crate::accounts::{self, Layout};
use crate::browser::Browser;
use crate::model::{ChatCommand, ChatUpdate, MediaKey, RoomDiff, RoomSummary, Tag, TimelineDiff, TimelineId};
use crate::net::{BoxFuture, Grants, Network, Redirect, Resolver, Route, SystemResolver};
use crate::records::HostRecords;
use crate::server::{request_async, request_now, Outbox};
use crate::sessions::{Handover, Session, Sessions};
use crate::wire;
use crate::{AccountInfo, Command, Config, Event, MatrixHandle, Services};
use serde_json::{json, Value};
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long a request waits for the Matrix thread's answer (a media file, the events of an archive page).
const ANSWER_WAIT: Duration = Duration::from_secs(120);
/// The folder of the exchange place that holds the files the host hands over (EXT-167, EXT-481): this add-on reads it.
pub const IN: &str = "in";
/// The folder of the exchange place that holds the files this add-on hands back.
pub const OUT: &str = "out";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn invalid(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(INVALID_PARAMS, e.to_string())
}

fn internal(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(INTERNAL_ERROR, e.to_string())
}

fn params<T: serde::de::DeserializeOwned + Validate>(v: &Value) -> Result<T, RpcError> {
    let p: T = serde_json::from_value(v.clone()).map_err(invalid)?;
    p.validate().map_err(invalid)?;
    Ok(p)
}

/// The host's ids of the accounts and the folder names this crate makes of them ([`accounts::local_id`]).
#[derive(Default)]
struct Ids {
    host_of: HashMap<String, String>,
}

impl Ids {
    fn local(&mut self, host: &str) -> String {
        let local = accounts::local_id(host);
        self.host_of.insert(local.clone(), host.to_string());
        local
    }

    fn host(&self, local: &str) -> String {
        self.host_of.get(local).cloned().unwrap_or_else(|| local.to_string())
    }

    /// Every account the host has named.
    fn hosts(&self) -> Vec<String> {
        let mut all: Vec<String> = self.host_of.values().cloned().collect();
        all.sort();
        all
    }
}

/// What a sign-in tells the request that drives it: the next step for the host, or the end.
enum FlowOut {
    Step(FlowStep),
    Done(Value),
    Failed(String),
}

/// The browser step of a sign-in as the protocol's step machine (EXT-168): [`Browser::open_and_give`] hands the host a step and waits for the
/// answer that the host's next `invoke` brings.
#[derive(Default)]
struct FlowBrowser {
    redirect: Mutex<Option<String>>,
    steps: Mutex<Option<Sender<FlowOut>>>,
    answer: Mutex<Option<tokio::sync::oneshot::Sender<FlowAnswer>>>,
}

impl Browser for FlowBrowser {
    fn redirect_uri(&self) -> Result<String, String> {
        lock(&self.redirect).clone().ok_or_else(|| "The host named no address for the browser's answer, so the sign-in cannot start.".to_string())
    }

    fn open_and_give<'a>(&'a self, url: String, give: RedirectGive, cancel: Arc<AtomicBool>, timeout: Duration) -> BoxFuture<'a, Result<RedirectAnswer, String>> {
        Box::pin(async move {
            let (tx, mut rx) = tokio::sync::oneshot::channel();
            *lock(&self.answer) = Some(tx);
            let steps = lock(&self.steps).clone().ok_or_else(|| "The sign-in has no one to ask.".to_string())?;
            steps.send(FlowOut::Step(FlowStep::OpenUrlAndGive { url, give: give.clone() })).map_err(|_| "The sign-in has no one to ask.".to_string())?;
            let started = Instant::now();
            let answer = loop {
                if cancel.load(Ordering::SeqCst) {
                    return Err("The sign-in was cancelled.".to_string());
                }
                if started.elapsed() > timeout {
                    return Err("The sign-in took too long and was given up. Try again.".to_string());
                }
                match tokio::time::timeout(Duration::from_millis(200), &mut rx).await {
                    Ok(Ok(answer)) => break answer,
                    Ok(Err(_)) => return Err("The sign-in was cancelled.".to_string()),
                    Err(_) => {}
                }
            };
            if !answer.confirmed {
                return Err("The sign-in was cancelled.".to_string());
            }
            RedirectAnswer::from_answer(&answer, &give).map_err(|e| e.to_string())
        })
    }
}

/// An account, a host and a port: what a question about a redirect is about.
type RedirectKey = (String, String, u16);

/// `net/allow` as the crate's [`Grants`] (EXT-172): the host checks the host with the broker's rules and extends the grant, or refuses.
struct HostGrants {
    out: Arc<Outbox>,
    ids: Arc<Mutex<Ids>>,
    /// the questions about redirects: by account, host and port
    redirects: Arc<Mutex<HashMap<RedirectKey, Asking>>>,
}

/// What the host said to a question about a redirect, or that none came yet.
enum Asking {
    Pending,
    Answered(Redirect),
}

impl HostGrants {
    fn ask(&self, account: &str, host: &str, port: u16) -> NetAllow {
        NetAllow::grant(&lock(&self.ids).host(account), host, port)
    }
}

fn refusal(host: &str, e: RpcError) -> String {
    if e.code == NET_ALLOW_REFUSED {
        e.message
    } else {
        format!("the host could not check {host}: {}", e.message)
    }
}

impl Grants for HostGrants {
    fn allow<'a>(&'a self, account: &'a str, host: &'a str, port: u16) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let ask = self.ask(account, host, port);
            ask.validate().map_err(|e| e.to_string())?;
            request_async(&self.out, NET_ALLOW, &ask).await.map(|_| ()).map_err(|e| refusal(host, e))
        })
    }

    /// A redirect to a host that is not on the list is a `net/allow` of the reason `redirect` (EXT-172): the host turns it into the question "Allow redirects to …".
    /// The request goes out and this returns [`Redirect::Asked`] at once; the answer is recorded when it comes, and the next call says it (and asks again after a no).
    /// Nothing waits.
    fn redirect(&self, account: &str, from: (&str, u16), host: &str, port: u16, with_body: bool) -> Redirect {
        let key = (account.to_string(), host.to_string(), port);
        {
            let mut asking = lock(&self.redirects);
            match asking.get(&key) {
                Some(Asking::Pending) => return Redirect::Asked,
                Some(Asking::Answered(answer)) => {
                    let answer = answer.clone();
                    asking.remove(&key);
                    return answer;
                }
                None => {}
            }
            asking.insert(key.clone(), Asking::Pending);
        }
        let mut ask = self.ask(account, host, port);
        ask = NetAllow::redirect(&ask.account, host, port, &format!("{}:{}", from.0, from.1), with_body);
        if let Err(e) = ask.validate() {
            lock(&self.redirects).remove(&key);
            return Redirect::Refused(e.to_string());
        }
        let (out, redirects) = (self.out.clone(), self.redirects.clone());
        tokio::spawn(async move {
            let answer = match request_async(&out, NET_ALLOW, &ask).await {
                Ok(value) => match serde_json::from_value::<NetAllowAnswer>(value) {
                    Ok(NetAllowAnswer { as_address: true }) => Redirect::AllowedAsAddress,
                    _ => Redirect::Allowed,
                },
                Err(e) => Redirect::Refused(refusal(&ask.host, e)),
            };
            lock(&redirects).insert(key, Asking::Answered(answer));
        });
        Redirect::Asked
    }
}

/// The events of an archive request and the ids that were not found.
type EventsAnswer = (Vec<crate::model::EventItem>, Vec<String>);

/// The bytes of a file, or why they could not be had.
type FileAnswer = Result<Vec<u8>, String>;

/// The IDs that are stored, or why the store could not be asked.
type StoredResult = Result<Vec<String>, String>;

/// Who waits for what the Matrix thread answers by an event.
#[derive(Default)]
struct Waiters {
    media: HashMap<(String, String), Vec<Sender<FileAnswer>>>,
    archive_file: HashMap<(String, String), Vec<Sender<FileAnswer>>>,
    events: HashMap<(String, String), Vec<Sender<EventsAnswer>>>,
    /// who waits for the answer of `chat/stored`, by account (EXT-414)
    stored: HashMap<(String, u64), Sender<StoredResult>>,
    /// The one question about the versions of a server that is under way (the `versions` action, EXT-182).
    versions: Option<Sender<Result<Vec<String>, String>>>,
    /// Who waits for the end of a removal, by account (CHAT-585).
    ended: HashMap<String, Sender<Result<(), String>>>,
}

/// How long `sign_out`, `forget` and `forgotten` wait for their work: less than the host waits for the answer.
const REMOVAL_WAIT: Duration = Duration::from_secs(55);

/// The sign-in that is under way (one at a time): the steps it tells and the answers it waits for.
struct Flow {
    steps: Receiver<FlowOut>,
}

/// What opening an account sends to the Matrix thread. Only a host that lists `chat-held` can ask about old messages; for another
/// nothing changes (EXT-500).
fn opening(negotiated: Option<Negotiated>, account: String) -> Vec<Command> {
    let ask = negotiated.is_some_and(|n| n.has(feature::CHAT_HELD)).then_some(Command::AskAboutWaiting);
    ask.into_iter().chain([Command::ChatStart { account }]).collect()
}

/// The service: one per helper.
pub struct Service {
    out: Arc<Outbox>,
    /// The host's store of the two lists (EXT-485).
    records: Arc<dyn crate::records::Records>,
    dir: PathBuf,
    /// The exchange place of the files (EXT-481); none when the host named none, then no file can be handed over.
    exchange: Option<PathBuf>,
    handle: Mutex<MatrixHandle>,
    sessions: Arc<Handover>,
    flow_browser: Arc<FlowBrowser>,
    ids: Arc<Mutex<Ids>>,
    builders: Mutex<HashMap<(String, TimelineId), TimelineBuilder>>,
    open: Mutex<HashSet<(String, TimelineId)>>,
    waiters: Mutex<Waiters>,
    /// the next number of a `chat/stored` request (EXT-414)
    stored_requests: AtomicU64,
    /// The rooms (by host account and room id; "" is the list itself) that the person was told were too big to be listed whole (EXT-309): told once, not at every list.
    told: Mutex<HashSet<(String, String)>>,
    flow: Mutex<Option<Flow>>,
    blobs: AtomicU64,
    stop: Arc<AtomicBool>,
    pump: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Service {
    /// Start the Matrix thread in the data folder `dir` and the pump that turns its events into the host's messages. `route` is how the
    /// helper reaches the servers ([`Route::Broker`] in the sandbox of Linux, EXT-173).
    pub fn start(out: Arc<Outbox>, dir: PathBuf, exchange: Option<PathBuf>, route: Route) -> Result<Arc<Service>, String> {
        Service::start_with(out, dir, exchange, route, Arc::new(SystemResolver { local: false }))
    }

    /// [`Service::start`] with the resolver of the direct route given: the program that runs the helper in process (Windows and macOS, EXT-178) gives its own checked one.
    pub fn start_with(out: Arc<Outbox>, dir: PathBuf, exchange: Option<PathBuf>, route: Route, resolver: Arc<dyn Resolver>) -> Result<Arc<Service>, String> {
        Service::start_configured(out, dir, exchange, route, resolver, Config::new)
    }

    /// [`Service::start_with`] with the Matrix thread's configuration made by `config` (a test's takes `http` to this computer).
    pub(crate) fn start_configured(out: Arc<Outbox>, dir: PathBuf, exchange: Option<PathBuf>, route: Route, resolver: Arc<dyn Resolver>, config: fn(PathBuf, Services) -> Config) -> Result<Arc<Service>, String> {
        let ids: Arc<Mutex<Ids>> = Arc::default();
        let (sink_out, sink_ids) = (out.clone(), ids.clone());
        // a request, not a notification: the host answers whether its keyring took the session (EXT-171)
        let sessions = Arc::new(Handover::new(Box::new(move |local, device, session| {
            let account = lock(&sink_ids).host(local);
            let answer = request_now(
                &sink_out,
                ACCOUNT_SESSION,
                AccountSession {
                    account,
                    device_id: device.map(str::to_string),
                    session: SessionSecret { access_token: ChatSecret::new(&session.tokens.access_token), refresh_token: session.tokens.refresh_token.as_deref().map(ChatSecret::new), store_key: ChatSecret::new(&session.store_key) },
                },
            );
            Box::pin(async move { answer.await.map(|_| ()).map_err(|e| e.message) })
        })));
        let grants = Arc::new(HostGrants { out: out.clone(), ids: ids.clone(), redirects: Arc::default() });
        let flow_browser = Arc::new(FlowBrowser::default());
        let services =
            Services { sessions: sessions.clone(), browser: flow_browser.clone(), net: Network::new(route, grants, resolver, exchange.as_ref().map_or_else(|| dir.clone(), |e| e.join(OUT))), records: Arc::new(HostRecords(out.clone())) };
        let (wake, woken) = channel::<()>();
        let config = config(dir.clone(), services);
        let records = config.services.records.clone();
        let handle = MatrixHandle::spawn(config, move || {
            let _ = wake.send(());
        })?;
        let service = Arc::new(Service {
            out,
            dir,
            records,
            exchange,
            handle: Mutex::new(handle),
            sessions,
            flow_browser,
            ids,
            builders: Mutex::new(HashMap::new()),
            open: Mutex::new(HashSet::new()),
            waiters: Mutex::new(Waiters::default()),
            stored_requests: AtomicU64::new(0),
            told: Mutex::new(HashSet::new()),
            flow: Mutex::new(None),
            blobs: AtomicU64::new(0),
            stop: Arc::new(AtomicBool::new(false)),
            pump: Mutex::new(None),
        });
        let pumping = Arc::downgrade(&service);
        let stop = service.stop.clone();
        let thread = std::thread::Builder::new()
            .name("shale-matrix-pump".into())
            .spawn(move || {
                // woken by each event; the timeout only lets the loop see that it is to stop
                while !stop.load(Ordering::SeqCst) {
                    let _ = woken.recv_timeout(Duration::from_millis(250));
                    let Some(service) = pumping.upgrade() else { break };
                    loop {
                        // the guard is let go before the event is handled: handling it may send a command
                        let next = lock(&service.handle).try_recv();
                        let Some(event) = next else { break };
                        service.on_event(event);
                    }
                }
            })
            .map_err(|e| format!("the helper's event pump did not start: {e}"))?;
        *lock(&service.pump) = Some(thread);
        Ok(service)
    }

    /// End the pump and the Matrix thread (the host closed the connection).
    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(pump) = lock(&self.pump).take() {
            let _ = pump.join();
        }
        // the program may end with a request still holding the service: the stores are closed here, not by its drop (EXT-491)
        lock(&self.handle).stop();
    }

    fn send(&self, command: Command) {
        lock(&self.handle).send(command);
    }

    fn local(&self, host: &str) -> String {
        lock(&self.ids).local(host)
    }

    fn host(&self, local: &str) -> String {
        lock(&self.ids).host(local)
    }

    // ------------------------------------------------------------------ the Matrix thread's events

    fn on_event(&self, event: Event) {
        match event {
            Event::Chat { account, update } => self.on_update(&account, *update),
            Event::SessionEnded { account, message } => self.out.notify(CHAT_UPDATE, ChatNotification { account: self.host(&account), notice: ChatNotice::Account { info: ended(&message) }, connection: None, send_id: None }),
            Event::SignedIn { account, restored: false } => self.flow_done(Ok(account_json(&account))),
            Event::Failed { command: AccountCommand::SignIn, message, .. } => self.flow_done(Err(message)),
            Event::ServerVersions { versions, .. } => self.versions_done(Ok(versions)),
            Event::Failed { command: AccountCommand::ServerVersions, message, .. } => self.versions_done(Err(message)),
            Event::SignInProgress { .. } | Event::SignedIn { .. } => {}
            Event::SignedOut { account } | Event::Forgotten { account } => {
                self.removal_done(&account.id, Ok(()));
            }
            Event::RemovalFinished { account } => {
                self.removal_done(&account, Ok(()));
            }
            Event::Failed { command: command @ (AccountCommand::SignOut | AccountCommand::ForgetLocally), account: Some(account), message } => {
                // (who waits for the answer is told there, everyone else by the notice)
                if !self.removal_done(&account, Err(message.clone())) {
                    self.failed(command, Some(&account), &message);
                }
            }
            Event::Failed { command, account, message } => self.failed(command, account.as_deref(), &message),
            Event::RestoreFailed { account, message } => self.out.notify(CHAT_UPDATE, ChatNotification { account: self.host(&account.id), notice: ChatNotice::Error { message }, connection: None, send_id: None }),
            Event::Accounts(_) | Event::WhoAmI { .. } | Event::MediaCacheCleared { .. } => {}
        }
    }

    /// A command that did not work, told to the account it was for. The host takes a notice only for an account it knows, so one of no account (the list of the
    /// accounts, the restore) is told to every account the host has named (#1604).
    fn failed(&self, command: AccountCommand, account: Option<&str>, why: &str) {
        let to = account.map_or_else(|| lock(&self.ids).hosts(), |a| vec![self.host(a)]);
        if to.is_empty() {
            tracing::warn!("{command} failed, with no account to tell: {why}");
        }
        for account in to {
            self.out.notify(CHAT_UPDATE, ChatNotification { account, notice: ChatNotice::Error { message: format!("{command}: {why}") }, connection: None, send_id: None });
        }
    }

    /// Answers who waits for the removal of `account`; whether someone did.
    fn removal_done(&self, account: &str, result: Result<(), String>) -> bool {
        lock(&self.waiters).ended.remove(account).is_some_and(|waiting| waiting.send(result).is_ok())
    }

    /// Sends a command that removes something and waits for its end: the host clears the keyring entries only after it (CHAT-585).
    fn removal(&self, account: String, command: Command) -> Result<Value, RpcError> {
        let (tx, rx) = channel();
        lock(&self.waiters).ended.insert(account, tx);
        self.send(command);
        let result = rx.recv_timeout(REMOVAL_WAIT).unwrap_or_else(|_| Err("the removal did not end in time".to_string()));
        result.map(|()| json!({})).map_err(|why| RpcError::new(INTERNAL_ERROR, why))
    }

    fn versions_done(&self, result: Result<Vec<String>, String>) {
        if let Some(waiting) = lock(&self.waiters).versions.take() {
            let _ = waiting.send(result);
        }
    }

    fn flow_done(&self, result: Result<Value, String>) {
        if let Some(steps) = lock(&self.flow_browser.steps).take() {
            let _ = steps.send(match result {
                Ok(account) => FlowOut::Done(account),
                Err(why) => FlowOut::Failed(why),
            });
        }
    }

    fn on_update(&self, local: &str, update: ChatUpdate) {
        let account = self.host(local);
        match update {
            ChatUpdate::Rooms(diffs) => {
                for diff in &diffs {
                    match diff {
                        RoomDiff::Reset(list) => self.send_room_list(&account, list),
                        RoomDiff::Upsert(_) => self.out.notify(CHAT_ROOMS, wire::rooms_diff_to_proto(&account, diff)),
                    }
                }
            }
            ChatUpdate::Timeline { id, diffs } => self.on_timeline(&account, local, id, diffs),
            ChatUpdate::Media { key, result } => deliver(&mut lock(&self.waiters).media, (local.to_string(), key.0), result),
            ChatUpdate::ArchiveFile { key, result } => deliver(&mut lock(&self.waiters).archive_file, (local.to_string(), key.0), result),
            ChatUpdate::ArchiveEvents { room, events, failed } => deliver(&mut lock(&self.waiters).events, (local.to_string(), room), (events, failed)),
            ChatUpdate::Stored { request, answer } => {
                if let Some(waiter) = lock(&self.waiters).stored.remove(&(local.to_string(), request)) {
                    let _ = waiter.send(answer);
                }
            }
            // the client was built again: the host's open timelines are asked for again, as the window would (CHAT-516)
            ChatUpdate::Restarted => {
                let open: Vec<TimelineId> = lock(&self.open).iter().filter(|(a, _)| a == local).map(|(_, t)| t.clone()).collect();
                for id in open {
                    self.send(Command::Chat { account: local.to_string(), command: open_command(&id), tag: Tag::default() });
                }
            }
            // what became of a command of the host: the number it came with goes back on the notice, unchanged (#1532)
            ChatUpdate::Outcome { tag, update } => {
                if let Some(notice) = wire::notice_of(&update) {
                    self.out.notify(CHAT_UPDATE, ChatNotification { account, notice, connection: tag.connection, send_id: tag.send_id });
                }
            }
            other => {
                if let Some(notice) = wire::notice_of(&other) {
                    self.out.notify(CHAT_UPDATE, ChatNotification { account, notice, connection: None, send_id: None });
                }
            }
        }
    }

    /// A whole room list: one message when it fits in a line, else its parts in order (EXT-309). A room that had to be listed with fewer children, and rooms
    /// left out of a list that is far bigger than any account's, are told to the person once in words, after the list.
    fn send_room_list(&self, account: &str, list: &[RoomSummary]) {
        let sent = wire::rooms_reset_to_proto(account, list);
        for message in sent.messages {
            self.out.notify(CHAT_ROOMS, message);
        }
        let mut told = lock(&self.told);
        let mut words = Vec::new();
        for (id, name) in sent.shortened {
            if told.insert((account.to_string(), id)) {
                words.push(format!("The space {name} names more rooms than fit in one message to Shale, so Shale shows only some of them."));
            }
        }
        if sent.left_out > 0 && told.insert((account.to_string(), String::new())) {
            words.push(format!("This account has more rooms than Shale can list: {} of them are not shown.", sent.left_out));
        }
        drop(told);
        for message in words {
            self.out.notify(CHAT_UPDATE, ChatNotification { account: account.to_string(), notice: ChatNotice::Error { message }, connection: None, send_id: None });
        }
    }

    /// The diffs of a timeline by position as one `changes` batch (EXT-164): the builder knows the order and turns a local echo that gets its
    /// event id into one delete and one insert.
    fn on_timeline(&self, account: &str, local: &str, id: TimelineId, diffs: Vec<TimelineDiff>) {
        let key = (local.to_string(), id.clone());
        let mut builders = lock(&self.builders);
        let builder = builders.entry(key).or_insert_with(|| TimelineBuilder::new(account, &wire::timeline_to_proto(&id)));
        let protos = |items: &[crate::model::EventItem]| items.iter().map(wire::event_to_proto).collect::<Vec<_>>();
        for diff in diffs {
            let outcome = match diff {
                TimelineDiff::Reset(items) => {
                    builder.reset(&protos(&items));
                    Ok(())
                }
                TimelineDiff::Append(items) => {
                    builder.append(&protos(&items));
                    Ok(())
                }
                TimelineDiff::Prepend(items) => {
                    builder.prepend(&protos(&items));
                    Ok(())
                }
                TimelineDiff::Insert { index, item } => {
                    builder.insert(index, &wire::event_to_proto(&item));
                    Ok(())
                }
                TimelineDiff::Set { index, item } => builder.set(index, &wire::event_to_proto(&item)),
                TimelineDiff::Remove { index } => builder.remove(index),
            };
            if let Err(message) = outcome {
                // a position the builder does not hold: the host's copy cannot be trusted, so it is asked for again from the start
                self.out
                    .notify(CHAT_UPDATE, ChatNotification { account: account.to_string(), notice: ChatNotice::Error { message: format!("A timeline went out of step ({message}); it is opened again.") }, connection: None, send_id: None });
                builders.remove(&(local.to_string(), id.clone()));
                drop(builders);
                self.send(Command::Chat { account: local.to_string(), command: open_command(&id), tag: Tag::default() });
                return;
            }
        }
        if builder.is_empty() {
            return;
        }
        let changes = builder.finish();
        match check_timeline_changes(&changes) {
            Ok(()) => self.out.notify(methods::CHANGES, changes),
            Err(e) => self.out.notify(CHAT_UPDATE, ChatNotification { account: account.to_string(), notice: ChatNotice::Error { message: format!("A timeline batch was not sent: {e}") }, connection: None, send_id: None }),
        }
    }

    // ------------------------------------------------------------------ requests

    /// The answer to a request of the host, or `None` for a method that is not the service's.
    pub fn handle(&self, method: &str, p: &Value) -> Option<Result<Value, RpcError>> {
        Some(match method {
            ACCOUNT_OPEN => self.account_open(p),
            ACCOUNT_CLOSE => self.account_close(p),
            CHAT_OPEN => self.chat_open(p),
            CHAT_CLOSE => self.chat_close(p),
            CHAT_PAGINATE => self.chat_paginate(p),
            CHAT_COMMAND => self.chat_command(p),
            CHAT_TRUST => self.chat_trust(p),
            CHAT_FETCH_MEDIA => self.fetch(p, false),
            CHAT_ARCHIVE_FILE => self.fetch(p, true),
            CHAT_ARCHIVE_REFRESH => self.archive(p, false),
            CHAT_ARCHIVE_CATCH_UP => self.archive(p, true),
            CHAT_STORED => self.stored(p),
            methods::INVOKE => self.invoke(p),
            methods::USAGE => self.usage(),
            methods::USAGE_CLEAR => self.usage_clear(p),
            _ => return None,
        })
    }

    fn ack() -> Result<Value, RpcError> {
        serde_json::to_value(ChatAck {}).map_err(internal)
    }

    fn account_open(&self, p: &Value) -> Result<Value, RpcError> {
        let open: AccountOpen = params(p)?;
        let local = self.local(&open.account);
        let layout = Layout::new(self.dir.clone(), self.records.clone());
        if layout.find(&local).map_err(internal)?.is_none() {
            return Err(invalid("this account is not known here: sign in again"));
        }
        if let Some(secret) = open.session {
            let tokens = matrix_sdk::SessionTokens { access_token: secret.access_token.expose().to_string(), refresh_token: secret.refresh_token.as_ref().map(|t| t.expose().to_string()) };
            self.sessions.put(&local, Session { tokens, store_key: secret.store_key.expose().to_string() });
        }
        for command in opening(self.out.negotiated(), local) {
            self.send(command);
        }
        Self::ack()
    }

    fn account_close(&self, p: &Value) -> Result<Value, RpcError> {
        let close: AccountClose = params(p)?;
        let local = self.local(&close.account);
        lock(&self.open).retain(|(a, _)| *a != local);
        lock(&self.builders).retain(|(a, _), _| *a != local);
        self.send(Command::ChatStop { account: local.clone() });
        self.sessions.clear(&local);
        Self::ack()
    }

    fn chat_open(&self, p: &Value) -> Result<Value, RpcError> {
        let open: ChatOpen = params(p)?;
        let (local, id) = (self.local(&open.account), wire::timeline_from_proto(&open.timeline));
        lock(&self.open).insert((local.clone(), id.clone()));
        // a fresh builder: the first batch is a reset
        lock(&self.builders).remove(&(local.clone(), id.clone()));
        self.send(Command::Chat { account: local, command: open_command(&id), tag: Tag::default() });
        serde_json::to_value(ChatTimelineState { collection: open.timeline.collection_id(), pagination: ChatPagination::Idle }).map_err(internal)
    }

    fn chat_close(&self, p: &Value) -> Result<Value, RpcError> {
        let close: ChatClose = params(p)?;
        let (local, id) = (self.local(&close.account), wire::timeline_from_proto(&close.timeline));
        lock(&self.open).remove(&(local.clone(), id.clone()));
        lock(&self.builders).remove(&(local.clone(), id.clone()));
        self.send(Command::Chat { account: local, command: ChatCommand::CloseTimeline(id), tag: Tag::default() });
        Self::ack()
    }

    fn chat_paginate(&self, p: &Value) -> Result<Value, RpcError> {
        let page: ChatPaginate = params(p)?;
        self.send(Command::Chat { account: self.local(&page.account), command: ChatCommand::Paginate(wire::timeline_from_proto(&page.timeline)), tag: Tag::default() });
        // the pagination state is part of the answer (EXT-164): the page is being loaded; where it ends (more to ask, or the start of the room) the helper tells by a notice
        serde_json::to_value(ChatTimelineState { collection: page.timeline.collection_id(), pagination: ChatPagination::Loading }).map_err(internal)
    }

    fn chat_command(&self, p: &Value) -> Result<Value, RpcError> {
        let c: ChatCommandParams = params(p)?;
        let local = self.local(&c.account);
        if let Some(policy) = wire::policy_from_proto(&c.command) {
            self.send(Command::SetPolicy(policy));
            return Self::ack();
        }
        let command = wire::command_from_proto(&c.command, &|blob| self.read_blob(blob)).map_err(invalid)?;
        self.send(Command::Chat { account: local, command, tag: Tag { connection: c.connection, send_id: c.send_id.clone() } });
        Self::ack()
    }

    fn chat_trust(&self, p: &Value) -> Result<Value, RpcError> {
        let t: ChatTrustParams = params(p)?;
        let command = ChatCommand::Trust(wire::trust_cmd_from_proto(&t.command).map_err(invalid)?);
        self.send(Command::Chat { account: self.local(&t.account), command, tag: Tag::default() });
        Self::ack()
    }

    /// `chat/fetch_media` and `chat/archive_file` (EXT-167): the bytes go to a blob of the spool and the answer is its handle; the cap `max` is checked.
    fn fetch(&self, p: &Value, archive: bool) -> Result<Value, RpcError> {
        let ask: ChatFetchMedia = params(p)?;
        let (local, key) = (self.local(&ask.account), MediaKey(ask.key.clone()));
        let (tx, rx) = channel();
        {
            let mut waiters = lock(&self.waiters);
            let map = if archive { &mut waiters.archive_file } else { &mut waiters.media };
            map.entry((local.clone(), ask.key.clone())).or_default().push(tx);
        }
        let command = if archive { ChatCommand::ArchiveFile(key, ask.max) } else { ChatCommand::FetchMedia(key) };
        self.send(Command::Chat { account: local, command, tag: Tag::default() });
        let bytes = rx.recv_timeout(ANSWER_WAIT).map_err(|_| internal("the file did not come in time"))?.map_err(internal)?;
        if bytes.len() as u64 > ask.max {
            return Err(internal("the file is bigger than the most the host asked for"));
        }
        let answer = ChatMediaBlob { blob: self.write_blob(&bytes).map_err(internal)? };
        serde_json::to_value(answer).map_err(internal)
    }

    /// `chat/archive_refresh` and `chat/archive_catch_up` (EXT-169): the events as the server has them now.
    fn archive(&self, p: &Value, catch_up: bool) -> Result<Value, RpcError> {
        let (account, room, command) = if catch_up {
            let c: ChatArchiveCatchUp = params(p)?;
            (c.account, c.room.clone(), ChatCommand::ArchiveCatchUp { room: c.room, anchors: Arc::new(c.anchors.into_iter().collect()), limit: c.limit as usize })
        } else {
            let r: ChatArchiveRefresh = params(p)?;
            (r.account, r.room.clone(), ChatCommand::ArchiveRefresh { room: r.room, events: r.events })
        };
        let local = self.local(&account);
        let (tx, rx) = channel();
        lock(&self.waiters).events.entry((local.clone(), room.clone())).or_default().push(tx);
        self.send(Command::Chat { account: local, command, tag: Tag::default() });
        let (events, failed) = rx.recv_timeout(ANSWER_WAIT).map_err(|_| internal("the archive's events did not come in time"))?;
        let answer = ChatArchiveEvents { room, events: events.iter().map(wire::event_to_proto).collect(), failed };
        answer.validate().map_err(internal)?;
        serde_json::to_value(answer).map_err(internal)
    }

    /// `chat/stored` (EXT-414, #1545): which of the asked IDs the account's own store knows, and the IDs the host has settled are dropped. Reads the local store only, so it
    /// needs neither the server nor an up-to-date room; the chat of the account has to be running (else the answer is an error, which the host reads as "not known").
    fn stored(&self, p: &Value) -> Result<Value, RpcError> {
        let ask: ChatStored = params(p)?;
        let local = self.local(&ask.account);
        let (tx, rx) = channel();
        let request = self.stored_requests.fetch_add(1, Ordering::Relaxed);
        lock(&self.waiters).stored.insert((local.clone(), request), tx);
        self.send(Command::Chat { account: local.clone(), command: ChatCommand::Stored { request, ask: ask.ask.clone(), forget: ask.forget }, tag: Tag::default() });
        let answered = rx.recv_timeout(ANSWER_WAIT);
        if answered.is_err() {
            // a request that timed out takes its waiter out
            lock(&self.waiters).stored.remove(&(local, request));
        }
        let known = answered.map_err(|_| internal("the store did not answer in time"))?.map_err(internal)?;
        // only what was asked can be answered
        let answer = ChatStoredAnswer { stored: known.into_iter().filter(|i| ask.ask.contains(i)).collect() };
        answer.validate().map_err(internal)?;
        serde_json::to_value(answer).map_err(internal)
    }

    // ------------------------------------------------------------------ the spool (EXT-167)

    /// The folder `side` of the exchange place the host named.
    fn exchange(&self, side: &str) -> Result<PathBuf, String> {
        self.exchange.as_ref().map(|home| home.join(side)).ok_or_else(|| "the host named no exchange folder".to_string())
    }

    /// Put bytes in a new file of the spool and say its handle: the path is relative to the spool, its size and SHA-256.
    fn write_blob(&self, bytes: &[u8]) -> Result<BlobHandle, String> {
        use sha2::{Digest, Sha256};
        let spool = self.exchange(OUT)?;
        crate::files::ensure_private_dir(&spool).map_err(|e| format!("the spool could not be made: {e}"))?;
        let name = format!("m{}-{}", std::process::id(), self.blobs.fetch_add(1, Ordering::SeqCst));
        crate::files::write_atomic_private(&spool.join(&name), bytes).map_err(|e| format!("the file could not be put in the spool: {e}"))?;
        Ok(BlobHandle { path: name, size: bytes.len() as u64, sha256: crate::files::hex(&Sha256::digest(bytes)) })
    }

    /// The bytes of a blob the host put in the spool, checked against its size and SHA-256.
    fn read_blob(&self, blob: &BlobHandle) -> Result<Vec<u8>, String> {
        use sha2::{Digest, Sha256};
        blob.validate().map_err(|e| e.to_string())?;
        let bytes = shale_fsio::read(self.exchange(IN)?.join(&blob.path)).map_err(|e| format!("the file of the spool could not be read: {e}"))?;
        if bytes.len() as u64 != blob.size || crate::files::hex(&Sha256::digest(&bytes)) != blob.sha256 {
            return Err("the file of the spool is not the one that was named".to_string());
        }
        Ok(bytes)
    }

    // ------------------------------------------------------------------ invoke: the sign-in and the account actions

    fn invoke(&self, p: &Value) -> Result<Value, RpcError> {
        let invoke: InvokeParams = serde_json::from_value(p.clone()).map_err(invalid)?;
        let local = self.local(&invoke.account);
        match invoke.action.as_str() {
            "sign_in" => self.sign_in(&invoke),
            "sign_out" => self.removal(local.clone(), Command::SignOut { account: local }),
            "forget" => self.removal(local.clone(), Command::ForgetLocally { account: local }),
            // the host has cleared the keyring entries of a removed account (CHAT-585)
            "forgotten" => self.removal(local.clone(), Command::FinishRemoval { account: local }),
            // the Matrix versions a server speaks (`shale matrix-versions`, CHAT-006, EXT-182): the add-on asks the server and the answer is the list
            "versions" => {
                let server = invoke.params.get("server").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).ok_or_else(|| invalid("no server is named"))?.to_string();
                let (tx, rx) = channel();
                if lock(&self.waiters).versions.replace(tx).is_some() {
                    return Err(invalid("another question about the versions of a server is under way"));
                }
                self.send(Command::ServerVersions { server, account: Some(local) });
                let answer = rx.recv_timeout(Duration::from_secs(60)).unwrap_or_else(|_| Err("the server did not answer in time".to_string()));
                lock(&self.waiters).versions = None;
                answer.map(|versions| json!({"versions": versions})).map_err(|why| RpcError::new(INTERNAL_ERROR, why))
            }
            other => Err(invalid(format!("{other:?} is not an action of this add-on"))),
        }
    }

    /// The sign-in as steps over `invoke` (EXT-012, EXT-168): the first call starts it (the account's `server` and `legacy`, and the host's
    /// `redirect_uri`) and answers with the first step; a call with the host's `answer` goes on. Each call answers with the next step: the browser step,
    /// `done` with the account, or `failed`.
    fn sign_in(&self, invoke: &InvokeParams) -> Result<Value, RpcError> {
        let answer = invoke.params.get("answer").cloned();
        match answer {
            Some(answer) => {
                let answer: FlowAnswer = serde_json::from_value(answer).map_err(invalid)?;
                let waiting = lock(&self.flow_browser.answer).take().ok_or_else(|| invalid("no sign-in waits for an answer"))?;
                let _ = waiting.send(answer);
            }
            None => {
                let value = |name: &str| invoke.record.as_ref().and_then(|r| r.values.get(name)).or_else(|| invoke.params.get(name));
                let target = value("server").and_then(Value::as_str).filter(|t| !t.trim().is_empty()).ok_or_else(|| invalid("the account names no server or user ID"))?.to_string();
                let legacy = value("legacy").and_then(Value::as_bool).unwrap_or(false);
                *lock(&self.flow_browser.redirect) = invoke.params.get("redirect_uri").and_then(Value::as_str).map(str::to_string);
                let (steps, next) = channel();
                if lock(&self.flow_browser.steps).replace(steps).is_some() {
                    return Err(invalid("A sign-in is already waiting for the browser. Finish or cancel it first."));
                }
                *lock(&self.flow) = Some(Flow { steps: next });
                self.send(Command::SignIn { account: Some(invoke.account.clone()), target, legacy });
            }
        }
        let flow = lock(&self.flow).take().ok_or_else(|| invalid("no sign-in is under way"))?;
        let next = flow.steps.recv_timeout(Duration::from_secs(600)).unwrap_or_else(|_| FlowOut::Failed("The sign-in took too long and was given up. Try again.".to_string()));
        let (value, over) = match next {
            FlowOut::Step(step) => (serde_json::to_value(step).map_err(internal)?, false),
            FlowOut::Done(account) => {
                let mut v = serde_json::to_value(FlowStep::Done).map_err(internal)?;
                v["account"] = account;
                (v, true)
            }
            FlowOut::Failed(reason) => (serde_json::to_value(FlowStep::Failed { reason }).map_err(internal)?, true),
        };
        if !over {
            *lock(&self.flow) = Some(flow);
        }
        Ok(value)
    }

    // ------------------------------------------------------------------ usage (EXT-175)

    /// The sizes of the accounts' stores, one entry each; the media cache is cleared with `usage/clear` of the same id.
    fn usage(&self) -> Result<Value, RpcError> {
        let layout = Layout::new(self.dir.clone(), self.records.clone());
        let records = layout.accounts().map_err(internal)?;
        let usage: Vec<Usage> = records.iter().map(|r| Usage { id: r.id.clone(), label: format!("Matrix: {}", r.user_id), bytes: dir_bytes(&layout.store_dir(&r.id)), retention: false }).collect();
        serde_json::to_value(usage).map_err(internal)
    }

    fn usage_clear(&self, p: &Value) -> Result<Value, RpcError> {
        let clear: UsageClear = serde_json::from_value(p.clone()).map_err(invalid)?;
        self.send(Command::ClearMediaCache { account: clear.id });
        Ok(json!({}))
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn open_command(id: &TimelineId) -> ChatCommand {
    match &id.thread {
        None => ChatCommand::OpenRoom { room: id.room.clone() },
        Some(root) => ChatCommand::OpenThread { room: id.room.clone(), root: root.clone() },
    }
}

/// Tell every waiter of `key` the answer (each gets a copy); the key is free again.
fn deliver<K: std::hash::Hash + Eq, V: Clone>(map: &mut HashMap<K, Vec<Sender<V>>>, key: K, value: V) {
    for waiter in map.remove(&key).unwrap_or_default() {
        let _ = waiter.send(value.clone());
    }
}

fn account_json(a: &AccountInfo) -> Value {
    json!({"id": a.id, "user_id": a.user_id, "device_id": a.device_id, "homeserver": a.homeserver, "oauth": a.oauth})
}

/// The account state that says the server ended the session: the host shows it as needing a sign-in.
fn ended(message: &str) -> ChatAccountInfo {
    ChatAccountInfo { display_name: String::new(), avatar: None, sync: ChatSync::Error { message: message.to_string() }, trust: ChatTrustState::Unverified, backup: ChatBackup::Unknown }
}

/// The bytes in a folder (the SDK's store of one account), 0 for one that is not there.
fn dir_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .filter_map(Result::ok)
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => dir_bytes(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
