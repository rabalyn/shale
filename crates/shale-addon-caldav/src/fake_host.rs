//! The fake host of CalDAV's tests (EXT-198): the SDK's fake host (`shale_addon_sdk::testing::FakeHost`, EXT-251: the record of calls, the
//! `changes`, the refusals, the cancelling, the waits and the host's side of a wire) with CalDAV's part on it. That part answers `http/request`
//! from the pretend CalDAV server with the login added the way EXT-094 says (the add-on sends none), after the check the host makes of the
//! address (its own server alone, EXT-042), and `http/read` for an answer over one line (EXT-110). It stands in for the host in the crate's
//! tests and, behind the `fake` feature, in the host-side suite.

use crate::fake_server::{FakeDav, PASSWORD, SERVER, USER};
use base64::Engine as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use shale_addon_sdk::testing::FakeHost as SdkHost;
use shale_addon_sdk::Host;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{methods, AccountRecord, Header, HttpChunk, HttpRead, HttpRequest, HttpResponse, LargeBody};
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// What a test does to a big answer before the add-on reads it: the host would never, so the add-on's own checks of size and hash are
/// what the test looks at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Damage {
    #[default]
    None,
    /// one byte of the body differs
    Flip,
}

/// What the answers of the host to `http/request` and `http/read` are made from: the handlers the SDK's fake host runs share it with the
/// test.
struct Server {
    /// the pretend server that answers `http/request`
    dav: FakeDav,
    /// the login the real host would add as `Authorization: Basic …` (EXT-094, EXT-194)
    user: String,
    password: String,
    /// the address of the account's own server: a request to any other is refused as the grant of the real host does
    server: String,
    /// every `http/request` as the add-on sent it, before the host added the login
    sent: Vec<HttpRequest>,
    /// Whether the host keeps an answer over one line for `http/read` (the feature `http-read`, EXT-110).
    large_answers: bool,
    large: HashMap<u64, Vec<u8>>,
    /// `(handle, offset)` of every `http/read`, in order.
    reads: Vec<(u64, u64)>,
    /// What is done to a big answer when it is read.
    damage: Damage,
}

fn bad(method: &str, e: impl std::fmt::Display) -> RpcError {
    RpcError::new(INVALID_PARAMS, format!("{method}: {e}"))
}

impl Server {
    /// What the host does with an answer over one line when the add-on listed `http-read` (EXT-110): keeps the body and answers with
    /// the handle, the size and the hash.
    fn keep_if_large(&mut self, mut answer: HttpResponse) -> HttpResponse {
        if !self.large_answers || answer.body_base64.len() <= 4 * (512 * 1024usize).div_ceil(3) {
            return answer;
        }
        let body = base64::engine::general_purpose::STANDARD.decode(answer.body_base64.as_bytes()).unwrap_or_default();
        let handle = self.large.len() as u64 + self.reads.len() as u64 + 1;
        let sha256: String = Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect();
        answer.large = Some(LargeBody { handle, size: body.len() as u64, sha256 });
        answer.body_base64 = String::new();
        self.large.insert(handle, body);
        answer
    }

    fn http_request(&mut self, params: Value) -> Result<Value, RpcError> {
        let method = methods::HTTP_REQUEST;
        let mut request: HttpRequest = serde_json::from_value(params).map_err(|e| bad(method, e))?;
        request.validate().map_err(|e| bad(method, e))?;
        self.sent.push(request.clone());
        if !crate::http::same_server(&request.url, &self.server) {
            return Err(RpcError::new(INTERNAL_ERROR, format!("{} is not on this account's list of servers; the account may not connect there", request.url)));
        }
        let login = base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", self.user, self.password));
        request.headers.push(Header { name: "Authorization".into(), value: format!("Basic {login}") });
        let answer = self.dav.handle(&request).map_err(|e| RpcError::new(INTERNAL_ERROR, e))?;
        Ok(serde_json::to_value(self.keep_if_large(answer)).unwrap_or(Value::Null))
    }

    fn http_read(&mut self, params: Value) -> Result<Value, RpcError> {
        let method = methods::HTTP_READ;
        let p: HttpRead = serde_json::from_value(params).map_err(|e| bad(method, e))?;
        self.reads.push((p.handle, p.offset));
        let Some(body) = self.large.get(&p.handle) else { return Err(bad(method, "handle is not an answer that is still kept")) };
        let mut body = body.clone();
        if p.offset >= body.len() as u64 {
            return Err(bad(method, "offset is at or past the end"));
        }
        if self.damage == Damage::Flip {
            body[0] ^= 1;
        }
        let from = p.offset as usize;
        let to = (from + shale_source_protocol::MAX_READ_CHUNK).min(body.len());
        let chunk = HttpChunk { data_base64: base64::engine::general_purpose::STANDARD.encode(&body[from..to]), eof: to == body.len() };
        chunk.validate().map_err(|e| bad(method, e))?;
        Ok(serde_json::to_value(chunk).unwrap_or(Value::Null))
    }
}

/// The pretend server, locked for the length of a statement (see [`FakeHost::dav`]).
pub struct DavGuard<'a>(MutexGuard<'a, Server>);

impl Deref for DavGuard<'_> {
    type Target = FakeDav;

    fn deref(&self) -> &FakeDav {
        &self.0.dav
    }
}

impl DerefMut for DavGuard<'_> {
    fn deref_mut(&mut self) -> &mut FakeDav {
        &mut self.0.dav
    }
}

/// The host as the add-on's tests and the host-side suite see it: the SDK's fake host (reached through `Deref`: `calls`, `changes`, `refuse`,
/// `cancelled`, `cancel_after`, `request_over`, …) and the pretend server with the login.
pub struct FakeHost {
    sdk: SdkHost,
    server: Arc<Mutex<Server>>,
}

impl Default for FakeHost {
    fn default() -> FakeHost {
        let server =
            Arc::new(Mutex::new(Server { dav: FakeDav::new(), user: USER.into(), password: PASSWORD.into(), server: SERVER.into(), sent: Vec::new(), large_answers: true, large: HashMap::new(), reads: Vec::new(), damage: Damage::None }));
        let mut sdk = SdkHost::new();
        let requests = Arc::clone(&server);
        sdk.on(methods::HTTP_REQUEST, move |params| requests.lock().unwrap_or_else(PoisonError::into_inner).http_request(params));
        let reads = Arc::clone(&server);
        sdk.on(methods::HTTP_READ, move |params| reads.lock().unwrap_or_else(PoisonError::into_inner).http_read(params));
        FakeHost { sdk, server }
    }
}

impl Deref for FakeHost {
    type Target = SdkHost;

    fn deref(&self) -> &SdkHost {
        &self.sdk
    }
}

impl DerefMut for FakeHost {
    fn deref_mut(&mut self) -> &mut SdkHost {
        &mut self.sdk
    }
}

impl FakeHost {
    pub fn new() -> FakeHost {
        FakeHost::default()
    }

    /// A host whose server holds one empty calendar, `work`.
    pub fn with_calendar() -> FakeHost {
        let mut host = FakeHost::new();
        host.dav().add_calendar("work");
        host
    }

    fn server(&self) -> MutexGuard<'_, Server> {
        self.server.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The pretend server that answers `http/request`: a test changes what it holds and scripts its answers. The guard is held for one
    /// statement, never across a call of the add-on.
    pub fn dav(&mut self) -> DavGuard<'_> {
        DavGuard(self.server())
    }

    /// The methods of the requests the add-on sent to the server, with their paths: `METHOD path`.
    pub fn requests(&self) -> Vec<String> {
        self.server().dav.requests.clone()
    }

    /// Every `http/request` as the add-on sent it, before the host added the login.
    pub fn sent(&self) -> Vec<HttpRequest> {
        self.server().sent.clone()
    }

    /// `(handle, offset)` of every `http/read`, in order.
    pub fn reads(&self) -> Vec<(u64, u64)> {
        self.server().reads.clone()
    }

    /// The password the host adds to the login: a test makes it a wrong one.
    pub fn set_password(&mut self, password: &str) {
        self.server().password = password.to_string();
    }

    /// Whether the host keeps an answer over one line for `http/read` (the feature `http-read`, EXT-110).
    pub fn set_large_answers(&mut self, on: bool) {
        self.server().large_answers = on;
    }

    /// What is done to a big answer when it is read.
    pub fn set_damage(&mut self, damage: Damage) {
        self.server().damage = damage;
    }
}

impl Host for FakeHost {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.sdk.call(method, params)
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.sdk.notify(method, params);
    }

    fn cancelled(&mut self) -> bool {
        self.sdk.cancelled()
    }

    fn wait(&mut self, duration: std::time::Duration) {
        self.sdk.wait(duration);
    }
}

/// The account record the host sends for the fake server: its `url` and the login's id (EXT-194).
pub fn record() -> AccountRecord {
    serde_json::from_value(json!({"name": "Work", "url": SERVER, "folder": "", "login": "main"})).expect("a record")
}
