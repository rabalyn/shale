//! The helper's side of the protocol (EXT-003, EXT-004, EXT-162, EXT-178): `ssp/hello`, `ssp/ping`, `tasks/cancel`, and the chat requests, which the
//! [`Service`](crate::service::Service) answers. The main thread reads the host's lines; a request runs on a thread of its own, so a request
//! that waits (a media file, a sign-in) never holds up the next one, and its answer is written from there. What the add-on asks of the host
//! (`net/allow`) is a request of its own whose answer the reader routes back.

use crate::net::Route;
use crate::service::Service;
use serde_json::{json, Value};
use shale_source_protocol::framing::{FrameError, Id, Message, Request, RpcError, INTERNAL_ERROR, METHOD_NOT_FOUND};
use shale_source_protocol::transport::Endpoint;
use shale_source_protocol::{feature, methods, ExtensionInfo, Hello, ProtocolVersion};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A fingerprint of the manifest the helper is built with: the host sees when it changed (EXT-004).
fn manifest_hash() -> String {
    use sha2::{Digest, Sha256};
    crate::files::hex(&Sha256::digest(crate::MANIFEST.as_bytes()))
}

/// Our `ssp/hello`: protocol 1.0, 1.1 and 1.2 and the features of the chat (EXT-162) and of the account form (EXT-104).
pub fn hello() -> Hello {
    let mut features: Vec<&str> = feature::V1_2.to_vec();
    features.push(feature::ACCOUNT_SCHEMA);
    let mut h = Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1), ProtocolVersion::V1_2], &features);
    h.extension = Some(ExtensionInfo { id: crate::ID.into(), version: env!("CARGO_PKG_VERSION").into(), manifest_hash: manifest_hash() });
    h
}

type Answer = Result<Value, RpcError>;

/// Who waits for the host's answer to a request of ours: an async task, or a thread that blocks (the redirect policy of the HTTP client is not async).
enum Waiting {
    Task(tokio::sync::oneshot::Sender<Answer>),
    Thread(std::sync::mpsc::Sender<Answer>),
}

/// What the helper writes to the host: notifications, answers and requests of its own.
pub struct Outbox {
    out: Mutex<Endpoint<std::io::Empty, Box<dyn Write + Send>>>,
    next_id: AtomicI64,
    pending: Mutex<HashMap<i64, Waiting>>,
}

impl Outbox {
    pub fn new(writer: Box<dyn Write + Send>) -> Outbox {
        Outbox { out: Mutex::new(Endpoint::new(std::io::empty(), writer)), next_id: AtomicI64::new(1), pending: Mutex::new(HashMap::new()) }
    }

    fn send(&self, message: &Message) {
        // a host that is gone has nobody to tell
        let _ = lock(&self.out).send(message);
    }

    /// A notification to the host.
    pub fn notify(&self, method: &str, params: impl serde::Serialize) {
        self.send(&Message::notification(method, params));
    }

    /// A request to the host; its answer comes when the reader has routed it back ([`Outbox::answered`]).
    pub async fn request(&self, method: &str, params: impl serde::Serialize) -> Answer {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = tokio::sync::oneshot::channel();
        lock(&self.pending).insert(id, Waiting::Task(tx));
        self.send(&Message::request(id, method, params));
        rx.await.unwrap_or_else(|_| Err(RpcError::new(INTERNAL_ERROR, "the host closed the connection")))
    }

    /// A request to the host whose answer a **thread** waits for (at most `wait`): for the redirect policy of the HTTP client, which cannot await. The
    /// answer is routed back by the reader thread, so blocking the Matrix thread here does not hold it up.
    pub fn request_blocking(&self, method: &str, params: impl serde::Serialize, wait: std::time::Duration) -> Answer {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = std::sync::mpsc::channel();
        lock(&self.pending).insert(id, Waiting::Thread(tx));
        self.send(&Message::request(id, method, params));
        let answer = rx.recv_timeout(wait).unwrap_or_else(|_| Err(RpcError::new(INTERNAL_ERROR, "the host did not answer in time")));
        lock(&self.pending).remove(&id);
        answer
    }

    /// The answer of the host to one of our requests: whoever waits for it is told. An id that is not waiting is ignored.
    pub(crate) fn answered(&self, id: &Id, outcome: Answer) {
        if let Id::Number(n) = id {
            if let Some(waiting) = lock(&self.pending).remove(n) {
                match waiting {
                    Waiting::Task(tx) => drop(tx.send(outcome)),
                    Waiting::Thread(tx) => drop(tx.send(outcome)),
                }
            }
        }
    }

    fn reply(&self, id: Id, outcome: Answer) {
        self.send(&match outcome {
            Ok(v) => Message::ok(id, v),
            Err(e) => Message::err(id, e),
        });
    }
}

/// How the helper reaches the network: through the broker's endpoint that the host named in [`crate::net::BROKER_VARIABLE`], else directly.
fn route_from_env() -> Route {
    match std::env::var_os(crate::net::BROKER_VARIABLE) {
        Some(socket) => Route::Broker(PathBuf::from(socket)),
        None => Route::Direct,
    }
}

/// Serves the host over `reader` and `writer` in the data folder `dir` until it closes the connection.
pub fn run<R: Read>(reader: R, writer: Box<dyn Write + Send>, dir: PathBuf) -> Result<(), String> {
    serve(reader, writer, dir, route_from_env())
}

/// [`run`] with the route given (a test gives [`Route::Direct`]).
pub fn serve<R: Read>(reader: R, writer: Box<dyn Write + Send>, dir: PathBuf, route: Route) -> Result<(), String> {
    let out = Arc::new(Outbox::new(writer));
    let service = Service::start(out.clone(), dir, route)?;
    let mut input = Endpoint::new(reader, std::io::sink());
    loop {
        let message = match input.recv() {
            Ok(Some(m)) => m,
            Ok(None) | Err(FrameError::Io(_)) => break,
            // a line that cannot be read is skipped
            Err(_) => continue,
        };
        match message {
            Message::Response(r) => out.answered(&r.id, r.outcome),
            Message::Notification(_) => {}
            Message::Request(r) => dispatch(&service, &out, r),
        }
    }
    service.shutdown();
    Ok(())
}

fn dispatch(service: &Arc<Service>, out: &Arc<Outbox>, r: Request) {
    match r.method.as_str() {
        methods::HELLO => out.reply(r.id, serde_json::to_value(hello()).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))),
        methods::PING | methods::TASKS_CANCEL => out.reply(r.id, Ok(json!({}))),
        method => {
            let (service, out, method, id) = (service.clone(), out.clone(), method.to_string(), r.id.clone());
            let (failed_out, failed_id) = (out.clone(), r.id.clone());
            // a request of its own thread: a media file or a sign-in may wait for minutes
            let spawned = std::thread::Builder::new().name("shale-matrix-request".into()).spawn(move || {
                let outcome = service.handle(&method, &r.params).unwrap_or_else(|| Err(RpcError::new(METHOD_NOT_FOUND, format!("no method {method}"))));
                out.reply(id, outcome);
            });
            if let Err(e) = spawned {
                failed_out.reply(failed_id, Err(RpcError::new(INTERNAL_ERROR, format!("the request could not be started: {e}"))));
            }
        }
    }
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
