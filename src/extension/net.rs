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
use super::net_write::{WritePermit, Writes};
use super::services::spool::Spool;
use crate::connect::budget::Budget;
use crate::connect::http::{request, HttpReply, HttpRequest as ConnectRequest};
use crate::connect::relay::{Event, Limits, Relay};
use crate::connect::stream::{self, Kind, StreamAccount};
use crate::connect::write_pass::WriteForm;
use crate::connect::ConnectAccount;
use serde::de::DeserializeOwned;
use serde_json::Value;
use shale_source_protocol::framing::{Message, Request, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND};
use shale_source_protocol::validate::{check_id, check_len, check_text, Validate, MAX_TEXT};
use shale_source_protocol::{methods, BlobHandle, Header, HttpChunk, HttpRead, HttpRequest, HttpResponse, LargeBody, Manifest, NetAck, NetClose, NetConnect, NetConnected, NetData, StreamKind};
use shale_source_protocol::{MAX_LARGE_BODY, MAX_READ_CHUNK, MAX_TAIL_READ};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The most requests answered at the same moment.
const MAX_AT_ONCE: usize = 8;
/// The most streams open at once (each is a relay with a thread): 8 (SEC-078, ADR-0065 section 5.5).
const MAX_OPEN_STREAMS: usize = crate::netlimits::MAX_CONNECTIONS;
/// The biggest answer body of `http/request` that travels in the answer itself: it is base64 in one line of the protocol
/// (1 MiB at most). A bigger body is kept for `http/read` when the add-on negotiated `http-read` (EXT-110), else an error.
const MAX_BODY: u64 = 512 * 1024;
/// How long the host keeps a big answer that the add-on has not read to the end (EXT-110).
const LARGE_TTL: Duration = Duration::from_secs(10 * 60);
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
    /// The streams being opened right now: they count toward the limit before they are in `relays`, so eight requests at
    /// once cannot all pass the check.
    opening: AtomicUsize,
    /// The bytes this run of the extension may still move, both ways, streams and `http/request` together (SEC-078).
    budget: Arc<Budget>,
    next: AtomicU64,
    active: AtomicUsize,
    /// The spool for `to_blob` and the most bytes of a body that goes into it (EXT-101).
    spool: Mutex<Option<(Arc<Spool>, u64)>>,
    /// Whether the add-on of the running link negotiated `http-read` (EXT-110).
    large_on: AtomicBool,
    /// Whether the add-on of the running link negotiated `http-tail` (EXT-418).
    tail_on: AtomicBool,
    /// The big answers this add-on may read with `http/read`, by handle: the table of one add-on, so no other add-on's
    /// handle is in it.
    large: Mutex<HashMap<u64, Large>>,
    next_large: AtomicU64,
    large_ttl: Mutex<Option<Duration>>,
    /// The session cookies of this run, by account (EXT-135): none while the service keeps no session (every add-on but a sink run).
    session: Mutex<Option<HashMap<String, super::jar::Jar>>>,
    /// Where `from_input` reads from (EXT-134): none while the service serves no sink run.
    uploads: Mutex<Option<Uploads>>,
    /// The response headers of the target's own that an account's helper gets, by account (EXT-135): the sink's `response_headers`; none for any other account.
    passed: Mutex<HashMap<String, Vec<String>>>,
    /// The output folder of a sink run and the most bytes of a body taken from it (EXT-134): none while the service serves no sink run.
    outputs: Mutex<Option<(std::path::PathBuf, u64)>>,
    /// Set for an add-on that only reads (EXT-442): the paths it may `POST` to.
    read_only: Mutex<Option<Vec<String>>>,
    /// The writing forms of its manifest and the permits that are out (EXT-594).
    writes: Arc<Writes>,
}

/// The input folder of a sink run and what a body may be taken from it.
struct Uploads {
    dir: std::path::PathBuf,
    /// The most bytes of one file.
    cap: u64,
    /// Whether `sink/open` of this run made the copy of this name.
    opened: Arc<dyn Fn(&str) -> bool + Send + Sync>,
}

/// A big answer kept in the spool (EXT-110).
struct Large {
    blob: BlobHandle,
    at: Instant,
}

impl NetService {
    pub fn new() -> NetService {
        NetService::default()
    }

    /// Holds the add-on to its manifest's `read_only` and `read_posts` (EXT-442). It only narrows: a manifest without `read_only` changes nothing.
    /// Without a manifest nothing is known about the add-on, so it is held to `GET` and `HEAD`, gets no streams and no permit to write. The writing forms of
    /// `[shared_lists]` are kept for [`NetService::permit_write`] (EXT-594).
    pub fn limit_to_reads(&self, manifest: Option<&Manifest>) {
        let posts = match manifest {
            Some(m) if !m.read_only => return,
            Some(m) => m.read_posts.clone(),
            None => Vec::new(),
        };
        let forms = manifest.and_then(|m| m.shared_lists.as_ref()).map_or(&[][..], |l| l.write.as_slice());
        self.writes.set_forms(forms.iter().map(|f| WriteForm { method: f.method.clone(), path: f.path.clone() }).collect());
        *lock(&self.read_only) = Some(posts);
    }

    /// The permit for one writing request of `account`, for the one change the host is about to ask (EXT-594); none for an add-on without writing forms, or
    /// while one of this account is out.
    pub fn permit_write(&self, account: &str) -> Option<WritePermit> {
        self.writes.permit(account)
    }

    /// The permits and forms, for tests that stand in for the helper.
    #[cfg(test)]
    pub(crate) fn writes(&self) -> &Writes {
        &self.writes
    }

    /// The headers of an answer that start with `X` which the helper of `account` gets: the sink's `response_headers` (EXT-135). No other is passed on.
    pub fn set_response_headers(&self, account: &str, names: Vec<String>) {
        lock(&self.passed).insert(account.to_string(), names);
    }

    /// The service keeps the cookies the servers set, for this run only and per account, and sends them back to the account's own server (EXT-135).
    pub fn keep_session(&self) {
        *lock(&self.session) = Some(HashMap::new());
    }

    /// A body may be the file `from_input` names below `dir`, when `opened` says `sink/open` made it in this run and it is at most `cap` bytes (EXT-134).
    pub fn set_uploads(&self, dir: std::path::PathBuf, cap: u64, opened: Arc<dyn Fn(&str) -> bool + Send + Sync>) {
        *lock(&self.uploads) = Some(Uploads { dir, cap, opened });
    }

    /// A body may be a file the helper wrote in its output folder `dir`, a plain file of at most `cap` bytes (`from_output`, EXT-134).
    pub fn set_outputs(&self, dir: std::path::PathBuf, cap: u64) {
        *lock(&self.outputs) = Some((dir, cap));
    }

    /// The file a `from_output` names: a plain name, a regular file (no link) of the output folder of at most the cap.
    pub(crate) fn output_path(&self, name: &str) -> Result<std::path::PathBuf, RpcError> {
        let guard = lock(&self.outputs);
        let Some((dir, cap)) = guard.as_ref() else { return Err(invalid("from_output: this add-on has no output folder")) };
        let plain = !name.is_empty() && !name.starts_with('.') && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
        if !plain {
            return Err(invalid("from_output: is not a plain file name"));
        }
        let path = dir.join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() && m.len() <= *cap => Ok(path),
            Ok(m) if m.is_file() => Err(invalid(format!("from_output: the file is more than {cap} bytes"))),
            _ => Err(invalid("from_output: is not a plain file of the output folder")),
        }
    }

    /// The file a `from_input` names: a plain name that `sink/open` made in this run, a regular file (no link) of at most the cap.
    pub(crate) fn upload_path(&self, name: &str) -> Result<std::path::PathBuf, RpcError> {
        let guard = lock(&self.uploads);
        let Some(u) = guard.as_ref() else { return Err(invalid("from_input: this add-on has no input folder")) };
        let plain = !name.is_empty() && !name.starts_with('.') && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
        if !plain || !(u.opened)(name) {
            return Err(invalid("from_input: is not a copy that sink/open made in this run"));
        }
        let path = u.dir.join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() && m.len() <= u.cap => Ok(path),
            Ok(m) if m.is_file() => Err(invalid(format!("from_input: the file is more than {} bytes", u.cap))),
            _ => Err(invalid("from_input: is not a plain file of the input folder")),
        }
    }

    /// The spool that the body of a request with `to_blob` goes into, and the cap of such a body (EXT-101); without it a
    /// request with `to_blob` is refused.
    pub fn set_spool(&self, spool: Arc<Spool>, max_bytes: u64) {
        *lock(&self.spool) = Some((spool, max_bytes));
    }

    /// Whether the add-on of the running link negotiated `http-read`: the host then keeps an answer over one line for `http/read`
    /// instead of refusing it (EXT-110). Set when the `hello` agreed, and off again with [`NetService::end_link`].
    pub fn set_large_answers(&self, on: bool) {
        self.large_on.store(on, Ordering::SeqCst);
    }

    /// Whether the add-on of the running link negotiated `http-tail`: a request may then ask for only the end of the answer (EXT-418). Set when the `hello` agreed,
    /// and off again with [`NetService::end_link`].
    pub fn set_tail_answers(&self, on: bool) {
        self.tail_on.store(on, Ordering::SeqCst);
    }

    /// The add-on stopped: its big answers are dropped from the spool and the features are off until the next `hello` (EXT-110, EXT-418).
    pub fn end_link(&self) {
        self.writes.close_all();
        self.set_large_answers(false);
        self.set_tail_answers(false);
        let entries: Vec<Large> = lock(&self.large).drain().map(|(_, l)| l).collect();
        if let Some((spool, _)) = lock(&self.spool).clone() {
            for l in entries {
                spool.remove(&l.blob);
            }
        }
    }

    /// How many big answers are kept (tests).
    #[cfg(test)]
    pub fn large_kept(&self) -> usize {
        lock(&self.large).len()
    }

    /// A shorter time limit for the big answers (tests).
    #[cfg(test)]
    pub fn set_large_ttl(&self, ttl: Duration) {
        *lock(&self.large_ttl) = Some(ttl);
    }

    /// Drops the big answers that nobody finished within the time limit (EXT-110).
    fn purge_large(&self) {
        let ttl = lock(&self.large_ttl).unwrap_or(LARGE_TTL);
        let expired: Vec<Large> = {
            let mut table = lock(&self.large);
            let old: Vec<u64> = table.iter().filter(|(_, l)| l.at.elapsed() >= ttl).map(|(h, _)| *h).collect();
            old.into_iter().filter_map(|h| table.remove(&h)).collect()
        };
        if let Some((spool, _)) = lock(&self.spool).clone() {
            for l in expired {
                spool.remove(&l.blob);
            }
        }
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
        matches!(method, methods::NET_CONNECT | methods::HTTP_REQUEST | methods::HTTP_READ)
    }

    /// A smaller byte budget for this run (tests: none moves 2 GiB).
    #[cfg(test)]
    pub fn set_byte_budget(&self, cap: u64) {
        self.budget.set_cap(cap);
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
        let asked = Instant::now();
        let (outcome, started) = match r.method.as_str() {
            methods::NET_CONNECT => match self.connect(&r.params, out) {
                Ok((v, id)) => (Ok(v), Some(id)),
                Err(e) => (Err(e), None),
            },
            methods::HTTP_REQUEST => (self.http(&r.params), None),
            methods::HTTP_READ => (self.read(&r.params), None),
            other => (Err(RpcError::new(METHOD_NOT_FOUND, format!("the host does not offer {other} here"))), None),
        };
        if let Some(line) = super::host::slow_answer(&r.method, asked.elapsed()) {
            tracing::warn!("{line}");
        }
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
        let answer_id = id.clone();
        let spawned = std::thread::Builder::new().name("extension-net".into()).spawn(move || {
            // (a panic still answers the add-on, and the request is no longer counted as running, CRASH-012)
            if crate::jobs::catch_job(crate::job_failure::Job::AddonNetwork, || me.handle(&request, &reply)).is_err() {
                let _ = reply.send(Message::err(answer_id, failed("the request stopped because of an error in Shale")));
            }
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
        // a stream is a way to send anything: an add-on that only reads gets none
        if lock(&self.read_only).is_some() {
            return Err(failed("this add-on only reads: it gets no streams"));
        }
        let account = self.account(&p.account)?;
        let Some(streams) = account.streams else { return Err(failed("this account has no stream connections")) };
        let others_opening = self.opening.fetch_add(1, Ordering::SeqCst);
        let opened = self.open_stream(&streams, kind, &p, others_opening, out);
        self.opening.fetch_sub(1, Ordering::SeqCst);
        let id = opened?;
        let connected = serde_json::to_value(NetConnected { stream: id }).map_err(|e| failed(e.to_string()))?;
        Ok((connected, id))
    }

    /// Opens the stream, starts its relay and keeps it; `others_opening` streams were being opened already. A stream refused
    /// here for a limit is a line of the connection log like any refusal at open (SEC-077).
    fn open_stream(&self, streams: &StreamAccount, kind: Kind, p: &NetConnect, others_opening: usize, out: &Sender<Message>) -> Result<u64, RpcError> {
        let refusal = if self.open_streams() + others_opening >= MAX_OPEN_STREAMS {
            Some(format!("limit: this extension has too many streams open (at most {MAX_OPEN_STREAMS})"))
        } else if self.budget.exhausted() {
            Some(Budget::reason())
        } else {
            None
        };
        if let Some(why) = refusal {
            let line = crate::connlog::Line { who: &streams.who, host: &p.host, port: p.port, verdict: crate::connlog::Verdict::Refused(why.clone()), sent: 0, received: 0, duration: Duration::ZERO };
            crate::connlog::record(&line);
            return Err(failed(why));
        }
        let opened = stream::open(streams, kind, &p.host, p.port).map_err(failed)?;
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let limits = Limits::new(kind == Kind::Imap, Arc::clone(&self.budget));
        let relay = Relay::start(opened, sink(id, out.clone()), limits).map_err(failed)?;
        lock(&self.relays).insert(id, relay);
        Ok(id)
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
        if self.budget.exhausted() {
            return Err(failed(Budget::reason()));
        }
        let mut req = ConnectRequest::new(&p.method, &p.url).max_bytes(max_bytes);
        for h in &p.headers {
            req = req.header(&h.name, &h.value);
        }
        if let Some(body) = &p.body {
            req = req.body(body);
        }
        if let Some(name) = &p.from_input {
            if p.body.is_some() || !matches!(p.method.as_str(), "POST" | "PUT" | "PATCH") {
                return Err(invalid("from_input: needs POST, PUT or PATCH and no body"));
            }
            req.upload = Some(self.upload_path(name)?);
        }
        if let Some(name) = &p.from_output {
            if p.body.is_some() || p.from_input.is_some() || !matches!(p.method.as_str(), "POST" | "PUT" | "PATCH") {
                return Err(invalid("from_output: needs POST, PUT or PATCH and no body"));
            }
            req.upload = Some(self.output_path(name)?);
        }
        req.session_cookies = lock(&self.session).as_ref().and_then(|jar| jar.get(&p.account)).and_then(|j| j.header());
        req.follow = p.follow;
        req.read_only = lock(&self.read_only).clone();
        req.write = self.writes.pass(&p.account);
        req.tail = p.tail_bytes.map(|t| t as usize);
        let sent = p.body.as_ref().map_or(0, |b| b.len() as u64) + req.upload.as_ref().and_then(|file| std::fs::metadata(file).ok()).map_or(0, |m| m.len());
        let mut reply = request(&account, &req).map_err(failed)?;
        // a read of the end spends the whole length of the body that was read, not only the end that is kept (EXT-418, SEC-078)
        self.budget.spend(sent + reply.tail_of.unwrap_or(reply.body.len() as u64)).map_err(failed)?;
        let passed = lock(&self.passed).get(&p.account).cloned().unwrap_or_default();
        for (name, value) in std::mem::take(&mut reply.x_headers) {
            // `Link` (paging, RFC 8288) holds no secret and is capped by the client: every add-on gets it, like `ETag` (EXT-305); so do the rate-limit
            // counters `X-RateLimit-*`, which are numbers about the account's quota (FRG-113)
            if name.eq_ignore_ascii_case("link") || name.get(..12).is_some_and(|p| p.eq_ignore_ascii_case("x-ratelimit-")) || passed.iter().any(|w| w.eq_ignore_ascii_case(&name)) {
                reply.headers.push((name, value));
            }
        }
        // the cookies of an answer of the account's own server are kept for this run, those of any other host are not (EXT-135)
        if !reply.set_cookies.is_empty() {
            if let (Some(jar), Ok(origin)) = (lock(&self.session).as_mut(), crate::http_curl::Origin::parse(&reply.url)) {
                if account.grant.is_own(&origin.host, origin.port) {
                    jar.entry(p.account.clone()).or_default().absorb(&reply.set_cookies, &origin.host);
                }
            }
        }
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

    /// `http/request` with `tail_bytes` (EXT-418): the add-on gets the end of the body and the length of the whole, inline, whatever else was agreed. Nothing of the
    /// body goes into the spool, and no text of it is in an error.
    fn http_tail(&self, p: &HttpRequest) -> Result<Value, RpcError> {
        if !self.tail_on.load(Ordering::SeqCst) {
            return Err(invalid("tail_bytes needs the feature http-tail in both hellos"));
        }
        checked(p.validate())?;
        let reply = self.send(p, MAX_TAIL_READ)?;
        let headers: Vec<Header> = reply.headers.into_iter().map(|(name, value)| Header { name, value }).collect();
        let whole = reply.tail_of.unwrap_or(reply.body.len() as u64);
        let response = HttpResponse { status: reply.status, headers, body_base64: crate::encoding::base64_encode(&reply.body), blob: None, large: None, tail_of: Some(whole) };
        serde_json::to_value(response).map_err(|e| failed(e.to_string()))
    }

    fn http(&self, params: &Value) -> Result<Value, RpcError> {
        let p: HttpRequest = parse(params)?;
        if p.tail_bytes.is_some() {
            return self.http_tail(&p);
        }
        if p.to_blob {
            let Some((spool, cap)) = lock(&self.spool).clone() else { return Err(failed("this add-on has no spool for files")) };
            let (status, blob) = self.http_blob(&p, cap)?;
            // the body of an error is no file, and an add-on cannot release a blob: it is dropped here (EXT-101)
            let blob = if (200..=299).contains(&status) {
                Some(blob)
            } else {
                spool.remove(&blob);
                None
            };
            let response = HttpResponse { status, headers: vec![], body_base64: String::new(), blob, large: None, tail_of: None };
            return serde_json::to_value(response).map_err(|e| failed(e.to_string()));
        }
        let large = self.large_on.load(Ordering::SeqCst);
        let reply = self.send(&p, if large { MAX_LARGE_BODY } else { MAX_BODY })?;
        let headers: Vec<Header> = reply.headers.into_iter().map(|(name, value)| Header { name, value }).collect();
        if reply.body.len() as u64 > MAX_BODY {
            return self.keep_large(reply.status, headers, &reply.body);
        }
        let response = HttpResponse { status: reply.status, headers, body_base64: crate::encoding::base64_encode(&reply.body), blob: None, large: None, tail_of: None };
        serde_json::to_value(response).map_err(|e| failed(e.to_string()))
    }
}

impl NetService {
    /// An answer over one line goes into the spool and the add-on gets its handle (EXT-110); the spool's limit is the add-on's.
    fn keep_large(&self, status: u16, headers: Vec<Header>, body: &[u8]) -> Result<Value, RpcError> {
        self.purge_large();
        let Some((spool, _)) = lock(&self.spool).clone() else { return Err(failed("this add-on has no spool for big answers")) };
        let blob = spool.put(body).map_err(|e| failed(e.to_string()))?;
        let handle = self.next_large.fetch_add(1, Ordering::SeqCst) + 1;
        let large = LargeBody { handle, size: blob.size, sha256: blob.sha256.clone() };
        lock(&self.large).insert(handle, Large { blob, at: Instant::now() });
        let response = HttpResponse { status, headers, body_base64: String::new(), blob: None, large: Some(large), tail_of: None };
        serde_json::to_value(response).map_err(|e| failed(e.to_string()))
    }

    /// `http/read` (EXT-110): a chunk of the add-on's own big answer. Only the table of this add-on is searched, so a handle of
    /// another add-on, an unknown, finished or expired one, and an offset at or past the end are the same error. The entry and its
    /// file go when the end was read.
    fn read(&self, params: &Value) -> Result<Value, RpcError> {
        if !self.large_on.load(Ordering::SeqCst) {
            return Err(RpcError::new(METHOD_NOT_FOUND, "http/read needs the feature http-read in both hellos"));
        }
        let p: HttpRead = parse(params)?;
        self.purge_large();
        let Some(blob) = lock(&self.large).get(&p.handle).map(|l| l.blob.clone()) else {
            return Err(invalid("handle is not an answer of this add-on that is still kept"));
        };
        if p.offset >= blob.size {
            return Err(invalid("offset is at or past the end of the answer"));
        }
        let Some((spool, _)) = lock(&self.spool).clone() else { return Err(failed("this add-on has no spool for big answers")) };
        let bytes = spool.read_range(&blob, p.offset, MAX_READ_CHUNK).map_err(|e| failed(e.to_string()))?;
        let eof = p.offset + bytes.len() as u64 >= blob.size;
        if eof {
            lock(&self.large).remove(&p.handle);
            spool.remove(&blob);
        }
        let chunk = HttpChunk { data_base64: crate::encoding::base64_encode(&bytes), eof };
        serde_json::to_value(chunk).map_err(|e| failed(e.to_string()))
    }
}

/// Turns what happens on stream `id` into the protocol's messages to the extension: its bytes as `net/data`, what the
/// host wrote for it as `net/ack`, and the end as `net/close`, with the reason when a limit ended it.
fn sink(id: u64, out: Sender<Message>) -> Box<dyn Fn(Event) + Send> {
    Box::new(move |event| {
        let message = match event {
            Event::Data(bytes) => Message::notification(methods::NET_DATA, NetData { stream: id, data_base64: crate::encoding::base64_encode(&bytes) }),
            Event::Wrote(n) => Message::notification(methods::NET_ACK, NetAck { stream: id, bytes: n as u64 }),
            Event::Closed => Message::notification(methods::NET_CLOSE, NetClose { stream: id, reason: None }),
            Event::Limited(reason) => Message::notification(methods::NET_CLOSE, NetClose { stream: id, reason: Some(reason) }),
        };
        let _ = out.send(message);
    })
}
