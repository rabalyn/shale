//! What the host does for an extension beyond running it (ADR-0056, migration step 3b, #1027): one small module per
//! service, and the hook through which the host answers an extension's requests.
//!
//! * [`ServiceHandler`] and [`Dispatch`] (EXT-055): the host calls the handler of its [`Config`](super::host::Config)
//!   for every request an extension sends; a [`Dispatch`] routes by method.
//!
//! The other modules are plain values and functions that the UI thread (or a worker) drives, so each is tested on
//! its own against a [`FakeSource`](shale_source_protocol::testing::FakeSource) or a scripted in-process source.

use serde_json::Value;
use shale_source_protocol::framing::{Request, RpcError, METHOD_NOT_FOUND};

pub mod actions;
pub mod adapter;
pub mod banner;
pub mod index;
pub mod notify;
pub mod panels;
pub mod propose;
pub mod sign_in;
pub mod tasks;
pub mod usage;

#[cfg(test)]
mod dispatch_tests;
#[cfg(test)]
pub(crate) mod testkit;

/// Answers the requests an extension sends for the host's services (`vault/propose`, `http/request`, ...).
/// It runs on the host's supervisor thread, so it returns at once: a service that needs the UI thread or a slow
/// job queues its work and answers with what it has (EXT-057).
pub trait ServiceHandler: Send + Sync {
    fn handle(&self, request: &Request) -> Result<Value, RpcError>;
}

type Route = Box<dyn Fn(&Value) -> Result<Value, RpcError> + Send + Sync>;

/// A [`ServiceHandler`] that routes a request to the function registered for its method (EXT-055). A method with no
/// route is refused with `METHOD_NOT_FOUND`, which the extension sees as an error value.
#[derive(Default)]
pub struct Dispatch {
    routes: Vec<(&'static str, Route)>,
}

impl Dispatch {
    pub fn new() -> Dispatch {
        Dispatch::default()
    }

    /// Routes `method` to `f`; a second route for the same method is never reached.
    pub fn route(mut self, method: &'static str, f: impl Fn(&Value) -> Result<Value, RpcError> + Send + Sync + 'static) -> Dispatch {
        self.routes.push((method, Box::new(f)));
        self
    }
}

impl ServiceHandler for Dispatch {
    fn handle(&self, request: &Request) -> Result<Value, RpcError> {
        match self.routes.iter().find(|(m, _)| *m == request.method) {
            Some((_, f)) => f(&request.params),
            None => Err(RpcError::new(METHOD_NOT_FOUND, format!("the host does not offer {}", request.method))),
        }
    }
}
