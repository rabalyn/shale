//! The [`Host`]: runs one extension over a [`Launcher`], supervises it (EXT-002) and checks every message it sends
//! (EXT-005). The UI thread holds the `Host` and only ever sends a command on a channel or reads a shared value; one
//! supervisor thread owns the link, a reader thread per link reads the extension's lines, and a writer thread per link
//! writes ours, so a slow or hung extension blocks none of them but its own two. The waker (as in `chat/`) is called
//! when there is something to read.

use super::check::{admit_features, check, check_build, check_hello, refusal, Checked, Incoming};
use super::launch::{Launcher, Link};
use super::net::NetService;
use super::services::binding::Asked;
use super::services::ServiceHandler;
use super::supervise::{idle_expired, Next, Restarts, Timing};
use crate::chat::Waker;
use serde_json::Value;
use shale_source_protocol::framing::{message_line, FrameError, Id, LineError, Message, RpcError, ANSWER_MISSING, INTERNAL_ERROR, MAX_LINE, MESSAGE_TOO_LONG, METHOD_NOT_FOUND};
use shale_source_protocol::transport::Endpoint;
use shale_source_protocol::{feature, methods, negotiate, Hello, Negotiated, ProtocolVersion};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{self, Write};
use std::process::Child;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

/// The most checked notifications that wait to be read; more are dropped and counted (a flood is not trusted).
const MAX_INCOMING: usize = 10_000;
/// The messages between the threads that wait: a flooding extension waits for the supervisor, not the other way.
const INBOX: usize = 1024;

/// An answer of the host to a request of an extension that took this long is written to the log, with the method (EXT-055), so a sync that
/// seems to hang names the call it waited for.
pub(crate) const SLOW_ANSWER: Duration = Duration::from_secs(10);

/// The log line for a request of `method` that the host answered after `took`; none when that was quick (no account, URL or text in it).
pub(crate) fn slow_answer(method: &str, took: Duration) -> Option<String> {
    (took >= SLOW_ANSWER).then(|| format!("the host took {} s to answer {method} of an add-on", took.as_secs()))
}

/// The params of a request as the add-on may be sent them: an optional field of a feature that the add-on did not negotiate is left out, so an
/// add-on that does not know it gets the call it always got (EXT-004, EXT-289). Today the `pending` of `sync` (feature `sync-pending`).
pub(crate) fn for_negotiated(method: &str, mut params: Value, negotiated: Option<&Negotiated>) -> Value {
    if method == methods::SYNC && !negotiated.is_some_and(|n| n.has(feature::SYNC_PENDING)) {
        if let Some(object) = params.as_object_mut() {
            object.remove("pending");
        }
    }
    params
}

/// The protocol versions the host lists: 1.0 always, and 1.1 and 1.2 beside it when it offers a feature of the chat additions (EXT-162), which count only
/// when both sides negotiated 1.2 (`ChatSupport::of`), and 1.3 as well when it offers the forge (EXT-300, `ForgeSupport::of`). An add-on that has none of them
/// negotiates exactly what it did before, and a 1.2 peer keeps working with a host that lists 1.3 (the highest version both list is agreed).
fn versions_for(features: &[String]) -> Vec<ProtocolVersion> {
    let forge = features.iter().any(|f| feature::V1_3.contains(&f.as_str()));
    let chat = forge || features.iter().any(|f| feature::V1_2.contains(&f.as_str()));
    let mut versions = vec![ProtocolVersion::CURRENT];
    if chat {
        versions.extend([ProtocolVersion::new(1, 1), ProtocolVersion::V1_2]);
    }
    if forge {
        versions.push(ProtocolVersion::V1_3);
    }
    versions
}

pub struct Config {
    /// The extension's id; its `hello` must say the same.
    pub id: String,
    /// The features the host offers. An experimental one (`x-`) is offered only when `allow_experimental` (EXT-007).
    pub features: Vec<String>,
    /// Whether `x-` features are admitted. `Config::new` sets it to false (the installed-package case); the caller
    /// sets it to true only for a development build: the app's add-on state passes `cfg!(debug_assertions)` (EXT-086).
    pub allow_experimental: bool,
    pub timing: Timing,
    pub waker: Waker,
    /// Answers the extension's requests for the host's services (EXT-055); none: every one is refused.
    pub services: Option<Arc<dyn ServiceHandler>>,
    /// The connection service that answers `net/connect` and `http/request` (EXT-062); without it they get an error value.
    pub net: Option<Arc<NetService>>,
}

impl Config {
    pub fn new(id: &str, waker: Waker) -> Config {
        Config { id: id.to_string(), features: Vec::new(), allow_experimental: false, timing: Timing::default(), waker, services: None, net: None }
    }

    /// The `ssp/hello` the host sends with this configuration: the versions its features need and the features it admits.
    pub fn hello(&self) -> Hello {
        Hello { features: admit_features(self.features.clone(), self.allow_experimental), ..Hello::new(versions_for(&self.features), &[]) }
    }
}

/// Where the extension is, for the UI (the banner of a crash loop, EXT-002).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Not started yet, or stopped for being idle; the next request starts it.
    Stopped,
    /// Started, the `hello` is not answered yet.
    Starting,
    Running,
    /// It died; it is started again after a backoff. `attempt` counts the failures of the window.
    Restarting {
        attempt: usize,
    },
    /// Too many failures in the window: it stays stopped until [`Host::retry`]. The UI shows a banner.
    CrashLoop,
    /// It was started but is not what was expected (another id, no common protocol major); it is not started again.
    Refused(String),
}

/// The answer to a request. The UI thread does not wait for it: a worker thread does, and the waker says when the
/// notifications are there to drain.
pub struct Pending(Receiver<Result<Value, RpcError>>);

/// The request never went to the add-on: it is certain that the add-on did nothing with it.
fn stopped() -> RpcError {
    RpcError::new(INTERNAL_ERROR, "the add-on stopped")
}

/// The request was handed to the link's writer (or its answer's sender is gone) and has no answer: it is **not known** whether the add-on took it (#1541, EXT-325).
fn unanswered() -> RpcError {
    RpcError::new(ANSWER_MISSING, "the add-on stopped before it answered")
}

impl Pending {
    /// An answer that comes later: the sender is given to whoever answers (the chat link queues a request for a helper that is not running yet, EXT-170).
    pub fn channel() -> (Sender<Result<Value, RpcError>>, Pending) {
        let (reply, answer) = channel();
        (reply, Pending(answer))
    }

    /// Waits for the answer (for a worker thread or a test, not for the UI).
    pub fn wait(&self, timeout: Duration) -> Option<Result<Value, RpcError>> {
        match self.0.recv_timeout(timeout) {
            Ok(r) => Some(r),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(Err(unanswered())),
        }
    }
}

struct Shared {
    status: Mutex<Status>,
    negotiated: Mutex<Option<Negotiated>>,
    accounts: Mutex<HashSet<String>>,
    incoming: Mutex<VecDeque<Incoming>>,
    /// The accounts a `chat/rooms` message of was dropped (refused by the checks or for a full queue), until [`Host::take_dropped_rooms`] (EXT-309).
    lost_rooms: Mutex<HashSet<String>>,
    dropped: AtomicU64,
    starts: AtomicU64,
    wake: Waker,
}

/// The account of a `chat/rooms` notification that the host knows (a room list or an upsert); none for anything else, or an account that cannot be read or is unknown.
fn rooms_account(message: &Message, accounts: &HashSet<String>) -> Option<String> {
    let Message::Notification(n) = message else { return None };
    if n.method != shale_source_protocol::CHAT_ROOMS {
        return None;
    }
    n.params.get("account").and_then(Value::as_str).filter(|a| accounts.contains(*a)).map(str::to_string)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A handle that sends requests to one extension from any thread (a worker that clears a cache, EXT-016), where the [`Host`]
/// stays with the UI thread. It does not keep the extension running: once the host is dropped a request is answered with an
/// error.
#[derive(Clone)]
pub struct Requester {
    tx: SyncSender<Input>,
    /// The services of the extension (EXT-411): weak, so a handle that is kept somewhere does not keep the services of a stopped extension alive.
    services: Option<Weak<dyn ServiceHandler>>,
}

impl Requester {
    /// Sends a request; the extension is started first when it is not running. The answer is in the [`Pending`].
    pub fn request(&self, method: &str, params: Value) -> Pending {
        let (reply, answer) = channel();
        self.request_into(method, params, reply);
        Pending(answer)
    }

    /// Sends a request whose answer goes to `reply` (a request that was queued while the extension was not there, see [`Pending::channel`]). Every request is
    /// made here: the services are asked to remember it (EXT-411) before it leaves, and what they keep goes with the reply until it has been answered.
    pub fn request_into(&self, method: &str, params: Value, reply: Sender<Result<Value, RpcError>>) {
        let held = self.services.as_ref().and_then(Weak::upgrade).and_then(|services| services.asked(method, &params));
        // (when the host is gone the send fails and the input is dropped with its guard)
        let _ = self.tx.send(Input::Request { method: method.to_string(), params, reply: Reply { to: reply, held } });
    }
}

/// A handle to one extension. Dropping it stops the extension.
pub struct Host {
    shared: Arc<Shared>,
    tx: SyncSender<Input>,
    services: Option<Weak<dyn ServiceHandler>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Host {
    /// Nothing is started: the extension starts with [`Host::ensure_started`] or the first [`Host::request`]
    /// (EXT-002, lazy).
    pub fn new(config: Config, launcher: Box<dyn Launcher>) -> io::Result<Host> {
        let services = config.services.as_ref().map(Arc::downgrade);
        let shared = Arc::new(Shared {
            status: Mutex::new(Status::Stopped),
            negotiated: Mutex::new(None),
            accounts: Mutex::new(HashSet::new()),
            incoming: Mutex::new(VecDeque::new()),
            lost_rooms: Mutex::new(HashSet::new()),
            dropped: AtomicU64::new(0),
            starts: AtomicU64::new(0),
            wake: config.waker.clone(),
        });
        let (tx, rx) = sync_channel(INBOX);
        let ours = config.hello();
        let supervisor = Supervisor {
            cfg: config,
            ours,
            launcher,
            shared: Arc::clone(&shared),
            rx,
            tx: tx.clone(),
            link: None,
            gen: 0,
            phase: Phase::Stopped,
            restarts: Restarts::default(),
            next_id: 1,
            pending: HashMap::new(),
            queued: Vec::new(),
            last_activity: Instant::now(),
            ping: None,
            next_ping: Instant::now(),
            long_lived: false,
        };
        let thread = std::thread::Builder::new().name("extension-host".into()).spawn(move || supervisor.run())?;
        Ok(Host { shared, tx, services, thread: Some(thread) })
    }

    /// Starts the extension if it is not running (EXT-002); it does not wait for it.
    pub fn ensure_started(&self) {
        let _ = self.tx.send(Input::Start);
    }

    /// Sends a request; the extension is started first when it is not running. The answer is in the [`Pending`].
    pub fn request(&self, method: &str, params: Value) -> Pending {
        self.requester().request(method, params)
    }

    /// A handle that sends requests from another thread.
    pub fn requester(&self) -> Requester {
        Requester { tx: self.tx.clone(), services: self.services.clone() }
    }

    pub fn status(&self) -> Status {
        lock(&self.shared.status).clone()
    }

    /// How many incoming messages were dropped (EXT-005): a line that was not a message, a message that failed the
    /// checks, an answer to nothing.
    /// Built for tests only until a feature of the app needs it (EXT-001).
    #[cfg(test)]
    pub fn dropped(&self) -> u64 {
        self.shared.dropped.load(Ordering::Relaxed)
    }

    /// How many times the extension was started; the restarts are one less. A chat source tells a restart by it, however quick (EXT-170).
    pub fn starts(&self) -> u64 {
        self.shared.starts.load(Ordering::Relaxed)
    }

    /// What the last `hello` agreed on (the experimental features only in a development build, EXT-007); `None`
    /// while the extension is not running.
    pub fn negotiated(&self) -> Option<Negotiated> {
        lock(&self.shared.negotiated).clone()
    }

    /// An account the extension owns, as the host knows it (it listed it, or the person added it): messages that
    /// name another account are dropped (EXT-005). The accounts of a chat add-on (the person's Matrix accounts, which are not accounts of Settings → Add-ons)
    /// are added one by one with this; [`Host::set_accounts`] makes the whole set for the others.
    pub fn allow_account(&self, id: &str) {
        lock(&self.shared.accounts).insert(id.to_string());
    }

    /// The accounts the extension has now, exactly these (EXT-104): the ones the person made in Settings → Add-ons. A
    /// message that names another account is dropped (EXT-005), so an account that was removed is no longer one.
    pub fn set_accounts(&self, ids: HashSet<String>) {
        *lock(&self.shared.accounts) = ids;
    }

    /// The notifications that passed the checks since the last call, in order.
    pub fn drain(&self) -> Vec<Incoming> {
        lock(&self.shared.incoming).drain(..).collect()
    }

    /// The accounts a `chat/rooms` message was dropped for since the last call (refused by the checks, or the queue was full): the room list the person sees may be out of
    /// date, and a list in parts that lost a part is not whole (EXT-309). Only accounts the host knows are in it (EXT-005), so it is as small as the accounts are.
    pub fn take_dropped_rooms(&self) -> HashSet<String> {
        std::mem::take(&mut *lock(&self.shared.lost_rooms))
    }

    /// An extension that holds a long-lived connection (a chat sync) is not stopped for being idle.
    pub fn set_long_lived(&self, on: bool) {
        let _ = self.tx.send(Input::LongLived(on));
    }

    /// The person retries after a crash loop: the failures are forgotten and the extension starts again.
    pub fn retry(&self) {
        let _ = self.tx.send(Input::Retry);
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.tx.send(Input::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The method of a request or a notification, cut to a length that fits a line of the log.
fn message_method(message: &Message) -> Option<String> {
    let method = match message {
        Message::Request(r) => &r.method,
        Message::Notification(n) => &n.method,
        Message::Response(_) => return None,
    };
    Some(method.chars().take(64).collect())
}

enum Input {
    Start,
    Request {
        method: String,
        params: Value,
        reply: Reply,
    },
    LongLived(bool),
    Retry,
    Shutdown,
    /// A line of the link `.0`, read or not.
    Line(u64, Result<Message, FrameError>),
    /// The link `.0` ended.
    Closed(u64),
}

enum Phase {
    Stopped,
    Handshaking { id: i64, deadline: Instant },
    Running,
    Waiting { until: Instant },
    CrashLoop,
    Refused,
}

struct Live {
    gen: u64,
    /// The finished lines the writer thread writes (EXT-201): a message is made JSON, and its length checked, before it is queued here.
    lines: Sender<Vec<u8>>,
    /// The messages of the host's services (the connection service, [`NetService`]); a thread of the link makes their lines the same way ([`answer_line`]).
    out: Sender<Message>,
    process: Option<Child>,
}

/// Where the answer to a request of the host goes, with the request as the services remember it (EXT-411).
struct Reply {
    to: Sender<Result<Value, RpcError>>,
    held: Option<Asked>,
}

impl Reply {
    /// Gives the answer. What the services remember of the request goes first, so whoever sees the answer finds the request gone from their table.
    fn answer(self, outcome: Result<Value, RpcError>) {
        let Reply { to, held } = self;
        drop(held);
        let _ = to.send(outcome);
    }
}

/// Why a message of the host did not go out.
enum Unsent {
    /// There is no link, or its writer ended.
    Closed,
    /// The message is `.0` bytes as a line, more than one line holds (EXT-201).
    TooLong(usize),
}

/// The error of a message of the host that is too long (EXT-201): the size is in `data`, so a caller can say it in its own words. `code` is `MESSAGE_TOO_LONG` for a request
/// the host did not send (it stays in the host), `INTERNAL_ERROR` for an answer that goes over the wire.
fn too_long(code: i64, bytes: usize, what: &str) -> RpcError {
    RpcError { data: Some(serde_json::json!({ "bytes": bytes })), ..RpcError::new(code, format!("{what} was not sent: its message is {bytes} bytes, more than the {MAX_LINE} bytes one line holds")) }
}

/// The error answer in place of an answer of the host that is too long (EXT-201): the helper that waits for the answer to `id` gets this, in words, and goes on.
fn too_long_answer(id: Id, bytes: usize) -> Message {
    Message::err(id, too_long(INTERNAL_ERROR, bytes, "the host's answer"))
}

/// The line of a message that is no request of the host's own (an answer, a notification, the hello, a ping), or none (EXT-201): an answer that is too long is the
/// error answer with the same id; a notification that is too long is dropped and said in the log (method and size, never content).
pub(super) fn answer_line(message: &Message) -> Option<Vec<u8>> {
    match message_line(message) {
        Ok(line) => Some(line),
        Err(LineError::TooLong { bytes }) => match message {
            Message::Response(r) => message_line(&too_long_answer(r.id.clone(), bytes)).ok(),
            Message::Notification(n) => {
                tracing::warn!("a notification {} of {bytes} bytes was not sent: more than one line holds", n.method);
                None
            }
            Message::Request(r) => {
                tracing::warn!("a request {} of {bytes} bytes was not sent: more than one line holds", r.method);
                None
            }
        },
        Err(LineError::Invalid(_)) => None,
    }
}

struct Supervisor {
    cfg: Config,
    ours: Hello,
    launcher: Box<dyn Launcher>,
    shared: Arc<Shared>,
    rx: Receiver<Input>,
    tx: SyncSender<Input>,
    link: Option<Live>,
    gen: u64,
    phase: Phase,
    restarts: Restarts,
    next_id: i64,
    pending: HashMap<i64, Reply>,
    /// Requests that wait for the handshake.
    queued: Vec<(String, Value, Reply)>,
    last_activity: Instant,
    /// The outstanding ping: its id and the time by which it must be answered.
    ping: Option<(i64, Instant)>,
    next_ping: Instant,
    long_lived: bool,
}

impl Supervisor {
    fn run(mut self) {
        loop {
            let input = match self.deadline() {
                Some(at) => match self.rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                    Ok(i) => Some(i),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                },
                None => match self.rx.recv() {
                    Ok(i) => Some(i),
                    Err(_) => break,
                },
            };
            if let Some(i) = input {
                if matches!(i, Input::Shutdown) {
                    break;
                }
                self.handle(i, Instant::now());
            }
            self.tick(Instant::now());
        }
        self.stop_link();
        self.set_status(Status::Stopped);
    }

    fn busy(&self) -> bool {
        self.long_lived || !self.pending.is_empty()
    }

    /// The next time something is due.
    fn deadline(&self) -> Option<Instant> {
        match &self.phase {
            Phase::Stopped | Phase::CrashLoop | Phase::Refused => None,
            Phase::Handshaking { deadline, .. } => Some(*deadline),
            Phase::Waiting { until } => Some(*until),
            Phase::Running => {
                let ping = self.ping.map_or(self.next_ping, |(_, by)| by);
                let idle = (!self.busy()).then(|| self.last_activity + self.cfg.timing.idle_timeout);
                Some(idle.map_or(ping, |i| i.min(ping)))
            }
        }
    }

    fn tick(&mut self, now: Instant) {
        match self.phase {
            Phase::Handshaking { deadline, .. } if now >= deadline => self.failed(now, "no answer to hello"),
            Phase::Waiting { until } if now >= until => self.start_link(now),
            Phase::Running => {
                match self.ping {
                    Some((_, by)) if now >= by => return self.failed(now, "no answer to a ping"),
                    None if now >= self.next_ping => {
                        let id = self.take_id();
                        if self.send(Message::request(id, methods::PING, Value::Null)) {
                            self.ping = Some((id, now + self.cfg.timing.heartbeat_timeout));
                        }
                    }
                    _ => {}
                }
                if idle_expired(self.last_activity, now, self.busy(), &self.cfg.timing) {
                    self.stop_link();
                    self.phase = Phase::Stopped;
                    self.set_status(Status::Stopped);
                }
            }
            _ => {}
        }
    }

    fn handle(&mut self, input: Input, now: Instant) {
        match input {
            Input::Start => {
                if matches!(self.phase, Phase::Stopped) {
                    self.start_link(now);
                }
            }
            Input::Request { method, params, reply } => self.on_request(method, params, reply, now),
            Input::LongLived(on) => self.long_lived = on,
            Input::Retry => {
                if matches!(self.phase, Phase::CrashLoop) {
                    self.restarts.clear();
                    self.start_link(now);
                }
            }
            Input::Shutdown => {}
            Input::Line(gen, line) => {
                if self.link.as_ref().is_some_and(|l| l.gen == gen) {
                    self.on_line(line, now);
                }
            }
            Input::Closed(gen) => {
                if self.link.as_ref().is_some_and(|l| l.gen == gen) {
                    self.failed(now, "the add-on closed its output");
                }
            }
        }
    }

    fn on_request(&mut self, method: String, params: Value, reply: Reply, now: Instant) {
        let refusal = |why: &str| RpcError::new(INTERNAL_ERROR, why);
        self.last_activity = now;
        match self.phase {
            Phase::CrashLoop => self.answer_woken(reply, Err(refusal("the add-on keeps crashing"))),
            Phase::Refused => self.answer_woken(reply, Err(refusal("the add-on was refused"))),
            Phase::Waiting { .. } => self.answer_woken(reply, Err(refusal("the add-on is restarting"))),
            Phase::Running => self.send_request(method, params, reply),
            Phase::Handshaking { .. } => self.queued.push((method, params, reply)),
            Phase::Stopped => {
                self.queued.push((method, params, reply));
                self.start_link(now);
            }
        }
    }

    fn take_id(&mut self) -> i64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Sends a message that is no request (an answer, the hello, a ping); an answer that is too long goes as an error answer (EXT-201).
    fn send(&self, message: Message) -> bool {
        answer_line(&message).is_some_and(|line| self.send_line(line).is_ok())
    }

    fn send_line(&self, line: Vec<u8>) -> Result<(), Unsent> {
        self.link.as_ref().ok_or(Unsent::Closed)?.lines.send(line).map_err(|_| Unsent::Closed)
    }

    /// Sends a request of the host and keeps its reply for the answer. A request that cannot go out (too long, or no link) fails alone, at once, with the reason
    /// and nothing left in `pending`; the link, the ping and the other requests go on (EXT-201).
    fn send_request(&mut self, method: String, params: Value, reply: Reply) {
        let params = for_negotiated(&method, params, lock(&self.shared.negotiated).as_ref());
        let id = self.take_id();
        let sent = match message_line(&Message::request(id, &method, params)) {
            Ok(line) => self.send_line(line),
            Err(LineError::TooLong { bytes }) => Err(Unsent::TooLong(bytes)),
            Err(LineError::Invalid(_)) => Err(Unsent::Closed),
        };
        match sent {
            Ok(()) => {
                self.pending.insert(id, reply);
            }
            Err(Unsent::TooLong(bytes)) => {
                tracing::warn!(extension = %self.cfg.id, "the request {method} of {bytes} bytes was not sent: more than one line holds");
                self.answer_woken(reply, Err(too_long(MESSAGE_TOO_LONG, bytes, &format!("the request {method}"))));
            }
            Err(Unsent::Closed) => self.answer_woken(reply, Err(stopped())),
        }
    }

    /// Answers a request that was never sent, and wakes the window: what the services remembered of the request is gone with the answer (EXT-411), and a sync that
    /// waits for it to end (EXT-412) comes back for it. (An answer of the add-on wakes the window in [`Self::on_message`].)
    fn answer_woken(&self, reply: Reply, outcome: Result<Value, RpcError>) {
        reply.answer(outcome);
        (self.shared.wake)();
    }

    fn set_status(&self, status: Status) {
        let changed = {
            let mut s = lock(&self.shared.status);
            let changed = *s != status;
            *s = status;
            changed
        };
        if changed {
            (self.shared.wake)();
        }
    }

    /// EXT-002: starts the process (or the in-process source) and its two threads, and sends the `hello`.
    fn start_link(&mut self, now: Instant) {
        self.shared.starts.fetch_add(1, Ordering::Relaxed);
        self.set_status(Status::Starting);
        let Link { reader, writer, process } = match self.launcher.launch() {
            Ok(l) => l,
            // the system cannot confine the helper (EXT-031): not a crash to retry, the extension stays off
            Err(e) if e.kind() == io::ErrorKind::Unsupported => return self.refuse(e.to_string()),
            Err(e) => return self.failed(now, &format!("could not start: {e}")),
        };
        self.gen += 1;
        let gen = self.gen;
        let (lines, lines_rx) = channel::<Vec<u8>>();
        let (out, out_rx) = channel::<Message>();
        // from here on the process, if any, belongs to `self.link`, so a failure below kills it
        self.link = Some(Live { gen, lines: lines.clone(), out, process });
        let tx = self.tx.clone();
        let reading = std::thread::Builder::new().name("extension-reader".into()).spawn(move || {
            let mut endpoint = Endpoint::new(reader, io::sink());
            loop {
                let input = match endpoint.recv() {
                    Ok(Some(m)) => Input::Line(gen, Ok(m)),
                    Ok(None) | Err(FrameError::Io(_)) => {
                        let _ = tx.send(Input::Closed(gen));
                        return;
                    }
                    Err(e) => Input::Line(gen, Err(e)),
                };
                if tx.send(input).is_err() {
                    return;
                }
            }
        });
        let writing = std::thread::Builder::new().name("extension-writer".into()).spawn(move || {
            let mut writer = writer;
            for line in lines_rx {
                if writer.write_all(&line).and_then(|()| writer.flush()).is_err() {
                    return;
                }
            }
        });
        // the messages of the host's services become lines the same way, on a thread of their own (EXT-201)
        let answering = std::thread::Builder::new().name("extension-answers".into()).spawn(move || {
            for message in out_rx {
                if answer_line(&message).is_some_and(|line| lines.send(line).is_err()) {
                    return;
                }
            }
        });
        if let Err(e) = reading.and(writing).and(answering) {
            return self.failed(now, &format!("could not start threads: {e}"));
        }
        let id = self.take_id();
        let hello = Message::request(id, methods::HELLO, &self.ours);
        self.send(hello);
        self.phase = Phase::Handshaking { id, deadline: now + self.cfg.timing.handshake_timeout };
    }

    /// Closes the extension's input, gives it the grace to end, kills it if it does not, and forgets the link.
    /// Requests in flight get an error value.
    fn stop_link(&mut self) {
        self.close_link();
        self.answer_open();
    }

    /// The first half of [`Self::stop_link`]: the link is gone, the requests in flight have no answer yet.
    fn close_link(&mut self) {
        if let Some(live) = self.link.take() {
            drop(live.out);
            drop(live.lines);
            if let Some(mut child) = live.process {
                let end = Instant::now() + self.cfg.timing.stop_grace;
                loop {
                    match child.try_wait() {
                        Ok(Some(_)) => break,
                        Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(5)),
                        _ => {
                            // the helper and everything it started (EXT-270, #1308)
                            crate::proc_run::kill_tree(&mut child);
                            let _ = child.wait();
                            break;
                        }
                    }
                }
            }
        }
        self.ping = None;
        *lock(&self.shared.negotiated) = None;
        if let Some(net) = &self.cfg.net {
            net.end_link();
        }
    }

    /// The second half of [`Self::stop_link`]: every request that is open gets an error value. After a failure the status is set before this, so whoever sees its
    /// request fail because the extension died also sees that it is being started again, and does not send the next one into the backoff (EXT-412).
    fn answer_open(&mut self) {
        // (every request that is open ends here, with its guard: after a stop nothing of the old link is remembered, EXT-411)
        let mut any = false;
        for (_, reply) in self.pending.drain() {
            reply.answer(Err(unanswered()));
            any = true;
        }
        // (a queued request never went to the add-on: certain)
        for (_, _, reply) in self.queued.drain(..) {
            reply.answer(Err(stopped()));
            any = true;
        }
        // the status of a failure was set, and woke the window, before this: the wake that comes after the requests are forgotten is this one (EXT-412)
        if any {
            (self.shared.wake)();
        }
    }

    /// EXT-002: the extension died, hung or did not answer; it starts again after a backoff, or is in a crash loop.
    fn failed(&mut self, now: Instant, why: &str) {
        tracing::warn!(extension = %self.cfg.id, "{why}");
        self.close_link();
        match self.restarts.record_failure(now, &self.cfg.timing) {
            Next::RetryAt { at, attempt } => {
                self.phase = Phase::Waiting { until: at };
                self.set_status(Status::Restarting { attempt });
            }
            Next::CrashLoop => {
                self.phase = Phase::CrashLoop;
                self.set_status(Status::CrashLoop);
            }
        }
        self.answer_open();
    }

    fn refuse(&mut self, why: String) {
        tracing::warn!(extension = %self.cfg.id, "refused: {why}");
        self.stop_link();
        self.phase = Phase::Refused;
        self.set_status(Status::Refused(why));
    }

    /// A room list message of `account` was dropped: remembered for the window, which tells the person once (EXT-309).
    fn lose_rooms(&self, account: Option<String>) {
        if let Some(account) = account {
            lock(&self.shared.lost_rooms).insert(account);
            // (the window is told at once, not at the next repaint that something else asks for)
            (self.shared.wake)();
        }
    }

    /// EXT-005: a message that is not acted on.
    fn drop_message(&self, why: &str) {
        tracing::debug!(extension = %self.cfg.id, "dropped a message: {why}");
        self.shared.dropped.fetch_add(1, Ordering::Relaxed);
    }

    fn on_line(&mut self, line: Result<Message, FrameError>, now: Instant) {
        let message = match line {
            Ok(m) => m,
            Err(e) => return self.drop_message(&e.to_string()),
        };
        match self.phase {
            Phase::Handshaking { id, .. } => self.on_hello(message, id, now),
            Phase::Running => self.on_message(message, now),
            _ => {}
        }
    }

    /// The handshake: the extension's `hello` must be the answer to ours, valid, from the expected id, with a
    /// protocol major in common (EXT-004); the experimental features are dropped unless allowed (EXT-007).
    fn on_hello(&mut self, message: Message, id: i64, now: Instant) {
        let Message::Response(r) = message else { return self.drop_message("a message before the hello") };
        if r.id != Id::Number(id) {
            return self.drop_message("an answer to a request nobody made");
        }
        let theirs = match r.outcome {
            Ok(v) => match serde_json::from_value::<Hello>(v) {
                Ok(h) => h,
                Err(e) => return self.refuse(format!("the hello is not a hello: {e}")),
            },
            Err(e) => return self.refuse(format!("the add-on refused the hello: {e}")),
        };
        if let Err(why) = check_hello(&theirs, &self.cfg.id) {
            return self.refuse(why);
        }
        if let Err(why) = check_build(&self.ours, &theirs, &self.cfg.id, cfg!(debug_assertions)) {
            return self.refuse(why);
        }
        let mut agreed = match negotiate(&self.ours, &theirs) {
            Ok(n) => n,
            Err(e) => return self.refuse(e.to_string()),
        };
        agreed.features = admit_features(agreed.features, self.cfg.allow_experimental);
        // the chat features count only when both sides speak 1.2 (EXT-162): a 1.1 peer that lists a name by mistake gets none of them, and no session
        if agreed.version < ProtocolVersion::V1_2 {
            agreed.features.retain(|f| !feature::V1_2.contains(&f.as_str()));
        }
        // the forge features count only when both sides speak 1.3 (EXT-300)
        if agreed.version < ProtocolVersion::V1_3 {
            agreed.features.retain(|f| !feature::V1_3.contains(&f.as_str()));
        }
        if let Some(net) = &self.cfg.net {
            net.set_large_answers(agreed.has(shale_source_protocol::feature::HTTP_READ));
            net.set_tail_answers(agreed.has(shale_source_protocol::feature::HTTP_TAIL));
        }
        *lock(&self.shared.negotiated) = Some(agreed);
        self.phase = Phase::Running;
        self.last_activity = now;
        self.next_ping = now + self.cfg.timing.heartbeat;
        self.set_status(Status::Running);
        for (method, params, reply) in std::mem::take(&mut self.queued) {
            self.send_request(method, params, reply);
        }
    }

    fn on_message(&mut self, message: Message, now: Instant) {
        // (a request that is refused is still answered, with an error value: its sender waits for the answer, EXT-055)
        let asked = if let Message::Request(r) = &message { Some(r.id.clone()) } else { None };
        // (the account of a room list message is taken before `check` consumes it, to remember a drop; only a known account is kept)
        let rooms_of = rooms_account(&message, &lock(&self.shared.accounts));
        // (for the log of a refusal: the method only, never what came with it)
        let method = message_method(&message);
        let checked = check(message, &lock(&self.shared.accounts));
        match checked {
            Err(e) => {
                self.lose_rooms(rooms_of);
                if let Some(id) = asked {
                    self.send(Message::err(id, refusal(&e)));
                }
                // a method the add-on sent and the host does not take is a bug that must be seen: it was silent once (#1599)
                if let Some(method) = method {
                    tracing::warn!(extension = %self.cfg.id, method = ?method, "refused a message: {e}");
                }
                self.drop_message(&e.to_string())
            }
            Ok(Checked::Response(r)) => {
                let Id::Number(n) = r.id else { return self.drop_message("an answer with a text id") };
                if self.ping.is_some_and(|(id, _)| id == n) {
                    self.ping = None;
                    self.next_ping = now + self.cfg.timing.heartbeat;
                } else if let Some(reply) = self.pending.remove(&n) {
                    self.last_activity = now;
                    // (what the add-on sent before this answer was handled before it, on this thread: a `vault/propose` of the action found its request still
                    // remembered, EXT-411; from here on it is gone)
                    // `MESSAGE_TOO_LONG` and `ANSWER_MISSING` are the host's own and never come over the wire: an add-on that sends them is not believed (EXT-201, EXT-325)
                    reply.answer(r.outcome.map_err(|e| if e.code == MESSAGE_TOO_LONG || e.code == ANSWER_MISSING { RpcError { code: INTERNAL_ERROR, ..e } } else { e }));
                    (self.shared.wake)();
                } else {
                    self.drop_message("an answer to a request nobody made");
                }
            }
            Ok(Checked::Incoming(i)) => {
                self.last_activity = now;
                let mut queue = lock(&self.shared.incoming);
                if queue.len() >= MAX_INCOMING {
                    drop(queue);
                    self.lose_rooms(rooms_of);
                    return self.drop_message("too many notifications wait to be read");
                }
                queue.push_back(i);
                drop(queue);
                (self.shared.wake)();
            }
            // EXT-061: the bytes of a stream the host opened for the extension, queued for the stream's own thread
            Ok(Checked::Stream(event)) => {
                self.last_activity = now;
                match &self.cfg.net {
                    Some(net) => net.on_event(event),
                    None => self.drop_message("a stream message and no streams"),
                }
            }
            // EXT-062: `net/connect` and `http/request` wait for the server, so a thread of their own sends the answer
            Ok(Checked::ServiceRequest(r)) if NetService::handles(&r.method) => match (&self.cfg.net, &self.link) {
                (Some(net), Some(live)) => net.spawn_answer(r, live.out.clone()),
                _ => {
                    self.send(Message::err(r.id, RpcError::new(METHOD_NOT_FOUND, "the host does not offer this service yet")));
                }
            },
            // a service of the host (EXT-055): its handler answers; without one an error value, so the extension goes on
            Ok(Checked::ServiceRequest(r)) => {
                let features = lock(&self.shared.negotiated).as_ref().map(|n| n.features.clone()).unwrap_or_default();
                // one whose work may take long is answered by the handler on a thread of its own (EXT-171)
                let r = match (&self.cfg.services, &self.link) {
                    (Some(handler), Some(live)) => match handler.take_over(r, &lock(&self.shared.accounts), &features, &live.out) {
                        Some(r) => r,
                        None => return,
                    },
                    _ => r,
                };
                let started = Instant::now();
                let outcome = match &self.cfg.services {
                    Some(handler) => handler.handle(&r, &lock(&self.shared.accounts), &features),
                    None => Err(RpcError::new(METHOD_NOT_FOUND, "the host does not offer this service yet")),
                };
                if let Some(line) = slow_answer(&r.method, started.elapsed()) {
                    tracing::warn!(extension = %self.cfg.id, "{line}");
                }
                self.send(match outcome {
                    Ok(value) => Message::ok(r.id, value),
                    Err(e) => Message::err(r.id, e),
                });
            }
        }
    }
}

#[cfg(test)]
mod forge_versions_tests {
    use super::*;

    fn versions(features: &[&str]) -> Vec<ProtocolVersion> {
        versions_for(&features.iter().map(|f| (*f).to_string()).collect::<Vec<_>>())
    }

    // spec: FRG-130
    #[test]
    fn frg_130_the_host_lists_1_3_only_with_the_forge_feature_and_a_1_2_peer_still_agrees_on_1_2() {
        assert_eq!(versions(&[]), [ProtocolVersion::CURRENT]);
        assert_eq!(versions(&[feature::CHAT_TIMELINE]), [ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1), ProtocolVersion::V1_2], "the chat features list 1.1 and 1.2, as before");
        let forge = versions(&[feature::FORGE]);
        assert_eq!(forge, [ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1), ProtocolVersion::V1_2, ProtocolVersion::V1_3]);
        let ours = Hello::new(forge, &[]);
        let chat_peer = Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1), ProtocolVersion::V1_2], &[]);
        assert_eq!(negotiate(&ours, &chat_peer).unwrap().version, ProtocolVersion::V1_2, "a peer of 1.2 keeps working");
        let forge_peer = Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::V1_3], &[]);
        assert_eq!(negotiate(&ours, &forge_peer).unwrap().version, ProtocolVersion::V1_3);
    }
}
