//! The host's answer to `net/connect` and `http/request` (EXT-018, EXT-042, EXT-062): the connection service of
//! `connect/` offered to one extension. The extension names an account (one the host registered for it), the host
//! checks the account's grant, adds the credentials or signs in, and answers with the HTTP reply or with where the
//! signed-in stream can be picked up ([`crate::connect::relay`], EXT-061). Nothing the extension sends or gets back
//! holds a password or a token.
//!
//! A request can take seconds (a connect, a TLS handshake, a sign-in, a slow server), so [`NetService::spawn_answer`]
//! answers on a thread of its own and the supervisor of the host never waits for it; only a few run at once and only
//! a few streams are open at once, so an extension that floods the service gets an error and no more threads.

use crate::connect::http::{request, HttpRequest as ConnectRequest};
use crate::connect::relay::Relay;
use crate::connect::stream::{self, Kind, StreamAccount};
use crate::connect::ConnectAccount;
use serde::de::DeserializeOwned;
use serde_json::Value;
use shale_source_protocol::framing::{Message, Request, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND};
use shale_source_protocol::validate::{check_id, check_len, check_text, MAX_TEXT};
use shale_source_protocol::{methods, Header, HttpRequest, HttpResponse, NetConnect, NetConnected, StreamKind, StreamRelay};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};

/// The most requests answered at the same moment.
const MAX_AT_ONCE: usize = 8;
/// The most streams open at once (each is a relay with a thread and a port).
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
    relays: Mutex<HashMap<u64, Relay>>,
    next: AtomicU64,
    active: AtomicUsize,
}

impl NetService {
    pub fn new() -> NetService {
        NetService::default()
    }

    /// An account the extension may name: its grant and the credentials the host adds.
    pub fn add_account(&self, id: &str, account: NetAccount) {
        lock(&self.accounts).insert(id.to_string(), account);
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
        lock(&self.accounts).get(id).cloned().ok_or_else(|| invalid("is an account this extension has no connection for"))
    }

    /// Answers one request of `net/connect` or `http/request`, waiting as long as the server takes.
    pub fn answer(&self, r: &Request) -> Message {
        let outcome = match r.method.as_str() {
            methods::NET_CONNECT => self.connect(&r.params),
            methods::HTTP_REQUEST => self.http(&r.params),
            other => Err(RpcError::new(METHOD_NOT_FOUND, format!("the host does not offer {other} here"))),
        };
        match outcome {
            Ok(v) => Message::ok(r.id.clone(), v),
            Err(e) => Message::err(r.id.clone(), e),
        }
    }

    /// Answers on a thread of its own and sends the answer to `out`; refuses at once when too many are running.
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
            let answer = me.answer(&request);
            me.active.fetch_sub(1, Ordering::SeqCst);
            let _ = reply.send(answer);
        });
        if let Err(e) = spawned {
            self.active.fetch_sub(1, Ordering::SeqCst);
            let _ = out.send(Message::err(id, failed(format!("could not start the request: {e}"))));
        }
    }

    fn connect(&self, params: &Value) -> Result<Value, RpcError> {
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
        let relay = Relay::start(opened).map_err(failed)?;
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let connected = NetConnected { stream: id, relay: StreamRelay { port: relay.port, nonce: relay.nonce.clone() } };
        lock(&self.relays).insert(id, relay);
        serde_json::to_value(connected).map_err(|e| failed(e.to_string()))
    }

    fn http(&self, params: &Value) -> Result<Value, RpcError> {
        let p: HttpRequest = parse(params)?;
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
        let mut req = ConnectRequest::new(&p.method, &p.url).max_bytes(MAX_BODY);
        for h in &p.headers {
            req = req.header(&h.name, &h.value);
        }
        if let Some(body) = &p.body {
            req = req.body(body);
        }
        req.follow = p.follow;
        let reply = request(&account, &req).map_err(failed)?;
        let headers = reply.headers.into_iter().map(|(name, value)| Header { name, value }).collect();
        let response = HttpResponse { status: reply.status, headers, body_base64: crate::encoding::base64_encode(&reply.body) };
        serde_json::to_value(response).map_err(|e| failed(e.to_string()))
    }
}
