//! The host's answer to `net/connect` and `http/request` (EXT-018, EXT-042, EXT-062): the connection service of
//! `connect/` offered to one extension. The extension names an account (one the host registered for it), the host
//! checks the account's grant, adds the credentials or signs in, and answers with the HTTP reply or with the handle of
//! the signed-in stream. The stream's bytes then travel over the same protocol channel as `net/data` notifications
//! with `net/ack` flow control and `net/close` ([`crate::connect::relay`], EXT-061). Nothing the extension sends or
//! gets back holds a password or a token.
//!
//! A request can take seconds (a connect, a TLS handshake, a sign-in, a slow server), so [`NetService::spawn_answer`]
//! answers on a thread of its own and the supervisor of the host never waits for it; only a few run at once and only
//! a few streams are open at once, so an extension that floods the service gets an error and no more threads.

use super::check::StreamEvent;
use super::services::spool::Spool;
use crate::connect::http::{request, HttpReply, HttpRequest as ConnectRequest};
use crate::connect::relay::{Event, Relay};
use crate::connect::stream::{self, Kind, StreamAccount};
use crate::connect::ConnectAccount;
use serde::de::DeserializeOwned;
use serde_json::Value;
use shale_source_protocol::framing::{Message, Request, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND};
use shale_source_protocol::validate::{check_id, check_len, check_text, MAX_TEXT};
use shale_source_protocol::{methods, BlobHandle, Header, HttpRequest, HttpResponse, NetAck, NetClose, NetConnect, NetConnected, NetData, StreamKind};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};

/// The most requests answered at the same moment.
const MAX_AT_ONCE: usize = 8;
/// The most streams open at once (each is a relay with a thread).
const MAX_OPEN_STREAMS: usize = 16;
/// The biggest answer body of `http/request`: it travels as base64 in one line of the protocol (1 MiB at most). A bigger
/// body is a blob handle later.
const MAX_BODY: u64 = 512 * 1024;
/// The longest URL, in bytes.
const MAX_URL: usize = 8 * 1024;
/// The most headers of one request.
const MAX_HEADERS: usize = 64;

/// What the host knows of an account for the connection service: what `http/request` needs, and what `net/connect`
/// needs when the account has streams.
#[derive(Clone)]
pub struct NetAccount {
    pub connect: ConnectAccount,
    pub streams: Option<StreamAccount>,
}

impl std::fmt::Debug for NetAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NetAccount").field("connect", &self.connect).field("streams", &self.streams.is_some()).finish()
    }
}

/// How the host makes the [`NetAccount`] of an account when a request names it (EXT-094): its credentials are read from the
/// keyring then, on the thread that answers the request, so a changed or renewed secret is used and the UI thread never waits
/// for a keyring.
pub type Builder = Arc<dyn Fn() -> Result<NetAccount, String> + Send + Sync>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn invalid(why: impl Into<String>) -> RpcError {
    RpcError::new(INVALID_PARAMS, why)
}

fn failed(why: impl Into<String>) -> RpcError {
    RpcError::new(INTERNAL_ERROR, why)
}

fn parse<T: DeserializeOwned>(params: &Value) -> Result<T, RpcError> {
    serde_json::from_value(params.clone()).map_err(|e| invalid(e.to_string()))
}

fn checked(r: Result<(), shale_source_protocol::validate::ValidationError>) -> Result<(), RpcError> {
    r.map_err(|e| invalid(e.to_string()))
}

/// The accounts of one extension and the streams it has open.
#[derive(Default)]
pub struct NetService {
    accounts: Mutex<HashMap<String, NetAccount>>,
    built: Mutex<HashMap<String, Builder>>,
    relays: Mutex<HashMap<u64, Relay>>,
    next: AtomicU64,
    active: AtomicUsize,
    /// The spool for `to_blob` and the most bytes of a body that goes into it (EXT-101).
    spool: Mutex<Option<(Arc<Spool>, u64)>>,
}

impl NetService {
    pub fn new() -> NetService {
        NetService::default()
    }

    /// Built for tests only until the host serves `to_blob` in the app.
    #[cfg(test)]
    /// The spool that the body of a request with `to_blob` goes into, and the cap of such a body (EXT-101); without it a
    /// request with `to_blob` is refused.
    pub fn set_spool(&self, spool: Arc<Spool>, max_bytes: u64) {
        *lock(&self.spool) = Some((spool, max_bytes));
    }

    /// An account the extension may name, made once: its grant and the credentials the host adds. The app registers its
    /// accounts with [`NetService::set_built`]; this is for the tests of the service.
    #[cfg(test)]
    pub fn add_account(&self, id: &str, account: NetAccount) {
        lock(&self.accounts).insert(id.to_string(), account);
    }

    /// The accounts the host makes when a request names them, exactly these (EXT-094): what an earlier call set is dropped.
    pub fn set_built(&self, accounts: HashMap<String, Builder>) {
        *lock(&self.built) = accounts;
    }

    /// Whether a request for account `id` would be answered with a connection made by the host (tests).
    #[cfg(test)]
    pub fn knows(&self, id: &str) -> bool {
        lock(&self.accounts).contains_key(id) || lock(&self.built).contains_key(id)
    }

    /// Whether the host answers `method` with this service (the other services are not here yet).
    pub fn handles(method: &str) -> bool {
        matches!(method, methods::NET_CONNECT | methods::HTTP_REQUEST)
    }

    /// How many streams are open (a relay that ended is not counted).
    pub fn open_streams(&self) -> usize {
        let mut relays = lock(&self.relays);
        relays.retain(|_, r| !r.is_finished());
        relays.len()
    }

    fn account(&self, id: &str) -> Result<NetAccount, RpcError> {
        checked(check_id("account", id))?;
        if let Some(a) = lock(&self.accounts).get(id) {
            return Ok(a.clone());
        }
        let builder = lock(&self.built).get(id).cloned();
        match builder {
            Some(build) => build().map_err(failed),
            None => Err(invalid("is an account this extension has no connection for")),
        }
    }

    /// What the extension said about one of its streams (EXT-061). Never waits: the bytes are queued for the relay's
    /// own thread. A stream the host does not know (it ended) is ignored; one that got more than its window is closed.
    pub fn on_event(&self, event: StreamEvent) {
        let mut relays = lock(&self.relays);
        match event {
            StreamEvent::Data { stream, bytes } => {
                if relays.get(&stream).is_some_and(|r| r.write(bytes).is_err()) {
                    relays.remove(&stream);
                }
            }
            StreamEvent::Ack { stream, bytes } => {
                if let Some(r) = relays.get(&stream) {
                    r.ack(bytes);
                }
            }
            StreamEvent::Close { stream } => {
                if let Some(r) = relays.remove(&stream) {
                    r.close();
                }
            }
        }
    }

    /// Answers one request of `net/connect` or `http/request`, waiting as long as the server takes: the answer goes to
    /// `out`, and for a stream the bytes start to follow only after it.
    pub fn handle(&self, r: &Request, out: &Sender<Message>) {
        let (outcome, started) = match r.method.as_str() {
            methods::NET_CONNECT => match self.connect(&r.params, out) {
                Ok((v, id)) => (Ok(v), Some(id)),
                Err(e) => (Err(e), None),
            },
            methods::HTTP_REQUEST => (self.http(&r.params), None),
            other => (Err(RpcError::new(METHOD_NOT_FOUND, format!("the host does not offer {other} here"))), None),
        };
        let _ = out.send(match outcome {
            Ok(v) => Message::ok(r.id.clone(), v),
            Err(e) => Message::err(r.id.clone(), e),
        });
        let relays = lock(&self.relays);
        if let Some(relay) = started.and_then(|id| relays.get(&id)) {
            relay.go();
        }
    }

    /// Answers on a thread of its own; refuses at once when too many are running.
    pub fn spawn_answer(self: &Arc<Self>, request: Request, out: Sender<Message>) {
        let id = request.id.clone();
        if self.active.fetch_add(1, Ordering::SeqCst) >= MAX_AT_ONCE {
            self.active.fetch_sub(1, Ordering::SeqCst);
            let _ = out.send(Message::err(id, failed("the host is answering too many requests of this extension at once")));
            return;
        }
        let me = Arc::clone(self);
        let reply = out.clone();
        let spawned = std::thread::Builder::new().name("extension-net".into()).spawn(move || {
            me.handle(&request, &reply);
            me.active.fetch_sub(1, Ordering::SeqCst);
        });
        if let Err(e) = spawned {
            self.active.fetch_sub(1, Ordering::SeqCst);
            let _ = out.send(Message::err(id, failed(format!("could not start the request: {e}"))));
        }
    }

    fn connect(&self, params: &Value, out: &Sender<Message>) -> Result<(Value, u64), RpcError> {
        let p: NetConnect = parse(params)?;
        checked(check_text("host", &p.host, 253))?;
        if p.host.is_empty() || p.host.chars().any(char::is_control) {
            return Err(invalid("host is empty or has a control character"));
        }
        let kind = match &p.kind {
            StreamKind::Imap => Kind::Imap,
            StreamKind::Smtp => Kind::Smtp,
            StreamKind::Tls => Kind::Tls,
            StreamKind::Other(name) => return Err(invalid(format!("the host opens no stream of kind {name:?}"))),
        };
        let account = self.account(&p.account)?;
        let Some(streams) = account.streams else { return Err(failed("this account has no stream connections")) };
        if self.open_streams() >= MAX_OPEN_STREAMS {
            return Err(failed("this extension has too many streams open"));
        }
        let opened = stream::open(&streams, kind, &p.host, p.port).map_err(failed)?;
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let relay = Relay::start(opened, sink(id, out.clone())).map_err(failed)?;
        lock(&self.relays).insert(id, relay);
        let connected = serde_json::to_value(NetConnected { stream: id }).map_err(|e| failed(e.to_string()))?;
        Ok((connected, id))
    }

    /// The request of `p` for its account, with the body read up to `max_bytes` (the answer travels as base64 in one line or
    /// goes into the spool, so the caps differ).
    fn send(&self, p: &HttpRequest, max_bytes: u64) -> Result<HttpReply, RpcError> {
        checked(check_text("method", &p.method, 32))?;
        checked(check_text("url", &p.url, MAX_URL))?;
        checked(check_len("headers", p.headers.len(), MAX_HEADERS))?;
        for h in &p.headers {
            checked(check_text("headers.name", &h.name, MAX_TEXT))?;
            checked(check_text("headers.value", &h.value, MAX_TEXT))?;
        }
        if let Some(body) = &p.body {
            checked(check_text("body", body, MAX_BODY as usize))?;
        }
        let account = self.account(&p.account)?.connect;
        let mut req = ConnectRequest::new(&p.method, &p.url).max_bytes(max_bytes);
        for h in &p.headers {
            req = req.header(&h.name, &h.value);
        }
        if let Some(body) = &p.body {
            req = req.body(body);
        }
        req.follow = p.follow;
        let reply = request(&account, &req).map_err(failed)?;
        if reply.body.len() as u64 > max_bytes {
            return Err(failed(format!("the answer is more than {max_bytes} bytes")));
        }
        Ok(reply)
    }

    /// `http/request` with `to_blob` (EXT-101): the body goes into the spool, never into the message; the answer is the
    /// status and the blob. A body over `max_bytes` is refused.
    pub fn http_blob(&self, p: &HttpRequest, max_bytes: u64) -> Result<(u16, BlobHandle), RpcError> {
        let Some((spool, _)) = lock(&self.spool).clone() else { return Err(failed("this add-on has no spool for files")) };
        let reply = self.send(p, max_bytes)?;
        let handle = spool.put(&reply.body).map_err(|e| failed(e.to_string()))?;
        Ok((reply.status, handle))
    }

    fn http(&self, params: &Value) -> Result<Value, RpcError> {
        let p: HttpRequest = parse(params)?;
        if p.to_blob {
            let Some((_, cap)) = lock(&self.spool).clone() else { return Err(failed("this add-on has no spool for files")) };
            let (status, blob) = self.http_blob(&p, cap)?;
            let response = HttpResponse { status, headers: vec![], body_base64: String::new(), blob: Some(blob) };
            return serde_json::to_value(response).map_err(|e| failed(e.to_string()));
        }
        let reply = self.send(&p, MAX_BODY)?;
        let headers = reply.headers.into_iter().map(|(name, value)| Header { name, value }).collect();
        let response = HttpResponse { status: reply.status, headers, body_base64: crate::encoding::base64_encode(&reply.body), blob: None };
        serde_json::to_value(response).map_err(|e| failed(e.to_string()))
    }
}

/// Turns what happens on stream `id` into the protocol's messages to the extension: its bytes as `net/data`, what the
/// host wrote for it as `net/ack`, and the end as `net/close`.
fn sink(id: u64, out: Sender<Message>) -> Box<dyn Fn(Event) + Send> {
    Box::new(move |event| {
        let message = match event {
            Event::Data(bytes) => Message::notification(methods::NET_DATA, NetData { stream: id, data_base64: crate::encoding::base64_encode(&bytes) }),
            Event::Wrote(n) => Message::notification(methods::NET_ACK, NetAck { stream: id, bytes: n as u64 }),
            Event::Closed => Message::notification(methods::NET_CLOSE, NetClose { stream: id }),
        };
        let _ = out.send(message);
    })
}
