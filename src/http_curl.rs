//! The HTTP client of Shale's account-based features (CalDAV, the git forges, Zammad, social
//! accounts, OAuth2, link previews, the site publisher, ...). HTTP(S) goes through the system's
//! `curl` program (TLS with the system certificates). The user name, password and request body
//! are passed to curl on its standard input, never on the command line.
//!
//! Security rules, all enforced in `request_with` and its siblings so no caller can skip them:
//! - only `https://` addresses; `http://` only for servers on this computer (localhost);
//! - no user name or password inside an address;
//! - the user's `~/.curlrc` is ignored (`-q`), redirects only to allowed addresses, and curl
//!   never sends the password along a redirect to another server;
//! - header values with line breaks or control characters are refused (no header injection).
//!
//! It lived in `calendar/dav.rs` until #868 and moved here unchanged (the CalDAV client left the host in #1023: the CalDAV add-on reaches its server through the
//! host's connection service, which sends through [`request_hop`]).

use crate::grant::Grant;
use crate::http_redirect::{self, HttpError};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use zeroize::{Zeroize, Zeroizing};

mod file;
#[cfg(test)]
pub(crate) use file::GROUP_RUNS;
pub(crate) use file::{request_group, request_scoped, Member, Payload, Tally, Tls, RESULT_MARK};

#[derive(Clone, PartialEq)]
pub struct Account {
    /// for calendars: the calendar's address (the server addresses of events are checked against it)
    pub url: String,
    pub username: String,
    pub password: crate::secret::Secret,
}

impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Account").field("url", &self.url).field("username", &self.username).field("password", &redacted(self.password.expose())).finish()
    }
}

/// How a password shows up in debug output.
pub fn redacted(password: &str) -> &'static str {
    if password.is_empty() {
        ""
    } else {
        "***"
    }
}

// ---------------------------------------------------------------- addresses

/// Scheme, host (lower case, IPv6 in brackets) and port of an http(s) address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub scheme: String,
    pub host: String,
    pub port: u16,
}

impl Origin {
    pub fn parse(url: &str) -> Result<Origin, String> {
        let url = url.trim();
        let (scheme, rest) = url.split_once("://").ok_or_else(|| format!("not a web address: {url}"))?;
        let scheme = scheme.to_ascii_lowercase();
        let default_port = match scheme.as_str() {
            "https" => 443,
            "http" => 80,
            _ => return Err(format!("only https:// addresses are supported, not {scheme}://")),
        };
        let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
        if authority.contains('@') {
            return Err("the address must not contain a user name or password; enter them in their own fields".into());
        }
        let (host, port) = if let Some(after) = authority.strip_prefix('[') {
            let (h, tail) = after.split_once(']').ok_or("broken IPv6 address")?;
            if h.is_empty() || !h.chars().all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.') {
                return Err(format!("bad server name in {url}"));
            }
            (normalize_host(&format!("[{h}]")).map_err(|_| format!("bad server name in {url}"))?, tail)
        } else {
            let (h, tail) = match authority.rfind(':') {
                Some(p) => (&authority[..p], &authority[p..]),
                None => (authority, ""),
            };
            if h.is_empty() || !h.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '.' || c == '_') {
                return Err(format!("bad server name in {url}"));
            }
            (normalize_host(h).map_err(|_| format!("bad server name in {url}"))?, tail)
        };
        let port = if port.is_empty() || port == ":" { default_port } else { port.strip_prefix(':').and_then(|p| p.parse().ok()).ok_or_else(|| format!("bad port in {url}"))? };
        Ok(Origin { scheme, host, port })
    }

    /// The server as a person reads it in a message: `host`, with `:port` when the port is not the scheme's own.
    pub fn label(&self) -> String {
        let default = if self.scheme == "https" { 443 } else { 80 };
        if self.port == default {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// A server on this computer.
    pub fn is_local(&self) -> bool {
        let h = self.host.as_str();
        h == "localhost" || h.ends_with(".localhost") || h == "[::1]" || h.parse::<std::net::Ipv4Addr>().map(|a| a.is_loopback()).unwrap_or(false)
    }
}

/// A host in its one canonical form, for [`Origin`] and for the grants of `connect::Grant` (SEC-065): lower case, a name
/// in its IDNA punycode form (`bücher.example` is `xn--bcher-kva.example`), one trailing dot removed, an IPv4 address in
/// dotted decimal and an IPv6 address in its shortest form in brackets (also when it came without them). Text that is no
/// host (an empty name, `a..b`, a name ending in a number such as `0x7f.1`, `0177.0.0.1` or `2130706433` that a resolver would read as an address, a
/// zone id such as `fe80::1%eth0`, a name IDNA refuses) is an error.
pub fn normalize_host(host: &str) -> Result<String, String> {
    let h = host.trim();
    let bad = || format!("bad server name {host:?}");
    if let Some(inner) = h.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        return inner.parse::<Ipv6Addr>().map(|a| format!("[{a}]")).map_err(|_| bad());
    }
    if let Ok(a) = h.parse::<Ipv6Addr>() {
        return Ok(format!("[{a}]"));
    }
    let h = h.strip_suffix('.').unwrap_or(h);
    if h.is_empty() || h.chars().any(|c| c.is_whitespace() || c.is_control() || "/\\?#@:%*[]".contains(c)) {
        return Err(bad());
    }
    if let Ok(a) = h.parse::<Ipv4Addr>() {
        return Ok(a.to_string());
    }
    // a name whose last label is a number (`127.1`, `0x7f.1`, `2130706433`, `0177.0.0.1`, `1.2.3.04`) is an address to a
    // resolver, not a name: refused, never interpreted (SEC-073)
    if crate::netguard::number_like(h) {
        return Err(bad());
    }
    let ascii = idna::domain_to_ascii(h).map_err(|_| bad())?.to_ascii_lowercase();
    if ascii.is_empty() || ascii.starts_with('.') || ascii.ends_with('.') || ascii.contains("..") {
        return Err(bad());
    }
    Ok(ascii)
}

/// An address Shale may send credentials to: https, or http for this computer only.
pub fn check_url(url: &str) -> Result<Origin, String> {
    if crate::limits::url_has_glob(url) {
        return Err("the address contains [ ] { } characters".into());
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("the address contains spaces or line breaks".into());
    }
    let o = Origin::parse(url)?;
    if o.scheme == "http" && !o.is_local() {
        return Err("only https:// addresses are allowed: http:// would send your password unencrypted (it is only accepted for a server on this computer)".into());
    }
    Ok(o)
}

/// The host of an address, for messages.
pub fn host_of(url: &str) -> String {
    Origin::parse(url).map(|o| o.host).unwrap_or_else(|_| url.to_string())
}

fn has_scheme(href: &str) -> bool {
    match href.find(':') {
        Some(p) if p > 0 => {
            let s = &href[..p];
            s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
        }
        _ => false,
    }
}

/// Make an href from the server absolute.
pub fn resolve(base: &str, href: &str) -> String {
    let href = href.trim();
    if has_scheme(href) {
        return href.to_string();
    }
    let scheme_end = base.find("://").map(|p| p + 3).unwrap_or(0);
    if let Some(rest) = href.strip_prefix("//") {
        return format!("{}{rest}", &base[..scheme_end]);
    }
    let origin_end = base[scheme_end..].find('/').map(|p| scheme_end + p).unwrap_or(base.len());
    if href.starts_with('/') {
        format!("{}{}", &base[..origin_end], href)
    } else {
        let dir = match base.rfind('/') {
            Some(p) if p >= origin_end => &base[..=p],
            _ => &base[..origin_end],
        };
        format!("{}{}{href}", dir, if dir.ends_with('/') { "" } else { "/" })
    }
}

// ---------------------------------------------------------------- HTTP through curl

/// Largest answer accepted from a server.
const MAX_BYTES: u64 = 52_428_800;
const MARK: &str = "\n__SHALE__";
// (%{size_header}: bytes of all response headers, which `-i` puts before the body; works with
// any curl, unlike %header{…} which needs curl 7.84)
const WRITE_OUT: &str = "\n__SHALE__%{http_code}\t%{size_header}";

#[derive(Clone, Debug, PartialEq)]
pub struct Response {
    pub status: u16,
    pub body: String,
    /// where the answer came from in the end (after redirects)
    pub url: String,
    /// the ETag header of the answer
    pub etag: Option<String>,
}

/// Append `parts` as one curl config string: backslash escapes, and line breaks must be written
/// as \r / \n. `out` must have room (twice the text plus two) or it will grow, and a grown
/// `String` leaves its old buffer unwiped; `request_bytes_opts` sizes it ahead.
fn quote_into(out: &mut String, parts: &[&str]) {
    out.push('"');
    for c in parts.iter().flat_map(|p| p.chars()) {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn has_control(s: &str) -> bool {
    s.chars().any(char::is_control)
}

/// A version tag as the server sent it, or None when it is empty or could be used to inject headers.
pub fn clean_etag(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty() && !has_control(s) && !s.contains("%header")).then(|| s.to_string())
}

/// Tests only: a certificate authority that curl trusts instead of the system's (the test
/// environment's). There is no such switch outside tests.
#[cfg(test)]
pub(crate) static TEST_CA: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);

/// One HTTP request with any headers; the answer's body as text. The server of `url` is the account's own (tests: the
/// connectors name their server with [`server_grant`] and send through [`request_text_granted`]).
#[cfg(test)]
pub fn request_with(method: &str, url: &str, headers: &[&str], body: &str, acct: &Account) -> Result<Response, String> {
    request_opts(method, url, headers, body, acct, true)
}

/// Like [`request_with`]; `follow` = false never follows a redirect (the OAuth2 token endpoint:
/// its form holds secrets and must go only where it was addressed).
pub fn request_opts(method: &str, url: &str, headers: &[&str], body: &str, acct: &Account, follow: bool) -> Result<Response, String> {
    let grant = own_grant(url)?;
    let r = request_bytes_opts(method, url, headers, body, acct, MAX_BYTES, How { follow, upload: None, grant: &grant })?;
    Ok(text_response(r))
}

/// Like [`request_with`] with the hosts of `grant` (a connector's server and the redirects the person allowed) and a
/// structured error: a redirect to a host that is not on the list is [`HttpError::NeedsApproval`] (SEC-066).
pub fn request_text_granted(method: &str, url: &str, headers: &[&str], body: &str, acct: &Account, grant: &Grant) -> Result<Response, HttpError> {
    let r = request_bytes_opts(method, url, headers, body, acct, MAX_BYTES, How { follow: true, upload: None, grant })?;
    Ok(text_response(r))
}

/// The answer with its body as text; the bytes are wiped.
fn text_response(mut r: BytesResponse) -> Response {
    let text = String::from_utf8_lossy(&r.body).into_owned();
    r.body.zeroize();
    Response { status: r.status, body: text, url: r.url, etag: r.etag }
}

/// The answer to `request_bytes`: the body is raw (pictures, video).
#[derive(Clone, Debug, PartialEq)]
pub struct BytesResponse {
    pub status: u16,
    pub body: Vec<u8>,
    /// where the answer came from in the end (after redirects)
    pub url: String,
    pub etag: Option<String>,
    /// the Content-Type header of the answer (without parameters, lower case)
    pub content_type: Option<String>,
    /// the `Date` header of the answer (the server's clock), when it holds no control character
    pub date: Option<String>,
    /// the `Retry-After` header of the answer, when it holds no control character
    pub retry_after: Option<String>,
    /// the headers of the answer whose name starts with `X` (a token or a user the target names), the last of each name, each without a control
    /// character and at most 32: only the host reads them, and a sink's helper gets those its manifest names (EXT-135)
    pub x_headers: Vec<(String, String)>,
    /// the `Set-Cookie` lines of the answer, each without a control character: only the host reads them (the session jar of a sink, EXT-135)
    pub set_cookies: Vec<String>,
    /// A request that kept only the end of the body ([`request_hop`] with a `tail`, EXT-418): the length of the whole body, in bytes. `body` then holds its last
    /// bytes, as many as were asked for and the body had.
    pub tail_of: Option<u64>,
}

#[cfg(test)]
/// One HTTP request with any headers and a binary answer of at most `max_bytes` (bigger answers
/// are an error). All the security rules of this file apply. The server of `url` is the account's own and the
/// only one that gets the login (`acct`, an `Authorization`, `Cookie` or `Proxy-Authorization` header): a redirect to
/// another host drops them and is refused unless that host is granted (use [`request_bytes_granted`] for a grant
/// with more hosts), SEC-066.
pub fn request_bytes(method: &str, url: &str, headers: &[&str], body: &str, acct: &Account, max_bytes: u64) -> Result<BytesResponse, String> {
    let grant = own_grant(url)?;
    Ok(request_bytes_granted(method, url, headers, body, acct, max_bytes, &grant)?)
}

/// Like [`request_bytes`] with the hosts of `grant` (the account's own server and the hosts a redirect may go to) and a
/// structured error: a redirect to a host that is not granted is [`HttpError::NeedsApproval`].
pub fn request_bytes_granted(method: &str, url: &str, headers: &[&str], body: &str, acct: &Account, max_bytes: u64, grant: &Grant) -> Result<BytesResponse, HttpError> {
    request_bytes_opts(method, url, headers, body, acct, max_bytes, How { follow: true, upload: None, grant })
}

/// The grant of a request that names no other server: `url` is the account's own server.
fn own_grant(url: &str) -> Result<Grant, String> {
    server_grant("", url)
}

/// The grant of a connector: `url` is its server as the person set it (SEC-065), the only one that gets the login, and the
/// hosts the person allowed redirects to for it (`connector_hosts`, SEC-066) are on the list without one. `kind` names the
/// connector in a refusal and in the question about a redirect ("CalDAV server", "Paperless server"); empty: "the server".
pub fn server_grant(kind: &str, url: &str) -> Result<Grant, String> {
    let o = Origin::parse(url)?;
    let key = o.label();
    let kind = if kind.is_empty() { "the server" } else { kind };
    Ok(Grant::new().named(&format!("{kind} {key}")).keyed(&key).own(&o.host, &[o.port]).approved(&crate::connector_hosts::approved(&key)))
}

/// Whether a header line carries a login (`Authorization`, `Cookie`, `Proxy-Authorization`, `x-api-key`, a header named like a token): it goes only to the own server.
fn is_login_header(line: &str) -> bool {
    let name = line.split(':').next().unwrap_or("").trim().to_ascii_lowercase();
    matches!(name.as_str(), "authorization" | "cookie" | "proxy-authorization" | "x-api-key") || name.ends_with("token")
}

/// Like [`request_bytes`] for an address that another person supplied (a picture of a post, the host of a `did:web`
/// account): no login, and only servers on the public internet. The name is resolved here, every address must be
/// public, and the connection broker connects to the one that was checked, also for each redirect (SEC-050, SEC-071).
pub fn request_bytes_public(method: &str, url: &str, headers: &[&str], max_bytes: u64) -> Result<BytesResponse, String> {
    let none = Account { url: String::new(), username: String::new(), password: crate::secret::Secret::default() };
    Ok(request_bytes_opts(method, url, headers, "", &none, max_bytes, How { follow: true, upload: None, grant: &Grant::any() })?)
}

/// A file that curl sends as the body of a request (read by curl itself, so the bytes never pass
/// through a text field).
#[derive(Clone, Copy, Debug)]
pub enum Upload<'a> {
    /// the whole body is the file (`data-binary @file`); the caller sets `Content-Type`
    Raw { path: &'a std::path::Path },
    /// a `multipart/form-data` body: the file as `field`, and these text fields
    Form { field: &'a str, path: &'a std::path::Path, mime: &'a str, fields: &'a [(&'a str, &'a str)] },
    /// the whole body is the file, read as it is sent and never held in memory (`-T`, for files of any size)
    Stream { path: &'a std::path::Path },
}

/// How a request is sent besides its method, address and headers.
#[derive(Clone, Copy)]
struct How<'a> {
    /// follow redirects
    follow: bool,
    upload: Option<Upload<'a>>,
    /// the hosts the request and its redirects may reach
    grant: &'a Grant,
}

/// Whether a file path or type can stand in curl's `form` and `data-binary` values unchanged: no
/// `"`, `;`, `,` (curl's form syntax) and no control character (SEC-026). A backslash, a colon or a
/// tilde are fine: the config's quoting escapes the backslash (`quote_into`), and curl's form syntax
/// reads it as plain outside of quotes, so a Windows temp path goes through.
fn curl_plain(s: &str) -> bool {
    !s.chars().any(|c| c.is_control() || matches!(c, '"' | ';' | ','))
}

/// Like [`request_bytes`] with a file as the body (SOC-053). The path must be one Shale made (no
/// `"`, `;`, `,` or control character in it; a backslash is a normal part of a Windows path). Uploads may take longer than other requests.
/// (Tests: the connectors send through [`request_upload_granted`].)
#[cfg(test)]
pub fn request_upload(method: &str, url: &str, headers: &[&str], upload: Upload, acct: &Account, max_bytes: u64) -> Result<BytesResponse, String> {
    request_upload_opts(method, url, headers, upload, acct, max_bytes, true)
}

#[cfg(test)]
/// Like [`request_upload`]; `follow` = false follows no redirect: the answer is the `3xx` itself.
pub fn request_upload_opts(method: &str, url: &str, headers: &[&str], upload: Upload, acct: &Account, max_bytes: u64, follow: bool) -> Result<BytesResponse, String> {
    plain_upload(upload)?;
    let grant = own_grant(url)?;
    Ok(request_bytes_opts(method, url, headers, "", acct, max_bytes, How { follow, upload: Some(upload), grant: &grant })?)
}

/// Like [`request_upload`] with the hosts of `grant` and a structured error (a redirect to a host that is not on the list is
/// [`HttpError::NeedsApproval`], SEC-066).
pub fn request_upload_granted(method: &str, url: &str, headers: &[&str], upload: Upload, acct: &Account, max_bytes: u64, grant: &Grant) -> Result<BytesResponse, HttpError> {
    plain_upload(upload)?;
    request_bytes_opts(method, url, headers, "", acct, max_bytes, How { follow: true, upload: Some(upload), grant })
}

/// The file of an upload has a name and a type that curl's input can carry unchanged.
fn plain_upload(upload: Upload) -> Result<(), String> {
    let (path, mime) = match upload {
        Upload::Raw { path } | Upload::Stream { path } => (path, ""),
        Upload::Form { path, mime, .. } => (path, mime),
    };
    let p = path.to_str().ok_or("the file name is not text")?;
    if !curl_plain(p) || !curl_plain(mime) {
        return Err("the file cannot be sent (its name or type has special characters)".into());
    }
    Ok(())
}

/// The certificate authority of the test environment (tests/caldav-env/, CALENV-002); none outside tests.
#[cfg(test)]
fn test_ca() -> Vec<std::path::PathBuf> {
    TEST_CA.lock().unwrap().iter().cloned().collect()
}

#[cfg(not(test))]
fn test_ca() -> Vec<std::path::PathBuf> {
    Vec::new()
}

/// The options of one transfer: everything but the global ones (`-q`, `-sS`, `--parallel…`), the files, the write-out and the
/// address. They are the command line of a single run and, line by line, each group of a grouped run's configuration
/// (`file::request_group`): an option of a transfer is added here so that both have it. None of them is a secret.
fn transfer_args(max_time: &str, max_bytes: u64, method: &str, url: &str, endpoint: &std::path::Path, tls: &Tls) -> Result<Vec<std::ffi::OsString>, String> {
    // a local http server may redirect to http; the final address is checked by the caller
    let protos = if url.to_ascii_lowercase().starts_with("http://") { "=http,https" } else { "=https" };
    let connect = crate::netlimits::CURL_CONNECT_TIMEOUT.as_secs().to_string();
    // curl never follows a redirect itself (SEC-051): the caller reads the answer, checks the next address and asks again
    let mut args: Vec<std::ffi::OsString> =
        ["-g", "--max-redirs", "0", "--proto", protos, "--proto-redir", protos, "--connect-timeout", &connect, "--max-time", max_time, "--max-filesize", &max_bytes.to_string()].into_iter().map(Into::into).collect();
    args.extend(crate::sandbox::curl::proxy_args(endpoint).into_iter().map(Into::into));
    tls.args(&mut args)?;
    // tests only: trust the test environment's certificate authority
    for ca in test_ca() {
        args.extend(["--cacert".into(), ca.into_os_string()]);
    }
    args.extend(["-X", method].map(Into::into));
    Ok(args)
}

/// The curl command of a request: its arguments hold no user name, password, header or body (they
/// arrive on standard input, `-K -`, SEC-002), and `-q` comes first so that `~/.curlrc` is ignored.
fn curl_command(max_time: &str, max_bytes: u64, method: &str, url: &str, target: crate::sandbox::Target, file: FileIo, tls: &Tls) -> Result<std::process::Command, String> {
    // the sandbox (SEC-060): the system and the certificates to read and no home, nothing to write (the answer goes to
    // standard output), only the port of `url` (and of the proxy) to connect to, no redirect (SEC-051) and a clean environment
    let test_ca = test_ca();
    // the file of an upload is read by curl itself (named in the configuration on standard input)
    let reads: Vec<&std::path::Path> = test_ca.iter().map(std::path::PathBuf::as_path).chain(file.read()).chain(tls.reads()).collect();
    // curl has no network and no resolver and goes through the connection broker's endpoint, which resolves, checks and pins the name
    // itself (SEC-067, SEC-071)
    let (output_dir, file_bytes) = match file {
        FileIo::Sink { to, max } => (to.parent(), Some(max)),
        _ => (None, None),
    };
    let fetch = crate::sandbox::curl::Fetch { url, output_dir, timeout: std::time::Duration::from_secs(max_time.parse().unwrap_or(300)), max_bytes: file_bytes, read_also: &reads };
    let (mut curl, endpoint) = crate::sandbox::curl::confined_curl(&fetch, target, "curl", file.budget())?;
    // -q must come first: don't read ~/.curlrc (it could turn off certificate checks or trace the password to a file)
    curl.args(["-q", "-sS"]).args(transfer_args(max_time, max_bytes, method, url, &endpoint, tls)?);
    file.args(&mut curl);
    curl.args(["-w", WRITE_OUT, "-K", "-", url]);
    Ok(curl)
}

/// The byte budget of the connection broker of a run that moves `bytes` of files: the run's usual one, or more for bigger ones.
fn budget_for(bytes: u64) -> u64 {
    crate::netlimits::RUN_BUDGET.max(bytes.saturating_add(64 << 20))
}

/// A transfer of a file has no time limit but that of a connection that stands still.
fn stall_args() -> [String; 4] {
    ["--speed-limit".into(), "1".into(), "--speed-time".into(), crate::netlimits::IDLE_TIMEOUT.as_secs().to_string()]
}

/// What a run of curl does with files besides the request and the answer it holds in memory.
#[derive(Clone, Copy, Debug)]
enum FileIo<'a> {
    /// the headers and the body of the answer come on standard output
    No,
    /// curl also reads this file (the body of an upload, named in the configuration on standard input)
    Read(&'a std::path::Path),
    /// the body of the request is this file, streamed (`-T`)
    Send(&'a std::path::Path),
    /// the body of the answer goes into `to`, at most `max` bytes; only the headers come on standard output
    Sink { to: &'a std::path::Path, max: u64 },
}

impl<'a> FileIo<'a> {
    fn read(self) -> Option<&'a std::path::Path> {
        match self {
            FileIo::Read(path) | FileIo::Send(path) => Some(path),
            FileIo::No | FileIo::Sink { .. } => None,
        }
    }

    /// The byte budget of the connection broker of the run: the run's usual one, or more for a bigger file.
    fn budget(self) -> u64 {
        let file = match self {
            FileIo::Send(path) => std::fs::metadata(path).map_or(0, |m| m.len()),
            FileIo::Sink { max, .. } => max,
            FileIo::No | FileIo::Read(_) => 0,
        };
        budget_for(file)
    }

    /// The arguments of the answer and the body. A file has no time limit but that of a connection that stands still.
    fn args(self, curl: &mut std::process::Command) {
        match self {
            FileIo::No | FileIo::Read(_) => {
                curl.arg("-i");
                return;
            }
            FileIo::Send(path) => {
                curl.arg("-i").arg("-T").arg(path);
            }
            FileIo::Sink { to, .. } => {
                curl.args(["-D", "-", "-o"]).arg(to);
            }
        }
        curl.args(stall_args());
    }
}

/// One request, and the redirects of its answer when `how.follow`: the core `http_redirect::follow` makes each hop a
/// request of its own to an address that passed `check_url` and the `grant`, pinned to the addresses that were resolved
/// and checked, so nothing is fetched from an address that is not allowed (SEC-051, SEC-065, SEC-066). A redirect to
/// another host drops the user name and password and the `Authorization`, `Cookie` and `Proxy-Authorization` headers
/// and goes on when the host is granted and the request has no body; a `301`, `302` or `303` after a `POST` goes on as a
/// `GET` without a body, like curl does.
fn request_bytes_opts(method: &str, url: &str, headers: &[&str], body: &str, acct: &Account, max_bytes: u64, how: How) -> Result<BytesResponse, HttpError> {
    let plan = http_redirect::Plan { method, url, body, upload: how.upload, grant: how.grant, follow: how.follow };
    let nobody = Account { url: String::new(), username: String::new(), password: crate::secret::Secret::default() };
    let kept: Vec<&str> = headers.iter().copied().filter(|h| !is_login_header(h)).collect();
    let mut send = |hop: &http_redirect::Hop| -> Result<http_redirect::Sent, HttpError> {
        let (login, lines) = if hop.credentials { (acct, headers) } else { (&nobody, kept.as_slice()) };
        Ok(request_hop(hop, lines, login, max_bytes, None)?)
    };
    http_redirect::follow(&plan, &http_redirect::SYSTEM, &mut send).map(|(r, _)| r)
}

/// The line of curl's configuration with the login, when there is one.
fn push_user(cfg: &mut String, acct: &Account) {
    if !acct.username.is_empty() {
        cfg.push_str("user = ");
        quote_into(cfg, &[&acct.username, ":", acct.password.expose()]);
        cfg.push('\n');
    }
}

/// The lines of curl's configuration with the header lines.
fn push_headers(cfg: &mut String, headers: &[&str]) {
    for h in headers {
        cfg.push_str("header = ");
        quote_into(cfg, &[h]);
        cfg.push('\n');
    }
}

/// The lines of curl's configuration that name what is sent: the body (in the line itself, or the file `body_file`) and the file or form of an upload.
fn push_payload(cfg: &mut String, body: &str, body_file: Option<&BodyFile>, upload: Option<Upload>) {
    if let Some(file) = body_file {
        cfg.push_str("data-binary = ");
        quote_into(cfg, &["@", &file.0.to_string_lossy()]);
        cfg.push('\n');
    } else if !body.is_empty() {
        cfg.push_str("data-binary = ");
        quote_into(cfg, &[body]);
        cfg.push('\n');
    }
    match upload {
        Some(Upload::Raw { path }) => {
            cfg.push_str("data-binary = ");
            quote_into(cfg, &["@", &path.to_string_lossy()]);
            cfg.push('\n');
        }
        Some(Upload::Form { field, path, mime, fields }) => {
            cfg.push_str("form = ");
            quote_into(cfg, &[field, "=@", &path.to_string_lossy(), ";type=", mime]);
            cfg.push('\n');
            for (k, v) in fields {
                cfg.push_str("form-string = ");
                quote_into(cfg, &[k, "=", v]);
                cfg.push('\n');
            }
        }
        // the path of a stream is an argument of its own (`FileIo::Send`): no text of it goes into the configuration
        Some(Upload::Stream { .. }) | None => {}
    }
}

/// One request to `url`, no redirect followed, the kind of address in `pin`; the answer and the address its `Location` header names.
///
/// With `tail` (EXT-418) only the last `tail` bytes of the body are kept while it is read, and the length of the whole body is `tail_of` of the answer; `max_bytes` still
/// ends a longer answer.
pub(crate) fn request_hop(hop: &http_redirect::Hop, headers: &[&str], acct: &Account, max_bytes: u64, tail: Option<usize>) -> Result<(BytesResponse, Option<String>), String> {
    request_hop_to(hop, headers, acct, max_bytes, tail, None, &Tls::default())
}

/// What a request must not hold: it would end a line of curl's configuration or be read as more than it says.
fn check_hop(method: &str, body: &str, headers: &[&str], acct: &Account) -> Result<(), String> {
    if !method.chars().all(|c| c.is_ascii_uppercase()) || method.is_empty() {
        return Err(format!("bad request method {method:?}"));
    }
    if let Some(h) = headers.iter().find(|h| has_control(h)) {
        return Err(format!("refusing to send the header “{}”: it contains line breaks or control characters", h.split(':').next().unwrap_or("")));
    }
    if acct.username.contains(':') || has_control(&acct.username) {
        return Err("the user name must not contain ':' or control characters".into());
    }
    if acct.password.expose().contains('\0') || body.contains('\0') {
        return Err("the password or the event contains a NUL character".into());
    }
    Ok(())
}

/// [`request_hop`] whose body of the answer can go into the file `sink` (at most `max_bytes`) in place of memory, with the certificate files `tls`.
fn request_hop_to(hop: &http_redirect::Hop, headers: &[&str], acct: &Account, max_bytes: u64, tail: Option<usize>, sink: Option<&std::path::Path>, tls: &Tls) -> Result<(BytesResponse, Option<String>), String> {
    let http_redirect::Hop { method, url, body, upload, pin, .. } = *hop;
    let origin = check_url(url)?;
    check_hop(method, body, headers, acct)?;
    // the config holds the password, the body and the headers (tokens): sized ahead so that it never
    // reallocates, and zeroed when dropped (SEC-017)
    let room = 2 * (acct.username.len() + acct.password.len() + body.len() + headers.iter().map(|h| h.len()).sum::<usize>()) + 40 * (headers.len() + 3);
    let mut cfg = Zeroizing::new(String::with_capacity(room));
    push_user(&mut cfg, acct);
    // a body that is more than a line of curl's configuration can hold (an older curl takes about 100 KB) is read by curl from a private
    // file that is gone when this function ends, however it ends
    let body_file = if body.len() > CONFIG_BODY_MAX { Some(BodyFile::new(body.as_bytes())?) } else { None };
    push_payload(&mut cfg, body, body_file.as_ref(), upload);
    push_headers(&mut cfg, headers);
    let streams = sink.is_some() || matches!(upload, Some(Upload::Stream { .. }));
    let max_time = if streams {
        "86400"
    } else if max_bytes > 10_000_000 || upload.is_some() {
        "300"
    } else {
        ANSWER_TIME
    };
    let file = match (sink, upload) {
        (Some(to), _) => FileIo::Sink { to, max: max_bytes },
        (None, Some(Upload::Stream { path })) => FileIo::Send(path),
        (None, Some(Upload::Raw { path } | Upload::Form { path, .. })) => FileIo::Read(path),
        (None, None) => body_file.as_ref().map_or(FileIo::No, |f| FileIo::Read(&f.0)),
    };
    // with a sink only headers come on standard output
    let printed = if sink.is_some() { 1 << 20 } else { max_bytes };
    // a connection the server dropped before any answer came is tried once more when asking again is harmless (EXT-084); not for a read of the end of a log,
    // which the person asked for with one click and which is one request (EXT-418)
    let mut again = repeatable(method) && tail.is_none();
    let (out, whole) = loop {
        let mut curl = curl_command(max_time, max_bytes, method, url, pin.target, file, tls)?;
        let (out, whole) = run_curl(&mut curl, cfg.as_bytes(), printed, tail)?;
        if again && out.status.code().is_some_and(|code| lost_without_answer(code, &out.stdout)) {
            again = false;
            // a server that drops a connection is usually busy for a moment: a short wait before the second try
            std::thread::sleep(RETRY_PAUSE);
            continue;
        }
        break (out, whole);
    };
    drop(cfg);
    // curl failed: whatever status line was parsed (the last 302 of a redirect loop, the 200 of an answer
    // cut short) is not an answer, so the person gets the reason in words (CAL-030)
    match exit_of(&out) {
        Some(0) => {}
        // a refusal that reached curl before the server cut the connection (it answered 401 without reading the body, and
        // its reset came while curl was reading) is the refusal: the status says all, the unread body does not matter
        Some(code) if refusal_cut_short(code, &out.stdout) => {}
        Some(code) => {
            // a server that refuses the login and closes before it read the body can reset the connection before curl has the
            // answer (the kernel drops what it had received; through the connection broker curl sees the end of the connection and no reset, which
            // is exit 52 after a large body, that a server may have left unread): ask once more without a body, which it has nothing to leave unread
            // of, so the refusal is told as a refusal and not as a broken connection (EXT-084)
            if (matches!(code, 18 | 55 | 56) || (code == 52 && (upload.is_some() || body.len() >= RESET_BODY))) && !acct.username.is_empty() && (!body.is_empty() || upload.is_some()) {
                if let Some(refusal) = refusal_probe(hop, acct, tls) {
                    return Ok(refusal);
                }
            }
            return Err(local_network_hint(code, hint_target(&origin, pin.target, crate::sandbox::curl::proxy_for(&|n| std::env::var(n).ok(), origin.scheme == "https", &origin.host)), cfg!(target_os = "macos"))
                .unwrap_or_else(|| crate::sandbox::policies::etc::with_store_hint(code, curl_failure(code, max_bytes))));
        }
        None => return Err("curl was stopped before it got an answer".into()),
    }
    parsed_answer(out, url, max_bytes, whole)
}

/// The answer of a run of curl that ended well, and the address its `Location` header names.
fn parsed_answer(out: std::process::Output, url: &str, max_bytes: u64, whole: Option<u64>) -> Result<(BytesResponse, Option<String>), String> {
    // the answer can hold a token (the OAuth2 endpoint): wiped when this function is done
    let raw = Zeroizing::new(out.stdout);
    let stderr = || String::from_utf8_lossy(&out.stderr).trim().to_string();
    let Some(pos) = raw.windows(MARK.len()).rposition(|w| w == MARK.as_bytes()) else {
        let err = stderr();
        return Err(if err.is_empty() { "no answer from the server".into() } else { err });
    };
    let tail = String::from_utf8_lossy(&raw[pos + MARK.len()..]).into_owned();
    let (code, header_len) = tail.split_once('\t').unwrap_or((tail.as_str(), ""));
    let status: u16 = code.trim().parse().unwrap_or(0);
    let header_len = header_len.trim().parse::<usize>().unwrap_or(0).min(pos);
    let head = String::from_utf8_lossy(&raw[..header_len]).into_owned();
    let etag = last_header(&head, "etag").unwrap_or_default();
    let content_type = last_header(&head, "content-type").map(|c| c.split(';').next().unwrap_or("").trim().to_ascii_lowercase()).filter(|c| !c.is_empty() && !has_control(c));
    let body = raw[header_len..pos].to_vec();
    if status == 0 {
        let err = stderr();
        return Err(if err.is_empty() { "could not reach the server".into() } else { err });
    }
    if body.len() as u64 > max_bytes {
        return Err(too_big(max_bytes));
    }
    // curl followed nothing: the answer is the one of `url`
    let location = last_header(&head, "location").filter(|l| !l.is_empty() && !has_control(l));
    let plain_header = |name: &str| last_header(&head, name).filter(|v| !v.is_empty() && !has_control(v));
    Ok((
        BytesResponse {
            status,
            body,
            url: url.to_string(),
            etag: clean_etag(&etag),
            content_type,
            date: plain_header("date"),
            retry_after: plain_header("retry-after"),
            x_headers: x_headers(&head),
            set_cookies: all_headers(&head, "set-cookie").into_iter().filter(|c| !has_control(c)).collect(),
            tail_of: whole,
        },
        location,
    ))
}

/// The most of a request body that goes into curl's configuration as a line of its own: a longer one goes through a file.
/// Escaping can double it, and curl 7.88 (Debian 12) refuses a line of more than about 100,000 bytes (exit 26).
const CONFIG_BODY_MAX: usize = 32 << 10;

/// The `--max-time` of a request that moves no file and whose answer is small.
const ANSWER_TIME: &str = "30";

/// A request body that is too long for a line of curl's configuration, in a file that only this user can read, in a folder only
/// this user can enter, and removed when this is dropped. Not a second pipe: a
/// pipe that a sandboxed curl inherits is not the same on every system (Windows), and curl reads this file itself.
struct BodyFile(std::path::PathBuf);

impl BodyFile {
    fn new(bytes: &[u8]) -> Result<BodyFile, String> {
        use std::sync::atomic::AtomicUsize;
        static N: AtomicUsize = AtomicUsize::new(0);
        #[cfg(test)]
        let own = BODY_DIR_OF_TEST.with(|d| d.borrow().clone());
        #[cfg(not(test))]
        let own: Option<std::path::PathBuf> = None;
        let dir = match own {
            Some(dir) => dir,
            None => crate::fsutil::private_temp_root(BODY_DIR).map_err(|e| format!("could not prepare the request ({e})"))?,
        };
        let path = dir.join(format!("{}-{}.body", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        crate::fsutil::create_new_private(&path, bytes).map_err(|e| format!("could not prepare the request ({e})"))?;
        Ok(BodyFile(path))
    }
}

impl Drop for BodyFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The prefix of the private folder of [`BodyFile`]s.
const BODY_DIR: &str = "shale-body";

#[cfg(test)]
thread_local! {
    /// Tests only: the folder the [`BodyFile`]s of requests made on this thread go to, so that a test counts exactly its own files.
    static BODY_DIR_OF_TEST: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Give `input` to the standard input of `child` and read its answer. A curl that stops reading before the end (it ended
/// with an error of its own, which can come before it has read a large configuration) closes the pipe, and the failed write
/// is not the result: curl's exit and its words are (EXT-084). Any other failed write stops curl and is the error; and
/// a curl that ended well without having read the whole request is no answer, since the body was not fully sent.
#[cfg(test)]
fn feed_and_finish(child: std::process::Child, input: &[u8], max_bytes: u64) -> Result<std::process::Output, String> {
    feed_and_finish_keep(child, input, max_bytes, None).map(|(out, _)| out)
}

thread_local! {
    /// The flag that stops the curl runs of this thread ([`stoppable`]).
    static STOP: std::cell::RefCell<Option<Arc<AtomicBool>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// Tests only: the runs of curl that this thread started ([`run_curl`]).
    pub(crate) static CURL_RUNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The words of a request that a person stopped.
const STOPPED: &str = "the transfer was stopped";

/// Run `f` so that `flag` stops the requests it makes on this thread: the curl that runs is ended and no further one starts.
pub(crate) fn stoppable<T>(flag: Arc<AtomicBool>, f: impl FnOnce() -> T) -> T {
    let before = STOP.replace(Some(flag));
    let out = f();
    STOP.set(before);
    out
}

/// [`read_capped`] of curl's output; under [`stoppable`] curl is killed as soon as the flag is set.
fn read_answer(child: &mut std::process::Child, stdout: std::process::ChildStdout, cap: u64) -> std::io::Result<(Vec<u8>, bool)> {
    let Some(stop) = STOP.with_borrow(Clone::clone) else { return read_capped(stdout, cap) };
    std::thread::scope(|scope| {
        let reader = scope.spawn(move || read_capped(stdout, cap));
        while !reader.is_finished() && !stop.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        if stop.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = reader.join();
            return Err(std::io::Error::other(STOPPED));
        }
        reader.join().unwrap_or_else(|_| Err(std::io::Error::other("curl's answer could not be read")))
    })
}

/// Starts `curl` with its pipes, writes `input` to it and reads its answer ([`feed_and_finish_keep`]).
fn run_curl(curl: &mut std::process::Command, input: &[u8], max_bytes: u64, keep: Option<usize>) -> Result<(std::process::Output, Option<u64>), String> {
    if STOP.with_borrow(|stop| stop.as_ref().is_some_and(|f| f.load(Ordering::SeqCst))) {
        return Err(STOPPED.into());
    }
    #[cfg(test)]
    CURL_RUNS.set(CURL_RUNS.get() + 1);
    let child = crate::program::spawn(curl.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())).map_err(|e| format!("could not run curl ({e}) — is curl installed?"))?;
    feed_and_finish_keep(child, input, max_bytes, keep)
}

/// [`feed_and_finish`] that can keep only the end of the body (`keep` bytes, EXT-418): the answer is then the length of the whole body and a standard output
/// made of the headers, the kept end and curl's write-out, which the caller reads as it reads the whole.
fn feed_and_finish_keep(mut child: std::process::Child, input: &[u8], max_bytes: u64, keep: Option<usize>) -> Result<(std::process::Output, Option<u64>), String> {
    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("curl has no input".into());
    };
    let written = stdin.write_all(input);
    drop(stdin);
    match written {
        Ok(()) => finish_kept(child, max_bytes, keep),
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {
            let out = finish_kept(child, max_bytes, keep)?;
            if out.0.status.success() {
                return Err("curl stopped reading the request before its end".into());
            }
            Ok(out)
        }
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(e.to_string())
        }
    }
}

/// The answer of a `GET` without a body to the address of `hop` with the same login, when it is a `401` or `403`: the
/// refusal that a reset connection hid from the request itself. Nothing else is returned (not an answer that is a success, whose
/// body would be a different one than the request's).
fn refusal_probe(hop: &http_redirect::Hop, acct: &Account, tls: &Tls) -> Option<(BytesResponse, Option<String>)> {
    let probe = http_redirect::Hop { method: "GET", body: "", upload: None, ..*hop };
    let answer = request_hop_to(&probe, &[], acct, 64 << 10, None, None, tls).ok()?;
    matches!(answer.0.status, 401 | 403).then_some(answer)
}

/// The size of a request body from which a server can refuse before it has read it all, and an end of the connection without an
/// answer (curl exit 52) is the refusal that its reset was before the connection broker (EXT-084).
const RESET_BODY: usize = 16 << 10;

/// The exit code of curl, as it would be without the connection broker: a connection the broker did not make is exit 97 with the broker's
/// reply in the words of curl, read back to the code of a direct connection (SEC-071).
fn exit_of(out: &std::process::Output) -> Option<i32> {
    out.status.code().map(|c| crate::sandbox::curl::unbrokered_exit(c, &String::from_utf8_lossy(&out.stderr)))
}

/// The wait before a request is sent a second time after a lost connection (EXT-084).
const RETRY_PAUSE: std::time::Duration = std::time::Duration::from_millis(300);

/// Whether sending a request of `method` a second time does what sending it once does: a read (`GET`, `HEAD`, `OPTIONS`,
/// `PROPFIND`, `REPORT`) and a `DELETE` (a second one finds the resource gone, and that counts as removed). A write is not:
/// even one that names the version it expects (`If-Match`, `If-None-Match`) is refused (`412`) the second time when the
/// first one was done and only its answer was lost, which would be told as a change on the server. Its caller reads the
/// resource first and decides (the CalDAV add-on's `settle_lost_put`, EXT-084).
fn repeatable(method: &str) -> bool {
    matches!(method, "GET" | "HEAD" | "OPTIONS" | "PROPFIND" | "REPORT" | "DELETE")
}

/// Whether curl failed with a reset or an empty answer (exit 52, 55 or 56), or with a secure connection that was cut off
/// while it was set up (exit 35, a busy server drops it), and no status line had come: the connection was dropped before any answer.
fn lost_without_answer(code: i32, stdout: &[u8]) -> bool {
    if !matches!(code, 35 | 52 | 55 | 56) {
        return false;
    }
    let Some(pos) = stdout.windows(MARK.len()).rposition(|w| w == MARK.as_bytes()) else {
        return true;
    };
    let tail = String::from_utf8_lossy(&stdout[pos + MARK.len()..]);
    tail.split('\t').next().map(str::trim).is_some_and(|status| status.parse::<u16>().unwrap_or(0) == 0)
}

/// Whether curl failed only after it had read a `401` or `403` status line: exit 18 (partial file), 55 (send failure) or
/// 56 (receive failure, a reset) with the status in curl's write-out. A server that refuses a login and closes before it
/// has read the request body (Radicale, behind its TLS) resets the connection, and the answer is still the refusal.
fn refusal_cut_short(code: i32, stdout: &[u8]) -> bool {
    if !matches!(code, 18 | 55 | 56) {
        return false;
    }
    let Some(pos) = stdout.windows(MARK.len()).rposition(|w| w == MARK.as_bytes()) else {
        return false;
    };
    let tail = String::from_utf8_lossy(&stdout[pos + MARK.len()..]);
    matches!(tail.split('\t').next().map(str::trim), Some("401" | "403"))
}

/// Room beyond the body for curl's header lines and the write-out mark in what it prints.
const OUTPUT_ROOM: u64 = 1 << 20;
/// The most of curl's error output that is kept; the rest is read and dropped so curl never blocks on it.
const MAX_STDERR: u64 = 64 << 10;

/// Read at most `cap` bytes of `from`; the flag says that there was more (SEC-059).
fn read_capped(from: impl Read, cap: u64) -> std::io::Result<(Vec<u8>, bool)> {
    let mut buf = Vec::new();
    from.take(cap.saturating_add(1)).read_to_end(&mut buf)?;
    let over = buf.len() as u64 > cap;
    if over {
        buf.truncate(usize::try_from(cap).unwrap_or(usize::MAX));
    }
    Ok((buf, over))
}

/// Read the error output of curl on a thread of its own, so that curl never blocks on it: [`MAX_STDERR`] bytes are kept, the rest is read and dropped.
fn drain_stderr(stderr: Option<std::process::ChildStderr>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        if let Some(mut e) = stderr {
            let _ = (&mut e).take(MAX_STDERR).read_to_end(&mut kept);
            let _ = std::io::copy(&mut e, &mut std::io::sink());
        }
        kept
    })
}

/// Wait for `child` and what it printed: all of it up to the cap ([`finish_capped`]), or only the end of the body when `keep` says how much (EXT-418, [`finish_tail`]).
fn finish_kept(child: std::process::Child, max_bytes: u64, keep: Option<usize>) -> Result<(std::process::Output, Option<u64>), String> {
    match keep {
        None => finish_capped(child, max_bytes).map(|out| (out, None)),
        Some(tail) => finish_tail(child, tail, max_bytes),
    }
}

/// Like `wait_with_output`, but what curl prints is read through a cap of `max_bytes` and room for the headers: `--max-filesize`
/// does not hold for an answer with no length, so past the cap curl is killed and the answer is too big (SEC-059).
fn finish_capped(mut child: std::process::Child, max_bytes: u64) -> Result<std::process::Output, String> {
    let errors = drain_stderr(child.stderr.take());
    let Some(stdout) = child.stdout.take() else {
        return Err("curl has no output".into());
    };
    let read = read_answer(&mut child, stdout, max_bytes.saturating_add(OUTPUT_ROOM));
    if !matches!(read, Ok((_, false))) {
        // too much, or unreadable: curl is stopped, and so is waiting for it
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| e.to_string());
    let stderr = errors.join().unwrap_or_default();
    let (stdout, over) = read.map_err(|e| e.to_string())?;
    if over {
        return Err(too_big(max_bytes));
    }
    Ok(std::process::Output { status: status?, stdout, stderr })
}

/// The most of the start of an answer that a read of the end keeps, for the status line and the headers (EXT-418). A longer block of headers is an error.
const TAIL_HEAD: usize = 64 << 10;
/// Room in the ring behind the kept end for curl's mark and write-out (about 40 bytes; the ring is searched in its last half of this).
const TAIL_ROOM: usize = 256;

/// What a read of the end of an answer holds (EXT-418): the first [`TAIL_HEAD`] bytes, a ring of the last bytes (the end asked for and room for the mark and
/// write-out), and the count of all bytes seen. What is held never grows with the answer, and it is wiped when dropped: it may be a log with a secret in it.
struct TailKeeper {
    head: Zeroizing<Vec<u8>>,
    ring: Zeroizing<Vec<u8>>,
    /// where the next byte goes in the ring
    next: usize,
    /// how much of the ring holds bytes
    filled: usize,
    /// all bytes seen, also those that are gone
    count: u64,
    tail: usize,
}

impl TailKeeper {
    fn new(tail: usize) -> TailKeeper {
        TailKeeper { head: Zeroizing::new(Vec::with_capacity(TAIL_HEAD)), ring: Zeroizing::new(vec![0; tail + TAIL_ROOM]), next: 0, filled: 0, count: 0, tail }
    }

    /// The bytes held now: the head and the ring (counted, not timed: the tests check that it does not grow).
    #[cfg(test)]
    fn held(&self) -> usize {
        self.head.len() + self.filled
    }

    fn push(&mut self, chunk: &[u8]) {
        self.count += chunk.len() as u64;
        let room = TAIL_HEAD - self.head.len();
        self.head.extend_from_slice(&chunk[..room.min(chunk.len())]);
        let cap = self.ring.len();
        let chunk = &chunk[chunk.len().saturating_sub(cap)..];
        let first = chunk.len().min(cap - self.next);
        self.ring[self.next..self.next + first].copy_from_slice(&chunk[..first]);
        self.ring[..chunk.len() - first].copy_from_slice(&chunk[first..]);
        self.next = (self.next + chunk.len()) % cap;
        self.filled = (self.filled + chunk.len()).min(cap);
    }

    /// Read `from` to its end into the keeper; `true` when more than `cap` bytes came (the reading stops there).
    fn read_all(&mut self, from: &mut impl Read, cap: u64) -> std::io::Result<bool> {
        let mut chunk = Zeroizing::new(vec![0u8; 16 << 10]);
        loop {
            match from.read(&mut chunk[..]) {
                Ok(0) => return Ok(false),
                Ok(n) => {
                    self.push(&chunk[..n]);
                    if self.count > cap {
                        return Ok(true);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// The last `n` bytes seen, in order; `n` is at most what the ring holds.
    fn last(&self, n: usize) -> Zeroizing<Vec<u8>> {
        let cap = self.ring.len();
        let start = (self.next + cap - n) % cap;
        Zeroizing::new(if start + n <= cap { self.ring[start..start + n].to_vec() } else { [&self.ring[start..], &self.ring[..n - (cap - start)]].concat() })
    }

    /// What `curl` printed, made of what is held: the headers, the last bytes of the body (`tail` of them, or all of a shorter body) and curl's write-out, so
    /// that it reads like the whole output; and the length of the whole body. No mark in the end (curl failed on the way) is no output at all.
    fn stdout_of(&self, max_bytes: u64) -> Result<(Vec<u8>, Option<u64>), String> {
        let view = self.last(self.filled.min(TAIL_ROOM / 2));
        let Some(at) = view.windows(MARK.len()).rposition(|w| w == MARK.as_bytes()) else {
            return Ok((Vec::new(), None));
        };
        let writeout = &view[at..];
        let pos = self.count - writeout.len() as u64;
        let text = String::from_utf8_lossy(&writeout[MARK.len()..]).into_owned();
        let header_len = text.split_once('\t').map_or("", |(_, h)| h).trim().parse::<u64>().unwrap_or(0).min(pos);
        if header_len > self.head.len() as u64 {
            return Err(format!("the answer's headers are longer than {} KiB", TAIL_HEAD >> 10));
        }
        let body_len = pos - header_len;
        if body_len > max_bytes {
            return Err(too_big(max_bytes));
        }
        let keep = usize::try_from(body_len).map_or(self.tail, |n| n.min(self.tail));
        let end = self.last(writeout.len() + keep);
        let mut out = Vec::with_capacity(header_len as usize + keep + writeout.len());
        out.extend_from_slice(&self.head[..header_len as usize]);
        out.extend_from_slice(&end[..keep]);
        out.extend_from_slice(writeout);
        Ok((out, Some(body_len)))
    }
}

/// Like [`finish_capped`], but only the end of the body is kept while curl's output is read (EXT-418): [`TailKeeper`] holds the headers and the last `tail` bytes, and
/// more than `max_bytes` of body ends the request with the words of a too big answer. The answer is read as it comes and never stored whole, in memory or on a disk.
fn finish_tail(mut child: std::process::Child, tail: usize, max_bytes: u64) -> Result<(std::process::Output, Option<u64>), String> {
    let errors = drain_stderr(child.stderr.take());
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("curl has no output".into());
    };
    let mut keeper = TailKeeper::new(tail);
    let read = keeper.read_all(&mut stdout, max_bytes.saturating_add(OUTPUT_ROOM));
    if !matches!(read, Ok(false)) {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| e.to_string());
    let stderr = errors.join().unwrap_or_default();
    if read.map_err(|e| e.to_string())? {
        return Err(too_big(max_bytes));
    }
    let (stdout, whole) = keeper.stdout_of(max_bytes)?;
    Ok((std::process::Output { status: status?, stdout, stderr }, whole))
}

const LOST_52: &str = "the server closed the connection without an answer";
const LOST_55: &str = "the connection broke while the request was going out";
const LOST_56: &str = "the connection broke while the answer was coming in";

/// The words for a curl exit code other than 0 (CAL-030). **The forge add-on reads the words of the codes 6, 7, 35, 60 and 97** (`BEFORE_SENDING` in `crates/shale-addon-forge/src/client.rs`, checked by a test there that reads this file) to tell a write that was never sent from one that may have been made. Change those words and that list needs the new ones, or a refused write becomes "not sure" (safe, but a worse message). Unknown codes say the number, so a report can name it.
fn curl_failure(code: i32, max_bytes: u64) -> String {
    match code {
        1 => "the server sent the request on to a kind of address that is not allowed (for example from https to plain http)".into(),
        6 => "the server's name could not be found — check the address and your network".into(),
        7 => "could not connect to the server — it is down, the address or port is wrong, or a firewall is in the way".into(),
        26 => "curl could not read the request it was given (a request body of more than about 100 KB is more than an older curl takes)".into(),
        18 => "the answer was cut short — the server stopped sending before it was complete".into(),
        28 => "the server took too long to answer".into(),
        35 => "the secure connection could not be set up — the server closed it, or does not speak TLS at this address; trying again may help (curl error 35)".into(),
        60 => "the secure connection failed — the server's certificate is not trusted, was withdrawn or does not match the address (curl error 60)".into(),
        77 => "the secure connection failed — curl could not read the file with the trusted certificates (curl error 77)".into(),
        47 => "the server sent the request on too many times (a redirect loop) — check the address".into(),
        52 => LOST_52.into(),
        55 => LOST_55.into(),
        56 => LOST_56.into(),
        63 => too_big(max_bytes),
        // through the connection broker (SEC-071) a refused or unreachable server is the proxy's answer, not a connect error of
        // curl's own: the broker's line in the connection log names the reason
        97 => "the connection was not let through or the server could not be reached — Settings → Data → Connections says why".into(),
        c => format!("the connection to the server failed (curl error {c})"),
    }
}

/// The words for a connection that failed on macOS to an address of the local network (SEC-068): macOS 15 and newer
/// ask once before a program connects to the local network and give a program that was refused no error of its own, only a
/// connection that does not come (curl exit 7, 97 through the connection broker, or 28 when nothing answered), so the message names both causes. `None`
/// for every other code, for a public or loopback address and for every system but macOS (`macos`), where the message of
/// [`curl_failure`] stays.
fn local_network_hint(code: i32, target: crate::sandbox::Target, macos: bool) -> Option<String> {
    if !macos || target != crate::sandbox::Target::Private || !matches!(code, 7 | 28 | 97) {
        return None;
    }
    let what = if code != 28 { "could not connect to the server" } else { "the server did not answer" };
    Some(format!("{what} — it may be switched off, or macOS has not allowed Shale to reach the local network (System Settings → Privacy & Security → Local Network, then turn Shale on)"))
}

/// The kind of address a failed request went to, for [`local_network_hint`]: the kind curl was pinned to when it is
/// known (Windows), otherwise the first address the system resolves the server's name (or the proxy's) to, classified. Only
/// for the message: it changes nothing about how curl connects.
fn hint_target(origin: &Origin, known: crate::sandbox::Target, proxy: Option<(String, u16)>) -> crate::sandbox::Target {
    if known != crate::sandbox::Target::Public {
        return known;
    }
    let (host, port) = proxy.unwrap_or_else(|| (origin.host.clone(), origin.port));
    let ips = crate::netguard::own_addresses(&host, port, &crate::netguard::system_resolve).unwrap_or_default();
    ips.first().map_or(known, |ip| crate::netguard::classify(*ip).unwrap_or(known))
}

/// The address without a `user:password@` part in its authority.
pub(crate) fn without_user_info(url: &str) -> String {
    let Some(start) = url.find("://").map(|i| i + 3) else { return url.to_string() };
    let end = url[start..].find(['/', '?', '#']).map_or(url.len(), |i| start + i);
    match url[start..end].rfind('@') {
        Some(at) => format!("{}{}", &url[..start], &url[start + at + 1..]),
        None => url.to_string(),
    }
}

fn too_big(max_bytes: u64) -> String {
    if max_bytes >= 1_000_000 {
        format!("the answer is bigger than {} MB", max_bytes / 1_000_000)
    } else {
        format!("the answer is bigger than {max_bytes} bytes")
    }
}

/// A header of the last response in curl's `-i` output (after redirects and "100 Continue").
/// Every header called `name` of the last answer in `headers` (a header that may come twice, `Set-Cookie`).
fn all_headers(headers: &str, name: &str) -> Vec<String> {
    let block = headers.replace("\r\n", "\n");
    let Some(last) = block.split("\n\n").filter(|b| !b.trim().is_empty()).last() else { return Vec::new() };
    last.lines().skip(1).filter_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string())).collect()
}

/// The longest `Link` header value passed on, in bytes (EXT-305).
const MAX_LINK_HEADER: usize = 8 * 1024;

/// The headers of the last answer in `headers` whose name starts with `X`, and `Link` (the paging header of RFC 8288, EXT-305), the last value of each
/// name, with the name as the server wrote it. A `Link` over [`MAX_LINK_HEADER`] bytes is dropped.
fn x_headers(headers: &str) -> Vec<(String, String)> {
    let block = headers.replace("\r\n", "\n");
    let Some(last) = block.split("\n\n").filter(|b| !b.trim().is_empty()).last() else { return Vec::new() };
    let mut out: Vec<(String, String)> = Vec::new();
    for line in last.lines().skip(1) {
        let Some((k, v)) = line.split_once(':') else { continue };
        let (k, v) = (k.trim(), v.trim());
        let link = k.eq_ignore_ascii_case("link");
        if !(link || k.starts_with(['x', 'X'])) || v.is_empty() || has_control(v) || has_control(k) || k.contains(' ') || (link && v.len() > MAX_LINK_HEADER) {
            continue;
        }
        out.retain(|(name, _)| !name.eq_ignore_ascii_case(k));
        if out.len() < 32 {
            out.push((k.to_string(), v.to_string()));
        }
    }
    out
}

fn last_header(headers: &str, name: &str) -> Option<String> {
    let block = headers.replace("\r\n", "\n");
    let last = block.split("\n\n").filter(|b| !b.trim().is_empty()).last()?;
    last.lines().skip(1).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim().to_string())
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Whether `error` is the report of a request whose connection was lost before any answer (curl exit 52, 55 or 56): the server may have done what was
    /// asked or not. A write that names the version it expects is never sent again by this file for that (EXT-084): its caller reads the resource and decides,
    /// because sending it twice can be refused (`412`) after the first one was done (the CalDAV add-on does, `settle_lost_put`).
    fn is_lost_answer(error: &str) -> bool {
        [LOST_52, LOST_55, LOST_56].contains(&error)
    }

    /// A request the way CalDAV makes it (a `Depth` header and an XML body).
    fn request(method: &str, url: &str, depth: &str, body: &str, acct: &Account) -> Result<Response, String> {
        request_with(method, url, &[&format!("Depth: {depth}"), "Content-Type: application/xml; charset=utf-8"], body, acct)
    }

    // spec: CAL-030
    #[test]
    fn curl_exit_codes_have_words() {
        for (code, words) in [
            (1, "kind of address that is not allowed"),
            (6, "name could not be found"),
            (7, "could not connect"),
            (18, "cut short"),
            (26, "could not read the request"),
            (28, "took too long"),
            (35, "trying again may help"),
            (35, "(curl error 35)"),
            (60, "certificate is not trusted"),
            (60, "(curl error 60)"),
            (47, "redirect loop"),
            (52, "closed the connection without an answer"),
            (56, "connection broke"),
            (63, "bigger than 1000 bytes"),
            (97, "Settings → Data → Connections says why"),
            (99, "curl error 99"),
        ] {
            let text = curl_failure(code, 1000);
            assert!(text.contains(words), "{code}: {text}");
            assert!(!text.contains("status"), "{code}: {text}");
        }
        assert!(!curl_failure(35, 1000).contains("certificate"), "a cut-off handshake is not a certificate problem");
        assert!(!curl_failure(60, 1000).contains("trying again"));
        assert!(curl_failure(63, 20_000_000).contains("20 MB"));
        assert!(curl_failure(77, 1000).contains("(curl error 77)") && curl_failure(77, 1000).contains("trusted certificates"));
    }

    // spec: SEC-101
    #[test]
    fn sec_101_only_a_failed_certificate_check_gets_the_hint_about_the_missing_store() {
        for code in [1, 6, 7, 28, 35, 52, 97] {
            let text = curl_failure(code, 1000);
            assert_eq!(crate::sandbox::policies::etc::with_store_hint(code, text.clone()), text, "curl {code} has nothing to do with a certificate store");
        }
        // on a system that has a store (or names one) the words stay as they are; on one that has none the hint follows them
        for code in [60, 77] {
            let text = curl_failure(code, 1000);
            let told = crate::sandbox::policies::etc::with_store_hint(code, text.clone());
            assert!(told.starts_with(text.trim_end_matches('.')), "{told}");
            match crate::sandbox::policies::etc::certificate_hint() {
                Some(hint) => assert_eq!(told, format!("{}. {hint}", text.trim_end_matches('.'))),
                None => assert_eq!(told, text),
            }
        }
    }

    // spec: SEC-068
    #[test]
    fn sec_068_a_failed_connection_to_the_local_network_on_macos_names_both_causes() {
        use crate::sandbox::Target;
        for code in [7, 28, 97] {
            let text = local_network_hint(code, Target::Private, true).unwrap();
            assert!(text.contains("switched off") && text.contains("Privacy & Security → Local Network"), "{code}: {text}");
            // elsewhere, for a public or loopback address and for other codes the plain message stays
            assert_eq!(local_network_hint(code, Target::Private, false), None);
            assert_eq!(local_network_hint(code, Target::Public, true), None);
            assert_eq!(local_network_hint(code, Target::Loopback, true), None);
        }
        assert_eq!(local_network_hint(6, Target::Private, true), None);
        assert_eq!(local_network_hint(60, Target::Private, true), None);
        // the address class is the pinned one when known, else the resolved one (a literal address needs no resolver)
        let at = |url: &str| Origin::parse(url).unwrap();
        assert_eq!(hint_target(&at("http://192.168.1.20/"), Target::Public, None), Target::Private);
        assert_eq!(hint_target(&at("http://93.184.216.34/"), Target::Public, None), Target::Public);
        assert_eq!(hint_target(&at("http://127.0.0.1/"), Target::Public, None), Target::Loopback);
        assert_eq!(hint_target(&at("http://93.184.216.34/"), Target::Private, None), Target::Private);
    }

    // spec: SEC-060, SEC-066, SEC-067
    #[test]
    fn sec_067_curl_is_given_the_broker_socket_never_an_address() {
        use crate::sandbox::Target;
        let args = |c: &std::process::Command| c.get_args().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>();
        for (url, target) in [("https://nas.lan:5232/", Target::Private), ("http://127.0.0.1:1/", Target::Loopback)] {
            let cmd = curl_command("30", 1000, "PROPFIND", url, target, FileIo::No, &Tls::default()).unwrap();
            assert!(!args(&cmd).iter().any(|a| a == "--resolve"), "{:?}", args(&cmd));
            assert!(args(&cmd).iter().any(|a| a.starts_with("socks5h://localhost/")), "{:?}", args(&cmd));
        }
    }

    // spec: SEC-065
    #[test]
    fn sec_065_a_host_has_one_canonical_form() {
        for (typed, canonical) in [
            ("Dav.Example.COM", "dav.example.com"),
            ("dav.example.com.", "dav.example.com"),
            ("B\u{fc}cher.example", "xn--bcher-kva.example"),
            ("xn--bcher-kva.example", "xn--bcher-kva.example"),
            ("127.0.0.1", "127.0.0.1"),
            ("[::1]", "[::1]"),
            ("[0:0:0:0:0:0:0:1]", "[::1]"),
            ("[FD00:0:0:0:0:0:0:5]", "[fd00::5]"),
            ("2001:DB8::1", "[2001:db8::1]"),
            ("my_host.lan", "my_host.lan"),
        ] {
            assert_eq!(normalize_host(typed).as_deref(), Ok(canonical), "{typed}");
        }
        for bad in ["", ".", "a..b", "0x7f.1", "2130706433", "127.1", "[::1", "[zz]", "exa mple.org"] {
            assert!(normalize_host(bad).is_err(), "{bad:?}");
        }
        // the origin uses it: the same server written differently is one origin
        let o = Origin::parse("HTTPS://B\u{fc}cher.Example.:443/x").unwrap();
        assert_eq!((o.host.as_str(), o.port), ("xn--bcher-kva.example", 443));
        assert_eq!(Origin::parse("http://[0:0:0:0:0:0:0:1]:80/").unwrap().host, "[::1]");
        assert_eq!(Origin::parse("https://h.example:8443/").unwrap().label(), "h.example:8443");
        assert_eq!(Origin::parse("https://h.example/").unwrap().label(), "h.example");
    }

    // spec: CAL-019
    #[test]
    fn the_final_address_after_a_redirect_never_keeps_a_user_name_or_password() {
        // older curl reports it like this after a redirect (raba/shale#104)
        assert_eq!(without_user_info("https://ada:s3cret@dav.example.com/cal/"), "https://dav.example.com/cal/");
        assert_eq!(without_user_info("https://ada@dav.example.com:8443/x?a=b@c"), "https://dav.example.com:8443/x?a=b@c");
        assert_eq!(without_user_info("http://127.0.0.1:5232/p@q/"), "http://127.0.0.1:5232/p@q/", "an @ in the path stays");
        assert_eq!(without_user_info("https://dav.example.com"), "https://dav.example.com");
        assert_eq!(without_user_info("not a url"), "not a url");
    }

    // spec: SEC-017
    #[test]
    fn curl_config_strings_are_escaped() {
        let mut s = String::new();
        quote_into(&mut s, &["a\"b", ":", "c\\d\r\n\te"]);
        assert_eq!(s, "\"a\\\"b:c\\\\d\\r\\n\\te\"");
    }

    // spec: SEC-002, SEC-051, XWIKI-047
    #[cfg(unix)]
    #[test]
    fn the_curl_command_has_no_secret_in_it_and_ignores_the_curlrc() {
        let cmd = curl_command("30", 1000, "PROPFIND", "https://dav.example.com/cal/", crate::sandbox::Target::Public, FileIo::No, &Tls::default()).unwrap();
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        // (on macOS and Windows the sandbox's own arguments and the program, curl or curl.exe, come before)
        let q = args.iter().position(|a| a == "-q").expect("-q is there");
        assert!(q == 0 || args[q - 1] == "curl" || std::path::Path::new(&args[q - 1]).file_stem().is_some_and(|n| n == "curl"), "-q is the first argument of curl: {args:?}");
        let k = args.iter().position(|a| a == "-K").expect("the configuration is read with -K");
        assert_eq!(args[k + 1], "-", "{args:?}");
        for banned in ["--user", "-u", "--data", "-d", "--data-binary", "-H", "--header", "--form", "-F", "-b", "--cookie"] {
            assert!(!args.iter().any(|a| a == banned), "{banned} is on the command line: {args:?}");
        }
        // nothing but fixed words, numbers and the method and address is on the line
        assert!(args.iter().all(|a| !a.contains('@') && !a.contains("pw")), "{args:?}");
        assert_eq!(args.last().map(String::as_str), Some("https://dav.example.com/cal/"));
    }

    // spec: SEC-002
    #[cfg(target_os = "linux")]
    #[test]
    fn while_curl_runs_the_password_is_on_no_command_line_of_the_system() {
        if !has_curl() {
            return;
        }
        let secret = "pw-never-on-a-command-line-4711";
        let acct = Account { url: String::new(), username: "ada-never-on-a-command-line".into(), password: secret.into() };
        let (base, h) = mock_http(1, move |_, _, headers, body| {
            assert!(headers.to_ascii_lowercase().contains("authorization: basic"), "{headers}");
            // curl waits for this answer: look at every command line on this computer now
            let mut curls = 0;
            for entry in std::fs::read_dir("/proc").unwrap().flatten() {
                let Ok(raw) = std::fs::read(entry.path().join("cmdline")) else { continue };
                let line = String::from_utf8_lossy(&raw).replace('\0', " ");
                if line.contains("-K - ") && line.contains("--proto") {
                    curls += 1;
                    assert!(line.starts_with("curl -q ") || line.contains("/curl -q "), "{line}");
                    assert!(!line.contains(secret) && !line.contains("never-on-a-command-line") && !line.contains("BODYTEXT"), "{line}");
                }
            }
            assert!(curls >= 1, "the running curl was not found");
            assert_eq!(body, "BODYTEXT");
            (200, String::new())
        });
        let r = request("PUT", &format!("{base}/x"), "0", "BODYTEXT", &acct).unwrap();
        assert_eq!(r.status, 200);
        h.join().unwrap();
    }
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpListener;
    use std::process::Command;

    pub(crate) fn has_curl() -> bool {
        crate::test_net::curl_usable()
    }

    // spec: SEC-073
    #[test]
    fn sec_073_a_host_that_looks_like_a_number_or_has_a_zone_is_refused_and_a_literal_stays_a_literal() {
        for bad in ["2130706433", "0x7f.1", "0X7F000001", "0177.0.0.1", "127.1", "1.2.3.04", "10.1", "1.2.3.4.5", "example.0x1f", "fe80::1%eth0", "[fe80::1%eth0]", "[fe80::1%25eth0]", "fe80::1%25eth0", "127.0.0.1%25lo"] {
            assert!(normalize_host(bad).is_err(), "{bad:?}");
        }
        for url in ["http://2130706433/", "http://0x7f.1/", "http://0177.0.0.1:5232/", "http://127.1/", "https://1.2.3.04/", "http://[fe80::1%25eth0]/", "http://[fe80::1%eth0]/", "https://fe80::1%25eth0/", "https://0x7f000001:443/"] {
            assert!(check_url(url).is_err(), "{url}");
        }
        for (typed, literal) in [("127.0.0.1", "127.0.0.1"), ("[::ffff:7f00:1]", "[::ffff:127.0.0.1]"), ("::FFFF:127.0.0.1", "[::ffff:127.0.0.1]"), ("8.8.8.8.", "8.8.8.8"), ("[2002:808:808::1]", "[2002:808:808::1]")] {
            assert_eq!(normalize_host(typed).as_deref(), Ok(literal), "{typed}");
        }
        assert_eq!(check_url("http://127.0.0.1:5232/x").unwrap().host, "127.0.0.1");
        assert_eq!(check_url("https://8.8.8.8/x").unwrap().host, "8.8.8.8");
        assert!(normalize_host("1.example").is_ok() && normalize_host("a.b1").is_ok(), "a name with a number in it is a name");
    }

    // spec: SEC-001, SEC-004
    #[test]
    fn only_https_or_this_computer() {
        for ok in ["https://dav.example.com/cal/", "HTTPS://Dav.Example.com:8443/x", "http://localhost:5232/", "http://127.0.0.1:1/a", "http://[::1]:8080/", "http://radicale.localhost/"] {
            assert!(check_url(ok).is_ok(), "{ok}");
        }
        for bad in [
            "http://dav.example.com/",
            "http://127.0.0.1.evil.com/",
            "http://localhost.evil.com/",
            "ftp://x/",
            "file:///etc/passwd",
            "https://ada:pw@dav.example.com/",
            "https://dav.example.com/a b",
            "https://dav.example.com/\r\nX: y",
            "-K/etc/passwd",
            "https:///x",
        ] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
        // refused before curl even runs
        let acct = Account { url: String::new(), username: "ada".into(), password: "pw".into() };
        let err = request("PROPFIND", "http://dav.example.com/", "0", "", &acct).unwrap_err();
        assert!(err.contains("https"), "{err}");
    }

    // spec: SEC-001
    #[test]
    fn headers_with_line_breaks_are_refused() {
        let acct = Account { url: String::new(), username: "ada".into(), password: "pw".into() };
        let err = request_with("PUT", "http://127.0.0.1:1/x.ics", &["If-Match: \"a\"\r\nX-Evil: 1"], "x", &acct).unwrap_err();
        assert!(err.contains("If-Match"), "{err}");
        assert_eq!(clean_etag("\"a\"\r\nX: y"), None);
        assert_eq!(clean_etag(" \"a\" "), Some("\"a\"".into()));
        let bad_user = Account { username: "a:b".into(), ..acct };
        assert!(request("PROPFIND", "http://127.0.0.1:1/", "0", "", &bad_user).is_err());
    }

    fn acct(url: &str) -> Account {
        Account { url: url.into(), username: "ada".into(), password: "pw".into() }
    }

    /// A server that sends `bytes` to the first connection, whatever it asks, and hangs up.
    fn raw_server(bytes: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let h = std::thread::spawn(move || {
            let (mut s, _) = crate::test_net::accept(&l).unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            s.write_all(&bytes).unwrap();
        });
        (base, h)
    }

    // spec: CAL-019
    #[test]
    fn an_answer_that_is_not_http_is_an_error() {
        if !has_curl() {
            return;
        }
        for bytes in [&b"this is not http\r\n"[..], &b""[..], &b"HTTP/1.1 2"[..]] {
            let (base, h) = raw_server(bytes.to_vec());
            let err = request_bytes("GET", &format!("{base}/"), &[], "", &acct(&base), 10_000).unwrap_err();
            assert!(!err.is_empty(), "{bytes:?}");
            h.join().unwrap();
        }
        // nobody listens at all
        let down = closed_port();
        let base = format!("http://127.0.0.1:{}", down.port);
        assert!(!request_bytes("GET", &format!("{base}/"), &[], "", &acct(&base), 10_000).unwrap_err().is_empty());
    }

    // spec: SEC-001
    #[test]
    fn bad_requests_are_refused_before_anything_is_sent() {
        let a = acct("http://127.0.0.1:1/");
        let url = "http://127.0.0.1:1/";
        assert!(request_bytes("get", url, &[], "", &a, 10).unwrap_err().contains("bad request method"));
        assert!(request_bytes("", url, &[], "", &a, 10).unwrap_err().contains("bad request method"));
        let colon = Account { username: "a:b".into(), ..a.clone() };
        assert!(request_bytes("GET", url, &[], "", &colon, 10).unwrap_err().contains("user name"));
        let nul = Account { password: "a\0b".into(), ..a.clone() };
        assert!(request_bytes("GET", url, &[], "", &nul, 10).unwrap_err().contains("NUL"));
        assert!(request_bytes("PUT", url, &[], "a\0b", &a, 10).unwrap_err().contains("NUL"));
    }

    // spec: SEC-001
    #[test]
    fn an_answer_bigger_than_allowed_is_an_error_and_a_small_one_keeps_its_headers() {
        if !has_curl() {
            return;
        }
        let (base, h) = mock_http_with(2, |_, _, _, _| (200, "ETag: \"abc\"\r\n".into(), "x".repeat(5000)));
        let err = request_bytes("GET", &format!("{base}/big"), &[], "", &acct(&base), 1000);
        assert!(err.unwrap_err().contains("bigger than 1000 bytes"));
        let ok = request_bytes("GET", &format!("{base}/big"), &[], "", &acct(&base), 10_000).unwrap();
        assert_eq!((ok.status, ok.body.len(), ok.etag.as_deref(), ok.content_type.as_deref()), (200, 5000, Some("\"abc\""), Some("application/xml")));
        h.join().unwrap();
    }

    // spec: CAL-030
    #[test]
    fn a_redirect_loop_is_named_and_not_shown_as_its_last_status() {
        if !has_curl() {
            return;
        }
        // ten redirects are followed and the eleventh answer ends it
        let (base, h) = mock_http_with(11, |_, _, _, _| (302, "Location: /again\r\n".into(), String::new()));
        let err = request_bytes("GET", &format!("{base}/loop"), &[], "", &acct(&base), 10_000).unwrap_err();
        assert!(err.contains("redirect loop") && !err.contains("302"), "{err}");
        h.join().unwrap();
    }

    // spec: CAL-030
    #[test]
    fn an_empty_reply_a_refused_connection_and_a_cut_short_answer_are_named() {
        if !has_curl() {
            return;
        }
        // a server that hangs up on every connection without an answer: a read is asked twice (EXT-084), then the person is told
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let h = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut s, _) = crate::test_net::accept(&l).unwrap();
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
            }
        });
        let err = request_bytes("GET", &format!("{base}/"), &[], "", &acct(&base), 10_000).unwrap_err();
        assert!(err.contains("closed the connection without an answer"), "{err}");
        h.join().unwrap();
        // nobody listens at this port
        let down = closed_port();
        let base = format!("http://127.0.0.1:{}", down.port);
        let err = request_bytes("GET", &format!("{base}/"), &[], "", &acct(&base), 10_000).unwrap_err();
        assert!(err.contains("could not connect"), "{err}");
        // a 200 with a body that stops before its announced length is not a success
        let (base, h) = raw_server(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nabc".to_vec());
        let err = request_bytes("GET", &format!("{base}/"), &[], "", &acct(&base), 10_000).unwrap_err();
        assert!(err.contains("cut short"), "{err}");
        h.join().unwrap();
    }

    // spec: SEC-060
    #[test]
    fn sec_060_a_confined_curl_reaches_a_public_host_by_its_name() {
        use std::net::ToSocketAddrs;
        if !has_curl() {
            eprintln!("SKIPPED: curl is not installed");
            return;
        }
        // unconfined, in this process: when the name does not resolve here, there is nothing to compare with
        if ("api.github.com", 443).to_socket_addrs().map_or(true, |mut a| a.next().is_none()) {
            eprintln!("SKIPPED: api.github.com does not resolve without the sandbox either (no network)");
            return;
        }
        let none = Account { url: String::new(), username: String::new(), password: crate::secret::Secret::default() };
        // any answer counts as reached; a name that is not found (curl 6), no connection (7) or a timeout (28) is the failure
        let got = request_bytes("GET", "https://api.github.com/", &["Accept: application/json"], "", &none, 1 << 20);
        assert!(got.is_ok(), "a confined curl reaches the host by its name: {:?}\n{}", got.err(), verbose_run("https://api.github.com/"));
    }

    /// What curl itself says (`-v`) of a request without a login that goes the way of [`curl_command`]: confined, through the broker. For the
    /// message of a failed test, where the sentence for the person is not enough.
    fn verbose_run(url: &str) -> String {
        let tls = Tls::default();
        let mut curl = match curl_command("60", 1 << 20, "GET", url, crate::sandbox::Target::Public, FileIo::No, &tls) {
            Ok(curl) => curl,
            Err(e) => return format!("curl was not started: {e}"),
        };
        curl.arg("-v").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped());
        match crate::program::spawn(&mut curl).and_then(std::process::Child::wait_with_output) {
            Ok(out) => format!("{:?}, {}:\n{}", curl.get_program(), out.status, String::from_utf8_lossy(&out.stderr)),
            Err(e) => format!("curl was not started: {e}"),
        }
    }

    // spec: SEC-007, SEC-016
    #[test]
    fn passwords_stay_out_of_debug_output() {
        let acct = Account { url: "https://x".into(), username: "ada".into(), password: "hunter2".into() };
        let s = format!("{acct:?}");
        assert!(!s.contains("hunter2") && s.contains("***"), "{s}");
    }

    /// A loopback port that nothing listens on and that stays this test's own while the value
    /// lives, for a test of an unreachable server (a refused connection).
    ///
    /// Never make such a port by binding `127.0.0.1:0`, reading the port and dropping the
    /// listener: the kernel hands a released port out again at once (about 3 in 100 binds in a
    /// row get a port of the last 50), so under load another test's pretend server, or a
    /// process of the machine, is given the port between the drop and the connect, and the
    /// "unreachable" server answers (or takes one of the connections a `mock_http_with` counts).
    /// Hold the value until the connection attempt is over. DEV-016.
    ///
    /// A connect to the port is refused: the peer answers with an RST, so the error is "refused",
    /// never a timeout. No other bind gets the port while it is held. How the port is held
    /// differs, because the systems handle a socket that is bound but does not listen differently:
    ///
    /// - Linux and Windows: a socket that is bound to 127.0.0.1 and does not listen. Neither
    ///   system finds it for an incoming SYN (only listening and connected sockets are looked up),
    ///   so the SYN gets an RST. It blocks every other bind of the port, also one with
    ///   SO_REUSEADDR (which `TcpListener::bind` sets on Unix): Linux because the held socket has
    ///   no SO_REUSEADDR, Windows because the address is in use. The local port of a connected
    ///   socket is not enough there: Windows lets a bind take a port only connected sockets use.
    /// - macOS (BSD): `tcp_input` does find a bound, non-listening socket for the SYN, sees it in
    ///   state CLOSED and drops the segment without an RST, so the connect times out (#302). The
    ///   port is the local port of a connected socket instead. A SYN to it matches no listener
    ///   and no connection (its foreign address is another one), so it gets an RST. A bind
    ///   without SO_REUSEADDR is refused: its wildcard lookup counts connected sockets. A bind
    ///   with SO_REUSEADDR looks only for sockets without a foreign address and could take the
    ///   port; the kernel's hand-out of free ports (`127.0.0.1:0`) gets to it again only after
    ///   going through the ephemeral range, unlike a dropped listener's port. No socket can both
    ///   be refused and keep a SO_REUSEADDR bind away on BSD: whatever that bind's lookup finds,
    ///   the SYN's lookup finds too, and it is either listening (accepts) or closed (drops).
    pub(crate) struct ClosedPort {
        pub(crate) port: u16,
        #[cfg(all(unix, not(target_vendor = "apple")))]
        _socket: std::os::fd::OwnedFd,
        #[cfg(target_vendor = "apple")]
        _client: std::net::TcpStream,
        #[cfg(target_vendor = "apple")]
        _listener: TcpListener,
        #[cfg(windows)]
        socket: windows_sys::Win32::Networking::WinSock::SOCKET,
    }

    /// A TCP socket bound to 127.0.0.1:`port` (0: a free port) without SO_REUSEADDR and not
    /// listening, and the port it got.
    #[cfg(unix)]
    fn bound_socket(port: u16) -> std::io::Result<(std::os::fd::OwnedFd, u16)> {
        use std::os::fd::{FromRawFd, OwnedFd};
        // SAFETY: a plain socket call; the result is checked below
        let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: `fd` is a new, open descriptor that nothing else owns
        let socket = unsafe { OwnedFd::from_raw_fd(fd) };
        // SAFETY: an all-zero sockaddr_in is a valid value
        let mut addr: libc::sockaddr_in = unsafe { std::mem::zeroed() };
        addr.sin_family = libc::AF_INET as libc::sa_family_t;
        addr.sin_port = port.to_be();
        addr.sin_addr.s_addr = u32::from_ne_bytes([127, 0, 0, 1]);
        let size = libc::socklen_t::try_from(std::mem::size_of::<libc::sockaddr_in>()).unwrap();
        #[cfg(target_vendor = "apple")]
        {
            addr.sin_len = u8::try_from(size).unwrap();
        }
        // SAFETY: `addr` is a valid sockaddr_in of the length given
        if unsafe { libc::bind(fd, std::ptr::addr_of!(addr).cast(), size) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut len = size;
        // SAFETY: `addr` and `len` are valid for writing, `len` is the size of `addr`
        if unsafe { libc::getsockname(fd, std::ptr::addr_of_mut!(addr).cast(), &mut len) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok((socket, u16::from_be(addr.sin_port)))
    }

    #[cfg(all(unix, not(target_vendor = "apple")))]
    pub(crate) fn closed_port() -> ClosedPort {
        // port 0 and getsockname: no bind-drop-rebind race
        let (socket, port) = bound_socket(0).unwrap();
        ClosedPort { port, _socket: socket }
    }

    #[cfg(target_vendor = "apple")]
    pub(crate) fn closed_port() -> ClosedPort {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        ClosedPort { port: client.local_addr().unwrap().port(), _client: client, _listener: listener }
    }

    #[cfg(windows)]
    pub(crate) fn closed_port() -> ClosedPort {
        use windows_sys::Win32::Networking::WinSock as ws;
        // a free port; creating a std socket also starts Winsock for the calls below
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut addr = ws::SOCKADDR_IN { sin_family: ws::AF_INET, sin_port: port.to_be(), ..Default::default() };
        addr.sin_addr.S_un.S_addr = u32::from_ne_bytes([127, 0, 0, 1]);
        // SAFETY: plain Winsock calls on a socket made here; `addr` is a valid SOCKADDR_IN of the length given
        let socket = unsafe { ws::socket(i32::from(ws::AF_INET), ws::SOCK_STREAM, ws::IPPROTO_TCP) };
        assert_ne!(socket, ws::INVALID_SOCKET, "socket");
        let size = i32::try_from(std::mem::size_of::<ws::SOCKADDR_IN>()).unwrap();
        // SAFETY: see above
        let bound = unsafe { ws::bind(socket, std::ptr::addr_of!(addr).cast(), size) };
        assert_eq!(bound, 0, "bind");
        ClosedPort { port, socket }
    }

    #[cfg(windows)]
    impl Drop for ClosedPort {
        fn drop(&mut self) {
            // SAFETY: the socket is ours and closed once
            unsafe { windows_sys::Win32::Networking::WinSock::closesocket(self.socket) };
        }
    }

    // spec: DEV-016
    #[test]
    fn a_closed_port_refuses_connections_and_is_not_handed_to_anybody_while_it_is_held() {
        let held = closed_port();
        let addr = ("127.0.0.1", held.port);
        let err = std::net::TcpStream::connect(addr).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::ConnectionRefused, "{err}");
        // a bind without SO_REUSEADDR (the kernel's own rule for a port in use) is refused everywhere
        #[cfg(unix)]
        assert!(bound_socket(held.port).is_err(), "a plain bind is not given the port");
        // and on Linux and Windows even std's bind, which sets SO_REUSEADDR on Unix (see
        // `ClosedPort` for why macOS cannot refuse that one and the connect too)
        #[cfg(not(target_vendor = "apple"))]
        assert!(TcpListener::bind(addr).is_err(), "no pretend server can be given the port");
    }

    /// A pretend HTTP server on localhost: `handler(method, path, headers, body) -> (status, body)`.
    /// Serves `n` requests. Returns the base URL and, when joined, "METHOD PATH" of every request.
    pub(crate) fn mock_http(n: usize, handler: impl Fn(&str, &str, &str, &str) -> (u16, String) + Send + 'static) -> (String, std::thread::JoinHandle<Vec<String>>) {
        mock_http_with(n, move |m, p, h, b| {
            let (s, body) = handler(m, p, h, b);
            (s, String::new(), body)
        })
    }

    // spec: SOC-053, SEC-026
    #[test]
    fn an_upload_names_its_file_to_curl_through_its_input_never_the_command_line_and_odd_names_are_refused() {
        if !crate::test_net::curl_usable() {
            return;
        }
        let dir = test_dir::TestDir::new("upload-test");
        let file = dir.join("pic.bin");
        std::fs::write(&file, "FILEBYTES").unwrap();
        let nobody = Account { url: String::new(), username: String::new(), password: Default::default() };
        let (base, handle) = mock_http(2, |_, path, headers, body| {
            let low = headers.to_ascii_lowercase();
            assert!(low.contains("authorization: bearer tok-secret"), "{headers}");
            if path == "/raw" {
                assert!(low.contains("content-type: image/png") && body == "FILEBYTES", "{headers} {body}");
            } else {
                assert!(low.contains("multipart/form-data") && body.contains("name=\"file\"; filename=\"pic.bin\"") && body.contains("FILEBYTES") && body.contains("name=\"description\"") && body.contains("a \"quoted\" text"), "{body}");
            }
            (200, "{}".into())
        });
        let hs = ["Authorization: Bearer tok-secret", "Content-Type: image/png"];
        let r = request_upload("POST", &format!("{base}/raw"), &hs, Upload::Raw { path: &file }, &nobody, 1000).unwrap();
        assert_eq!(r.status, 200);
        let form = Upload::Form { field: "file", path: &file, mime: "image/png", fields: &[("description", "a \"quoted\" text")] };
        assert_eq!(request_upload("POST", &format!("{base}/form"), &hs[..1], form, &nobody, 1000).unwrap().status, 200);
        handle.join().unwrap();
        // a name or type that could change the meaning of curl's input is refused before curl runs
        for bad in ["a\"b.png", "a;b.png", "a,b.png", "a\nb.png"] {
            let p = dir.join(bad);
            assert!(request_upload("POST", &format!("{base}/raw"), &hs, Upload::Raw { path: &p }, &nobody, 1000).unwrap_err().contains("special characters"), "{bad}");
        }
        let odd_mime = Upload::Form { field: "file", path: &file, mime: "image/png;filename=x", fields: &[] };
        assert!(request_upload("POST", &format!("{base}/form"), &hs, odd_mime, &nobody, 1000).is_err());
    }

    // spec: SEC-059
    #[test]
    fn sec_059_curls_output_is_read_through_a_cap_and_an_endless_one_is_too_big() {
        let (buf, over) = read_capped(std::io::repeat(b'x'), 1000).unwrap();
        assert!(over && buf.len() == 1000);
        let (buf, over) = read_capped(&b"abc"[..], 1000).unwrap();
        assert!(!over && buf == b"abc");
        let (buf, over) = read_capped(&[7u8; 1000][..], 1000).unwrap();
        assert!(!over && buf.len() == 1000, "an answer exactly at the cap is not over it");
    }

    // spec: SEC-026
    #[test]
    fn a_windows_path_is_plain_for_curl_and_quoted_in_its_config_and_curl_syntax_is_not() {
        assert!(curl_plain(r"C:\Users\RUNNER~1\AppData\Local\Temp\shale-1234\pic.png"));
        assert!(curl_plain("image/png") && curl_plain("/tmp/shale x/pic.png"));
        for bad in ["a\"b.png", "a;b.png", "a,b.png", "a\nb.png", "a\rb", "image/png;filename=x", "a\0b"] {
            assert!(!curl_plain(bad), "{bad:?}");
        }
        // in the config the backslashes are doubled, so curl reads the path back unchanged
        let mut cfg = String::new();
        quote_into(&mut cfg, &["@", r"C:\Users\RUNNER~1\pic.png"]);
        assert_eq!(cfg, r#""@C:\\Users\\RUNNER~1\\pic.png""#);
    }

    /// Like `mock_http`, the handler also returns extra response header lines.
    pub(crate) fn mock_http_with(n: usize, handler: impl Fn(&str, &str, &str, &str) -> (u16, String, String) + Send + 'static) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let base = format!("http://127.0.0.1:{port}");
        let h = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for _ in 0..n {
                let (mut s, _) = crate::test_net::accept(&l).unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut first = String::new();
                r.read_line(&mut first).unwrap();
                let mut len = 0usize;
                let mut headers = String::new();
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                    headers.push_str(&h);
                }
                let mut body = vec![0u8; len];
                r.read_exact(&mut body).unwrap();
                let parts: Vec<&str> = first.split_whitespace().collect();
                let (method, path) = (parts[0].to_string(), parts[1].to_string());
                seen.push(format!("{method} {path}"));
                let (status, extra, reply) = handler(&method, &path, &headers, &String::from_utf8_lossy(&body));
                let resp = format!("HTTP/1.1 {status} X\r\nContent-Type: application/xml\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n{reply}", reply.len());
                s.write_all(resp.as_bytes()).unwrap();
            }
            seen
        });
        (base, h)
    }

    // spec: CAL-004
    #[test]
    fn headers_come_from_the_last_answer() {
        assert_eq!(last_header("HTTP/1.1 301 Moved\r\nETag: \"old\"\r\nLocation: /b\r\n\r\nHTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 201 Created\r\netag: \"new\"\r\n\r\n", "etag").as_deref(), Some("\"new\""));
        assert_eq!(last_header("HTTP/2 204\r\n\r\n", "etag"), None);
        if !has_curl() {
            return;
        }
        let (base, _h) = mock_http_with(2, |_, path, _, _| match path {
            "/a" => (301, "Location: /b\r\nETag: \"old\"\r\n".into(), String::new()),
            _ => (207, "ETag: \"new\"\r\n".into(), "<x>HTTP/1.1 200 OK\r\n\r\nnot a header</x>".into()),
        });
        let acct = Account { url: base.clone(), username: String::new(), password: Default::default() };
        let r = request("PROPFIND", &format!("{base}/a"), "0", "<x/>", &acct).unwrap();
        assert_eq!((r.status, r.etag.as_deref(), r.url.as_str()), (207, Some("\"new\""), format!("{base}/b").as_str()));
        assert_eq!(r.body, "<x>HTTP/1.1 200 OK\r\n\r\nnot a header</x>");
    }

    // spec: SEC-065, SEC-066
    #[test]
    fn sec_065_a_connectors_grant_names_it_lists_its_server_and_the_hosts_the_person_allowed() {
        let key = "grant994.example";
        let g = server_grant("CalDAV server", &format!("https://{key}/dav/")).unwrap();
        assert_eq!((g.key(), g.connector().as_str()), (Some(key), "CalDAV server grant994.example"));
        assert!(g.is_own(key, 443) && !g.permits("cdn994.example", 443));
        let refusal = g.check("evil.example", 443).unwrap_err();
        assert!(refusal.contains("CalDAV server grant994.example") && refusal.contains("evil.example") && !refusal.contains("manifest"), "{refusal}");
        assert!(server_grant("", "https://x.example/").unwrap().connector() == "the server x.example");
        crate::connector_hosts::allow_redirects(key, &Origin::parse("https://cdn994.example/").unwrap()).unwrap();
        let g = server_grant("CalDAV server", &format!("https://{key}/dav/")).unwrap();
        assert!(g.permits("cdn994.example", 443) && !g.is_own("cdn994.example", 443), "allowed for redirects, no login there");
        crate::connector_hosts::forget(key).unwrap();
        assert!(!server_grant("CalDAV server", &format!("https://{key}/")).unwrap().permits("cdn994.example", 443), "removed again");
    }

    /// Another server of this computer (another port) as a grant host.
    fn granted(first: &str, second: &str) -> Grant {
        let (a, b) = (Origin::parse(first).unwrap(), Origin::parse(second).unwrap());
        Grant::new().own(&a.host, &[a.port]).extra(&b.host, &[b.port])
    }

    // spec: XWIKI-047
    #[test]
    fn sec_051_a_cookie_and_a_token_header_are_login_headers_that_stay_with_the_own_server() {
        for line in ["Cookie: JSESSIONID=x", "cookie:a=b", "X-Form-Token: t", "X-Api-Key: k", "Authorization: Basic x"] {
            assert!(is_login_header(line), "{line}");
        }
        assert!(!is_login_header("Accept: application/xml") && !is_login_header("Content-Type: application/xml"));
    }

    // spec: EXT-135
    #[test]
    fn ext_135_the_headers_that_start_with_x_are_collected_from_the_last_answer_only() {
        let head = "HTTP/1.1 302 Found\r\nX-Old: 1\r\n\r\nHTTP/1.1 200 OK\r\nX-User: ada\r\nx-user: grace\r\nContent-Type: a\r\nX-Empty:\r\nX-Token: t\r\nSet-Cookie: a=b\r\n\r\n";
        assert_eq!(x_headers(head), [("x-user".to_string(), "grace".to_string()), ("X-Token".to_string(), "t".to_string())], "the last answer, the last value of a name, nothing empty, no cookie");
        assert!(x_headers("").is_empty());
    }

    // spec: EXT-305
    #[test]
    fn ext_305_the_link_header_is_collected_up_to_8_kib_and_never_with_a_control_character() {
        let head = "HTTP/1.1 200 OK\r\nLink: <https://h.example/r?page=2>; rel=\"next\"\r\nX-A: 1\r\n\r\n";
        assert_eq!(x_headers(head), [("Link".to_string(), "<https://h.example/r?page=2>; rel=\"next\"".to_string()), ("X-A".to_string(), "1".to_string())]);
        let big = format!("HTTP/1.1 200 OK\r\nlink: {}\r\n\r\n", "a".repeat(MAX_LINK_HEADER + 1));
        assert!(x_headers(&big).is_empty(), "over 8 KiB is dropped");
        let ok = format!("HTTP/1.1 200 OK\r\nlink: {}\r\n\r\n", "a".repeat(MAX_LINK_HEADER));
        assert_eq!(x_headers(&ok).len(), 1, "exactly 8 KiB stays");
        assert!(x_headers("HTTP/1.1 200 OK\r\nLink: <a>\u{7}\r\n\r\n").is_empty(), "a control character drops it");
    }

    // spec: SEC-051, SEC-066, XWIKI-047
    #[test]
    fn sec_051_a_redirect_is_checked_before_it_is_followed_and_never_takes_the_password_to_another_server() {
        if !has_curl() {
            return;
        }
        let acct = Account { url: String::new(), username: "ada".into(), password: crate::secret::Secret::from("pw-1") };
        // an address that is not allowed is never asked
        let (base, h) = mock_http_with(1, |_, _, _, _| (302, "Location: http://other.example/x\r\n".into(), String::new()));
        let e = request("GET", &format!("{base}/a"), "0", "", &acct).unwrap_err();
        assert!(e.contains("not allowed"), "{e}");
        assert_eq!(h.join().unwrap().len(), 1);
        // another server that is not granted is a question, and is not asked
        let (base, h) = mock_http_with(1, |_, _, _, _| (302, "Location: http://127.0.0.1:9/x\r\n".into(), String::new()));
        let e = request_bytes_granted("GET", &format!("{base}/a"), &[], "", &acct, 1000, &Grant::new().own_url(&base).unwrap()).unwrap_err();
        assert!(matches!(&e, HttpError::NeedsApproval { to, with_body: false, .. } if to.port == 9), "{e:?}");
        h.join().unwrap();
        // another server that is granted gets the request without the login: no password, no token, no cookie
        let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let log = seen.clone();
        let (second, h2) = mock_http_with(1, move |_, _, headers, _| {
            *log.lock().unwrap() = headers.to_ascii_lowercase();
            (200, String::new(), "ok".into())
        });
        let target = format!("{second}/x");
        let (first, h1) = mock_http_with(1, move |_, _, _, _| (302, format!("Location: {target}\r\n"), String::new()));
        let hs = ["Authorization: Bearer t", "Cookie: s=1", "Proxy-Authorization: Basic x", "Accept: text/plain"];
        let r = request_bytes_granted("GET", &format!("{first}/a"), &hs, "", &acct, 1000, &granted(&first, &second)).unwrap();
        assert_eq!((r.status, r.body.as_slice(), r.url.as_str()), (200, b"ok".as_slice(), format!("{second}/x").as_str()));
        let got = seen.lock().unwrap().clone();
        assert!(!got.contains("authorization") && !got.contains("cookie") && !got.contains("bearer"), "{got}");
        assert!(got.contains("accept: text/plain"), "other headers stay: {got}");
        h1.join().unwrap();
        h2.join().unwrap();
        // a redirect on the same server keeps the token
        let (base, h) = mock_http_with(2, |_, path, headers, _| {
            assert!(headers.to_ascii_lowercase().contains("authorization: bearer t"), "{path}: {headers}");
            if path == "/a" {
                (302, "Location: /b\r\n".into(), String::new())
            } else {
                (200, String::new(), "ok".into())
            }
        });
        let r = request_bytes("GET", &format!("{base}/a"), &["Authorization: Bearer t"], "", &acct, 1000).unwrap();
        assert_eq!(r.url, format!("{base}/b"));
        h.join().unwrap();
        // a 307 with a body to another granted server is never sent there
        let (second, h2) = mock_http_with(1, |_, _, _, _| (200, String::new(), "must not be asked".into()));
        let target = format!("{second}/x");
        let (first, h1) = mock_http_with(1, move |_, _, _, _| (307, format!("Location: {target}\r\n"), String::new()));
        let e = request_bytes_granted("POST", &format!("{first}/a"), &[], "SECRET-BODY", &acct, 1000, &granted(&first, &second)).unwrap_err();
        assert!(matches!(e, HttpError::NeedsApproval { with_body: true, .. }), "{e:?}");
        h1.join().unwrap();
        // the second server got nothing: connecting to it by hand now is its first connection
        let _ = std::net::TcpStream::connect(second.trim_start_matches("http://")).and_then(|mut s| s.write_all(b"GET /mine HTTP/1.1\r\nHost: x\r\n\r\n"));
        assert_eq!(h2.join().unwrap(), vec!["GET /mine".to_string()], "only the hand-made request reached the second server");
        // a loop ends after 10 follow-ups
        let (base, _h) = mock_http_with(11, |_, _, _, _| (302, "Location: /a\r\n".into(), String::new()));
        let e = request("GET", &format!("{base}/a"), "0", "", &acct).unwrap_err();
        assert!(e.contains("too many"), "{e}");
    }

    /// A server that drops the first connection after it read the request (no answer: curl exit 52) and answers the second.
    fn drops_the_first(answer: &'static str) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let h = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for (n, stream) in l.incoming().take(2).enumerate() {
                let mut r = BufReader::new(stream.unwrap());
                let mut first = String::new();
                r.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                }
                seen.push(first.trim().to_string());
                if n == 1 {
                    r.into_inner().write_all(answer.as_bytes()).unwrap();
                }
            }
            seen
        });
        (base, h)
    }

    // spec: EXT-084
    #[test]
    fn ext_084_a_request_that_is_safe_to_repeat_is_sent_again_when_the_server_dropped_the_connection_before_any_answer() {
        if !has_curl() {
            return;
        }
        let acct = |base: &str| Account { url: base.to_string(), username: "u".into(), password: crate::secret::Secret::new("p") };
        let created = "HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        // a write is never sent again by this file, even one that names the version it expects: its first try may have been
        // done, and the second would be refused (412) and told as a change on the server; the caller reads back (is_lost_answer)
        let (base, h) = drops_the_first(created);
        let e = request_with("PUT", &format!("{base}/e.ics"), &["If-None-Match: *"], "BEGIN:VCALENDAR", &acct(&base)).unwrap_err();
        assert!(is_lost_answer(&e), "{e}");
        let _ = std::net::TcpStream::connect(base.trim_start_matches("http://")).and_then(|mut s| s.write_all(b"GET / HTTP/1.1\r\n\r\n"));
        assert_eq!(h.join().unwrap(), ["PUT /e.ics HTTP/1.1", "GET / HTTP/1.1"], "one PUT only");
        // a read is repeated
        let (base, h) = drops_the_first(created);
        assert_eq!(request_with("PROPFIND", &format!("{base}/"), &["Depth: 0"], "<x/>", &acct(&base)).unwrap().status, 201);
        assert_eq!(h.join().unwrap().len(), 2);
        // a write that names no version is not: the person is told the connection broke, and nothing was sent twice
        let (base, h) = drops_the_first(created);
        let e = request_with("PUT", &format!("{base}/e.ics"), &[], "BEGIN:VCALENDAR", &acct(&base)).unwrap_err();
        assert!(is_lost_answer(&e), "{e}");
        // (its server waits for a second connection that never came: this one ends it)
        let _ = std::net::TcpStream::connect(base.trim_start_matches("http://")).and_then(|mut s| s.write_all(b"GET / HTTP/1.1\r\n\r\n"));
        assert_eq!(h.join().unwrap().len(), 2);
    }

    /// A server that closes each of `n` connections at once, without a word; its answer is how many it took.
    fn closes_every_connection(n: usize) -> (String, std::thread::JoinHandle<usize>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = l.local_addr().unwrap();
        let h = std::thread::spawn(move || (0..n).take_while(|_| crate::test_net::accept(&l).is_ok()).count());
        (format!("https://{address}"), h)
    }

    // spec: CAL-030, EXT-084
    #[test]
    fn cal_030_a_secure_connection_cut_off_is_tried_once_more_for_a_read_and_named_and_not_a_certificate_problem() {
        if !has_curl() {
            return;
        }
        let acct = Account { url: String::new(), username: String::new(), password: Default::default() };
        // a read is sent twice (counted: the server took two connections), and the words of the second failure are the ones of exit 35
        let (base, h) = closes_every_connection(2);
        let e = request_with("PROPFIND", &format!("{base}/"), &["Depth: 0"], "<x/>", &acct).unwrap_err();
        assert_eq!(h.join().unwrap(), 2, "tried once more, not more");
        assert!(e.contains("trying again may help") && e.contains("(curl error 35)") && !e.contains("certificate"), "{e}");
        // a write is told the same way (whether it is sent again is `repeatable`'s, tested above)
        let (base, h) = closes_every_connection(1);
        let e = request_with("PUT", &format!("{base}/e.ics"), &[], "BEGIN:VCALENDAR", &acct).unwrap_err();
        assert_eq!(h.join().unwrap(), 1);
        assert!(e.contains("trying again may help"), "{e}");
    }

    // spec: SEC-002, EXT-084
    #[test]
    fn ext_084_a_body_of_more_than_300_kb_reaches_the_server_byte_for_byte_and_leaves_no_file() {
        if !crate::test_net::curl_usable() {
            return;
        }
        // text with the characters that curl's configuration escapes, so that the body is more than 300 KB and not one line of it
        let body: String = "BEGIN:VEVENT\r\nSUMMARY:a \"quoted\" \\ text ü\r\n".repeat(8000);
        assert!(body.len() > 300_000);
        let acct = Account { url: String::new(), username: "u".into(), password: crate::secret::Secret::new("p") };
        // the body files of this test go to a folder of its own, so that they are counted exactly
        let dir = test_dir::TestDir::new("body-file");
        BODY_DIR_OF_TEST.with(|d| *d.borrow_mut() = Some(dir.to_path_buf()));
        let (expected, during) = (body.clone(), dir.to_path_buf());
        let (base, h) = mock_http(1, move |_, _, _, got| {
            // while the request runs the body is one file that only this user can read
            let files: Vec<_> = std::fs::read_dir(&during).unwrap().map(|e| e.unwrap().path()).collect();
            assert_eq!(files.len(), 1, "{files:?}");
            #[cfg(unix)]
            assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&files[0]).unwrap().permissions()) & 0o777, 0o600);
            (200, if got == expected { "same".into() } else { format!("different, {} bytes", got.len()) })
        });
        let r = request_with("PUT", &format!("{base}/big.ics"), &["Content-Type: text/calendar"], &body, &acct).unwrap();
        h.join().unwrap();
        assert_eq!(r.body, "same");
        assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), 0, "no body file is left after an answer");
        // and after a failure (nothing listens at a closed port)
        let closed = closed_port();
        let e = request_with("PUT", &format!("http://127.0.0.1:{}/big.ics", closed.port), &[], &body, &acct).unwrap_err();
        assert!(!e.is_empty());
        assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), 0, "no body file is left after a failure");
        BODY_DIR_OF_TEST.with(|d| *d.borrow_mut() = None);
    }

    // spec: EXT-084
    #[test]
    fn ext_084_which_requests_are_safe_to_repeat_and_which_failures_are_a_lost_connection() {
        assert!(repeatable("GET") && repeatable("PROPFIND") && repeatable("REPORT") && repeatable("DELETE"));
        assert!(!repeatable("PUT") && !repeatable("PROPPATCH") && !repeatable("POST"), "a write is read back by its caller, never sent blindly again");
        let none = b"\n__SHALE__000\t0";
        assert!(lost_without_answer(52, none) && lost_without_answer(56, none) && lost_without_answer(55, b""));
        assert!(lost_without_answer(35, none), "a secure connection cut off while it was set up is tried again");
        assert!(!lost_without_answer(60, none), "an untrusted certificate is not a lost connection");
        assert!(!lost_without_answer(7, none) && !lost_without_answer(28, none), "no connection, or too slow: not a lost one");
        assert!(!lost_without_answer(56, b"HTTP/1.1 201 Created\r\n\r\n\n__SHALE__201\t30"), "an answer that came is not lost");
    }

    /// A stand-in for curl that ends with `code` at once, without reading its standard input.
    fn leaves(code: i32) -> std::process::Child {
        #[cfg(unix)]
        let mut c = {
            let mut c = Command::new("sh");
            c.args(["-c", &format!("exit {code}")]);
            c
        };
        #[cfg(windows)]
        let mut c = {
            let mut c = Command::new("cmd");
            c.args(["/c", &format!("exit {code}")]);
            c
        };
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("the stand-in starts")
    }

    // spec: EXT-084
    #[test]
    fn ext_084_a_curl_that_ends_without_reading_its_input_gives_its_own_exit_and_not_the_broken_pipe() {
        // far more than a pipe holds, so the write cannot finish before the program is gone
        let input = vec![b'x'; 4 << 20];
        let out = feed_and_finish(leaves(7), &input, 1 << 20).expect("the program's own result, not the failed write");
        assert_eq!(out.status.code(), Some(7));
    }

    // spec: EXT-084
    #[test]
    fn ext_084_a_request_that_was_not_fully_read_is_never_an_answer() {
        let input = vec![b'x'; 4 << 20];
        let e = feed_and_finish(leaves(0), &input, 1 << 20).unwrap_err();
        assert!(e.contains("before its end"), "{e}");
    }

    /// What `curl` writes at the end of its output, after a body.
    fn writeout(headers: &str) -> String {
        format!("{MARK}200\t{}", headers.len())
    }

    // spec: EXT-418
    #[test]
    fn ext_418_the_keeper_holds_the_headers_and_the_end_whatever_the_length_of_the_body() {
        let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\r\n";
        let tail = 1000;
        let mut keeper = TailKeeper::new(tail);
        keeper.push(headers.as_bytes());
        let mut body = 0u64;
        // (chunks of odd sizes, smaller and bigger than the ring)
        for n in [1usize, 999, 4096, 70_000, 3, 1_300_000] {
            keeper.push(&vec![b'a'; n]);
            body += n as u64;
            assert!(keeper.held() <= TAIL_HEAD + tail + TAIL_ROOM, "{n}: {}", keeper.held());
        }
        keeper.push(b"the end of the log\n");
        body += 19;
        let writeout = writeout(headers);
        keeper.push(writeout.as_bytes());
        let (out, whole) = keeper.stdout_of(1 << 30).unwrap();
        assert_eq!(whole, Some(body));
        assert_eq!(out.len(), headers.len() + tail + writeout.len(), "no more than the end of the body is put together");
        assert!(out.starts_with(headers.as_bytes()));
        let end = &out[..out.len() - writeout.len()];
        assert!(end.ends_with(b"aaathe end of the log\n"), "in order across the turn of the ring");

        // a body shorter than the end asked for is whole, and an output with no mark (curl failed on the way) is nothing
        let mut short = TailKeeper::new(tail);
        short.push(format!("{headers}short{writeout}").as_bytes());
        let (out, whole) = short.stdout_of(1 << 30).unwrap();
        assert_eq!((out, whole), (format!("{headers}short{writeout}").into_bytes(), Some(5)));
        let mut cut = TailKeeper::new(tail);
        cut.push(b"HTTP/1.1 200 OK\r\n\r\nhalf");
        assert_eq!(cut.stdout_of(1 << 30).unwrap(), (Vec::new(), None));
    }

    // spec: EXT-418
    #[test]
    fn ext_418_a_longer_body_than_the_limit_is_refused_and_the_reading_stops() {
        let headers = "HTTP/1.1 200 OK\r\n\r\n";
        let mut keeper = TailKeeper::new(10);
        keeper.push(format!("{headers}{}{}", "x".repeat(101), writeout(headers)).as_bytes());
        assert!(keeper.stdout_of(100).is_err());
        // an endless one: the reading ends just after the limit
        let mut endless = TailKeeper::new(10);
        assert!(endless.read_all(&mut std::io::repeat(b'x'), 100_000).unwrap());
        assert!(endless.count > 100_000 && endless.count <= 100_000 + (16 << 10), "{}", endless.count);
    }
}
