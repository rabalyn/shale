//! What the host does for an extension beyond running it (ADR-0056, migration step 3b, #1027): one small module per
//! service, and the hook through which the host answers an extension's requests.
//!
//! * [`ServiceHandler`] and [`Dispatch`] (EXT-055): the host calls the handler of its [`Config`](super::host::Config)
//!   for every request an extension sends; a [`Dispatch`] routes by method, and a route of a protocol 1.1 feature
//!   (`vault/list`, `vault/retire`, `vault/state`) answers only an add-on that negotiated that feature (EXT-094).
//! * [`binding`] (EXT-410): the number of a binding of the services to a vault and the runs and retentions that belong to one; the gate of a
//!   [`Dispatch`] asks it, so a request of a run is answered only for the vault that run was started for; and the requests of the window that are
//!   still open (an action of the person, EXT-411) belong to the vault they were sent under ([`ServiceHandler::asked`]).
//! * [`vault`] and [`state`] (EXT-102, EXT-103): the add-on's own notes (list, retire) and the per-vault state.
//! * [`propose`] (EXT-057, EXT-096): `vault/propose`, queued for the UI thread that owns the vault; [`folders`] are the folders of the
//!   accounts' notes, shared by `propose` and `vault`.
//! * [`clicks`] (EXT-324): which vault a click that makes a note was made in.
//! * [`net`] and [`spool`] (EXT-101): the files of a proposal through the add-on's own connection, and the host's folder for the
//!   blobs of `http/request` with `to_blob`.
//!
//! The other modules are plain values and functions that the UI thread (or a worker) drives, so each is tested on
//! its own against a [`FakeSource`](shale_source_protocol::testing::FakeSource) or a scripted in-process source.

use serde_json::Value;
use shale_source_protocol::framing::{Message, Request, RpcError};
use std::collections::HashSet;
use std::sync::mpsc::Sender;

// Built for tests only, per module, until the step that makes it live (EXT-001): the banner is drawn by the app (EXT-002); the
// index, notifications, tasks and usage are wired to the app's registries by `app::wired` (EXT-091); `propose`, `vault`, `state`,
// `net`, the spool and the router are served to a started add-on by `app::services` (#1020); the panels, the actions and the
// sign-in steps are drawn by `addon_ui` (EXT-012, EXT-013, EXT-017, EXT-059, EXT-090); each of the others when the first
// add-on needs that service (the steps after it).
pub mod actions;
#[cfg(test)]
pub mod adapter;
pub mod banner;
pub mod binding;
pub mod clicks;
pub mod device_state;
pub mod folders;
pub mod index;
pub mod ledger;
pub mod net;
pub mod notify;
pub mod panels;
pub mod propose;
pub mod sign_in;
pub mod spool;
pub mod state;
pub mod tasks;
pub mod usage;
pub mod vault;
pub mod whole;
pub mod whole_write;
pub mod writer;

#[cfg(test)]
mod dispatch_tests;
#[cfg(test)]
pub(crate) mod testkit;
#[cfg(test)]
mod writer_tests;

/// Answers the requests an extension sends for the host's services (`vault/propose`, `http/request`, ...).
/// It runs on the host's supervisor thread, so it returns at once: a service that needs the UI thread or a slow
/// job queues its work and answers with what it has (EXT-057).
pub trait ServiceHandler: Send + Sync {
    /// `accounts` are the accounts this extension owns, as the host knows them (EXT-005); `features` are the features the
    /// two sides agreed on in `ssp/hello` (EXT-004), so a method of a feature the add-on did not negotiate is refused.
    fn handle(&self, request: &Request, accounts: &HashSet<String>, features: &[String]) -> Result<Value, RpcError>;

    /// A request whose work may take long, above all a keyring that waits for an unlock (EXT-171): the handler takes it, answers through `out` when it
    /// is done, and returns `None`, so the supervisor thread and the lock of the accounts are free meanwhile. `Some` gives it back for [`Self::handle`].
    fn take_over(&self, request: Request, _accounts: &HashSet<String>, _features: &[String], _out: &Sender<Message>) -> Option<Request> {
        Some(request)
    }

    /// Called on the sender's thread right before a request of `method` leaves for the add-on (EXT-411). What it returns is kept until the add-on has
    /// answered the request or has stopped, so the services can tell, for the requests the add-on sends meanwhile, which vault the request was sent under.
    /// Most handlers remember nothing.
    fn asked(&self, _method: &str, _params: &Value) -> Option<binding::Asked> {
        None
    }
}

mod route {
    use super::ServiceHandler;
    use serde_json::Value;
    use shale_source_protocol::framing::{Request, RpcError, INVALID_PARAMS, METHOD_NOT_FOUND};
    use std::collections::HashSet;

    type Route = Box<dyn Fn(&Value) -> Result<Value, RpcError> + Send + Sync>;

    /// The check of a [`Dispatch`] that runs before everything else: see [`Dispatch::only_when`].
    type Gate = Box<dyn Fn(&Request) -> Result<(), RpcError> + Send + Sync>;

    /// (method, what, feature, uses): see [`Dispatch::gate_when`].
    type ContentGate = (&'static str, &'static str, &'static str, fn(&Value) -> bool);

    struct Entry {
        method: &'static str,
        /// The protocol 1.1 feature the method belongs to; none: a method of protocol 1.0.
        feature: Option<&'static str>,
        route: Route,
    }

    /// A [`ServiceHandler`] that routes a request to the function registered for its method (EXT-055). A method with no
    /// route is refused with `METHOD_NOT_FOUND`, which the extension sees as an error value.
    #[derive(Default)]
    pub struct Dispatch {
        routes: Vec<Entry>,
        /// (method, param, feature): a request of `method` that carries `param` needs `feature`.
        gates: Vec<(&'static str, &'static str, &'static str)>,
        /// (method, what, feature, uses): a request of `method` whose params `uses` says use `what` needs `feature`.
        content_gates: Vec<ContentGate>,
        /// What a request must pass before anything else is looked at.
        gate: Option<Gate>,
    }

    impl Dispatch {
        pub fn new() -> Dispatch {
            Dispatch::default()
        }

        /// A check that every request passes first, before the account, the features and the routes (EXT-410): an error is the answer. The gate is
        /// part of this dispatch, which belongs to one binding of the services to a vault, so what it checks and the vault the route then serves are
        /// the same look: there is no moment between the check and the choice of the vault in which another vault could be bound.
        pub fn only_when(mut self, f: impl Fn(&Request) -> Result<(), RpcError> + Send + Sync + 'static) -> Dispatch {
            self.gate = Some(Box::new(f));
            self
        }

        /// Routes `method` to `f`; a second route for the same method is never reached.
        pub fn route(mut self, method: &'static str, f: impl Fn(&Value) -> Result<Value, RpcError> + Send + Sync + 'static) -> Dispatch {
            self.routes.push(Entry { method, feature: None, route: Box::new(f) });
            self
        }

        /// A parameter of a method of protocol 1.0 that belongs to a 1.1 feature (`layout` of `vault/propose`, feature
        /// `vault-layout`): a request that carries it from an add-on that did not negotiate the feature gets the "does not
        /// offer" error (EXT-094).
        pub fn gate_param(mut self, method: &'static str, param: &'static str, feature: &'static str) -> Dispatch {
            self.gates.push((method, param, feature));
            self
        }

        /// A part of the params of a method that belongs to a 1.1 feature and is told by what the params hold (a link value inside a layout,
        /// feature `vault-families`, EXT-113): when `uses` says the request has it, an add-on that did not negotiate `feature` gets the "does
        /// not offer" error (EXT-094).
        pub fn gate_when(mut self, method: &'static str, what: &'static str, feature: &'static str, uses: fn(&Value) -> bool) -> Dispatch {
            self.content_gates.push((method, what, feature, uses));
            self
        }

        /// [`Dispatch::route`] for a method of a protocol 1.1 feature: an add-on whose `hello` did not agree on `feature`
        /// gets the "does not offer" error, as if the method did not exist (EXT-094).
        pub fn route_feature(mut self, method: &'static str, feature: &'static str, f: impl Fn(&Value) -> Result<Value, RpcError> + Send + Sync + 'static) -> Dispatch {
            self.routes.push(Entry { method, feature: Some(feature), route: Box::new(f) });
            self
        }
    }

    impl ServiceHandler for Dispatch {
        fn handle(&self, request: &Request, accounts: &HashSet<String>, features: &[String]) -> Result<Value, RpcError> {
            if let Some(gate) = &self.gate {
                gate(request)?;
            }
            // the one place that checks a request's account: it must be one of this extension's (EXT-005, EXT-055)
            if let Some(account) = request.params.get("account") {
                if !account.as_str().is_some_and(|a| accounts.contains(a)) {
                    return Err(RpcError::new(INVALID_PARAMS, "account: is an account this extension never reported"));
                }
            }
            let needed = |f: &str| features.iter().any(|x| x == f);
            if let Some((_, param, feature)) = self.gates.iter().find(|(m, p, f)| *m == request.method && request.params.get(*p).is_some_and(|v| !v.is_null()) && !needed(f)) {
                return Err(RpcError::new(METHOD_NOT_FOUND, format!("the host does not offer {param} in {} without the {feature} feature", request.method)));
            }
            if let Some((_, what, feature, _)) = self.content_gates.iter().find(|(m, _, f, uses)| *m == request.method && !needed(f) && uses(&request.params)) {
                return Err(RpcError::new(METHOD_NOT_FOUND, format!("the host does not offer {what} in {} without the {feature} feature", request.method)));
            }
            match self.routes.iter().find(|e| e.method == request.method) {
                Some(Entry { feature: Some(feature), .. }) if !needed(feature) => Err(RpcError::new(METHOD_NOT_FOUND, format!("the host does not offer {} without the {feature} feature", request.method))),
                Some(e) => (e.route)(&request.params),
                None => Err(RpcError::new(METHOD_NOT_FOUND, format!("the host does not offer {}", request.method))),
            }
        }
    }
}

pub use route::Dispatch;
