//! What the add-on needs of the host: a `GET`, one of Immich's two searches (the only POSTs, IMM-001) or a file into the host's spool
//! (EXT-101), and why it failed, in words (IMM-010). The words name no address, no query and nothing Immich sent but the name of a
//! permission (EXT-440). Nothing is tried again: the host asks anew when the person goes on.

use base64::Engine as _;
use serde_json::Value;
use shale_addon_sdk::threaded::Outbox;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{methods, BlobHandle, Header, HttpRequest, HttpResponse, MAX_LINK_PICTURE};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// The longest name of a permission shown.
const MAX_PERMISSION: usize = 40;

/// The most requests of one search that are on their way at once (IMM-015).
pub const MAX_AT_ONCE: usize = 4;

pub trait Net: Sync {
    /// `http/request`: the host sends it with the credentials of the account and answers.
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError>;
}

/// The host as the helper's threads see it.
pub struct OutboxNet<'a>(pub &'a Outbox);

impl Net for OutboxNet<'_> {
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError> {
        let answer = self.0.request(methods::HTTP_REQUEST, request)?;
        serde_json::from_value(answer).map_err(|e| RpcError::new(INTERNAL_ERROR, format!("the host's answer is not an HTTP answer ({e})")))
    }
}

/// Why Immich gave nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// 401.
    Refused,
    /// The key lacks a permission: its name, empty when Immich did not say it.
    Forbidden(String),
    /// Not there, or not visible to this key: 404, or Immich's 400 "Not found or no … access".
    Gone,
    /// The server has smart search switched off.
    SmartOff,
    /// 429.
    Busy,
    Server(u16),
    Unreachable,
    Certificate,
    TooBig,
    NotImmich,
}

impl Failure {
    /// What the person reads.
    pub fn words(&self) -> String {
        match self {
            Failure::Refused => "Immich refused the key.".into(),
            Failure::Forbidden(permission) if permission.is_empty() => "This key may not do this.".into(),
            Failure::Forbidden(permission) => format!("This key lacks the permission {permission}."),
            Failure::Gone => "Immich did not find it, or hides it from this key.".into(),
            Failure::SmartOff => "Immich has smart search switched off.".into(),
            Failure::Busy => "Immich asks to slow down. Try again in a moment.".into(),
            Failure::Server(status) => format!("Immich answered with an error ({status})."),
            Failure::Unreachable => "Immich cannot be reached.".into(),
            Failure::Certificate => "The certificate of the Immich server is not trusted.".into(),
            Failure::TooBig => "The file is too big to be downloaded here.".into(),
            Failure::NotImmich => "This address answers, but not as an Immich.".into(),
        }
    }

    /// For an address that is not of one asset: "not found" there means that no Immich answers.
    pub fn off_asset(self) -> Failure {
        match self {
            Failure::Gone => Failure::NotImmich,
            other => other,
        }
    }
}

/// A request to the account's server. A redirect is not followed: the API does not send one.
fn request(account: &str, method: &str, url: String, body: Option<String>, to_blob: bool) -> HttpRequest {
    let mut headers = vec![Header { name: "Accept".into(), value: if to_blob { "*/*" } else { "application/json" }.into() }];
    if body.is_some() {
        headers.push(Header { name: "Content-Type".into(), value: "application/json".into() });
    }
    HttpRequest { account: account.to_string(), method: method.into(), url, headers, body, follow: false, to_blob, from_input: None, from_output: None, tail_bytes: None }
}

fn send(net: &dyn Net, request: &HttpRequest) -> Result<HttpResponse, Failure> {
    net.http(request).map_err(|e| {
        let words = e.message.to_ascii_lowercase();
        if words.contains("certificate") {
            Failure::Certificate
        } else if words.contains("bigger than") || words.contains("more than") {
            Failure::TooBig
        } else {
            Failure::Unreachable
        }
    })
}

fn body_of(answer: &HttpResponse) -> Option<Value> {
    let body = base64::engine::general_purpose::STANDARD.decode(answer.body_base64.as_bytes()).ok()?;
    serde_json::from_slice(&body).ok()
}

/// The message of an error of Immich: a text, or the first of a list.
fn message(body: Option<&Value>) -> &str {
    let message = body.map(|b| &b["message"]);
    message.and_then(|m| m.as_str().or_else(|| m[0].as_str())).unwrap_or_default()
}

/// The missing permission that a message names.
fn permission(message: &str) -> Option<String> {
    let rest = message.strip_prefix("Missing required permission")?;
    let named = rest.trim_start_matches([':', ' ']).chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    Some(named.take(MAX_PERMISSION).collect::<String>().trim_end_matches('.').to_string())
}

fn failure(status: u16, message: &str) -> Failure {
    match status {
        401 => Failure::Refused,
        403 => Failure::Forbidden(permission(message).unwrap_or_default()),
        404 => Failure::Gone,
        400 if message == "Smart search is not enabled" => Failure::SmartOff,
        400 if message.starts_with("Not found or no ") => Failure::Gone,
        400 => permission(message).map_or(Failure::Server(400), Failure::Forbidden),
        429 => Failure::Busy,
        402..=599 => Failure::Server(status),
        _ => Failure::NotImmich,
    }
}

fn json_of(net: &dyn Net, request: &HttpRequest) -> Result<Value, Failure> {
    let answer = send(net, request)?;
    let body = body_of(&answer);
    if answer.status != 200 {
        return Err(failure(answer.status, message(body.as_ref())));
    }
    body.filter(|b| b.is_object() || b.is_array()).ok_or(Failure::NotImmich)
}

/// `GET` of `url` for the account: a JSON object or list, or why there is none.
pub fn get(net: &dyn Net, account: &str, url: String) -> Result<Value, Failure> {
    json_of(net, &request(account, "GET", url, None, false))
}

/// One of the two searches: a `POST` of `question` (the manifest's `read_posts`).
pub fn search(net: &dyn Net, account: &str, url: String, question: &Value) -> Result<Value, Failure> {
    json_of(net, &request(account, "POST", url, Some(question.to_string()), false))
}

/// `GET` of a file into the host's spool, never through memory. An error is answered with its status alone (EXT-101), so only the
/// status tells; `permission` is the one this address needs.
pub fn file(net: &dyn Net, account: &str, url: String, permission: &str) -> Result<BlobHandle, Failure> {
    let answer = send(net, &request(account, "GET", url, None, true))?;
    match answer.status {
        200 => answer.blob.ok_or(Failure::NotImmich),
        403 => Err(Failure::Forbidden(permission.to_string())),
        400 => Err(Failure::Gone),
        status => Err(failure(status, "")),
    }
}

/// `GET` of a small picture: its bytes in base64 as the host hands them over, never a blob.
pub fn picture(net: &dyn Net, account: &str, url: String, permission: &str) -> Result<String, Failure> {
    let mut request = request(account, "GET", url, None, false);
    request.headers = vec![Header { name: "Accept".into(), value: "*/*".into() }];
    let answer = send(net, &request)?;
    match answer.status {
        200 if answer.body_base64.is_empty() => Err(Failure::NotImmich),
        200 if answer.body_base64.len() > MAX_LINK_PICTURE.div_ceil(3) * 4 => Err(Failure::TooBig),
        200 => Ok(answer.body_base64),
        403 => Err(Failure::Forbidden(permission.to_string())),
        400 => Err(Failure::Gone),
        status => Err(failure(status, "")),
    }
}

/// `work` for every job, at most [`MAX_AT_ONCE`] at a time; the results in the order of the jobs.
pub fn at_once<J: Sync, R: Send>(jobs: &[J], work: impl Fn(&J) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<(usize, R)>> = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..jobs.len().min(MAX_AT_ONCE) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                let Some(job) = jobs.get(i) else { break };
                let result = work(job);
                done.lock().unwrap_or_else(|e| e.into_inner()).push((i, result));
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_else(|e| e.into_inner());
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, result)| result).collect()
}
