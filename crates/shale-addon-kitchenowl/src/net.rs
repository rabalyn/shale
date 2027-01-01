//! What the add-on needs of the host: a request, the time, and why a server gave nothing (KOW-014, EXT-571). Reading is a `GET`
//! here; the writing requests are in `call` (KOW-024). Nothing is tried again: the host asks anew at the next refresh.

use crate::clean;
use base64::Engine as _;
use serde_json::Value;
use shale_addon_sdk::large::{read_large, LargeError};
use shale_addon_sdk::threaded::Outbox;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR, METHOD_NOT_FOUND};
use shale_source_protocol::{methods, Header, HttpChunk, HttpRead, HttpRequest, HttpResponse, LargeBody, ListsFailure, ListsReason};
use std::time::{SystemTime, UNIX_EPOCH};

/// The most characters of an error text of the server.
const MAX_SAID: usize = 500;

/// The biggest answer that is read, in bytes: about 25,000 items of a household as the server sends them (KOW-006).
pub const MAX_ANSWER: u64 = 8 * 1024 * 1024;

pub trait Net: Sync {
    /// `http/request`: the host sends it with the credentials of the account and answers.
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError>;

    /// `http/read` (EXT-110): a chunk of a big answer the host kept. A pretend host that keeps none says so.
    fn read(&self, _read: &HttpRead) -> Result<HttpChunk, RpcError> {
        Err(RpcError::new(METHOD_NOT_FOUND, "no big answers are kept"))
    }

    /// The time of now in milliseconds since 1970, for the time of ticking off.
    fn now_millis(&self) -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).ok().and_then(|d| u64::try_from(d.as_millis()).ok()).unwrap_or(0)
    }
}

/// The host as the helper's threads see it.
pub struct OutboxNet<'a>(pub &'a Outbox);

impl Net for OutboxNet<'_> {
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError> {
        let answer = self.0.request(methods::HTTP_REQUEST, request)?;
        serde_json::from_value(answer).map_err(|e| RpcError::new(INTERNAL_ERROR, format!("the host's answer is not an HTTP answer ({e})")))
    }

    fn read(&self, read: &HttpRead) -> Result<HttpChunk, RpcError> {
        let answer = self.0.request(methods::HTTP_READ, read)?;
        serde_json::from_value(answer).map_err(|e| RpcError::new(INTERNAL_ERROR, format!("the host's answer is not a chunk ({e})")))
    }
}

/// Why KitchenOwl gave nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// 401, or 422 for a damaged token.
    RefusedKey,
    /// 403, with the server's words.
    Forbidden(Option<String>),
    /// 404.
    Gone(Option<String>),
    Offline,
    Certificate,
    TooBig,
    NotKitchenOwl,
    /// Any other status.
    Server(Option<String>),
    /// The version of the server.
    TooOld(u64),
    TooNew,
}

impl Failure {
    /// The reason as the protocol names it.
    pub fn reason(&self) -> ListsReason {
        match self {
            Failure::RefusedKey => ListsReason::RefusedKey,
            Failure::Forbidden(_) => ListsReason::Forbidden,
            Failure::Gone(_) => ListsReason::Gone,
            Failure::Offline | Failure::Certificate => ListsReason::Offline,
            Failure::TooOld(_) => ListsReason::TooOld,
            Failure::TooNew => ListsReason::TooNew,
            Failure::TooBig | Failure::NotKitchenOwl | Failure::Server(_) => ListsReason::Other("other".to_string()),
        }
    }

    /// The server's words, if it sent any: content (KOW-022).
    pub fn said(&self) -> Option<&str> {
        match self {
            Failure::Forbidden(said) | Failure::Gone(said) | Failure::Server(said) => said.as_deref(),
            _ => None,
        }
    }

    pub fn failure(&self) -> ListsFailure {
        ListsFailure { reason: self.reason(), text: self.said().map(str::to_string) }
    }

    /// The same failure for the lists of one household: KitchenOwl answers 403 for a household the person has left (KOW-023).
    pub fn of_household(self) -> Failure {
        match self {
            Failure::Forbidden(said) => Failure::Gone(said),
            other => other,
        }
    }
}

/// A `GET` of the account's server. A redirect is not followed: the API does not send one.
fn request(account: &str, url: String) -> HttpRequest {
    let headers = vec![Header { name: "Accept".into(), value: "application/json".into() }];
    HttpRequest { account: account.to_string(), method: "GET".into(), url, headers, body: None, follow: false, to_blob: false, from_input: None, from_output: None, tail_bytes: None }
}

fn host_failure(error: &RpcError) -> Failure {
    let words = error.message.to_ascii_lowercase();
    if words.contains("certificate") {
        Failure::Certificate
    } else if words.contains("bigger than") || words.contains("more than") {
        Failure::TooBig
    } else {
        Failure::Offline
    }
}

pub(crate) fn body_of(answer: &HttpResponse) -> Option<Value> {
    let body = base64::engine::general_purpose::STANDARD.decode(answer.body_base64.as_bytes()).ok()?;
    serde_json::from_slice(&body).ok()
}

/// The text of an error answer: `msg` or `message`.
fn said(body: Option<&Value>) -> Option<String> {
    let body = body?;
    let text = body["msg"].as_str().or_else(|| body["message"].as_str())?;
    Some(clean::line(text, MAX_SAID)).filter(|t| !t.is_empty())
}

pub(crate) fn failure(status: u16, body: Option<&Value>) -> Failure {
    match status {
        401 | 422 => Failure::RefusedKey,
        403 => Failure::Forbidden(said(body)),
        404 => Failure::Gone(said(body)),
        502..=504 => Failure::Offline,
        300..=399 => Failure::NotKitchenOwl,
        _ => Failure::Server(said(body)),
    }
}

/// A big answer the host kept, read whole and checked, or nothing of it: half a list is never taken for the list (KOW-006).
fn kept(net: &dyn Net, large: &LargeBody) -> Result<Option<Value>, Failure> {
    let body = read_large(large, MAX_ANSWER, |read| net.read(read).map_err(|e| e.message)).map_err(|e| match e {
        LargeError::OverLimit => Failure::TooBig,
        LargeError::Failed(_) => Failure::Server(None),
    })?;
    Ok(serde_json::from_slice(&body).ok())
}

/// `GET` of `url` for the account: a JSON object or list, or why there is none.
pub fn get(net: &dyn Net, account: &str, url: String) -> Result<Value, Failure> {
    let answer = net.http(&request(account, url)).map_err(|e| host_failure(&e))?;
    if answer.status != 200 {
        return Err(failure(answer.status, body_of(&answer).as_ref()));
    }
    let body = match &answer.large {
        Some(large) => kept(net, large)?,
        None => body_of(&answer),
    };
    body.filter(|b| b.is_object() || b.is_array()).ok_or(Failure::NotKitchenOwl)
}

#[cfg(test)]
#[path = "net_tests.rs"]
mod tests;
