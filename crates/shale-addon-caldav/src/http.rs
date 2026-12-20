//! Every request of the add-on goes out as `http/request` to the host (EXT-062, EXT-197): the host checks the address against the
//! account's grant (its own server alone), adds the account's login as `Authorization: Basic` (EXT-094, EXT-194), follows a redirect
//! through the one core (SEC-066), repeats a read or a `DELETE` once when the connection broke, and never repeats a `PUT` (EXT-084). So
//! the add-on sees no password, and a lost answer to a `PUT` reaches it as a [`Failure`] with `lost` set, which [`crate::write`] settles.
//!
//! Also here: what the add-on checks of an address itself (SEC-051: an address that the server hands out is used only on the server of
//! the calendar) and the words of an answer's status (CAL-019, CAL-020).

use base64::Engine as _;
use sha2::{Digest, Sha256};
use shale_addon_sdk::Host;
use shale_dav::clean_etag;
use shale_source_protocol::{methods, Header, HttpChunk, HttpRead, HttpRequest, HttpResponse, LargeBody};

/// The biggest answer of a server, in bytes (EXT-084).
pub const MAX_ANSWER: u64 = 52_428_800;

/// The words of the host's connection service when the connection broke before any answer was read (`http_curl`): the three ways a
/// request that was sent can end without a status. A `PUT` that ends so may or may not have been done.
const LOST: [&str; 3] = ["the server closed the connection without an answer", "the connection broke while the request was going out", "the connection broke while the answer was coming in"];

/// Why a request gave no answer: the host's words, and whether it is a lost answer (the request may have been carried out).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub message: String,
    pub lost: bool,
}

impl Failure {
    pub fn new(message: impl Into<String>) -> Failure {
        let message = message.into();
        let lost = LOST.iter().any(|l| message.contains(l));
        Failure { message, lost }
    }
}

/// An answer: the status, the headers that matter, and the body as text (an XML or iCalendar answer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    /// the `ETag` header, cleaned
    pub etag: Option<String>,
    pub body: String,
}

fn header<'a>(r: &'a HttpResponse, name: &str) -> Option<&'a str> {
    r.headers.iter().find(|h| h.name.eq_ignore_ascii_case(name)).map(|h| h.value.as_str())
}

/// A big answer the host kept (EXT-110): read from the start in the host's chunks until `eof`, then the size and the SHA-256 the host
/// announced are checked, so a body that is cut or changed on the way is an error and never half a calendar.
fn read_large(host: &mut dyn Host, large: &LargeBody) -> Result<Vec<u8>, Failure> {
    if large.size > MAX_ANSWER {
        return Err(Failure::new("the answer is bigger than the limit"));
    }
    let mut body: Vec<u8> = Vec::with_capacity(large.size as usize);
    loop {
        let params = serde_json::to_value(HttpRead { handle: large.handle, offset: body.len() as u64 }).map_err(|e| Failure::new(e.to_string()))?;
        let value = host.call(methods::HTTP_READ, params).map_err(|e| Failure::new(e.message))?;
        let chunk: HttpChunk = serde_json::from_value(value).map_err(|e| Failure::new(format!("the host's answer is not a chunk ({e})")))?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(chunk.data_base64.as_bytes()).map_err(|_| Failure::new("a chunk is not base64"))?;
        if bytes.is_empty() && !chunk.eof {
            return Err(Failure::new("the host sent an empty chunk before the end of the answer"));
        }
        body.extend_from_slice(&bytes);
        if body.len() as u64 > large.size {
            return Err(Failure::new("the answer is longer than the host said"));
        }
        if chunk.eof {
            break;
        }
    }
    let hash: String = Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect();
    if body.len() as u64 != large.size || hash != large.sha256 {
        return Err(Failure::new("the answer is not what the host announced (size or hash)"));
    }
    Ok(body)
}

/// The requests of one account.
#[derive(Debug, Clone)]
pub struct Dav {
    account: String,
}

impl Dav {
    pub fn new(account: &str) -> Dav {
        Dav { account: account.to_string() }
    }

    /// One request. `headers` are the ones the request needs besides `User-Agent`; the host adds the login.
    pub fn send(&self, host: &mut dyn Host, method: &str, url: &str, headers: &[(&str, &str)], body: &str) -> Result<Reply, Failure> {
        let mut all = vec![Header { name: "User-Agent".into(), value: "Shale".into() }];
        all.extend(headers.iter().map(|(n, v)| Header { name: (*n).into(), value: (*v).into() }));
        let request =
            HttpRequest { account: self.account.clone(), method: method.into(), url: url.into(), headers: all, body: (!body.is_empty()).then(|| body.to_string()), follow: true, to_blob: false, from_input: None, from_output: None, tail_bytes: None };
        let params = serde_json::to_value(&request).map_err(|e| Failure::new(e.to_string()))?;
        let value = host.call(methods::HTTP_REQUEST, params).map_err(|e| Failure::new(e.message))?;
        let r: HttpResponse = serde_json::from_value(value).map_err(|e| Failure::new(format!("the host's answer is not an HTTP answer ({e})")))?;
        let bytes = match &r.large {
            Some(large) => read_large(host, large)?,
            None => base64::engine::general_purpose::STANDARD.decode(r.body_base64.as_bytes()).map_err(|_| Failure::new("the body is not base64"))?,
        };
        if bytes.len() as u64 > MAX_ANSWER {
            return Err(Failure::new("the answer is bigger than the limit"));
        }
        Ok(Reply { status: r.status, etag: header(&r, "ETag").and_then(clean_etag), body: String::from_utf8_lossy(&bytes).into_owned() })
    }

    /// A WebDAV request with an XML body (`PROPFIND`, `REPORT`) and its `Depth`.
    pub fn xml(&self, host: &mut dyn Host, method: &str, url: &str, depth: &str, body: &str) -> Result<Reply, Failure> {
        self.send(host, method, url, &[("Depth", depth), ("Content-Type", "application/xml; charset=utf-8")], body)
    }
}

// ---------------------------------------------------------------- addresses

/// The scheme, the host (lower case) and the port of an address.
fn origin(url: &str) -> Option<(String, String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') || authority.is_empty() {
        return None;
    }
    let (host, port) = if authority.starts_with('[') {
        let end = authority.find(']')?;
        (&authority[..=end], authority[end + 1..].strip_prefix(':'))
    } else {
        match authority.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        }
    };
    if host.is_empty() {
        return None;
    }
    let default = match scheme.as_str() {
        "https" => 443,
        "http" => 80,
        _ => return None,
    };
    let port = match port {
        Some(p) => p.parse().ok()?,
        None => default,
    };
    Some((scheme, host.to_ascii_lowercase(), port))
}

/// Both addresses are on the same server (scheme, host and port).
pub fn same_server(a: &str, b: &str) -> bool {
    matches!((origin(a), origin(b)), (Some(x), Some(y)) if x == y)
}

/// The host of an address, for messages.
pub fn host_of(url: &str) -> String {
    origin(url).map(|o| o.1).unwrap_or_else(|| url.to_string())
}

/// What is wrong with an address that the login would go to, in a sentence: https, or http on this computer; no user name in it.
pub fn check_url(url: &str) -> Result<(), String> {
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("the address contains spaces or line breaks".into());
    }
    let Some((scheme, host, _)) = origin(url) else { return Err("the address is not a web address (https://…) or has a user name in it".into()) };
    let local = host == "localhost" || host == "127.0.0.1" || host == "[::1]" || host.ends_with(".localhost");
    if scheme == "http" && !local {
        return Err("only https:// addresses are allowed: http:// would send your password unencrypted (it is only accepted for a server on this computer)".into());
    }
    Ok(())
}

// ---------------------------------------------------------------- words

/// The words of a status that ended a discovery or a read (CAL-019).
pub fn read_words(status: u16) -> String {
    match status {
        401 | 403 => "the server refused the user name or password".into(),
        404 => "nothing found at this address (404)".into(),
        s => format!("the server answered with status {s}"),
    }
}

/// What a lost or changed state of an event is called to the person (CAL-020).
const CHANGED_MEANWHILE: &str = "the event was changed on the server meanwhile; refresh the calendar and try again";

/// An event whose address is on another server is never written to or removed from there (SEC-051).
pub const OTHER_SERVER: &str = "the event's address on the server points to a different server; Shale does not send your password there";

/// The words of a status that refused a write or a removal (CAL-020).
pub fn write_words(status: u16, creating: bool) -> String {
    match status {
        401 => "the server refused the user name or password".into(),
        403 => "you don't have permission to write to this calendar".into(),
        405 | 501 => "this calendar is read-only".into(),
        412 if creating => "an event with the same ID already exists in this calendar".into(),
        412 => CHANGED_MEANWHILE.into(),
        415 => "this calendar doesn't accept events".into(),
        507 => "the server has no space left".into(),
        s => format!("the server answered with status {s}"),
    }
}

#[cfg(test)]
#[path = "http_tests.rs"]
mod tests;
