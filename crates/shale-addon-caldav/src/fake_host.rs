//! A fake host that records what the add-on asks of it (EXT-198) and answers as the real host does: `http/request` from the pretend
//! CalDAV server with the login added the way EXT-094 says (the add-on sends none), after the check the host makes of the address (its
//! own server alone, EXT-042), and `http/read` for an answer over one line (EXT-110). The `changes` notifications are kept as the
//! batches they are. It stands in for the host in the crate's tests and, behind the `fake` feature, in the host-side suite.

use crate::fake_server::{FakeDav, PASSWORD, SERVER, USER};
use crate::host::Host;
use base64::Engine as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use shale_source_protocol::framing::{Id, Message, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND};
use shale_source_protocol::transport::Endpoint;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{methods, AccountRecord, Changes, Header, HttpChunk, HttpRead, HttpRequest, HttpResponse, LargeBody};
use std::collections::HashMap;
use std::io::{Read, Write};

/// What a test does to a big answer before the add-on reads it: the host would never, so the add-on's own checks of size and hash are
/// what the test looks at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Damage {
    #[default]
    None,
    /// one byte of the body differs
    Flip,
}

/// The host as the add-on's tests and the host-side suite see it.
pub struct FakeHost {
    /// the pretend server that answers `http/request`
    pub dav: FakeDav,
    /// the login the real host would add as `Authorization: Basic …` (EXT-094, EXT-194)
    pub user: String,
    pub password: String,
    /// the address of the account's own server: a request to any other is refused as the grant of the real host does
    pub server: String,
    /// every `http/request` as the add-on sent it, before the host added the login
    pub sent: Vec<HttpRequest>,
    /// every request and notification the add-on made, in order: `(method, params)`
    pub calls: Vec<(String, Value)>,
    /// the `changes` batches, in order
    pub changes: Vec<Changes>,
    /// a refusal to answer for a method (a host that does not know it, a failure)
    pub refuse: HashMap<String, RpcError>,
    /// the running task is cancelled (a `tasks/cancel` arrived)
    pub cancelled: bool,
    /// the task is cancelled once this many requests were made
    pub cancel_after: Option<usize>,
    /// Whether the host keeps an answer over one line for `http/read` (the feature `http-read`, EXT-110).
    pub large_answers: bool,
    large: HashMap<u64, Vec<u8>>,
    /// `(handle, offset)` of every `http/read`, in order.
    pub reads: Vec<(u64, u64)>,
    /// What is done to a big answer when it is read.
    pub damage: Damage,
}

impl Default for FakeHost {
    fn default() -> FakeHost {
        FakeHost {
            dav: FakeDav::new(),
            user: USER.into(),
            password: PASSWORD.into(),
            server: SERVER.into(),
            sent: Vec::new(),
            calls: Vec::new(),
            changes: Vec::new(),
            refuse: HashMap::new(),
            cancelled: false,
            cancel_after: None,
            large_answers: true,
            large: HashMap::new(),
            reads: Vec::new(),
            damage: Damage::None,
        }
    }
}

fn bad(method: &str, e: impl std::fmt::Display) -> RpcError {
    RpcError::new(INVALID_PARAMS, format!("{method}: {e}"))
}

impl FakeHost {
    pub fn new() -> FakeHost {
        FakeHost::default()
    }

    /// A host whose server holds one empty calendar, `work`.
    pub fn with_calendar() -> FakeHost {
        let mut host = FakeHost::new();
        host.dav.add_calendar("work");
        host
    }

    /// The methods of the requests the add-on sent to the server, with their paths: `METHOD path`.
    pub fn requests(&self) -> &[String] {
        &self.dav.requests
    }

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

    fn answer(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        if let Some(e) = self.refuse.get(method) {
            return Err(e.clone());
        }
        match method {
            methods::HTTP_REQUEST => {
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
            methods::HTTP_READ => {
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
            other => Err(RpcError::new(METHOD_NOT_FOUND, format!("the fake host has no {other}"))),
        }
    }

    /// The host's side of a real connection to the helper: sends `method` and answers what the helper asks meanwhile, until its
    /// answer comes.
    pub fn request_over<R: Read, W: Write>(&mut self, endpoint: &mut Endpoint<R, W>, id: i64, method: &str, params: Value) -> Result<Value, RpcError> {
        endpoint.send(&Message::request(id, method, params)).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))?;
        loop {
            match endpoint.recv() {
                Ok(Some(Message::Response(r))) if r.id == Id::Number(id) => return r.outcome,
                Ok(Some(Message::Request(r))) => {
                    let reply = match self.call(&r.method, r.params) {
                        Ok(v) => Message::ok(r.id, v),
                        Err(e) => Message::err(r.id, e),
                    };
                    endpoint.send(&reply).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))?;
                }
                Ok(Some(Message::Notification(n))) => self.notify(&n.method, n.params),
                Ok(Some(Message::Response(_))) => {}
                Ok(None) => return Err(RpcError::new(INTERNAL_ERROR, "the helper closed the connection")),
                Err(e) => return Err(RpcError::new(INTERNAL_ERROR, e.to_string())),
            }
        }
    }
}

impl Host for FakeHost {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.calls.push((method.to_string(), params.clone()));
        if self.cancel_after.is_some_and(|n| self.sent.len() >= n) {
            self.cancelled = true;
        }
        self.answer(method, params)
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.calls.push((method.to_string(), params.clone()));
        if method == methods::CHANGES {
            if let Ok(c) = serde_json::from_value::<Changes>(params) {
                self.changes.push(c);
            }
        }
    }

    fn cancelled(&mut self) -> bool {
        if self.cancel_after.is_some_and(|n| self.sent.len() >= n) {
            self.cancelled = true;
        }
        self.cancelled
    }
}

/// The account record the host sends for the fake server: its `url` and the login's id (EXT-194).
pub fn record() -> AccountRecord {
    serde_json::from_value(json!({"name": "Work", "url": SERVER, "folder": "", "login": "main"})).expect("a record")
}
