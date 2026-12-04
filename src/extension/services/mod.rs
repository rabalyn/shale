//! What the host does for an extension beyond running it (ADR-0056, migration step 3b, #1027): one small module per
//! service, and the hook through which the host answers an extension's requests.
//!
//! * [`ServiceHandler`] and [`Dispatch`] (EXT-055): the host calls the handler of its [`Config`](super::host::Config)
//!   for every request an extension sends; a [`Dispatch`] routes by method.
//!
//! The other modules are plain values and functions that the UI thread (or a worker) drives, so each is tested on
//! its own against a [`FakeSource`](shale_source_protocol::testing::FakeSource) or a scripted in-process source.

use serde_json::Value;
use shale_source_protocol::framing::{Request, RpcError};
use std::collections::HashSet;

// Built for tests only, per module, until the step that makes it live (EXT-001): the banner is drawn by the app (EXT-002); the
// index, notifications, tasks and usage are wired to the app's registries by `app::wired` (EXT-091); each of the others when the
// first add-on needs that service (#1020 and the steps after it).
#[cfg(test)]
pub mod actions;
#[cfg(test)]
pub mod adapter;
pub mod banner;
pub mod index;
pub mod notify;
#[cfg(test)]
pub mod panels;
#[cfg(test)]
pub mod propose;
#[cfg(test)]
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
    /// `accounts` are the accounts this extension owns, as the host knows them (EXT-005).
    fn handle(&self, request: &Request, accounts: &HashSet<String>) -> Result<Value, RpcError>;
}

// the router is used by the tests of the services until the first service is wired to the app (EXT-001)
#[cfg(test)]
mod route {
    use super::ServiceHandler;
    use serde_json::Value;
    use shale_source_protocol::framing::{Request, RpcError, INVALID_PARAMS, METHOD_NOT_FOUND};
    use std::collections::HashSet;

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
        fn handle(&self, request: &Request, accounts: &HashSet<String>) -> Result<Value, RpcError> {
            // the one place that checks a request's account: it must be one of this extension's (EXT-005, EXT-055)
            if let Some(account) = request.params.get("account") {
                if !account.as_str().is_some_and(|a| accounts.contains(a)) {
                    return Err(RpcError::new(INVALID_PARAMS, "account: is an account this extension never reported"));
                }
            }
            match self.routes.iter().find(|(m, _)| *m == request.method) {
                Some((_, f)) => f(&request.params),
                None => Err(RpcError::new(METHOD_NOT_FOUND, format!("the host does not offer {}", request.method))),
            }
        }
    }
}

#[cfg(test)]
pub use route::Dispatch;
