//! The helper's side of the protocol (EXT-106, EXT-133, EXT-139): `serve` reads the host's requests from an endpoint (stdio for the helper binary, an
//! in-process pipe for the host's tests, EXT-008) and answers `ssp/hello`, `ssp/ping`, `sink/check`, `sink/describe`, `sink/push` and `tasks/cancel`. While a push runs, the
//! add-on's requests to the host (`sink/entries`, `sink/open`, `http/request`) go over the same endpoint and their answers are read here, so a `tasks/cancel`
//! or a ping that arrives meanwhile is answered at once and a cancelled run stops at its next page (EXT-015).

use crate::host::Host;
use crate::sink;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use shale_source_protocol::framing::{FrameError, Id, Message, Request, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND, NO_COMMON_VERSION};
use shale_source_protocol::transport::Endpoint;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, methods, negotiate, push_task_key, ExtensionInfo, Hello, Negotiated, ProtocolVersion, SinkCheck, SinkDescribe, SinkPush, TaskCancel, SINK_CHECK, SINK_DESCRIBE, SINK_PUSH};
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::time::Duration;

/// Our `ssp/hello`: protocol 1.0 and 1.1 and the feature `sinks` (EXT-004, EXT-139).
pub fn hello() -> Hello {
    let mut h = Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1)], &[feature::SINKS, feature::HTTP_READ]);
    let hash: String = Sha256::digest(crate::MANIFEST.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    h.extension = Some(ExtensionInfo { id: crate::ID.into(), version: env!("CARGO_PKG_VERSION").into(), manifest_hash: hash });
    h
}

/// The host as the add-on sees it while one request of the host is being answered.
struct Session<'a, R: Read, W: Write> {
    endpoint: &'a mut Endpoint<R, W>,
    next_id: &'a mut i64,
    cancelled: &'a mut BTreeSet<String>,
    /// the key of the task this request is, which a `tasks/cancel` names
    task: Option<String>,
    /// the host closed the connection: the run stops
    closed: bool,
}

fn io_error(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(INTERNAL_ERROR, e.to_string())
}

impl<R: Read, W: Write> Session<'_, R, W> {
    /// What the add-on answers while it waits for the host: a ping, and the cancelling of a task. Anything else waits.
    fn answer_meanwhile(&mut self, r: Request) -> Message {
        match r.method.as_str() {
            methods::PING => Message::ok(r.id, json!({})),
            methods::TASKS_CANCEL => {
                if let Ok(c) = serde_json::from_value::<TaskCancel>(r.params) {
                    self.cancelled.insert(c.key);
                }
                Message::ok(r.id, json!({}))
            }
            _ => Message::err(r.id, RpcError::new(INTERNAL_ERROR, "busy: a run is going on")),
        }
    }
}

impl<R: Read, W: Write> Host for Session<'_, R, W> {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        let id = *self.next_id;
        *self.next_id += 1;
        self.endpoint.send(&Message::request(id, method, params)).map_err(io_error)?;
        loop {
            match self.endpoint.recv() {
                Ok(Some(Message::Response(r))) if r.id == Id::Number(id) => return r.outcome,
                Ok(Some(Message::Request(r))) => {
                    let reply = self.answer_meanwhile(r);
                    self.endpoint.send(&reply).map_err(io_error)?;
                }
                Ok(Some(_)) => {}
                Ok(None) => {
                    self.closed = true;
                    return Err(RpcError::new(INTERNAL_ERROR, "the host closed the connection"));
                }
                Err(e @ FrameError::Io(_)) => {
                    self.closed = true;
                    return Err(io_error(e));
                }
                // a line that cannot be read is skipped
                Err(_) => {}
            }
        }
    }

    fn notify(&mut self, method: &str, params: Value) {
        if self.endpoint.send(&Message::notification(method, params)).is_err() {
            self.closed = true;
        }
    }

    fn cancelled(&mut self) -> bool {
        self.closed || self.task.as_ref().is_some_and(|k| self.cancelled.contains(k))
    }

    fn wait(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

fn invalid(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(INVALID_PARAMS, e.to_string())
}

struct Server {
    next_id: i64,
    cancelled: BTreeSet<String>,
    negotiated: Option<Negotiated>,
}

impl Server {
    fn session<'a, R: Read, W: Write>(&'a mut self, endpoint: &'a mut Endpoint<R, W>, task: Option<String>) -> Session<'a, R, W> {
        if let Some(t) = &task {
            self.cancelled.remove(t);
        }
        Session { endpoint, next_id: &mut self.next_id, cancelled: &mut self.cancelled, task, closed: false }
    }

    /// Whether the host speaks the sinks (EXT-139). A host that sent no `ssp/hello` (a test) is taken as it is.
    fn check_features(&self) -> Result<(), RpcError> {
        match &self.negotiated {
            Some(n) if !n.has(feature::SINKS) => Err(RpcError::new(INTERNAL_ERROR, "this version of Shale does not speak the sinks: update the add-on and Shale together")),
            _ => Ok(()),
        }
    }

    fn hello(&mut self, params: Value) -> Result<Value, RpcError> {
        let theirs: Hello = serde_json::from_value(params).map_err(invalid)?;
        let ours = hello();
        self.negotiated = Some(negotiate(&ours, &theirs).map_err(|e| RpcError::new(NO_COMMON_VERSION, e.to_string()))?);
        serde_json::to_value(ours).map_err(io_error)
    }

    fn push<R: Read, W: Write>(&mut self, endpoint: &mut Endpoint<R, W>, params: Value) -> Result<Value, RpcError> {
        self.check_features()?;
        let p: SinkPush = serde_json::from_value(params).map_err(invalid)?;
        p.validate().map_err(invalid)?;
        let mut host = self.session(endpoint, Some(push_task_key(crate::ID, &p.sink)));
        serde_json::to_value(sink::push(&mut host, &p)).map_err(io_error)
    }

    fn check<R: Read, W: Write>(&mut self, endpoint: &mut Endpoint<R, W>, params: Value) -> Result<Value, RpcError> {
        self.check_features()?;
        let c: SinkCheck = serde_json::from_value(params).map_err(invalid)?;
        let mut host = self.session(endpoint, Some(shale_source_protocol::check_task_key(crate::ID, &c.sink)));
        serde_json::to_value(sink::check(&mut host, &c)).map_err(io_error)
    }

    /// `sink/describe` (EXT-150): answered from the settings alone, with no request to the host.
    fn describe(&self, params: Value) -> Result<Value, RpcError> {
        self.check_features()?;
        let d: SinkDescribe = serde_json::from_value(params).map_err(invalid)?;
        serde_json::to_value(sink::describe(&d)).map_err(io_error)
    }

    fn handle<R: Read, W: Write>(&mut self, endpoint: &mut Endpoint<R, W>, r: Request) -> Message {
        let outcome = match r.method.as_str() {
            methods::HELLO => self.hello(r.params),
            methods::PING | methods::TASKS_CANCEL => Ok(json!({})),
            SINK_PUSH => self.push(endpoint, r.params),
            SINK_CHECK => self.check(endpoint, r.params),
            SINK_DESCRIBE => self.describe(r.params),
            other => Err(RpcError::new(METHOD_NOT_FOUND, format!("no method {other}"))),
        };
        match outcome {
            Ok(v) => Message::ok(r.id, v),
            Err(e) => Message::err(r.id, e),
        }
    }
}

/// Serve the host over `endpoint` until it closes the connection.
pub fn serve<R: Read, W: Write>(endpoint: &mut Endpoint<R, W>) -> Result<(), FrameError> {
    let mut server = Server { next_id: 1, cancelled: BTreeSet::new(), negotiated: None };
    loop {
        match endpoint.recv() {
            Ok(None) => return Ok(()),
            Ok(Some(Message::Request(r))) => {
                let reply = server.handle(endpoint, r);
                endpoint.send(&reply)?;
            }
            Ok(Some(_)) => {}
            Err(e @ FrameError::Io(_)) => return Err(e),
            // a line that cannot be read is skipped
            Err(_) => {}
        }
    }
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
