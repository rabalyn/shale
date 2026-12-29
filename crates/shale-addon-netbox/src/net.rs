//! The one thing the add-on needs of the host: a `GET` of the account's server (EXT-442), and why it failed, in words (NBX-008). The
//! words name no address, no query and nothing NetBox sent (EXT-440). Nothing is tried again: the host asks anew when the person goes on.

use base64::Engine as _;
use serde_json::Value;
use shale_addon_sdk::threaded::Outbox;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{methods, Header, HttpRequest, HttpResponse};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// The most requests of one search or check that are on their way at once (NBX-004).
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

/// Why NetBox gave nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// 401, or a 403 that `status/` answers too ([`token_refused`]).
    Refused,
    /// 403: a missing permission, or a token NetBox does not take.
    Forbidden,
    /// 404.
    Missing,
    /// 429.
    Busy,
    Server(u16),
    Unreachable,
    Certificate,
    NotNetbox,
    /// 400: NetBox does not take the request. In words as [`Failure::NotNetbox`]; the probe of a filter tells them apart (NBX-020).
    Rejected,
}

impl Failure {
    /// What the person reads; `what` names the types of a 403.
    pub fn words(self, what: &str) -> String {
        match self {
            Failure::Refused => "NetBox refused the token.".into(),
            Failure::Forbidden => format!("This token may not view {what}."),
            Failure::Busy => "NetBox asks to slow down. Try again in a moment.".into(),
            Failure::Server(status) => format!("NetBox answered with an error ({status})."),
            Failure::Unreachable => "NetBox cannot be reached.".into(),
            Failure::Certificate => "The certificate of the NetBox server is not trusted.".into(),
            Failure::Missing | Failure::NotNetbox | Failure::Rejected => "This address answers, but not as a NetBox.".into(),
        }
    }
}

/// `GET` of `url` for the account: a JSON object, or why there is none. A redirect is not followed: the API does not send one.
pub fn get(net: &dyn Net, account: &str, url: String) -> Result<Value, Failure> {
    let request = HttpRequest {
        account: account.to_string(),
        method: "GET".into(),
        url,
        headers: vec![Header { name: "Accept".into(), value: "application/json".into() }],
        body: None,
        follow: false,
        to_blob: false,
        from_input: None,
        from_output: None,
        tail_bytes: None,
    };
    let answer = net.http(&request).map_err(|e| if e.message.to_ascii_lowercase().contains("certificate") { Failure::Certificate } else { Failure::Unreachable })?;
    match answer.status {
        200 => {}
        400 => return Err(Failure::Rejected),
        401 => return Err(Failure::Refused),
        403 => return Err(Failure::Forbidden),
        404 => return Err(Failure::Missing),
        429 => return Err(Failure::Busy),
        status @ 500..=599 => return Err(Failure::Server(status)),
        _ => return Err(Failure::NotNetbox),
    }
    let body = base64::engine::general_purpose::STANDARD.decode(answer.body_base64.as_bytes()).map_err(|_| Failure::NotNetbox)?;
    serde_json::from_slice::<Value>(&body).ok().filter(Value::is_object).ok_or(Failure::NotNetbox)
}

/// Whether a 403 is about the token. NetBox answers a missing, wrong, expired or disabled token with 403, as it answers a missing
/// permission, and the words differ only by language. `status/` needs a valid token and no permission on any type, so it tells them
/// apart. `status` is its address.
pub fn token_refused(net: &dyn Net, account: &str, status: String) -> bool {
    matches!(get(net, account, status), Err(Failure::Refused | Failure::Forbidden))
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
