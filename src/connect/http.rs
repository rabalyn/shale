//! An HTTP request of an account with the credentials added by the host (EXT-042). The caller describes the request
//! without a login; the host checks the grant for the address and for every redirect, adds the account's Basic or Bearer
//! credentials (only for the account's own server), sends it through `http_curl` and returns status, headers and body.
//! The redirects are followed by the one core of `http_redirect` (SEC-066): a redirect to another granted host goes on
//! without the login, one to a host that is not granted is a question for the person ([`crate::http_redirect::HttpError`]).

use super::write_pass::WritePass;
use super::{ConnectAccount, Credentials};
use crate::http_curl::{self, Account};
use crate::http_redirect::{self, HttpError};
use std::sync::Arc;
use zeroize::Zeroizing;

/// Headers that carry a login: the host adds them, a caller may not (case does not matter).
const CREDENTIAL_HEADERS: [&str; 4] = ["authorization", "cookie", "proxy-authorization", "x-api-key"];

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
    /// The file that is the body, streamed by the client (a sink's `from_input`, EXT-134); the caller has checked it.
    pub upload: Option<std::path::PathBuf>,
    /// The cookies of the run's session (the jar of a sink, EXT-135): sent to the account's own server only, in the one `Cookie` header with the
    /// account's own cookie login.
    pub session_cookies: Option<Zeroizing<String>>,
    /// Keep only this many bytes of the end of the body (EXT-418): the answer's `tail_of` is the length of the whole body and `max_bytes` still ends a longer one.
    /// Only for a `GET` without a body.
    pub tail: Option<usize>,
    /// The request is of an add-on that only reads (EXT-442): the paths below the account's address that it may `POST` to. None: every method may be sent.
    pub read_only: Option<Vec<String>>,
    /// The pass of the change the host is running for this account (EXT-594): the one further exception of `read_only`, for one request.
    pub write: Option<Arc<WritePass>>,
}

/// The headers that make a server take a request for another method than the one it was sent with.
const METHOD_OVERRIDE_HEADERS: [&str; 3] = ["x-http-method-override", "x-http-method", "x-method-override"];

/// Whether a request of an add-on that only reads may go as a reading one (EXT-442): `GET` and `HEAD`, and `POST` to the account's own server at a listed path
/// below the account's address. The address is compared as it is written: one that needs any normalisation (`..`, `%2e`, a query) is not equal to a listed one,
/// so it is refused.
fn is_reading(posts: &[String], method: &str, url: &str, own: bool, base: &str) -> bool {
    match method {
        "GET" | "HEAD" => true,
        "POST" => own && is_listed(posts, url, base),
        _ => false,
    }
}

fn is_listed(posts: &[String], url: &str, base: &str) -> bool {
    path_below(url, base).is_some_and(|path| posts.iter().any(|p| p == path))
}

/// What `url` has behind the server and the account's path `base`, as it is written; none when it is not below them.
pub(crate) fn path_below<'a>(url: &'a str, base: &str) -> Option<&'a str> {
    let (_, rest) = url.split_once("://")?;
    rest.find(['/', '?', '#']).and_then(|at| rest[at..].strip_prefix(base))
}

fn refused_write() -> HttpError {
    HttpError::Plain("this add-on only reads: the request was not sent (it may use GET and HEAD, POST to the addresses its manifest lists, and one request of a writing form for each change of yours)".into())
}

/// Whether `hop` of an add-on that only reads is the writing request of the pass (EXT-594); false for a reading one, an error for anything else. Only the first
/// hop can be: a write is never reached by a redirect.
fn writes(req: &HttpRequest, hop: &http_redirect::Hop, first: bool, base: &str) -> Result<bool, HttpError> {
    let Some(posts) = &req.read_only else { return Ok(false) };
    if is_reading(posts, hop.method, hop.url, hop.credentials, base) {
        return Ok(false);
    }
    let covered = req.write.as_ref().is_some_and(|pass| pass.covers(hop.method, hop.url, base));
    if first && hop.credentials && req.upload.is_none() && covered {
        return Ok(true);
    }
    Err(refused_write())
}

impl std::fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpRequest").field("method", &self.method).field("url", &self.url).field("header_names", &self.headers.iter().map(|h| h.0.as_str()).collect::<Vec<_>>()).field("body_bytes", &self.body.len()).finish()
    }
}

impl HttpRequest {
    pub fn new(method: &str, url: &str) -> HttpRequest {
        HttpRequest {
            method: method.to_string(),
            url: url.to_string(),
            headers: Vec::new(),
            body: Zeroizing::new(String::new()),
            follow: true,
            max_bytes: MAX_REPLY,
            upload: None,
            session_cookies: None,
            tail: None,
            read_only: None,
            write: None,
        }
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
    /// the `Set-Cookie` lines of the answer: for the host's jar, never passed on
    pub set_cookies: Vec<String>,
    /// the headers of the answer whose name starts with `X` and its `Link` (EXT-305): a sink's helper gets those its manifest names, and no other (EXT-135)
    pub x_headers: Vec<(String, String)>,
    /// The length of the whole body when the request kept only its end ([`HttpRequest::tail`], EXT-418); `body` is then the end.
    pub tail_of: Option<u64>,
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
        if req.read_only.is_some() && METHOD_OVERRIDE_HEADERS.iter().any(|h| name.trim().eq_ignore_ascii_case(h)) {
            return Err(format!("this add-on only reads: it may not set the header {}", name.trim()));
        }
        if value.chars().any(char::is_control) {
            return Err(format!("the header {} holds a line break or control character", name.trim()));
        }
    }
    // a write never follows a redirect (EXT-594)
    let follow = req.follow && !req.write.as_ref().is_some_and(|pass| pass.covers(&req.method, &req.url, account.grant.base_path()));
    let plan = http_redirect::Plan { method: &req.method, url: &req.url, body: req.body.as_str(), upload: req.upload.as_deref().map(|path| http_curl::Upload::Raw { path }), grant: &account.grant, follow };
    let mut first = true;
    let mut send = |hop: &http_redirect::Hop| -> Result<http_redirect::Sent, HttpError> {
        // before anything is sent, and again for every address a redirect leads to
        let writing = writes(req, hop, std::mem::replace(&mut first, false), account.grant.base_path())?;
        let (login, bearer) = login_for(account, hop.credentials)?;
        let mut lines: Vec<Zeroizing<String>> = req.headers.iter().map(|(k, v)| crate::secret::concat(&[k.trim(), ": ", v])).collect();
        let jar = req.session_cookies.as_ref().filter(|_| hop.credentials);
        match (bearer, jar) {
            // one Cookie header: the account's own cookie login and the cookies of the session
            (Some(line), Some(jar)) if line.starts_with("Cookie: ") => lines.push(crate::secret::concat(&[line.as_str(), "; ", jar.as_str()])),
            (line, jar) => {
                lines.extend(line);
                lines.extend(jar.map(|j| crate::secret::concat(&["Cookie: ", j.as_str()])));
            }
        }
        let lines: Vec<&str> = lines.iter().map(|l| l.as_str()).collect();
        // used up right before the first byte leaves: of two requests at the same moment one passes
        if writing && !req.write.as_ref().is_some_and(|pass| pass.claim()) {
            return Err(refused_write());
        }
        Ok(http_curl::request_hop(hop, &lines, &login, req.max_bytes, req.tail)?)
    };
    let (r, location) = http_redirect::follow(&plan, &http_redirect::SYSTEM, &mut send)?;
    let url = r.url.clone();
    Ok(reply(r, &url, location))
}

/// The user name and password for curl's own input (Basic) and the login line (`Authorization`, `Cookie` or `x-api-key`) the host adds, for a
/// server that is the account's own; nothing for any other.
fn login_for(account: &ConnectAccount, own: bool) -> Result<(Account, Option<Zeroizing<String>>), String> {
    let none = Account { url: String::new(), username: String::new(), password: crate::secret::Secret::default() };
    if !own {
        return Ok((none, None));
    }
    match &account.credentials {
        Credentials::None => Ok((none, None)),
        Credentials::Basic { user, password } => Ok((Account { url: String::new(), username: user.clone(), password: password.clone() }, None)),
        Credentials::Bearer(token) => Ok((none, Some(authorization("Authorization: Bearer ", &token()?)?))),
        Credentials::Token(token) => Ok((none, Some(authorization("Authorization: Token token=", &token()?)?))),
        Credentials::Cookie(cookies) => Ok((none, Some(authorization("Cookie: ", &cookies()?)?))),
        Credentials::ApiKey(key) => Ok((none, Some(authorization("x-api-key: ", &key()?)?))),
        Credentials::AuthToken { secret, bearer_prefix } => {
            let value = secret()?;
            let bearer = bearer_prefix.as_deref().is_some_and(|p| !p.is_empty() && value.starts_with(p));
            Ok((none, Some(authorization(if bearer { "Authorization: Bearer " } else { "Authorization: Token " }, &value)?)))
        }
    }
}

/// The login line for `token`, which may not hold a line break.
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
    HttpReply { status: r.status, headers, body: r.body, url: url.to_string(), set_cookies: r.set_cookies, x_headers: r.x_headers, tail_of: r.tail_of }
}
