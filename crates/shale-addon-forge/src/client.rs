//! One request to a forge (FRG-008, FRG-011, FRG-018, FRG-020, FRG-023): built here, sent by the host as `http/request` (the host adds `Authorization: Bearer` for the
//! account's server and the add-on never sees the token), the answer decoded and sorted into done, final or "try again". Only `GET` can be built: the one constructor
//! below makes a read (FRG-008); the writes of a later lane get their own constructor behind the account's write permission.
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
use base64::Engine as _;
use serde_json::Value;
use shale_addon_sdk::retry::{Retry, RetryPolicy};
use shale_source_protocol::{ForgeKind, Header, HttpRequest, HttpResponse};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// The tries after the first one (FRG-011).
pub const MAX_RETRIES: u32 = 3;
/// The quota an account has left when the index sync stops asking (FRG-201): the views and the person's own requests keep what is left.
pub const QUOTA_FLOOR: u64 = 200;
/// The longest a quota's reset or a `Retry-After` is obeyed, in seconds.
pub const MAX_WAIT_SECS: u64 = 300;
/// The version of the GitHub REST API every request names (FRG-020).
pub const GITHUB_API_VERSION: &str = "2022-11-28";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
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

/// The request for `target` (a path and a query, starting with `/`) of the account's API: a `GET` with the headers of the kind of forge, and `If-None-Match` when the
/// add-on has an `ETag` of the answer. The only constructor of a request (FRG-008); no `Authorization` is set, the host adds it (FRG-005, FRG-023).
fn request(account: &AccountConfig, target: &str, etag: Option<&str>) -> HttpRequest {
    let accept = if account.kind == ForgeKind::Github { "application/vnd.github+json" } else { "application/json" };
    let mut headers = vec![Header { name: "Accept".into(), value: accept.into() }, Header { name: "User-Agent".into(), value: "Shale".into() }];
    if account.kind == ForgeKind::Github {
        headers.push(Header { name: "X-GitHub-Api-Version".into(), value: GITHUB_API_VERSION.into() });
    }
    if let Some(e) = etag {
        headers.push(Header { name: "If-None-Match".into(), value: e.into() });
    }
    HttpRequest { account: account.id.clone(), method: "GET".into(), url: format!("{}{target}", account.api), headers, body: None, follow: true, to_blob: false, from_input: None, from_output: None }
}

/// The answer of the host as a [`Reply`]: the body decoded, a body the protocol did not carry whole refused (EXT-062).
fn decode(response: HttpResponse) -> Result<Reply, ForgeError> {
    if response.large.is_some() || response.blob.is_some() {
        return Err(ForgeError::TooLarge);
    }
    let body = base64::engine::general_purpose::STANDARD.decode(response.body_base64.as_bytes()).map_err(|_| ForgeError::Parse("the body is not base64".into()))?;
    Ok(Reply { status: response.status, headers: response.headers, body })
}

/// A network error that another try may fix; a refusal of the address, a redirect to another server or a too big answer will not change.
fn transient(e: &str) -> bool {
    let refused = e.contains("may not connect") || e.contains("not on its list of servers") || e.contains("not allowed") || e.contains("certificate") || e.contains("bigger than") || e.contains("refusing");
    !refused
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
    /// When background sync can try again for accounts with less than [`QUOTA_FLOOR`] requests left.
    low_until: Mutex<HashMap<String, u64>>,
}

impl Client {
    pub fn new(clock: Arc<dyn Clock>) -> Client {
        Client { clock, blocked: Mutex::new(HashMap::new()), low_until: Mutex::new(HashMap::new()) }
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
        let cap = now.saturating_add(MAX_WAIT_SECS * 1000);
        let reset = reply.header("x-ratelimit-reset").and_then(|v| v.trim().parse::<u64>().ok()).map(|s| s.saturating_mul(1000));
        {
            let mut low_until = lock(&self.low_until);
            if remaining < QUOTA_FLOOR {
                low_until.insert(account.to_string(), reset.filter(|t| *t > now).unwrap_or(cap));
            } else {
                low_until.remove(account);
            }
        }
        let mut blocked = lock(&self.blocked);
        if remaining == 0 {
            blocked.insert(account.to_string(), reset.unwrap_or(cap).clamp(now, cap));
        } else {
            blocked.remove(account);
        }
    }

    /// Whether the quota of the account is nearly used up (the last answer that told it, FRG-201): the index sync stops, the views do not.
    pub fn quota_low(&self, account: &str) -> bool {
        lock(&self.low_until).get(account).is_some_and(|until| *until > self.clock.now_ms())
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
                    let reply = decode(response)?;
                    self.note_quota(&account.id, &reply);
                    match self.verdict(account, reply) {
                        Verdict::Done(reply) => return Ok(reply),
                        Verdict::Final(e) => return Err(e),
                        Verdict::Again(after, why) => (after, why),
                    }
                }
                Err(e) => {
                    let words = crate::sanitize::line(&e.message, 300);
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
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
