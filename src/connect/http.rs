//! An HTTP request of an account with the credentials added by the host (EXT-042). The caller describes the request
//! without a login; the host checks the grant for the address and for every redirect, adds the account's Basic or Bearer
//! credentials (only for the account's own server), sends it through `http_curl` and returns status, headers and body.

use super::{ConnectAccount, Credentials};
use crate::http_curl::{self, Account};
use zeroize::Zeroizing;

/// Headers that carry a login: the host adds them, a caller may not (case does not matter).
const CREDENTIAL_HEADERS: [&str; 3] = ["authorization", "cookie", "proxy-authorization"];

/// The most redirects one request follows.
const MAX_REDIRECTS: usize = 5;

/// The biggest answer the host returns when the caller names no limit.
const MAX_REPLY: u64 = 50 * 1024 * 1024;

/// A request without credentials. The body can hold a secret of its own (a client secret in a token request): it is
/// wiped when dropped and `Debug` shows only its size.
#[derive(Clone)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// Text (a JSON or XML body); a binary body is a blob handle later.
    pub body: Zeroizing<String>,
    /// Follow a redirect (each address is checked against the grant again) or return it as it is.
    pub follow: bool,
    /// The biggest answer, in bytes; a bigger one is an error.
    pub max_bytes: u64,
}

impl std::fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpRequest").field("method", &self.method).field("url", &self.url).field("header_names", &self.headers.iter().map(|h| h.0.as_str()).collect::<Vec<_>>()).field("body_bytes", &self.body.len()).finish()
    }
}

impl HttpRequest {
    pub fn new(method: &str, url: &str) -> HttpRequest {
        HttpRequest { method: method.to_string(), url: url.to_string(), headers: Vec::new(), body: Zeroizing::new(String::new()), follow: true, max_bytes: MAX_REPLY }
    }

    pub fn header(mut self, name: &str, value: &str) -> HttpRequest {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    pub fn body(mut self, body: &str) -> HttpRequest {
        self.body = Zeroizing::new(body.to_string());
        self
    }

    pub fn max_bytes(mut self, max: u64) -> HttpRequest {
        self.max_bytes = max;
        self
    }
}

/// The answer: the headers are the ones the HTTP client reads (`ETag`, `Content-Type`, `Date`, `Retry-After`, and
/// `Location` of a redirect that was not followed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpReply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// where the answer came from in the end (after redirects)
    pub url: String,
}

impl HttpReply {
    /// The first header called `name` (case does not matter).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// The name of a header the caller may not send, when `name` is one: a login, or a name that is not a header name.
fn refused_header(name: &str) -> Option<String> {
    let n = name.trim();
    if n.is_empty() || !n.chars().all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c)) {
        return Some(format!("{n:?} is not a header name"));
    }
    CREDENTIAL_HEADERS.contains(&n.to_ascii_lowercase().as_str()).then(|| format!("the header {n} carries a login: the host adds the account's credentials, a request may not set them"))
}

/// Send `req` for `account`. Errors are words for the person and never hold a credential.
pub fn request(account: &ConnectAccount, req: &HttpRequest) -> Result<HttpReply, String> {
    for (name, value) in &req.headers {
        if let Some(why) = refused_header(name) {
            return Err(why);
        }
        if value.chars().any(char::is_control) {
            return Err(format!("the header {} holds a line break or control character", name.trim()));
        }
    }
    let (mut url, mut method, mut body) = (req.url.clone(), req.method.clone(), req.body.as_str());
    let mut hops = 0;
    loop {
        let origin = http_curl::check_url(&url)?;
        account.grant.check(&origin.host, origin.port)?;
        let own = account.grant.is_own(&origin.host, origin.port);
        if !own && !body.is_empty() {
            return Err(format!("a request with a body goes only to the account's own server, not to {}", origin.host));
        }
        let (login, bearer) = login_for(account, own)?;
        let mut lines: Vec<Zeroizing<String>> = req.headers.iter().map(|(k, v)| crate::secret::concat(&[k.trim(), ": ", v])).collect();
        lines.extend(bearer);
        let lines: Vec<&str> = lines.iter().map(|l| l.as_str()).collect();
        let (r, location) = http_curl::request_once(&method, &url, &lines, body, &login, req.max_bytes, !own)?;
        let redirect = matches!(r.status, 301 | 302 | 303 | 307 | 308);
        let Some(next) = location.clone().filter(|_| req.follow && redirect) else {
            return Ok(reply(r, &url, location));
        };
        if hops == MAX_REDIRECTS {
            return Err("the server sent the request on too many times (a redirect loop) — check the address".into());
        }
        hops += 1;
        let next = http_curl::resolve(&url, &next);
        let to = http_curl::check_url(&next).map_err(|e| format!("the server redirected to an address that is not allowed: {e}"))?;
        account.grant.check(&to.host, to.port)?;
        if own && !matches!(account.credentials, Credentials::None) && !http_curl::same_server(&next, &url) {
            return Err(format!("the server sent the request on to {}; Shale does not send your login to another server", http_curl::host_of(&next)));
        }
        if r.status == 303 || (matches!(r.status, 301 | 302) && method == "POST") {
            method = "GET".into();
            body = "";
        }
        url = next;
    }
}

/// The user name and password for curl's own input (Basic) and the `Authorization` line (Bearer) the host adds, for a
/// server that is the account's own; nothing for any other.
fn login_for(account: &ConnectAccount, own: bool) -> Result<(Account, Option<Zeroizing<String>>), String> {
    let none = Account { url: String::new(), username: String::new(), password: crate::secret::Secret::default() };
    if !own {
        return Ok((none, None));
    }
    match &account.credentials {
        Credentials::None => Ok((none, None)),
        #[cfg(test)]
        Credentials::Basic { user, password } => Ok((Account { url: String::new(), username: user.clone(), password: password.clone() }, None)),
        Credentials::Bearer(token) => Ok((none, Some(authorization("Authorization: Bearer ", &token()?)?))),
        Credentials::Token(token) => Ok((none, Some(authorization("Authorization: Token token=", &token()?)?))),
    }
}

/// The `Authorization` line for `token`, which may not hold a line break.
fn authorization(prefix: &str, token: &str) -> Result<Zeroizing<String>, String> {
    if token.chars().any(char::is_control) {
        return Err("the access token contains line breaks or control characters".into());
    }
    Ok(crate::secret::concat(&[prefix, token]))
}

fn reply(r: http_curl::BytesResponse, url: &str, location: Option<String>) -> HttpReply {
    let mut headers = Vec::new();
    for (name, value) in [("ETag", r.etag), ("Content-Type", r.content_type), ("Date", r.date), ("Retry-After", r.retry_after), ("Location", location)] {
        headers.extend(value.map(|v| (name.to_string(), v)));
    }
    HttpReply { status: r.status, headers, body: r.body, url: url.to_string() }
}
