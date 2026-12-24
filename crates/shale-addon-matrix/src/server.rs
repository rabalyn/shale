//! The helper's side of the protocol (EXT-003, EXT-004, EXT-162, EXT-178, EXT-254): the request loop is the SDK's ([`shale_addon_sdk::threaded`]: `ssp/hello`,
//! `ssp/ping`, `tasks/cancel`, a request on a thread of its own so that one that waits, a media file or a sign-in, never holds up the next one), and the
//! chat requests are answered by the [`Service`](crate::service::Service). What the add-on asks of the host (`net/allow`) is a request of its own whose
//! answer the SDK's reader routes back ([`request_async`] waits for it in async code).

use crate::net::{BoxFuture, Route};
use crate::service::Service;
use shale_addon_sdk::hello::{self, V1_2};
use shale_addon_sdk::threaded::{self, Answer, Call, Handled, Options};
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{feature, Hello};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;

pub use shale_addon_sdk::threaded::Outbox;

/// A fingerprint of the manifest the helper is built with: the host sees when it changed (EXT-004).
fn manifest_hash() -> String {
    use sha2::{Digest, Sha256};
    crate::files::hex(&Sha256::digest(crate::MANIFEST.as_bytes()))
}

/// Our `ssp/hello`: protocol 1.0, 1.1 and 1.2 and the features of the chat (EXT-162) and of the account form (EXT-104).
pub fn hello() -> Hello {
    let mut features: Vec<&str> = feature::V1_2.to_vec();
    features.push(feature::ACCOUNT_SCHEMA);
    features.push(feature::CHAT_STORED);
    features.push(feature::DEVICE_STATE);
    features.push(feature::CHAT_HELD);
    hello::hello(crate::ID, env!("CARGO_PKG_VERSION"), &manifest_hash(), &V1_2, &features)
}

/// A request to the host from async code: the SDK calls back with the answer once its reader routed it, which wakes the task that waits here.
pub async fn request_async(out: &Outbox, method: &str, params: impl serde::Serialize) -> Answer {
    request_now(out, method, params).await
}

/// A request that goes out **with this call**, not when the answer is first awaited: two of them reach the host in the order they were made.
pub fn request_now(out: &Outbox, method: &str, params: impl serde::Serialize) -> BoxFuture<'static, Answer> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    out.request_with(method, params, move |answer| {
        let _ = tx.send(answer);
    });
    Box::pin(async move { rx.await.unwrap_or_else(|_| Err(RpcError::new(INTERNAL_ERROR, "the host closed the connection"))) })
}

/// The chat service as the SDK's loop sees it.
pub(crate) struct Matrix(pub(crate) Arc<Service>);

impl threaded::Service for Matrix {
    fn hello(&self) -> Hello {
        hello()
    }

    fn handle(&self, call: Call) -> Handled {
        match self.0.handle(&call.method, &call.params) {
            Some(outcome) => Handled::Answer(outcome),
            None => Handled::Unknown,
        }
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
    serve(reader, writer, dir, std::env::var_os(crate::net::EXCHANGE_VARIABLE).map(PathBuf::from), route_from_env())
}

/// [`run`] with the route given (a test gives [`Route::Direct`]).
pub fn serve<R: Read>(reader: R, writer: Box<dyn Write + Send>, dir: PathBuf, exchange: Option<PathBuf>, route: Route) -> Result<(), String> {
    serve_with(reader, writer, dir, exchange, route, Arc::new(crate::net::SystemResolver { local: false }))
}

/// [`serve`] with the resolver of the direct route given (the program that runs the helper in process gives its checked one, EXT-178).
pub fn serve_with<R: Read>(reader: R, writer: Box<dyn Write + Send>, dir: PathBuf, exchange: Option<PathBuf>, route: Route, resolver: Arc<dyn crate::net::Resolver>) -> Result<(), String> {
    let out = Arc::new(Outbox::new(writer));
    let service = Service::start_with(out.clone(), dir, exchange, route, resolver)?;
    serve_started(reader, &out, service)
}

/// Tests (and the host's tests, feature `fake`): [`serve_with`] for the pretend homeserver of this computer, which speaks `http`.
#[cfg(any(test, feature = "fake"))]
pub fn serve_pretend<R: Read>(reader: R, writer: Box<dyn Write + Send>, dir: PathBuf, exchange: PathBuf, resolver: Arc<dyn crate::net::Resolver>) -> Result<(), String> {
    let out = Arc::new(Outbox::new(writer));
    let service = Service::start_configured(out.clone(), dir, Some(exchange), Route::Direct, resolver, |root, services| crate::Config::for_test(root, crate::SIGN_IN_TIMEOUT, services))?;
    serve_started(reader, &out, service)
}

fn serve_started<R: Read>(reader: R, out: &Arc<Outbox>, service: Arc<Service>) -> Result<(), String> {
    // a request of its own thread: a media file or a sign-in may wait for minutes
    let options = Options { thread_name: "shale-matrix-request".into(), stack_size: None };
    threaded::serve(reader, out, &Arc::new(Matrix(service.clone())), &options);
    service.shutdown();
    Ok(())
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
