//! What the host lets through from an extension (EXT-005) and which features it admits (EXT-007). Pure functions, so
//! every branch is tested without a process.

use serde::de::DeserializeOwned;
use shale_source_protocol::framing::{Message, Request, Response};
use shale_source_protocol::validate::{Validate, ValidationError};
use shale_source_protocol::{is_experimental, methods, Changes, Hello, Notify, TaskProgress};
use std::collections::HashSet;

/// A notification of the extension that passed the checks, ready for the rest of Shale.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Changes(Changes),
    Progress(TaskProgress),
    Notify(Notify),
}

/// A message that passed [`check`].
#[derive(Debug, Clone, PartialEq)]
pub enum Checked {
    /// The answer to a request of the host; whether that request exists is for the supervisor to see.
    Response(Response),
    Incoming(Incoming),
    /// A request for a service of the host (`oauth/start`, `http/request`, ...).
    ServiceRequest(Request),
}

/// The requests of the host's services an extension may send (EXT-018, EXT-019, EXT-020).
const SERVICES: [&str; 5] = [methods::OAUTH_START, methods::VAULT_PROPOSE, methods::BLOB_PUT, methods::NET_CONNECT, methods::HTTP_REQUEST];

fn refuse(field: &str, reason: impl Into<String>) -> ValidationError {
    ValidationError { field: field.to_string(), reason: reason.into() }
}

fn parse<T: DeserializeOwned + Validate>(params: &serde_json::Value) -> Result<T, ValidationError> {
    let value: T = serde_json::from_value(params.clone()).map_err(|e| refuse("params", e.to_string()))?;
    value.validate()?;
    Ok(value)
}

fn known(field: &str, account: &str, accounts: &HashSet<String>) -> Result<(), ValidationError> {
    if accounts.contains(account) {
        Ok(())
    } else {
        Err(refuse(field, "is an account this extension never reported"))
    }
}

/// EXT-005: the schema and the sizes of an incoming message (the crate's `validate`), and that every account and
/// collection it names belongs to this extension (`accounts` is what the host has seen from it). A message that fails
/// is an error value for the caller to drop and count; this never panics.
pub fn check(message: Message, accounts: &HashSet<String>) -> Result<Checked, ValidationError> {
    match message {
        Message::Response(r) => Ok(Checked::Response(r)),
        Message::Request(r) if SERVICES.contains(&r.method.as_str()) => Ok(Checked::ServiceRequest(r)),
        Message::Request(r) => Err(refuse("method", format!("{} is not a request an extension may send", r.method))),
        Message::Notification(n) => match n.method.as_str() {
            methods::CHANGES => {
                let c: Changes = parse(&n.params)?;
                known("changes.account", &c.account, accounts)?;
                if c.upserts.iter().any(|i| i.collection != c.collection) {
                    return Err(refuse("changes.upserts.collection", "is not the collection of the batch"));
                }
                Ok(Checked::Incoming(Incoming::Changes(c)))
            }
            methods::PROGRESS => Ok(Checked::Incoming(Incoming::Progress(parse(&n.params)?))),
            methods::NOTIFY => {
                let notify: Notify = parse(&n.params)?;
                known("notify.account", &notify.account, accounts)?;
                Ok(Checked::Incoming(Incoming::Notify(notify)))
            }
            other => Err(refuse("method", format!("{other} is not a notification an extension may send"))),
        },
    }
}

/// The extension's `hello` is valid and says it is the extension the host started (a helper that answers as another
/// extension is refused).
pub fn check_hello(theirs: &Hello, expected_id: &str) -> Result<(), String> {
    theirs.validate().map_err(|e| e.to_string())?;
    match &theirs.extension {
        Some(e) if e.id == expected_id => Ok(()),
        Some(e) => Err(format!("the helper says it is {:?}, not {expected_id:?}", e.id)),
        None => Err("the helper's hello does not say which extension it is".to_string()),
    }
}

/// EXT-007: an experimental feature (`x-...`) is dropped from the set unless `allow_experimental` (a development
/// build; an installed package is refused its `x-` features, but is not refused as a whole). The host's
/// `Config::allow_experimental` is passed, so both branches are tested in one build.
pub fn admit_features(features: Vec<String>, allow_experimental: bool) -> Vec<String> {
    features.into_iter().filter(|f| allow_experimental || !is_experimental(f)).collect()
}
