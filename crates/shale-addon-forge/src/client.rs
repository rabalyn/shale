//! One request to a forge (FRG-008, FRG-011, FRG-018, FRG-020, FRG-023, FRG-183): built here, sent by the host as `http/request` (the host adds `Authorization: Bearer` for the
//! account's server and the add-on never sees the token), the answer decoded and sorted into done, final or "try again". A read is a `GET` ([`Client::get`], with the
//! retries below); a write is [`Client::send`], which makes one `http/request` and never tries again (FRG-183; the host may repeat a `DELETE` whose connection was lost, which is why a 404 of one is looked at, `send_delete`), after the account's write permission was checked (`act`).
//!
//! Retries: 429, 5xx, a secondary rate limit (403 with `Retry-After`) and a network error are tried again up to 3 times after the wait the forge names in `Retry-After`
//! (at most 300 s) or a back-off of 1 s, 2 s, 4 s, through [`Net::wait`], so a test records the waits and never waits. A used-up quota (`x-ratelimit-remaining: 0`, which the
//! host passes on, FRG-113) is not waited for in a request: the account is blocked until the quota's reset (at most 300 s), and a request in that time fails at once, without
//! a request to the forge, saying when Shale asks again.

use crate::account::AccountConfig;
use crate::clock::{rfc3339, Clock};
use crate::error::ForgeError;
use crate::net::Net;
use crate::parse;
use crate::write::{refused, unsure, Fail, Wrote};
use base64::Engine as _;
use serde_json::Value;
use shale_addon_sdk::large::{read_large, LargeError};
use shale_addon_sdk::retry::{Retry, RetryPolicy};
use shale_source_protocol::framing::{RpcError, INVALID_PARAMS};
use shale_source_protocol::{ForgeKind, Header, HttpRequest, HttpResponse};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

/// The tries after the first one (FRG-011).
pub const MAX_RETRIES: u32 = 3;
/// The quota an account has left when the index sync stops asking (FRG-201): the views and the person's own requests keep what is left.
pub const QUOTA_FLOOR: u64 = 200;
/// The longest a quota's reset or a `Retry-After` is obeyed, in seconds.
pub const MAX_WAIT_SECS: u64 = 300;
/// The version of the GitHub REST API every request names (FRG-020).
pub const GITHUB_API_VERSION: &str = "2022-11-28";

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A text for a query string or a path part: everything but the unreserved characters in `%XX`.
pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// An answer of a forge: its status, its headers and its body.
#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<Header>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|h| h.name.eq_ignore_ascii_case(name)).map(|h| h.value.as_str())
    }

    /// The server's `ETag`, to send back as `If-None-Match`.
    pub fn etag(&self) -> Option<String> {
        self.header("etag").map(str::trim).filter(|e| !e.is_empty() && e.len() <= 256).map(str::to_string)
    }

    /// 304: the answer the add-on already has is still the one (FRG-107).
    pub fn not_modified(&self) -> bool {
        self.status == 304
    }

    /// The body as JSON, checked (FRG-015).
    pub fn json(&self) -> Result<Value, ForgeError> {
        parse::json(&self.body)
    }
}

/// The end of an answer, as the host kept it ([`Client::get_tail`], EXT-418): the last bytes of the body and the length of the whole body.
pub struct Tail {
    pub bytes: Vec<u8>,
    pub whole: u64,
}

/// The request for `target` (a path and a query, starting with `/`) of the account's API: the headers of the kind of forge, and `If-None-Match` when the add-on has an
/// `ETag` of the answer. A `GET` follows a redirect (the host checks each address against the account's list); any other method does not, so a redirect can neither send a
/// write twice nor turn it into a read (FRG-183). No `Authorization` is set, the host adds it (FRG-005, FRG-023). The only constructor of a request (FRG-008, FRG-180).
fn build(account: &AccountConfig, method: &str, target: &str, etag: Option<&str>, body: Option<String>) -> HttpRequest {
    let accept = if account.kind == ForgeKind::Github { "application/vnd.github+json" } else { "application/json" };
    let mut headers = vec![Header { name: "Accept".into(), value: accept.into() }, Header { name: "User-Agent".into(), value: "Shale".into() }];
    if account.kind == ForgeKind::Github {
        headers.push(Header { name: "X-GitHub-Api-Version".into(), value: GITHUB_API_VERSION.into() });
    }
    if let Some(e) = etag {
        headers.push(Header { name: "If-None-Match".into(), value: e.into() });
    }
    if body.is_some() {
        headers.push(Header { name: "Content-Type".into(), value: "application/json".into() });
    }
    HttpRequest { account: account.id.clone(), method: method.into(), url: format!("{}{target}", account.api), headers, body, follow: method == "GET", to_blob: false, from_input: None, from_output: None, tail_bytes: None }
}

/// The read of `target`.
fn request(account: &AccountConfig, target: &str, etag: Option<&str>) -> HttpRequest {
    build(account, "GET", target, etag, None)
}

/// The methods of a write. Nothing else is ever sent (FRG-180).
const WRITE_METHODS: [&str; 4] = ["POST", "PATCH", "PUT", "DELETE"];

/// The answer of the host as a [`Reply`]: the body decoded, or read in chunks when the host kept it (EXT-110, FRG-280).
fn decode(net: &dyn Net, response: HttpResponse) -> Result<Reply, ForgeError> {
    if response.blob.is_some() {
        return Err(ForgeError::TooLarge);
    }
    let body = match &response.large {
        Some(large) => read_large(large, parse::MAX_BODY as u64, |read| net.read(read).map_err(|e| e.message)).map_err(|e| match e {
            LargeError::OverLimit => ForgeError::TooLarge,
            LargeError::Failed(words) => ForgeError::Network(crate::sanitize::line(&words, 300)),
        })?,
        None => base64::engine::general_purpose::STANDARD.decode(response.body_base64.as_bytes()).map_err(|_| ForgeError::Parse("the body is not base64".into()))?,
    };
    Ok(Reply { status: response.status, headers: response.headers, body })
}

/// The words of the host's errors for a body it does not hand on (`src/http_curl.rs` `too_big`, `src/extension/net.rs`): the forge did
/// answer (FRG-280). Copied here like [`BEFORE_SENDING`]; a stale phrase only brings back the plain words of the host.
fn too_big(e: &str) -> bool {
    e.contains("the answer is bigger than") || e.contains("the answer is more than")
}

/// A network error that another try may fix; a refusal of the address or a redirect to another server will not change.
fn transient(e: &str) -> bool {
    let refused = e.contains("may not connect") || e.contains("not on its list of servers") || e.contains("not allowed") || e.contains("certificate") || e.contains("refusing");
    !refused
}

/// What the host's words say a request that went wrong did before it failed: the phrases of the failures that are decided **before** the request leaves for the forge.
const BEFORE_SENDING: [&str; 16] = [
    "may not connect",
    "list of servers",
    "could not be found",
    "could not connect to the server",
    "certificate",
    "could not be set up",
    "was not let through",
    "refusing to send",
    "line break",
    "bad server name",
    "bad port",
    "bad request method",
    "could not prepare the request",
    "a request with a body goes only",
    "the address must",
    // the SDK's words for a request that does not fit in one line (EXT-202); "the host's answer was not sent" is something else: that request may have been made
    "the request http/request was not sent",
];

/// Whether the error of the host's `http/request` is certain to have come before anything went to the forge (FRG-183).
///
/// **The phrases of [`BEFORE_SENDING`] are the words of the host's own errors** (`src/http_curl.rs` `curl_failure`, `src/http_redirect.rs`, `src/grant.rs`,
/// `src/connect/http.rs`), the last one those of the SDK (`crates/shale-addon-sdk/src/long.rs`), copied here; the helper cannot see that code. When the host changes such a word, the phrase stops matching and a refusal becomes "not sure": that is
/// the only thing a stale phrase can do, never the other way round. (A comment at `curl_failure` names this list.)
///
/// The host's errors are of two kinds. A request it refuses to make: its params are wrong (`INVALID_PARAMS`: an unknown account, a header or an address that is not allowed),
/// the account may not connect to the address (the grant), the name of the server cannot be found, the connection cannot be made (nothing is listening, a firewall, the
/// connection broker says no), the secure connection cannot be set up (a certificate that is not trusted, no TLS): in all of these the request body was never written to
/// the network. And a request that was made and went wrong afterwards: a timeout, a connection that broke while the request went out or the answer came in, an answer that
/// ends too early, one that is bigger than the protocol carries, the byte budget (which is counted after the answer came), an answer the helper's pipe cannot read, the host
/// that ended or was cancelled. For these the forge may well have made the write. The words of the host are the only thing that tells the two apart (all but the first
/// have the same code), so only the phrases of [`BEFORE_SENDING`] count as "before", and **every error that is not known is "not sure"**: a wrong answer here can never
/// lead to a second post of a comment, a wrong "before" could.
fn left_before_sending(e: &RpcError) -> bool {
    if e.code == INVALID_PARAMS {
        return true;
    }
    let words = e.message.to_lowercase();
    BEFORE_SENDING.iter().any(|phrase| words.contains(phrase))
}

/// The request for the end of `target` (EXT-418): a `GET` that asks the host for the last `tail` bytes of the body. The `Accept` is `*/*` (a log is no JSON), but for GitHub's
/// own, which keeps its media type.
fn tail_request(account: &AccountConfig, target: &str, tail: u32) -> HttpRequest {
    let mut request = request(account, target, None);
    if account.kind != ForgeKind::Github {
        for h in request.headers.iter_mut().filter(|h| h.name == "Accept") {
            h.value = "*/*".into();
        }
    }
    request.tail_bytes = Some(tail);
    request
}

enum Verdict {
    Done(Reply),
    Final(ForgeError),
    /// Try again after this `Retry-After`, or a back-off; `why` is the error if the tries run out.
    Again(Option<String>, ForgeError),
}

/// The client of the add-on: one per process, shared by the foreground and the background threads. It keeps which accounts are blocked by a used-up quota.
pub struct Client {
    clock: Arc<dyn Clock>,
    blocked: Mutex<HashMap<String, u64>>,
    /// The accounts whose last answer said that less than [`QUOTA_FLOOR`] requests are left.
    low: Mutex<HashSet<String>>,
    /// What each account's server does with several words (FRG-311).
    pub(crate) readings: crate::gitea::words::Readings,
}

impl Client {
    pub fn new(clock: Arc<dyn Clock>) -> Client {
        Client { clock, blocked: Mutex::new(HashMap::new()), low: Mutex::new(HashSet::new()), readings: Default::default() }
    }

    /// Whether the quota of the account is used up and the time (RFC 3339) Shale asks again, from the last answer.
    fn blocked_until(&self, account: &str) -> Option<u64> {
        let now = self.clock.now_ms();
        let mut blocked = lock(&self.blocked);
        match blocked.get(account) {
            Some(until) if *until > now => Some(*until),
            Some(_) => {
                blocked.remove(account);
                None
            }
            None => None,
        }
    }

    /// Notes the quota the answer reports: used up blocks the account until the reset (at most [`MAX_WAIT_SECS`]), anything else frees it.
    fn note_quota(&self, account: &str, reply: &Reply) {
        let Some(remaining) = reply.header("x-ratelimit-remaining").and_then(|v| v.trim().parse::<u64>().ok()) else { return };
        let now = self.clock.now_ms();
        {
            let mut low = lock(&self.low);
            if remaining < QUOTA_FLOOR {
                low.insert(account.to_string());
            } else {
                low.remove(account);
            }
        }
        let mut blocked = lock(&self.blocked);
        if remaining == 0 {
            let cap = now + MAX_WAIT_SECS * 1000;
            let reset = reply.header("x-ratelimit-reset").and_then(|v| v.trim().parse::<u64>().ok()).map_or(cap, |s| s.saturating_mul(1000).min(cap));
            blocked.insert(account.to_string(), reset.max(now));
        } else {
            blocked.remove(account);
        }
    }

    /// Whether the quota of the account is nearly used up (the last answer that told it, FRG-201): the index sync stops, the views do not.
    pub fn quota_low(&self, account: &str) -> bool {
        lock(&self.low).contains(account)
    }

    fn rate_limited(&self, account: &str, message: String) -> ForgeError {
        ForgeError::RateLimited { until: self.blocked_until(account).map(rfc3339).unwrap_or_default(), message }
    }

    fn verdict(&self, account: &AccountConfig, reply: Reply) -> Verdict {
        let words = parse::words(&reply.body);
        let used_up = reply.header("x-ratelimit-remaining").is_some_and(|v| v.trim() == "0");
        let retry_after = reply.header("retry-after").map(str::to_string);
        match reply.status {
            200..=299 | 304 => Verdict::Done(reply),
            401 => Verdict::Final(ForgeError::Unauthorized(words)),
            404 => Verdict::Final(ForgeError::NotFound(words)),
            403 | 429 if used_up => Verdict::Final(self.rate_limited(&account.id, words)),
            429 => Verdict::Again(retry_after, ForgeError::Status { code: 429, message: words }),
            403 if retry_after.is_some() || words.to_ascii_lowercase().contains("rate limit") => Verdict::Again(retry_after, ForgeError::RateLimited { until: String::new(), message: words }),
            403 => Verdict::Final(ForgeError::Forbidden(words)),
            code @ 500..=599 => Verdict::Again(retry_after, ForgeError::Status { code, message: words }),
            code => Verdict::Final(ForgeError::Status { code, message: words }),
        }
    }

    /// `GET target` of the account's API, with the retries of FRG-011. `etag` is the `ETag` of the answer the add-on has: a 304 comes back as a [`Reply`] with
    /// [`Reply::not_modified`] and no body (FRG-107).
    pub fn get(&self, net: &dyn Net, account: &AccountConfig, target: &str, etag: Option<&str>) -> Result<Reply, ForgeError> {
        let request = request(account, target, etag);
        let mut retry = Retry::new(RetryPolicy { retries: MAX_RETRIES, ..RetryPolicy::DEFAULT });
        loop {
            if self.blocked_until(&account.id).is_some() {
                return Err(self.rate_limited(&account.id, String::new()));
            }
            let (retry_after, why) = match net.http(&request) {
                Ok(response) => {
                    let reply = decode(net, response)?;
                    self.note_quota(&account.id, &reply);
                    match self.verdict(account, reply) {
                        Verdict::Done(reply) => return Ok(reply),
                        Verdict::Final(e) => return Err(e),
                        Verdict::Again(after, why) => (after, why),
                    }
                }
                Err(e) => {
                    let words = crate::sanitize::line(&e.message, 300);
                    if too_big(&words) {
                        return Err(ForgeError::TooLarge);
                    }
                    if !transient(&words) {
                        return Err(ForgeError::Network(words));
                    }
                    (None, ForgeError::Network(words))
                }
            };
            match retry.next_delay(retry_after.as_deref()) {
                Some(wait) => net.wait(wait),
                None => return Err(why),
            }
        }
    }

    /// The end of the body of `target` of the account's API (EXT-418, EXT-416): **one** request, no retry and no cache, and the end of the answer is kept only in what is
    /// returned. A 404 or 410 is [`ForgeError::NoLog`]; the other refusals have the usual words, without anything of the body (it may be a log). A host that did not honour the
    /// request (an answer longer than `tail`) is [`ForgeError::TooLarge`].
    pub fn get_tail(&self, net: &dyn Net, account: &AccountConfig, target: &str, tail: u32) -> Result<Tail, ForgeError> {
        if self.blocked_until(&account.id).is_some() {
            return Err(self.rate_limited(&account.id, String::new()));
        }
        let response = net.http(&tail_request(account, target, tail)).map_err(|e| ForgeError::Network(crate::sanitize::line(&e.message, 300)))?;
        let tail_of = response.tail_of;
        // (the end comes inline: an answer the host kept for `http/read` or in the spool is not the end that was asked for, and is never read, EXT-418)
        if response.large.is_some() {
            return Err(ForgeError::TooLarge);
        }
        let reply = decode(net, response)?;
        self.note_quota(&account.id, &reply);
        let used_up = reply.header("x-ratelimit-remaining").is_some_and(|v| v.trim() == "0");
        match reply.status {
            200..=299 => {}
            404 | 410 => return Err(ForgeError::NoLog),
            401 => return Err(ForgeError::Unauthorized(String::new())),
            403 | 429 if used_up => return Err(self.rate_limited(&account.id, String::new())),
            403 => return Err(ForgeError::Forbidden(String::new())),
            code => return Err(ForgeError::Status { code, message: String::new() }),
        }
        if reply.body.len() > tail as usize {
            return Err(ForgeError::TooLarge);
        }
        let whole = tail_of.unwrap_or(reply.body.len() as u64).max(reply.body.len() as u64);
        Ok(Tail { bytes: reply.body, whole })
    }

    /// The words and the verdict of the answer to a write: done on 2xx; refused (the forge changed nothing) on a redirect and on any 4xx, a used-up quota included; not sure
    /// on 5xx and on any other status (FRG-183, FRG-188).
    fn write_verdict(&self, account: &AccountConfig, reply: Reply) -> Wrote<Reply> {
        let words = parse::words(&reply.body);
        let used_up = reply.header("x-ratelimit-remaining").is_some_and(|v| v.trim() == "0");
        let said = |e: ForgeError| format!("{e}");
        match reply.status {
            200..=299 => Ok(reply),
            code @ 300..=399 => Err(refused(format!("The forge sent the request on to another address (status {code}), which Shale does not follow for a write. Nothing was written."))),
            401 => Err(refused(format!("{} Nothing was written.", said(ForgeError::Unauthorized(words))))),
            404 => Err(refused(format!("{} Nothing was written.", said(ForgeError::NotFound(words))))),
            403 | 429 if used_up => Err(refused(format!("{} Nothing was written.", said(self.rate_limited(&account.id, words))))),
            403 => Err(refused(format!("{} Nothing was written.", said(ForgeError::Forbidden(words))))),
            code @ 400..=499 => Err(refused(format!("{} Nothing was written.", said(ForgeError::Status { code, message: words })))),
            code => Err(unsure(format!("{} The write may have been made.", said(ForgeError::Status { code, message: words })))),
        }
    }

    /// One write to the account's API: `method` is `POST`, `PATCH`, `PUT` or `DELETE`, the body (when there is one) JSON. **The helper makes exactly one `http/request`, never a
    /// second one:** no [`Retry`], not after a 429, a 5xx or a network error (FRG-183; a write is not idempotent), and a redirect is not followed. (The host may send a `DELETE`
    /// whose connection was lost without an answer once more, EXT-084: that is harmless for the helper only because the second finds the thing gone, so a `DELETE` is sent
    /// with [`Client::send_delete`], which hands a 404 to the caller to check.) The result is typed (FRG-188): the reply of a 2xx; [`crate::write::Fail::Refused`] when the
    /// forge certainly changed nothing (a quota that is used up, an error of the host that came before the request left, see [`left_before_sending`], a redirect, a 4xx);
    /// [`crate::write::Fail::Unsure`] for every other network error, a 5xx and an answer that cannot be read.
    pub fn send(&self, net: &dyn Net, account: &AccountConfig, method: &str, target: &str, body: Option<&Value>) -> Wrote<Reply> {
        self.send_once(net, account, method, target, body, false).and_then(|answer| answer)
    }

    /// A `DELETE` (taking something back). The host may have sent it twice (EXT-084), the first having worked and its answer lost, so a **404 is not "nothing was written"**:
    /// it comes back as the inner `Err` (the refusal with the forge's words) for the caller to look at what is there now. Every other failure is the outer `Err`.
    pub fn send_delete(&self, net: &dyn Net, account: &AccountConfig, target: &str, body: Option<&Value>) -> Wrote<Result<Reply, Fail>> {
        self.send_once(net, account, "DELETE", target, body, true)
    }

    fn send_once(&self, net: &dyn Net, account: &AccountConfig, method: &str, target: &str, body: Option<&Value>, gone_ok: bool) -> Wrote<Result<Reply, Fail>> {
        if !WRITE_METHODS.contains(&method) {
            return Err(refused("This kind of request is not one Shale sends to a forge."));
        }
        if self.blocked_until(&account.id).is_some() {
            return Err(refused(format!("{} Nothing was written.", self.rate_limited(&account.id, String::new()))));
        }
        let body = body.map(Value::to_string);
        let response = match net.http(&build(account, method, target, None, body)) {
            Ok(response) => response,
            Err(e) => {
                let words = crate::sanitize::line(&e.message, 300);
                return Err(if left_before_sending(&e) {
                    refused(format!("The request was not sent: {words} Nothing was written."))
                } else {
                    unsure(format!("The request may have reached the forge: {words}. It is not known whether the write was made."))
                });
            }
        };
        let reply = decode(net, response).map_err(|e| unsure(format!("The forge answered, but the answer cannot be read ({e}). The write may have been made.")))?;
        self.note_quota(&account.id, &reply);
        if gone_ok && reply.status == 404 {
            return Ok(self.write_verdict(account, reply));
        }
        self.write_verdict(account, reply).map(Ok)
    }
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
