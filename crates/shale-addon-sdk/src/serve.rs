//! The request loop of an add-on whose requests run one after the other (EXT-251): `serve` reads the host's requests from a wire (stdio for the helper,
//! an in-process pipe for tests, EXT-008), answers `ssp/hello` (with the negotiation of EXT-004), `ssp/ping` and `tasks/cancel`, hands every other
//! request to the add-on's [`Addon::handle`] and answers a method the add-on does not know with `METHOD_NOT_FOUND`.
//!
//! While a request runs, the add-on's own requests to the host (`http/request`, `vault/*`, ...) go over the same wire through a [`Session`], which reads the
//! answers and, meanwhile, answers a ping and records a `tasks/cancel`, so that a cancelled run stops at its next request (EXT-015). The framing rules are
//! the protocol crate's (EXT-003): a line that cannot be read is skipped and the stream goes on; only an I/O error ends the loop.
//!
//! Where the five hand-written copies differed, this takes the stricter behaviour: the host's `hello` is validated (sizes) before it is negotiated, a
//! notification is never answered, and a request that arrives while a run waits for the host and is not a ping or a cancel is answered with an error
//! at once, never left waiting.

use crate::error::{internal, invalid};
use crate::host::Host;
use crate::long;
use serde_json::{json, Value};
use shale_source_protocol::framing::{FrameError, Id, Message, RpcError, INTERNAL_ERROR, METHOD_NOT_FOUND, NO_COMMON_VERSION};
use shale_source_protocol::transport::Endpoint;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{check_build_id, methods, negotiate, Hello, Negotiated, TaskCancel};
use std::collections::BTreeSet;
use std::io::{Read, Write};

/// One wire to the host: lines in and lines out. [`Endpoint`] is one.
pub trait Wire {
    fn send(&mut self, message: &Message) -> Result<(), FrameError>;
    /// The next message; `Ok(None)` once the host has closed.
    fn recv(&mut self) -> Result<Option<Message>, FrameError>;
}

impl<R: Read, W: Write> Wire for Endpoint<R, W> {
    fn send(&mut self, message: &Message) -> Result<(), FrameError> {
        Endpoint::send(self, message)
    }

    fn recv(&mut self) -> Result<Option<Message>, FrameError> {
        Endpoint::recv(self)
    }
}

/// What an add-on is to the loop: who it is and how it answers its own methods.
pub trait Addon {
    /// Our `ssp/hello` (see [`crate::hello::hello`]): the loop negotiates it with the host's.
    fn hello(&self) -> Hello;

    /// The answer to a request of the host other than `ssp/hello`, `ssp/ping` and `tasks/cancel`; `None` when the add-on has no such method.
    fn handle(&mut self, conn: &mut Conn<'_>, method: &str, params: Value) -> Option<Result<Value, RpcError>>;

    /// A notification of the host (the protocol has none that an add-on must act on today). Nothing is answered.
    fn notification(&mut self, _method: &str, _params: Value) {}
}

/// What the loop keeps between two requests.
struct State {
    next_id: i64,
    cancelled: BTreeSet<String>,
    negotiated: Option<Negotiated>,
}

/// The connection as one request sees it: the wire, the numbers of the requests to the host, the cancelled tasks and what `ssp/hello` agreed on.
pub struct Conn<'a> {
    wire: &'a mut dyn Wire,
    state: &'a mut State,
}

impl Conn<'_> {
    /// What the `ssp/hello` agreed on; `None` when the host sent none (a test).
    pub fn negotiated(&self) -> Option<&Negotiated> {
        self.state.negotiated.as_ref()
    }

    /// Whether the host and the add-on both list `feature`. False when there was no `ssp/hello`.
    pub fn has(&self, feature: &str) -> bool {
        self.negotiated().is_some_and(|n| n.has(feature))
    }

    /// `Err` with `why` when the host did not agree to one of `features`. A host that sent no `ssp/hello` (a test) is taken as it is.
    pub fn require(&self, features: &[&str], why: &str) -> Result<(), RpcError> {
        match self.negotiated() {
            Some(n) if features.iter().any(|f| !n.has(f)) => Err(RpcError::new(INTERNAL_ERROR, why)),
            _ => Ok(()),
        }
    }

    /// The host for the work of one request. `task` is the key of the task this request is, which a `tasks/cancel` names (`sync_task_key`,
    /// `push_task_key`, ...); a cancel of an earlier run of the same task is forgotten.
    pub fn session(&mut self, task: Option<String>) -> Session<'_> {
        if let Some(t) = &task {
            self.state.cancelled.remove(t);
        }
        Session { wire: &mut *self.wire, state: &mut *self.state, task, closed: false }
    }
}

/// The host as the add-on sees it while one request of the host is being answered ([`Host`] over the wire).
pub struct Session<'a> {
    wire: &'a mut dyn Wire,
    state: &'a mut State,
    task: Option<String>,
    /// the host closed the connection: the run stops
    closed: bool,
}

impl Session<'_> {
    /// What the add-on answers while it waits for the host: a ping, and the cancelling of a task. Anything else is told the add-on is busy.
    fn answer_meanwhile(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        match method {
            methods::PING => Ok(json!({})),
            methods::TASKS_CANCEL => {
                if let Ok(c) = serde_json::from_value::<TaskCancel>(params) {
                    self.state.cancelled.insert(c.key);
                }
                Ok(json!({}))
            }
            _ => Err(RpcError::new(INTERNAL_ERROR, "busy: a run is going on")),
        }
    }
}

impl Host for Session<'_> {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        let id = self.state.next_id;
        self.state.next_id += 1;
        let request = Message::request(id, method, params);
        // a request that is too long fails alone, with its method and size, and the run goes on (EXT-202)
        match self.wire.send(&request) {
            Err(FrameError::TooLong) => return Err(long::request_not_sent(method, &request)),
            sent => sent.map_err(internal)?,
        }
        loop {
            match self.wire.recv() {
                Ok(Some(Message::Response(r))) if r.id == Id::Number(id) => return r.outcome,
                Ok(Some(Message::Request(r))) => {
                    let reply = match self.answer_meanwhile(&r.method, r.params) {
                        Ok(v) => Message::ok(r.id, v),
                        Err(e) => Message::err(r.id, e),
                    };
                    let wire = &mut *self.wire;
                    long::send_answer(&mut |m| wire.send(m), &reply).map_err(internal)?;
                }
                Ok(Some(_)) => {}
                Ok(None) => {
                    self.closed = true;
                    return Err(RpcError::new(INTERNAL_ERROR, "the host closed the connection"));
                }
                Err(e @ FrameError::Io(_)) => {
                    self.closed = true;
                    return Err(internal(e));
                }
                // a line that cannot be read is skipped
                Err(_) => {}
            }
        }
    }

    fn notify(&mut self, method: &str, params: Value) {
        let message = Message::notification(method, params);
        match self.wire.send(&message) {
            Ok(()) => {}
            // one line too long is dropped and said; only an I/O error means the host is gone (EXT-202)
            Err(FrameError::TooLong) => long::note_dropped(&message),
            Err(_) => self.closed = true,
        }
    }

    fn cancelled(&mut self) -> bool {
        self.closed || self.task.as_ref().is_some_and(|k| self.state.cancelled.contains(k))
    }
}

/// `ssp/hello`: ours is negotiated with the host's; no common major is `NO_COMMON_VERSION` (EXT-004).
fn answer_hello(state: &mut State, addon: &impl Addon, params: Value) -> Result<Value, RpcError> {
    let theirs: Hello = serde_json::from_value(params).map_err(invalid)?;
    theirs.validate().map_err(invalid)?;
    let ours = addon.hello();
    check_build_id(&ours, &theirs, cfg!(debug_assertions)).map_err(|e| RpcError::new(NO_COMMON_VERSION, e.to_string()))?;
    state.negotiated = Some(negotiate(&ours, &theirs).map_err(|e| RpcError::new(NO_COMMON_VERSION, e.to_string()))?);
    serde_json::to_value(ours).map_err(internal)
}

fn answer(wire: &mut dyn Wire, state: &mut State, addon: &mut impl Addon, method: &str, params: Value) -> Result<Value, RpcError> {
    match method {
        methods::HELLO => answer_hello(state, addon, params),
        // a cancel while nothing runs has nothing to stop; a run forgets an older cancel of its task when it starts
        methods::PING | methods::TASKS_CANCEL => Ok(json!({})),
        other => addon.handle(&mut Conn { wire, state }, other, params).unwrap_or_else(|| Err(RpcError::new(METHOD_NOT_FOUND, format!("no method {other}")))),
    }
}

/// Serves the host over `wire` until it closes the connection.
pub fn serve(wire: &mut impl Wire, addon: &mut impl Addon) -> Result<(), FrameError> {
    let mut state = State { next_id: 1, cancelled: BTreeSet::new(), negotiated: None };
    loop {
        match wire.recv() {
            Ok(None) => return Ok(()),
            Ok(Some(Message::Request(r))) => {
                let reply = match answer(&mut *wire, &mut state, addon, &r.method, r.params) {
                    Ok(v) => Message::ok(r.id, v),
                    Err(e) => Message::err(r.id, e),
                };
                long::send_answer(&mut |m| wire.send(m), &reply)?;
            }
            Ok(Some(Message::Notification(n))) => addon.notification(&n.method, n.params),
            Ok(Some(Message::Response(_))) => {}
            Err(e @ FrameError::Io(_)) => return Err(e),
            // a line that cannot be read is skipped
            Err(_) => {}
        }
    }
}

/// [`serve`] on the helper's own stdin and stdout, the only wire a helper has.
pub fn serve_stdio(addon: &mut impl Addon) -> Result<(), FrameError> {
    let mut wire = Endpoint::new(std::io::stdin().lock(), std::io::stdout().lock());
    serve(&mut wire, addon)
}
