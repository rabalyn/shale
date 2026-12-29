//! The request loop of an add-on whose requests run on threads of their own (EXT-251): a chat client, a compiler, an importer. The thread that calls
//! [`serve`] reads the host's lines and answers `ssp/hello`, `ssp/ping` and `tasks/cancel` at once; every other request runs on a new thread, so a request
//! that waits (a media file, a sign-in, a compile) never holds up the next one, and its answer is written from there. What the add-on asks of the host
//! goes through the shared [`Outbox`], whose answers the reader routes back to whoever waits.
//!
//! The same framing rules as [`crate::serve`]: a line that cannot be read is skipped; the host closing the connection ends the loop. A handler that
//! panics answers its request with an error instead of leaving the host waiting.

use crate::hello::answer_host_hello;
use crate::long;
use serde_json::{json, Value};
use shale_source_protocol::framing::{read_message, write_message, FrameError, Id, Message, Request, RpcError, INTERNAL_ERROR, METHOD_NOT_FOUND};
use shale_source_protocol::{methods, wrong_kind, Hello, Kind, Negotiated, TaskCancel};
use std::collections::{BTreeSet, HashMap};
use std::io::{BufReader, Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard};

/// The outcome of a request.
pub type Answer = Result<Value, RpcError>;

type Callback = Box<dyn FnOnce(Answer) + Send>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn host_closed() -> RpcError {
    RpcError::new(INTERNAL_ERROR, "the host closed the connection")
}

/// What the add-on writes to the host: notifications, answers and requests of its own. Shared between threads.
pub struct Outbox {
    out: Mutex<Box<dyn Write + Send>>,
    next_id: AtomicI64,
    pending: Mutex<HashMap<i64, Callback>>,
    /// The host closed: set and read while `pending` is locked, so no request starts to wait after everyone was told.
    closed: AtomicBool,
    cancelled: Mutex<BTreeSet<String>>,
    negotiated: Mutex<Option<Negotiated>>,
}

impl Outbox {
    pub fn new(writer: Box<dyn Write + Send>) -> Outbox {
        Outbox { out: Mutex::new(writer), next_id: AtomicI64::new(1), pending: Mutex::new(HashMap::new()), closed: AtomicBool::new(false), cancelled: Mutex::new(BTreeSet::new()), negotiated: Mutex::new(None) }
    }

    /// One line to the host. The writer is locked for this write only.
    fn send(&self, message: &Message) -> Result<(), FrameError> {
        write_message(&mut *lock(&self.out), message)
    }

    /// A notification to the host. One that is too long is dropped and said on stderr (EXT-202); a host that is gone has nobody to tell.
    pub fn notify(&self, method: &str, params: impl serde::Serialize) {
        if let Some(why) = wrong_kind(method, Kind::Notification) {
            eprintln!("not sent: {why}");
            return;
        }
        let message = Message::notification(method, params);
        if let Err(FrameError::TooLong) = self.send(&message) {
            long::note_dropped(&message);
        }
    }

    /// A request to the host; `then` is called with its answer when the reader has routed it back, or with an error when the host closes first,
    /// has closed already or cannot be written to: it never waits for an answer that cannot come.
    pub fn request_with(&self, method: &str, params: impl serde::Serialize, then: impl FnOnce(Answer) + Send + 'static) {
        // a method sent in the wrong kind is never heard (EXT-455): it fails here, at once and in words
        if let Some(why) = wrong_kind(method, Kind::Request) {
            eprintln!("not sent: {why}");
            return then(Err(RpcError::new(INTERNAL_ERROR, why)));
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        {
            let mut pending = lock(&self.pending);
            if self.closed.load(Ordering::SeqCst) {
                drop(pending);
                return then(Err(host_closed()));
            }
            pending.insert(id, Box::new(then));
        }
        let request = Message::request(id, method, params);
        // a request that was not sent fails its own callback and leaves nothing in `pending` (EXT-202). The callback is called on this thread, with no lock of the SDK held
        if let Err(e) = self.send(&request) {
            let waiting = lock(&self.pending).remove(&id);
            if let Some(then) = waiting {
                then(Err(match e {
                    FrameError::TooLong => long::request_not_sent(method, &request),
                    _ => host_closed(),
                }));
            }
        }
    }

    /// [`Outbox::request_with`], waiting on this thread for the answer. Never call it on the reader's thread (the answer could not arrive).
    pub fn request(&self, method: &str, params: impl serde::Serialize) -> Answer {
        let (tx, rx) = channel();
        self.request_with(method, params, move |answer| {
            let _ = tx.send(answer);
        });
        rx.recv().unwrap_or_else(|_| Err(host_closed()))
    }

    /// The answer to a request of the host. A handler that answered early ([`Handled::Replied`]) uses it.
    pub fn reply(&self, id: Id, outcome: Answer) {
        let message = match outcome {
            Ok(v) => Message::ok(id, v),
            Err(e) => Message::err(id, e),
        };
        // an answer that is too long (also an error that is) goes as an error answer with the same id (EXT-202); a host that is gone has nobody to tell
        let _ = long::send_answer(&mut |m| self.send(m), &message);
    }

    /// The host's answer to one of our requests: whoever waits for it is told. An id that is not waiting is ignored.
    fn answered(&self, id: &Id, outcome: Answer) {
        if let Id::Number(n) = id {
            let waiting = lock(&self.pending).remove(n);
            if let Some(then) = waiting {
                then(outcome);
            }
        }
    }

    /// How many requests of ours wait for an answer (tests).
    #[cfg(test)]
    pub(crate) fn pending_count(&self) -> usize {
        lock(&self.pending).len()
    }

    /// The host closed: everyone who waits for an answer is told so.
    fn close(&self) {
        let waiting: Vec<Callback> = {
            let mut pending = lock(&self.pending);
            self.closed.store(true, Ordering::SeqCst);
            pending.drain().map(|(_, then)| then).collect()
        };
        for then in waiting {
            then(Err(host_closed()));
        }
    }

    /// Whether a `tasks/cancel` named `key` since [`Outbox::clear_cancel`] (EXT-015). A run checks it between two steps.
    pub fn is_cancelled(&self, key: &str) -> bool {
        lock(&self.cancelled).contains(key)
    }

    /// Forgets a cancel of `key`: a run does it when it starts, so an older cancel does not stop it.
    pub fn clear_cancel(&self, key: &str) {
        lock(&self.cancelled).remove(key);
    }

    /// What the `ssp/hello` agreed on; `None` before the host's `hello`.
    pub fn negotiated(&self) -> Option<Negotiated> {
        lock(&self.negotiated).clone()
    }
}

/// One request of the host, for a handler on its own thread.
pub struct Call {
    pub id: Id,
    pub method: String,
    pub params: Value,
    pub out: Arc<Outbox>,
}

/// What a handler did with a [`Call`].
pub enum Handled {
    /// No such method: the SDK answers `METHOD_NOT_FOUND`.
    Unknown,
    /// The answer; the SDK sends it.
    Answer(Answer),
    /// The handler answered itself with [`Outbox::reply`] (a cancelled compile answers at once, before its thread ends).
    Replied,
}

/// An add-on whose requests run on threads of their own.
pub trait Service: Send + Sync + 'static {
    /// Our `ssp/hello` (see [`crate::hello::hello`]).
    fn hello(&self) -> Hello;

    /// Handles a request other than `ssp/hello`, `ssp/ping` and `tasks/cancel`, on a thread of its own.
    fn handle(&self, call: Call) -> Handled;

    /// Called on the reader thread for every request handed to a handler thread, before that thread is spawned: so a `tasks/cancel` that follows the request on the wire is always processed after it.
    fn accept(&self, _call: &Call) {}

    /// A `tasks/cancel` arrived for `key` (also recorded in the [`Outbox`]); an add-on that can stop a task sets its flag here.
    fn cancel(&self, _key: &str) {}
}

/// How the threads of the requests are made.
#[derive(Debug, Clone)]
pub struct Options {
    pub thread_name: String,
    /// The stack of a request's thread when the default is too small.
    pub stack_size: Option<usize>,
}

impl Default for Options {
    fn default() -> Options {
        Options { thread_name: "shale-addon-request".into(), stack_size: None }
    }
}

fn hello(out: &Outbox, service: &dyn Service, params: Value) -> Answer {
    let (negotiated, answer) = answer_host_hello(service.hello(), params)?;
    *lock(&out.negotiated) = Some(negotiated);
    Ok(answer)
}

fn cancel(out: &Outbox, service: &dyn Service, params: Value) -> Answer {
    if let Ok(c) = serde_json::from_value::<TaskCancel>(params) {
        lock(&out.cancelled).insert(c.key.clone());
        service.cancel(&c.key);
    }
    Ok(json!({}))
}

fn dispatch<S: Service>(service: &Arc<S>, out: &Arc<Outbox>, options: &Options, request: Request) {
    let Request { id, method, params } = request;
    match method.as_str() {
        methods::HELLO => out.reply(id, hello(out, service.as_ref(), params)),
        methods::PING => out.reply(id, Ok(json!({}))),
        methods::TASKS_CANCEL => out.reply(id, cancel(out, service.as_ref(), params)),
        _ => {
            let (service, out) = (service.clone(), out.clone());
            let (failed_out, failed_id, answer_id) = (out.clone(), id.clone(), id.clone());
            let call = Call { id, method: method.clone(), params, out: out.clone() };
            service.accept(&call);
            let mut builder = std::thread::Builder::new().name(options.thread_name.clone());
            if let Some(size) = options.stack_size {
                builder = builder.stack_size(size);
            }
            let spawned = builder.spawn(move || match catch_unwind(AssertUnwindSafe(|| service.handle(call))) {
                Ok(Handled::Answer(outcome)) => out.reply(answer_id, outcome),
                Ok(Handled::Unknown) => out.reply(answer_id, Err(RpcError::new(METHOD_NOT_FOUND, format!("no method {method}")))),
                Ok(Handled::Replied) => {}
                Err(_) => out.reply(answer_id, Err(RpcError::new(INTERNAL_ERROR, format!("{method}: the add-on failed unexpectedly")))),
            });
            if let Err(e) = spawned {
                failed_out.reply(failed_id, Err(RpcError::new(INTERNAL_ERROR, format!("the request could not be started: {e}"))));
            }
        }
    }
}

/// Serves the host over `reader` until it closes the connection; the answers go out through `out`. The caller stops what it started (the service's own
/// threads) after this returns; requests still running on their threads answer into a closed pipe and end.
pub fn serve<R: Read, S: Service>(reader: R, out: &Arc<Outbox>, service: &Arc<S>, options: &Options) {
    let mut reader = BufReader::new(reader);
    loop {
        match read_message(&mut reader) {
            Ok(Some(Message::Response(r))) => out.answered(&r.id, r.outcome),
            Ok(Some(Message::Notification(_))) => {}
            Ok(Some(Message::Request(r))) => dispatch(service, out, options, r),
            Ok(None) | Err(FrameError::Io(_)) => break,
            // a line that cannot be read is skipped
            Err(_) => {}
        }
    }
    out.close();
}

#[cfg(test)]
#[path = "threaded_tests.rs"]
mod tests;
