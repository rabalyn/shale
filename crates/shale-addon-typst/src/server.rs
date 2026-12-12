//! The helper's side of the protocol (EXT-220 to EXT-222, EXT-225): `serve` reads the host's requests (stdio for the helper binary, an
//! in-process pipe for the host's tests, EXT-008) and answers `ssp/hello`, `ssp/ping`, `engine/check`, `engine/compile` and `tasks/cancel`.
//!
//! The compile runs on a thread of its own, so a ping or a `tasks/cancel` that arrives meanwhile is answered at once. A cancel answers the
//! compile with the outcome `cancelled` at once and the world refuses the compiler its next file; Typst cannot be interrupted, so the host
//! ends the process after the grace of EXT-137 (EXT-225), which also ends a document that only computes.

use crate::compile::compile;
use crate::fonts::bundled_families;
use crate::{COMPILER_VERSION, ENGINE, ID};
use serde_json::{json, Value};
use shale_source_protocol::framing::{read_message, write_message, FrameError, Id, Message, Request, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND, NO_COMMON_VERSION};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{compile_task_key, feature, methods, negotiate, EngineChecked, EngineCompile, EngineOutcome, EngineResult, ExtensionInfo, Hello, ProtocolVersion, TaskCancel};
use shale_source_protocol::{ENGINE_CHECK, ENGINE_COMPILE};
use std::io::{BufReader, Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// The stack of the compile thread: Typst recurses deeply on a deeply nested document.
const COMPILE_STACK: usize = 16 * 1024 * 1024;

/// Our `ssp/hello`: protocol 1.0 and 1.1 and the feature `engines` (EXT-004, EXT-221).
pub fn hello() -> Hello {
    let mut h = Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1)], &[feature::ENGINES]);
    h.extension = Some(ExtensionInfo { id: ID.into(), version: env!("CARGO_PKG_VERSION").into(), manifest_hash: String::new() });
    h
}

/// What the main loop hears: the host's lines, and the end of a compile (with the number of the run it belongs to).
enum Event {
    Message(Message),
    Unreadable,
    Closed,
    Done(u64, EngineResult),
}

fn invalid(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(INVALID_PARAMS, e.to_string())
}

/// The compile that is going on: the request it answers, the number that tells its end from an older one and its cancel flag.
struct Active {
    id: Id,
    seq: u64,
    cancel: Arc<AtomicBool>,
}

/// The state of the helper between two messages.
struct Server {
    events: Sender<Event>,
    active: Option<Active>,
    /// how many compiles were started: the number of the next one
    started: u64,
}

impl Server {
    fn hello(&self, params: Value) -> Result<Value, RpcError> {
        let theirs: Hello = serde_json::from_value(params).map_err(invalid)?;
        let ours = hello();
        negotiate(&ours, &theirs).map_err(|e| RpcError::new(NO_COMMON_VERSION, e.to_string()))?;
        serde_json::to_value(ours).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))
    }

    /// `engine/check` (EXT-221): the compiler's version and the families of the fonts the add-on brings.
    fn check(&self) -> Result<Value, RpcError> {
        let checked = EngineChecked { version: COMPILER_VERSION.to_string(), fonts: bundled_families() };
        checked.validate().map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))?;
        serde_json::to_value(checked).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))
    }

    /// Starts the compile on a thread; the answer is sent when it is done ([`Server::done`]) or cancelled ([`Server::cancel`]).
    fn start(&mut self, id: Id, params: Value) -> Option<Message> {
        let req: EngineCompile = match serde_json::from_value(params) {
            Ok(r) => r,
            Err(e) => return Some(Message::err(id, invalid(e))),
        };
        if let Err(e) = req.validate() {
            return Some(Message::err(id, invalid(e)));
        }
        if req.engine != ENGINE {
            return Some(Message::err(id, invalid(format!("this add-on has no engine {:?}", req.engine))));
        }
        if self.active.is_some() {
            return Some(Message::err(id, RpcError::new(INTERNAL_ERROR, "busy: a compile is going on")));
        }
        self.started += 1;
        let seq = self.started;
        let cancel = Arc::new(AtomicBool::new(false));
        self.active = Some(Active { id: id.clone(), seq, cancel: Arc::clone(&cancel) });
        let events = self.events.clone();
        let spawned = std::thread::Builder::new().name("typst-compile".into()).stack_size(COMPILE_STACK).spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(|| compile(&req, cancel))).unwrap_or_else(|_| EngineResult::failed("the compiler stopped unexpectedly"));
            let _ = events.send(Event::Done(seq, result));
        });
        match spawned {
            Ok(_) => None,
            Err(e) => {
                self.active = None;
                Some(Message::err(id, RpcError::new(INTERNAL_ERROR, e.to_string())))
            }
        }
    }

    /// A compile ended: its answer, unless it was answered already (cancelled) or is an older run's.
    fn done(&mut self, seq: u64, mut result: EngineResult) -> Option<Message> {
        if !matches!(&self.active, Some(a) if a.seq == seq) {
            return None;
        }
        let id = self.active.take()?.id;
        if let Err(e) = result.validate() {
            result = EngineResult::failed(&format!("the compile's answer is not valid: {e}"));
        }
        Some(Message::ok(id, result))
    }

    /// `tasks/cancel`: the key of the compile task ends it with the outcome `cancelled`, answered at once; any other key is not ours.
    fn cancel(&mut self, params: Value) -> Result<Vec<Message>, RpcError> {
        let c: TaskCancel = serde_json::from_value(params).map_err(invalid)?;
        let mut out = Vec::new();
        if c.key == compile_task_key(ID, ENGINE) {
            if let Some(active) = self.active.take() {
                active.cancel.store(true, Ordering::Relaxed);
                let mut result = EngineResult::failed("the compile was cancelled");
                result.outcome = EngineOutcome::Cancelled;
                out.push(Message::ok(active.id, result));
            }
        }
        Ok(out)
    }

    /// The messages to send for a request: none while a compile is going on (it answers when it is done).
    fn handle(&mut self, r: Request) -> Vec<Message> {
        let outcome = match r.method.as_str() {
            methods::HELLO => self.hello(r.params),
            methods::PING => Ok(json!({})),
            methods::TASKS_CANCEL => {
                return match self.cancel(r.params) {
                    Ok(mut messages) => {
                        messages.push(Message::ok(r.id, json!({})));
                        messages
                    }
                    Err(e) => vec![Message::err(r.id, e)],
                };
            }
            ENGINE_CHECK => self.check(),
            ENGINE_COMPILE => return self.start(r.id, r.params).into_iter().collect(),
            other => Err(RpcError::new(METHOD_NOT_FOUND, format!("no method {other}"))),
        };
        vec![match outcome {
            Ok(v) => Message::ok(r.id, v),
            Err(e) => Message::err(r.id, e),
        }]
    }
}

/// Reads the host's lines on a thread of its own, so that the main loop can hear a ping and a cancel while the compile runs.
fn read_lines<R: Read + Send + 'static>(reader: R, events: Sender<Event>) -> std::io::Result<()> {
    std::thread::Builder::new().name("typst-reader".into()).spawn(move || {
        let mut reader = BufReader::new(reader);
        loop {
            let event = match read_message(&mut reader) {
                Ok(Some(m)) => Event::Message(m),
                Ok(None) | Err(FrameError::Io(_)) => Event::Closed,
                Err(_) => Event::Unreadable,
            };
            let end = matches!(event, Event::Closed);
            if events.send(event).is_err() || end {
                break;
            }
        }
    })?;
    Ok(())
}

/// Serve the host until it closes the connection. `reader` and `writer` are the helper's stdin and stdout, or the ends of an in-process
/// pipe. The helper's working directory is its own data folder (EXT-022); it keeps nothing there.
pub fn serve<R: Read + Send + 'static, W: Write>(reader: R, mut writer: W) -> Result<(), String> {
    let (events, inbox): (Sender<Event>, Receiver<Event>) = channel();
    read_lines(reader, events.clone()).map_err(|e| e.to_string())?;
    let mut server = Server { events, active: None, started: 0 };
    while let Ok(event) = inbox.recv() {
        let replies = match event {
            Event::Closed => {
                if let Some(active) = server.active.take() {
                    active.cancel.store(true, Ordering::Relaxed);
                }
                return Ok(());
            }
            Event::Unreadable => Vec::new(),
            Event::Done(seq, result) => server.done(seq, result).into_iter().collect(),
            Event::Message(Message::Request(r)) => server.handle(r),
            Event::Message(_) => Vec::new(),
        };
        for m in &replies {
            write_message(&mut writer, m).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
