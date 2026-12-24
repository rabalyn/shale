//! Fixtures of the tests of the host side of a chat add-on (EXT-184): the events of the window's model, a **fake chat add-on** (a small, test-only add-on that
//! answers the chat methods over the in-process transport and keeps a log of what the host asked of it), and the rig that puts a real [`Host`] between it and
//! a [`ProtocolChatSource`](super::source::ProtocolChatSource). No test here asserts a time: they wait for what must happen with a long deadline, and count.
#![cfg(test)]

use super::inbox::{ChatInbox, Inbound};
use super::map::wire_event;
use super::source::{ChatLink, ProtocolChatSource, SourceEnv};
use crate::chat::{Attachment, Change, ChangeKind, ChatAccountEntry, ChatUpdate, Content, EventItem, MediaKey, Message, MsgKind, Reaction, ReplyTo, SendState, Sender, Shield, ThreadSummary};
use crate::extension::check::Incoming;
use crate::extension::host::{Config, Host, Pending, Status};
use crate::extension::launch::{InProcessLauncher, Launcher};
use crate::extension::services::spool::{Spool, IN, OUT};
use crate::extension::supervise::Timing;
use serde_json::{json, Value};
use shale_source_protocol::framing::{FrameError, Message as Wire, RpcError, INVALID_PARAMS, METHOD_NOT_FOUND};
use shale_source_protocol::transport::PipeEndpoint;
use shale_source_protocol::{
    feature, methods, AccountSession, BlobHandle, ChatAck, ChatArchiveCatchUp, ChatArchiveEvents, ChatArchiveRefresh, ChatCmd, ChatCommandParams, ChatEvent, ChatFetchMedia, ChatMediaBlob, ChatNotice, ChatNotification, ChatOpen,
    ChatPaginate, ChatPagination, ChatRecover, ChatRooms, ChatSecret, ChatSupport, ChatTimeline, ChatTimelineState, ChatTrustCmd, ChatTrustParams, ChatTrustUpdate, ChatVerify, ExtensionInfo, FlowAnswer, FlowStep, Hello, InvokeParams,
    ProtocolVersion, RedirectAnswer, RedirectGive, SessionSecret, TimelineBuilder, ACCOUNT_CLOSE, ACCOUNT_OPEN, ACCOUNT_SESSION, CHAT_ARCHIVE_CATCH_UP, CHAT_ARCHIVE_FILE, CHAT_ARCHIVE_REFRESH, CHAT_CLOSE, CHAT_COMMAND, CHAT_FETCH_MEDIA,
    CHAT_OPEN, CHAT_PAGINATE, CHAT_ROOMS, CHAT_TRUST, CHAT_UPDATE,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use test_dir::TestDir;

/// 12:30 UTC of a day, far from a local midnight in every time zone.
pub const DAY: i64 = 86_400;
pub const NOON: i64 = 1_699_963_200 + 1_800;

pub(crate) fn text_event(id: &str, ts: i64, body: &str) -> EventItem {
    EventItem {
        event_id: id.into(),
        room_id: "!r:x".into(),
        sender: Sender { user_id: "@ben:x".into(), name: "Ben".into(), avatar: Some(MediaKey("mxc://x/ben".into())) },
        ts,
        own: false,
        content: Content::Message(Message { kind: MsgKind::Text, body: body.into(), formatted: Some(format!("<b>{body}</b>")), edited: true, attachment: None }),
        reactions: vec![Reaction { key: "👍".into(), senders: vec!["Ada".into()], own: true }],
        in_reply_to: Some(ReplyTo { event_id: "$0".into(), sender: "Ada".into(), preview: Some("hi".into()) }),
        thread_root: Some("$0".into()),
        thread: Some(ThreadSummary { reply_count: 2, latest_sender: "Ada".into(), latest_preview: "ok".into() }),
        shield: Shield::Unverified,
        send: None,
        change: Some(Change { kind: ChangeKind::Edit, state: SendState::Failed { why: "no".into(), identities: vec!["@x:y".into()] } }),
    }
}

pub(crate) fn picture_event() -> EventItem {
    let mut e = text_event("$pic", 5, "photo.png");
    e.content = Content::Message(Message {
        kind: MsgKind::Image,
        body: "photo.png".into(),
        formatted: None,
        edited: false,
        attachment: Some(Attachment { name: "photo.png".into(), mime: "image/png".into(), size: 1234, source: MediaKey("mxc://x/p".into()), thumbnail: Some(MediaKey("mxc://x/t".into())), width: 640, height: 480 }),
    });
    e.send = Some(SendState::Uploading { percent: 40 });
    e.change = None;
    e
}

// ---------------------------------------------------------------- the fake chat add-on

/// The events a fresh timeline starts with: two of the first day.
pub fn first_events() -> Vec<ChatEvent> {
    vec![wire_event(&text_event("$1", NOON, "first")), wire_event(&text_event("$2", NOON + 10, "second"))]
}

/// The older page `chat/paginate` brings: two events of the day before.
pub fn older_events() -> Vec<ChatEvent> {
    vec![wire_event(&text_event("$o1", NOON - DAY, "older one")), wire_event(&text_event("$o2", NOON - DAY + 10, "older two"))]
}

fn ok_empty() -> Value {
    serde_json::to_value(ChatAck {}).unwrap_or(Value::Null)
}

fn params<T: serde::de::DeserializeOwned>(r: &shale_source_protocol::framing::Request) -> Result<T, RpcError> {
    serde_json::from_value(r.params.clone()).map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))
}

/// A file the fake read from the spool: its name and bytes.
pub type Upload = (String, Vec<u8>);
/// A code of a redirect with its state.
pub type RedirectCode = (String, Option<String>);

/// A chat add-on that answers the chat methods of protocol 1.2 from a small script and records every request it gets. It builds its timelines with the
/// protocol's own `TimelineBuilder`, as the real add-on does, so what the host sees are real batches; it keeps nothing between two runs but what is in its
/// `Arc`s (a restart of the helper is a new `run` over the same fake).
#[derive(Clone)]
pub struct FakeChat {
    /// Every request of the host: the method and its params, in order.
    pub log: Arc<Mutex<Vec<(String, Value)>>>,
    /// How many times the host started it.
    pub runs: Arc<AtomicUsize>,
    /// The method the next request of which ends the add-on without an answer (once).
    pub die_on: Arc<Mutex<Option<String>>>,
    /// The recovery keys it was handed.
    pub keys: Arc<Mutex<Vec<String>>>,
    /// The files it read from the spool for an upload: the name and the bytes.
    pub uploads: Arc<Mutex<Vec<Upload>>>,
    /// The codes of a redirect it was handed, with the state.
    pub codes: Arc<Mutex<Vec<RedirectCode>>>,
    /// The redirect addresses the host told it in the first request of a sign-in.
    pub redirects: Arc<Mutex<Vec<String>>>,
    /// The id the add-on says in its hello.
    id: String,
    /// The exchange folder of the run (EXT-481): uploads are read from `in`, files are made in `out`.
    exchange: PathBuf,
    /// The server the first request of a sign-in finds (see [`FakeChat::finds_a_server_while_it_signs_in`]) and whether it did.
    late_host: Option<(String, bool)>,
    late_found: Arc<std::sync::atomic::AtomicBool>,
    versions: Vec<ProtocolVersion>,
    features: Vec<String>,
    blobs: Arc<AtomicUsize>,
    /// false: an add-on that does not know the connection number and returns none on an outcome (#1532)
    returns_connection: bool,
}

impl FakeChat {
    /// A fake add-on whose exchange folder is `exchange`.
    pub fn new(exchange: PathBuf) -> FakeChat {
        FakeChat {
            log: Arc::default(),
            runs: Arc::default(),
            die_on: Arc::default(),
            keys: Arc::default(),
            uploads: Arc::default(),
            codes: Arc::default(),
            redirects: Arc::default(),
            id: "chatfake".into(),
            exchange,
            late_host: None,
            late_found: Arc::default(),
            versions: vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1), ProtocolVersion::V1_2],
            features: feature::V1_2.iter().map(|f| (*f).to_string()).collect(),
            blobs: Arc::default(),
            returns_connection: true,
        }
    }

    /// An add-on that does not know the connection number of `chat/command` (#1532): the outcome of a command has none.
    pub fn without_connection_number(mut self) -> FakeChat {
        self.returns_connection = false;
        self
    }

    /// The connection numbers the host put on its `chat/command`s, in order.
    pub fn connections(&self) -> Vec<Option<u64>> {
        self.requests(CHAT_COMMAND).into_iter().filter_map(|p| serde_json::from_value::<ChatCommandParams>(p).ok()).map(|p| p.connection).collect()
    }

    /// The same add-on under another id: a test that shares a global of the process (the list of hosts of an add-on) gives its own.
    pub fn named(mut self, id: &str) -> FakeChat {
        self.id = id.to_string();
        self
    }

    /// An add-on that speaks protocol 1.1 only but lists the names of the chat features by mistake.
    pub fn old_and_confused(mut self) -> FakeChat {
        self.versions = vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1)];
        self
    }

    /// An add-on whose first request of a sign-in finds a server that is not on the list yet: it asks the host for `host` (`net/allow`) and, when `fails`, fails once, as a
    /// request through a broker that lacks the server does; else it answers, and only a later request would fail.
    pub fn finds_a_server_while_it_signs_in(mut self, host: &str, fails: bool) -> FakeChat {
        self.late_host = Some((host.to_string(), fails));
        self
    }

    /// An add-on that does not list `session-secret`.
    pub fn without_session(mut self) -> FakeChat {
        self.features.retain(|f| f != feature::SESSION_SECRET);
        self
    }

    pub fn launcher(&self) -> Box<dyn Launcher> {
        let me = self.clone();
        Box::new(InProcessLauncher::new(move |end| {
            // the grant of the run is taken when the helper starts, as the launcher behind the broker does (`BrokeredLauncher::launch`)
            super::hosts::hosts_for(&me.id).mark_started();
            me.run(end)
        }))
    }

    /// The params of every request of `method`, in order.
    pub fn requests(&self, method: &str) -> Vec<Value> {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(m, _)| m == method).map(|(_, p)| p.clone()).collect()
    }

    /// The commands of `chat/command`, in order.
    pub fn commands(&self) -> Vec<ChatCmd> {
        self.requests(CHAT_COMMAND).into_iter().filter_map(|p| serde_json::from_value::<ChatCommandParams>(p).ok()).map(|p| p.command).collect()
    }

    fn hello(&self) -> Hello {
        let mut h = Hello::new(self.versions.clone(), &[]);
        h.features = self.features.clone();
        h.extension = Some(ExtensionInfo { id: self.id.clone(), version: "1".into(), manifest_hash: String::new() });
        h
    }

    /// A file of the spool that holds `bytes`, as the add-on makes it for the host to read.
    fn put(&self, bytes: &[u8]) -> BlobHandle {
        let sha256 = crate::digest::sha256_hex(bytes);
        let path = format!("fake-{}.blob", self.blobs.fetch_add(1, Ordering::SeqCst));
        let abs = self.exchange.join(OUT).join(&path);
        std::fs::write(&abs, bytes).expect("a blob");
        BlobHandle { path, size: bytes.len() as u64, sha256 }
    }

    fn run(&self, mut end: PipeEndpoint) {
        self.runs.fetch_add(1, Ordering::SeqCst);
        // the builders of the open timelines, by the id of their collection
        let mut builders: HashMap<String, TimelineBuilder> = HashMap::new();
        let mut echoes = 0;
        loop {
            let r = match end.recv() {
                Ok(Some(Wire::Request(r))) => r,
                Ok(Some(_)) => continue,
                Ok(None) | Err(FrameError::Io(_)) => return,
                Err(_) => continue,
            };
            if r.method != methods::HELLO && r.method != methods::PING {
                self.log.lock().unwrap_or_else(|e| e.into_inner()).push((r.method.clone(), r.params.clone()));
            }
            if self.die_on.lock().unwrap_or_else(|e| e.into_inner()).take_if(|m| *m == r.method).is_some() {
                return;
            }
            let outcome = self.answer(&r, &mut end, &mut builders, &mut echoes);
            let reply = match outcome {
                Ok(v) => Wire::ok(r.id.clone(), v),
                Err(e) => Wire::err(r.id.clone(), e),
            };
            if end.send(&reply).is_err() {
                return;
            }
        }
    }

    fn notify(end: &mut PipeEndpoint, method: &str, params: impl serde::Serialize) {
        // the pretend add-on sends nothing the real one could not (EXT-455)
        assert_eq!(shale_source_protocol::wrong_kind(method, shale_source_protocol::Kind::Notification), None);
        let _ = end.send(&Wire::notification(method, params));
    }

    fn notice(end: &mut PipeEndpoint, account: &str, notice: ChatNotice) {
        FakeChat::notify(end, CHAT_UPDATE, ChatNotification { account: account.to_string(), notice, connection: None, send_id: None });
    }

    /// The outcome of a command: the number the command came with goes back on it, unchanged (#1532), unless this add-on does not know the field.
    fn outcome(&self, end: &mut PipeEndpoint, account: &str, notice: ChatNotice, connection: Option<u64>) {
        let connection = connection.filter(|_| self.returns_connection);
        FakeChat::notify(end, CHAT_UPDATE, ChatNotification { account: account.to_string(), notice, connection, send_id: None });
    }

    fn answer(&self, r: &shale_source_protocol::framing::Request, end: &mut PipeEndpoint, builders: &mut HashMap<String, TimelineBuilder>, echoes: &mut usize) -> Result<Value, RpcError> {
        match r.method.as_str() {
            methods::HELLO => Ok(serde_json::to_value(self.hello()).unwrap_or(Value::Null)),
            methods::PING => Ok(json!({})),
            ACCOUNT_OPEN | ACCOUNT_CLOSE => Ok(ok_empty()),
            CHAT_OPEN => {
                let open: ChatOpen = params(r)?;
                let mut b = TimelineBuilder::new(&open.account, &open.timeline);
                b.reset(&first_events());
                FakeChat::notify(end, methods::CHANGES, b.finish());
                builders.insert(open.timeline.collection_id(), b);
                Ok(serde_json::to_value(ChatTimelineState { collection: open.timeline.collection_id(), pagination: ChatPagination::Idle }).unwrap_or(Value::Null))
            }
            CHAT_PAGINATE => {
                let p: ChatPaginate = params(r)?;
                let id = p.timeline.collection_id();
                let b = builders.get_mut(&id).ok_or_else(|| RpcError::new(INVALID_PARAMS, "that timeline is not open"))?;
                b.prepend(&older_events());
                FakeChat::notify(end, methods::CHANGES, b.finish());
                Ok(serde_json::to_value(ChatTimelineState { collection: id, pagination: ChatPagination::Done }).unwrap_or(Value::Null))
            }
            CHAT_CLOSE => {
                let p: ChatOpen = params(r)?;
                builders.remove(&p.timeline.collection_id());
                Ok(ok_empty())
            }
            CHAT_COMMAND => self.command(r, end, builders, echoes),
            CHAT_TRUST => {
                let p: ChatTrustParams = params(r)?;
                let update = match p.command {
                    ChatTrustCmd::Request { .. } => Some(ChatTrustUpdate::Verify {
                        verify: ChatVerify::Emoji { device: "D2".into(), step: FlowStep::ConfirmEmoji { emoji: vec![shale_source_protocol::emoji_entry("🐶", "Dog"), shale_source_protocol::emoji_entry("🔒", "Lock")] } },
                    }),
                    ChatTrustCmd::Confirm => Some(ChatTrustUpdate::Verify { verify: ChatVerify::Done }),
                    ChatTrustCmd::Recover { key } => {
                        self.keys.lock().unwrap_or_else(|e| e.into_inner()).push(key.expose().to_string());
                        Some(ChatTrustUpdate::Recover { recover: if key.expose() == "wrong" { ChatRecover::Failed { message: "that is not the recovery key".into() } } else { ChatRecover::Done } })
                    }
                    _ => None,
                };
                if let Some(update) = update {
                    FakeChat::notice(end, &p.account, ChatNotice::Trust { update });
                }
                Ok(ok_empty())
            }
            CHAT_FETCH_MEDIA | CHAT_ARCHIVE_FILE => {
                let p: ChatFetchMedia = params(r)?;
                match p.key.as_str() {
                    "mxc://x/missing" => Err(RpcError::new(-32000, "the file is not on the server")),
                    // a file that claims more than the host asked for
                    "mxc://x/huge" => {
                        let mut blob = self.put(b"small");
                        blob.size = p.max + 1;
                        Ok(serde_json::to_value(ChatMediaBlob { blob }).unwrap_or(Value::Null))
                    }
                    key => Ok(serde_json::to_value(ChatMediaBlob { blob: self.put(format!("bytes of {key}").as_bytes()) }).unwrap_or(Value::Null)),
                }
            }
            CHAT_ARCHIVE_REFRESH => {
                let p: ChatArchiveRefresh = params(r)?;
                let (gone, found): (Vec<String>, Vec<String>) = p.events.iter().cloned().partition(|id| id.starts_with("$gone"));
                let events = found.iter().map(|id| wire_event(&text_event(id, NOON, "as the server has it now"))).collect();
                Ok(serde_json::to_value(ChatArchiveEvents { room: p.room, events, failed: gone }).unwrap_or(Value::Null))
            }
            CHAT_ARCHIVE_CATCH_UP => {
                let p: ChatArchiveCatchUp = params(r)?;
                let events = p.anchors.iter().map(|id| wire_event(&text_event(id, NOON, "edited while Shale was closed"))).collect();
                Ok(serde_json::to_value(ChatArchiveEvents { room: p.room, events, failed: vec![] }).unwrap_or(Value::Null))
            }
            methods::USAGE => Ok(json!([{"id": "m1", "label": "Matrix: @ada:example.org", "bytes": 1234}])),
            methods::USAGE_CLEAR => Ok(json!({})),
            methods::INVOKE => self.invoke(r, end),
            "test/emit" => {
                for n in r.params["notify"].as_array().cloned().unwrap_or_default() {
                    let _ = end.send(&Wire::notification(n["method"].as_str().unwrap_or_default(), n["params"].clone()));
                }
                Ok(json!({}))
            }
            other => Err(RpcError::new(METHOD_NOT_FOUND, format!("no method {other}"))),
        }
    }

    fn command(&self, r: &shale_source_protocol::framing::Request, end: &mut PipeEndpoint, builders: &mut HashMap<String, TimelineBuilder>, echoes: &mut usize) -> Result<Value, RpcError> {
        let p: ChatCommandParams = params(r)?;
        match p.command {
            ChatCmd::Send { room, message } => {
                if message.body == "refuse" {
                    return Err(RpcError::new(-32000, "the server said no"));
                }
                *echoes += 1;
                self.outcome(end, &p.account, ChatNotice::Queued { room: room.clone() }, p.connection);
                if let Some(b) = builders.get_mut(&ChatTimeline::room(&room).collection_id()) {
                    // the local echo first, then the same message with the event id the server gave it: one remove and one insert in a batch (EXT-164)
                    let mut echo = text_event(&format!("txn-{echoes}"), NOON + 100, &message.body);
                    (echo.own, echo.send, echo.change) = (true, Some(SendState::Sending), None);
                    b.append(&[wire_event(&echo)]);
                    FakeChat::notify(end, methods::CHANGES, b.finish());
                    let at = b.ids().len() - 1;
                    (echo.event_id, echo.send) = (format!("$sent-{echoes}"), None);
                    b.set(at, &wire_event(&echo)).map_err(|e| RpcError::new(INVALID_PARAMS, e))?;
                    FakeChat::notify(end, methods::CHANGES, b.finish());
                }
            }
            ChatCmd::SendFile { room, file } => {
                let bytes = std::fs::read(self.exchange.join(IN).join(&file.blob.path)).map_err(|e| RpcError::new(-32000, format!("no such blob: {e}")))?;
                self.uploads.lock().unwrap_or_else(|e| e.into_inner()).push((file.name.clone(), bytes));
                self.outcome(end, &p.account, ChatNotice::FileQueued { room, name: file.name }, p.connection);
            }
            ChatCmd::UploadLimit => FakeChat::notice(end, &p.account, ChatNotice::UploadLimit { bytes: Some(50 << 20) }),
            ChatCmd::Other => return Err(RpcError::new(INVALID_PARAMS, "a command this add-on does not know")),
            _ => {}
        }
        Ok(ok_empty())
    }

    fn invoke(&self, r: &shale_source_protocol::framing::Request, end: &mut PipeEndpoint) -> Result<Value, RpcError> {
        let p: InvokeParams = params(r)?;
        let step = |s: FlowStep| serde_json::to_value(s).unwrap_or(Value::Null);
        match p.action.as_str() {
            "sign_in" => {
                if let Some(server) = p.params.get("server") {
                    // the first request: the host's redirect address comes with it (EXT-168), and the add-on puts the literal `{state}` into the address
                    let redirect = p.params["redirect_uri"].as_str().unwrap_or_default().to_string();
                    if let Some((host, fails)) = &self.late_host {
                        if !self.late_found.swap(true, Ordering::SeqCst) {
                            let _ = super::hosts::hosts_for(&self.id).allow(p.account.as_str(), host, 443);
                            if *fails {
                                return Err(RpcError::new(-32000, "client registration failed: Request failed"));
                            }
                        }
                    }
                    self.redirects.lock().unwrap_or_else(|e| e.into_inner()).push(redirect.clone());
                    if server == "@nobody:example.org" {
                        return Ok(step(FlowStep::Failed { reason: "no such server".into() }));
                    }
                    let encoded = redirect.replace(':', "%3A").replace('/', "%2F");
                    return Ok(step(FlowStep::OpenUrlAndGive { url: format!("https://idp.example/auth?redirect_uri={encoded}&state={{state}}"), give: RedirectGive::Code }));
                }
                let answer: FlowAnswer = serde_json::from_value(p.params["answer"].clone()).map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))?;
                let given = RedirectAnswer::from_answer(&answer, &RedirectGive::Code).map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))?;
                self.codes.lock().unwrap_or_else(|e| e.into_inner()).push((given.code.map(|c| c.expose().to_string()).unwrap_or_default(), given.state));
                let session = AccountSession {
                    account: p.account.clone(),
                    device_id: Some("DEV1".into()),
                    session: SessionSecret { access_token: ChatSecret::new("ACCESS-1"), refresh_token: Some(ChatSecret::new("REFRESH-1")), store_key: ChatSecret::new("STORE-1") },
                };
                let _ = end.send(&Wire::request(900, ACCOUNT_SESSION, session));
                let mut done = step(FlowStep::Done);
                done["account"] = json!({"id": p.account, "user_id": "@ada:example.org", "device_id": "DEV1", "homeserver": "https://example.org", "oauth": true});
                Ok(done)
            }
            "forgotten" if p.account.ends_with("-stuck") => Err(RpcError::new(-32000, "the folder is in use")),
            "sign_out" | "forget" | "forgotten" => Ok(json!({})),
            other => Err(RpcError::new(METHOD_NOT_FOUND, format!("no action {other}"))),
        }
    }
}

// ---------------------------------------------------------------- the rig

pub fn quick() -> Timing {
    Timing {
        heartbeat: Duration::from_millis(40),
        heartbeat_timeout: Duration::from_secs(30),
        handshake_timeout: Duration::from_secs(30),
        backoff_base: Duration::from_millis(20),
        backoff_max: Duration::from_millis(200),
        crash_window: Duration::from_secs(600),
        max_restarts: 5,
        idle_timeout: Duration::from_secs(600),
        stop_grace: Duration::from_secs(5),
    }
}

/// The link of a [`Host`] for a source.
pub struct HostLink {
    pub host: Arc<Host>,
    /// How many times a restart for a new grant was asked for.
    pub restarts: Arc<AtomicUsize>,
    /// The add-on of the link: the key of its list of hosts.
    pub addon: String,
}

impl ChatLink for HostLink {
    fn request(&self, method: &str, params: Value) -> Pending {
        self.host.request(method, params)
    }

    fn restart(&self) {
        // (the launcher takes the grant when it starts the helper: the test has none, so it says so)
        self.restarts.fetch_add(1, Ordering::SeqCst);
        super::hosts::hosts_for(&self.addon).mark_started();
    }

    fn start(&self) {
        self.host.ensure_started();
    }

    fn status(&self) -> Status {
        self.host.status()
    }

    fn generation(&self) -> u64 {
        self.host.starts()
    }

    fn support(&self) -> ChatSupport {
        self.host.negotiated().map(|n| ChatSupport::of(&n)).unwrap_or_default()
    }

    fn allow_account(&self, id: &str) {
        self.host.allow_account(id);
    }
}

/// A host over a fake chat add-on, its spool and its inbox: what the window has for an add-on.
pub struct Rig {
    /// The id of the rig's add-on: one per rig, so that tests running as threads of one process share no list of hosts (DEV-052).
    pub addon: String,
    pub host: Arc<Host>,
    pub fake: FakeChat,
    pub inbox: Arc<ChatInbox>,
    pub spool: Arc<Spool>,
    /// How many restarts for a new grant the link was asked for.
    pub restarts: Arc<AtomicUsize>,
    /// The folder of the rig, kept until the rig is dropped.
    pub _dir: TestDir,
    /// What the window does with the parts of a room list before the inbox (EXT-309).
    parts: Mutex<super::rooms_parts::RoomsParts>,
}

impl Rig {
    pub fn new(tag: &str) -> Rig {
        Rig::with(tag, |fake| fake)
    }

    /// A rig whose fake add-on is changed by `change` first.
    pub fn with(tag: &str, change: impl FnOnce(FakeChat) -> FakeChat) -> Rig {
        let dir = TestDir::new(&format!("chat-rig-{tag}"));
        let exchange = dir.join("exchange");
        let spool = Arc::new(Spool::exchange(&exchange).expect("a spool"));
        let addon = format!("chatfake-{tag}");
        let fake = change(FakeChat::new(exchange)).named(&addon);
        let mut config = Config::new(&addon, Arc::new(|| {}));
        config.timing = quick();
        config.features = feature::V1_2.iter().map(|f| (*f).to_string()).collect();
        config.services = Some(super::services::ChatServices::new(&addon) as Arc<dyn crate::extension::services::ServiceHandler>);
        let host = Arc::new(Host::new(config, fake.launcher()).expect("a host"));
        Rig { addon, host, fake, inbox: Arc::default(), spool, restarts: Arc::default(), _dir: dir, parts: Mutex::default() }
    }

    /// What every source of the rig's add-on shares.
    pub fn env(&self) -> SourceEnv {
        SourceEnv { addon: self.addon.clone(), link: self.link(), inbox: Arc::clone(&self.inbox), spool: Arc::clone(&self.spool), policy: Arc::default(), wake: Arc::new(|| {}), ended: Arc::new(|_, _| {}) }
    }

    /// The account `account` as the settings hold it.
    pub fn entry(account: &str) -> ChatAccountEntry {
        ChatAccountEntry { id: account.into(), user_id: "@ada:example.org".into(), homeserver: "https://example.org".into(), display_name: "Ada".into(), ..Default::default() }
    }

    /// The source of `account`, made the way the backend makes it.
    pub fn source(&self, account: &str) -> ProtocolChatSource {
        self.host.allow_account(account);
        ProtocolChatSource::new(self.env(), Rig::entry(account), None)
    }

    pub fn link(&self) -> Arc<dyn ChatLink> {
        Arc::new(HostLink { host: Arc::clone(&self.host), restarts: Arc::clone(&self.restarts), addon: self.addon.clone() })
    }

    /// What `app::wired` does every frame: what the host drained that is for the chat goes to the inbox.
    pub fn pump(&self) {
        let drained = self.host.drain();
        let starts = self.host.starts();
        for i in self.parts.lock().unwrap_or_else(|e| e.into_inner()).feed(starts, drained, self.host.take_dropped_rooms()) {
            match i {
                Incoming::Timeline(c) => self.inbox.push(Inbound::Timeline(c)),
                Incoming::ChatRooms(r) => self.inbox.push(Inbound::Rooms(r)),
                Incoming::Chat(n) => self.inbox.push(Inbound::Notice(n)),
                Incoming::Changes(_) | Incoming::Progress(_) | Incoming::Notify(_) | Incoming::Forge(_) => {}
            }
        }
    }

    /// Makes the fake add-on send these notifications now.
    pub fn emit(&self, notifications: Vec<(&str, Value)>) {
        let list: Vec<Value> = notifications.into_iter().map(|(m, p)| json!({"method": m, "params": p})).collect();
        self.host.request("test/emit", json!({"notify": list})).wait(Duration::from_secs(60)).expect("an answer in time").expect("no error");
    }

    /// The room list as the fake sends it.
    pub fn emit_rooms(&self, account: &str, reset: bool, names: &[(&str, &str)]) {
        let rooms = names.iter().map(|(id, name)| shale_source_protocol::ChatRoom::new(account, id, name, None, 3, shale_source_protocol::ChatRoomSummary::default())).collect();
        self.emit(vec![(CHAT_ROOMS, serde_json::to_value(ChatRooms { account: account.into(), reset, rooms, part: None }).expect("rooms"))]);
    }
}

/// Polls `step` (which pumps the rig and the source and says whether it is done) until it is, with a hang guard of a minute: waiting for a condition, never a
/// fixed sleep and never a limit the test asserts.
pub fn wait_for(what: &str, mut step: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !step() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(3));
    }
}

/// The updates of a source until `done` says so over everything collected.
pub fn collect(rig: &Rig, source: &mut dyn crate::chat::ChatSource, what: &str, mut done: impl FnMut(&[ChatUpdate]) -> bool) -> Vec<ChatUpdate> {
    let mut all = Vec::new();
    wait_for(what, || {
        rig.pump();
        all.extend(source.poll());
        done(&all)
    });
    all
}
