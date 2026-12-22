//! The host as the contract cases and the live test need it (FRG-221, FRG-223, #1338): `http/request` answered by a real `curl` process, the way the host does it. The helper
//! never sees a token; this stand-in adds `Authorization: Bearer <token>` of the account, and the token goes to `curl` on its standard input (`-K -`), never as an argument.
//! One origin only: a request, or a redirect, to another address is refused before anything is sent (the host's grant).
//!
//! Both test files use everything here (a `pub` item that one of them did not use would be dead code there).

use base64::Engine as _;
use serde_json::Value;
use shale_addon_forge::net::Net;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use shale_source_protocol::{Header, HttpRequest, HttpResponse};
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

/// How many redirects of one `GET` are followed (the host's limit is of the same size).
const MAX_REDIRECTS: usize = 5;
/// The longest one request may take: a hang guard, never a timing.
const MAX_SECONDS: &str = "60";

/// A token. Its `Debug` hides it, it has no `Display`, and nothing prints it.
#[derive(Clone)]
pub struct Token(String);

impl Token {
    pub fn new(value: &str) -> Token {
        Token(value.trim().to_string())
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(<hidden>)")
    }
}

/// One answer of `curl`, before the host's rules (a redirect) are applied.
#[derive(Debug, PartialEq)]
pub struct Parsed {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Parsed {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// A text for a line of `curl`'s configuration file: in double quotes, with the escapes the file reads. A line break would end the line: the caller refuses it first.
pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// What `curl -i` printed: the head of the answer and its body. An interim answer (`1xx`) is skipped.
pub fn parse_output(out: &[u8]) -> Result<Parsed, String> {
    let mut rest = out;
    loop {
        let Some(end) = rest.windows(4).position(|w| w == b"\r\n\r\n") else { return Err("the answer has no end of headers".into()) };
        let head = String::from_utf8_lossy(&rest[..end]).to_string();
        let tail = &rest[end + 4..];
        let mut lines = head.split("\r\n");
        let status: u16 = lines.next().and_then(|l| l.split_whitespace().nth(1)).and_then(|s| s.parse().ok()).ok_or("the answer has no status")?;
        if (100..200).contains(&status) {
            rest = tail;
            continue;
        }
        let headers = lines.filter_map(|l| l.split_once(':')).map(|(n, v)| (n.trim().to_string(), v.trim().to_string())).collect();
        return Ok(Parsed { status, headers, body: tail.to_vec() });
    }
}

/// The address a redirect names: an absolute one as it is, a path on the origin of the request.
pub fn resolve(origin: &str, location: &str) -> Result<String, String> {
    if location.starts_with("http://") || location.starts_with("https://") {
        Ok(location.to_string())
    } else if location.starts_with('/') && !location.starts_with("//") {
        Ok(format!("{origin}{location}"))
    } else {
        Err(format!("the redirect to {location:?} is not an address"))
    }
}

/// The host stand-in: the answers of one origin, with the token of each account.
pub struct CurlNet {
    origin: String,
    tokens: Vec<(String, Token)>,
}

impl CurlNet {
    /// `origin` is `scheme://host[:port]`; `tokens` are the tokens by the account's id.
    pub fn new(origin: &str, tokens: Vec<(String, Token)>) -> CurlNet {
        CurlNet { origin: origin.trim_end_matches('/').to_string(), tokens }
    }

    fn on_origin(&self, url: &str) -> bool {
        url.strip_prefix(self.origin.as_str()).is_some_and(|rest| rest.starts_with('/'))
    }

    /// One request, the redirects not followed.
    fn once(&self, token: &Token, method: &str, url: &str, headers: &[Header], body: Option<&str>) -> Result<Parsed, RpcError> {
        let mut config = format!("url = {}\nrequest = {}\n", quote(url), quote(method));
        for h in headers {
            if ["authorization", "cookie", "proxy-authorization"].contains(&h.name.to_ascii_lowercase().as_str()) {
                return Err(RpcError::new(INVALID_PARAMS, format!("the header {} may not be set: the host adds the login", h.name)));
            }
            if h.name.contains(['\r', '\n', ':']) || h.value.contains(['\r', '\n']) {
                return Err(RpcError::new(INVALID_PARAMS, "a header with a line break is refused"));
            }
            config.push_str(&format!("header = {}\n", quote(&format!("{}: {}", h.name, h.value))));
        }
        config.push_str(&format!("header = {}\n", quote(&format!("Authorization: Bearer {}", token.0))));
        if let Some(body) = body {
            config.push_str(&format!("data-binary = {}\n", quote(body)));
        }
        // `-q` first: no `.curlrc`; `-g`: no globbing of the address; `-i`: the head of the answer in the output; the config, with the token, on stdin
        let mut child = Command::new("curl")
            .args(["-q", "-sS", "-g", "-i", "--max-time", MAX_SECONDS, "--proto", "=http,https", "-K", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| RpcError::new(INTERNAL_ERROR, format!("curl could not be started: {e}")))?;
        let mut stdin = child.stdin.take().ok_or_else(|| RpcError::new(INTERNAL_ERROR, "curl has no standard input"))?;
        stdin.write_all(config.as_bytes()).map_err(|e| RpcError::new(INTERNAL_ERROR, format!("the request could not be handed to curl: {e}")))?;
        drop(stdin);
        let out = child.wait_with_output().map_err(|e| RpcError::new(INTERNAL_ERROR, format!("curl did not end: {e}")))?;
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr);
            let words = said.lines().next().unwrap_or("").trim();
            // the host's words for a server that cannot be reached: the phrase of the helper's list of failures that come before anything is sent
            return Err(if out.status.code() == Some(7) { RpcError::new(INTERNAL_ERROR, format!("could not connect to the server ({words})")) } else { RpcError::new(INTERNAL_ERROR, format!("the request failed ({words})")) });
        }
        parse_output(&out.stdout).map_err(|e| RpcError::new(INTERNAL_ERROR, e))
    }
}

impl Net for CurlNet {
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError> {
        let token = self.tokens.iter().find(|(a, _)| *a == request.account).map(|(_, t)| t).ok_or_else(|| RpcError::new(INVALID_PARAMS, "the host has no account of this name"))?;
        let mut url = request.url.clone();
        let mut hops = 0;
        let parsed = loop {
            if !self.on_origin(&url) {
                return Err(RpcError::new(INVALID_PARAMS, format!("the account may not connect to {url}: it is not on its list of servers")));
            }
            let parsed = self.once(token, &request.method, &url, &request.headers, request.body.as_deref())?;
            let redirect = matches!(parsed.status, 301 | 302 | 303 | 307 | 308);
            // only a read follows a redirect (the helper says so with `follow`); a write gets the answer of the redirect itself
            if !(redirect && request.follow && request.method == "GET") {
                break parsed;
            }
            hops += 1;
            let location = parsed.header("location").ok_or_else(|| RpcError::new(INTERNAL_ERROR, "a redirect without an address"))?;
            if hops > MAX_REDIRECTS {
                return Err(RpcError::new(INTERNAL_ERROR, "too many redirects"));
            }
            url = resolve(&self.origin, location).map_err(|e| RpcError::new(INTERNAL_ERROR, e))?;
        };
        Ok(HttpResponse {
            status: parsed.status,
            headers: parsed.headers.into_iter().map(|(name, value)| Header { name, value }).collect(),
            body_base64: base64::engine::general_purpose::STANDARD.encode(&parsed.body),
            blob: None,
            large: None,
            tail_of: None,
        })
    }

    fn notify(&self, _method: &str, _params: Value) {}

    fn wait(&self, duration: Duration) {
        std::thread::sleep(duration.min(Duration::from_secs(10)));
    }
}
