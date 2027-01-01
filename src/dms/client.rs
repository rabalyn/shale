//! The Paperless-ngx REST client (ADR-0061, DMS-010 to DMS-015, DMS-022, DMS-023): the system `curl` through the same
//! chokepoint as CalDAV, social and Zammad (`http_curl`: https only, redirects checked, size limits, a timeout; the
//! token goes in `Authorization: Token …` on curl's standard input, never on the command line, SEC-002). Every answer is
//! hostile input: it is read within a size cap, its text is one plain line (`remote_text::plain_name`) and an id that is
//! not a sane number drops that one hit.

use crate::http_curl;
use crate::secret::Secret;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use zeroize::Zeroizing;

/// The `Accept` header of every request: the API version of Paperless-ngx 3.x (DMS-001).
pub(crate) const ACCEPT: &str = "Accept: application/json; version=10";
/// The biggest JSON answer read.
const MAX_JSON_BYTES: u64 = 8 << 20;
/// Retries after the first try of a request that sent no body (DMS-022).
const MAX_RETRIES: u32 = 3;
/// The longest a `Retry-After` is obeyed, in seconds.
const MAX_RETRY_AFTER: u64 = 60;
/// The longest back-off without a `Retry-After`, in seconds.
const MAX_BACKOFF: u64 = 8;
/// The biggest id taken from an answer (anything above is a made-up number, not a document).
const MAX_ID: u64 = u32::MAX as u64;
/// How many hits one page of a search has (DMS-065).
pub(crate) const PAGE: usize = 20;
/// How many pages of 1000 names are read at most: a guard against a list that never ends, far beyond any real library (DMS-066).
const MAX_NAME_PAGES: u32 = 1000;

/// One page of a list of the server: what it holds and whether the server says there is another one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Page<T> {
    pub(crate) items: Vec<T>,
    pub(crate) more: bool,
}

/// One hit of a search: what the completion list shows (ids of the correspondent, type and tags
/// are looked up with [`Client::names`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hit {
    pub(crate) id: u64,
    /// one plain line
    pub(crate) title: String,
    /// `YYYY-MM-DD` or empty
    pub(crate) created: String,
    pub(crate) correspondent: Option<u64>,
    pub(crate) document_type: Option<u64>,
    /// the ids of the tags: the details form of the upload (#971) and the preview of a link (#972) read them; the completion does not show tags
    pub(crate) tags: Vec<u64>,
}

/// Why a request did not give an answer (DMS-022: each kind has its own words).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Error {
    /// the address is not one Shale sends a token to, or the token is empty
    Setup(String),
    /// 401: the token is refused
    Unauthorized,
    /// 403: the token lacks a right
    Forbidden,
    /// 404
    NotFound,
    /// 406: this server does not speak API version 10 (Paperless-ngx 3.x, DMS-001)
    Unsupported,
    /// 413: the server refuses a file this big
    TooLarge,
    /// 429, after the retries
    Throttled,
    /// 5xx, after the retries
    Server(u16),
    /// any other status, with the server's words as one plain line
    Status { code: u16, message: String },
    /// no answer: not reachable, a certificate that is not trusted, a timeout (in words)
    Network(String),
    /// an answer that is no Paperless answer, or a file that is not what it should be
    Parse(String),
    /// the person's file cannot be sent, or an upload was cancelled
    Refused(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Setup(m) | Error::Network(m) | Error::Refused(m) => f.write_str(m),
            Error::Unauthorized => f.write_str("Paperless-ngx refused the token. Check that it is correct and has not been deleted."),
            Error::Forbidden => f.write_str("Paperless-ngx says the token may not do this. Check the permissions of its user."),
            Error::NotFound => f.write_str("Paperless-ngx does not have this document (any more), or the address is wrong."),
            Error::Unsupported => f.write_str("This Paperless-ngx is not supported (Shale needs version 3.x, API version 10)."),
            Error::TooLarge => f.write_str("Paperless-ngx refuses a file this large."),
            Error::Throttled => f.write_str("Paperless-ngx is asking Shale to slow down. Try again in a minute."),
            Error::Server(code) => write!(f, "Paperless-ngx has a problem of its own (status {code}). Try again later."),
            Error::Status { code, message } if message.is_empty() => write!(f, "Paperless-ngx answered with status {code}."),
            Error::Status { code, message } => write!(f, "Paperless-ngx answered with status {code}: {message}"),
            Error::Parse(m) => write!(f, "The answer does not look like Paperless-ngx's ({m}). Check the address."),
        }
    }
}

/// The address Shale sends a token to: https, or http on this computer; no user name; no trailing slash.
pub(crate) fn clean_base(url: &str) -> Result<String, Error> {
    let url = url.trim().trim_end_matches('/');
    http_curl::check_url(url).map_err(Error::Setup)?;
    if url.contains(['?', '#']) {
        return Err(Error::Setup("the address of the Paperless server must not hold a query or a fragment".into()));
    }
    Ok(url.to_string())
}

/// A text for a query string: everything but the unreserved characters in `%XX`.
pub(crate) fn encode(s: &str) -> String {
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

/// What a request can carry besides its headers.
pub(crate) enum Body {
    None,
    /// a multipart form with the file of the upload and these text fields
    Form {
        path: std::path::PathBuf,
        mime: String,
        fields: Vec<(String, String)>,
    },
}

/// A successful answer.
pub(crate) struct Reply {
    pub(crate) body: Vec<u8>,
}

/// The kinds of names the server lists (the completion shows them, the details form picks from them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Names {
    Correspondents,
    DocumentTypes,
    Tags,
    /// the users of the server, for the owner of an upload (DMS-049)
    Users,
}

impl Names {
    fn path(self) -> &'static str {
        match self {
            Names::Correspondents => "correspondents",
            Names::DocumentTypes => "document_types",
            Names::Tags => "tags",
            Names::Users => "users",
        }
    }

    /// The field that holds the name: a user has a `username`.
    fn field(self) -> &'static str {
        match self {
            Names::Users => "username",
            Names::Correspondents | Names::DocumentTypes | Names::Tags => "name",
        }
    }
}

/// A client of one Paperless-ngx server.
pub(crate) struct Client {
    base: String,
    token: Secret,
    /// the folder of the private temporary files (DMS-016, DMS-019); none: the private folder of Shale's own
    pub(crate) temp: Option<PathBuf>,
    /// set by the first 406: nothing more is sent (DMS-013)
    unsupported: AtomicBool,
    pause: Arc<dyn Fn(Duration) + Send + Sync>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // DMS-011: the token never shows
        f.debug_struct("Client").field("base", &"…").field("token", &"…").finish()
    }
}

impl Client {
    /// A client for `base` (https, or http on this computer) with a user token.
    pub(crate) fn new(base: &str, token: Secret) -> Result<Client, Error> {
        let base = clean_base(base)?;
        if token.expose().trim().is_empty() || token.expose().chars().any(char::is_control) {
            return Err(Error::Setup("the token is empty or holds a control character".into()));
        }
        Ok(Client { base, token, temp: None, unsupported: AtomicBool::new(false), pause: Arc::new(std::thread::sleep) })
    }

    /// The folder of the private temporary files of downloads and uploads.
    #[cfg(test)]
    pub(crate) fn with_temp(mut self, temp: PathBuf) -> Client {
        self.temp = Some(temp);
        self
    }

    /// Tests: a client that records its waits instead of sleeping.
    #[cfg(all(test, unix))]
    pub(crate) fn with_pause(mut self, pause: impl Fn(Duration) + Send + Sync + 'static) -> Client {
        self.pause = Arc::new(pause);
        self
    }

    pub(crate) fn wait(&self, d: Duration) {
        (self.pause)(d);
    }

    /// How long to wait before try number `attempt` + 1: `Retry-After` when the server named one, else 1 s, 2 s, 4 s ….
    fn delay(attempt: u32, retry_after: Option<&str>) -> Duration {
        match retry_after.and_then(|r| r.trim().parse::<u64>().ok()) {
            Some(secs) => Duration::from_secs(secs.min(MAX_RETRY_AFTER)),
            None => Duration::from_secs((1u64 << attempt.min(10)).min(MAX_BACKOFF)),
        }
    }

    /// One request. 429, 5xx and network errors are tried again up to `retries` times with `Retry-After` honoured; a
    /// request that sent a body is never retried (`retries` is 0 for it, DMS-022). A 406 ends this client's calls (DMS-013).
    pub(crate) fn request(&self, method: &str, path: &str, body: &Body, retries: u32, max_bytes: u64) -> Result<Reply, Error> {
        if self.unsupported.load(Ordering::SeqCst) {
            return Err(Error::Unsupported);
        }
        let url = format!("{}{path}", self.base);
        let auth = Zeroizing::new(format!("Authorization: Token {}", self.token.expose()));
        let headers = [auth.as_str(), ACCEPT, "User-Agent: Shale"];
        let acct = http_curl::Account { url: self.base.clone(), username: String::new(), password: Secret::default() };
        // the server is the one in the vault's settings (SEC-065); a redirect elsewhere is a question for the person (SEC-066)
        let grant = http_curl::server_grant("Paperless server", &self.base).map_err(Error::Setup)?;
        let mut attempt = 0;
        loop {
            let answer = match body {
                Body::None => http_curl::request_bytes_granted(method, &url, &headers, "", &acct, max_bytes, &grant),
                Body::Form { path, mime, fields } => {
                    let refs: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                    http_curl::request_upload_granted(method, &url, &headers, http_curl::Upload::Form { field: "document", path, mime, fields: &refs }, &acct, max_bytes, &grant)
                }
            }
            .map_err(String::from);
            let retry_after = match &answer {
                Ok(r) if r.status == 429 || r.status >= 500 => Some(r.retry_after.clone()),
                Err(e) if transient(e) => Some(None),
                _ => None,
            };
            if let (Some(retry_after), true) = (&retry_after, attempt < retries) {
                self.wait(Client::delay(attempt, retry_after.as_deref()));
                attempt += 1;
                continue;
            }
            let r = answer.map_err(Error::Network)?;
            return match r.status {
                200..=299 => Ok(Reply { body: r.body }),
                401 => Err(Error::Unauthorized),
                403 => Err(Error::Forbidden),
                404 => Err(Error::NotFound),
                406 => {
                    self.unsupported.store(true, Ordering::SeqCst);
                    Err(Error::Unsupported)
                }
                413 => Err(Error::TooLarge),
                429 => Err(Error::Throttled),
                500..=599 => Err(Error::Server(r.status)),
                code => Err(Error::Status { code, message: server_words(&r.body) }),
            };
        }
    }

    fn get_json(&self, path: &str) -> Result<Value, Error> {
        let r = self.request("GET", path, &Body::None, MAX_RETRIES, MAX_JSON_BYTES)?;
        serde_json::from_slice(&r.body).map_err(|_| Error::Parse("not JSON".into()))
    }

    /// The version check of a session (DMS-013): a one-document list with `version=10` (the API root redirects to the
    /// schema, measured on 3.5.1). A 406 means this server is not 3.x and every later call of this client fails at once
    /// with the same words.
    pub(crate) fn check_version(&self) -> Result<u64, Error> {
        let v = self.get_json("/api/documents/?page_size=1&fields=id")?;
        match (v["count"].as_u64(), v["results"].is_array()) {
            (Some(n), true) => Ok(n),
            _ => Err(Error::Parse("no document list".into())),
        }
    }

    /// Test connection (DMS-028): the version check, how many documents the token may read, and who the token's user is (the
    /// user is optional: a server that does not say, or a token that may not ask, still passes).
    pub(crate) fn check(&self) -> Result<super::settings::Checked, Error> {
        let documents = self.check_version()?;
        let user = self.get_json("/api/ui_settings/").ok().and_then(|u| u["user"]["username"].as_str().map(crate::remote_text::plain_name)).unwrap_or_default();
        Ok(super::settings::Checked { user, documents })
    }

    /// One page (from 1) of the title search (DMS-014, DMS-065): the field list and nothing else, the words percent-encoded as one
    /// value. A later page that is not there (any more) is the end of the list and not an error. `filter`: parameters of the
    /// document list, ids only (DMS-068), or none. Without words the filter alone is asked: a blank title search would find
    /// nothing.
    pub(crate) fn search(&self, filter: &str, words: &str, page: u32) -> Result<Page<Hit>, Error> {
        let title = if words.trim().is_empty() { String::new() } else { format!("title_search={}&", encode(words)) };
        self.documents(&title, filter, page)
    }

    /// One page (from 1) of the full search of the server (DMS-070): titles, texts and Paperless' query syntax, the whole query
    /// percent-encoded as one value. Fields and paging are those of [`Client::search`].
    pub(crate) fn search_full(&self, query: &str, page: u32) -> Result<Page<Hit>, Error> {
        self.documents(&format!("query={}&", encode(query)), "", page)
    }

    /// One page of the document list: `what` is the search parameter with its `&`, or empty.
    fn documents(&self, what: &str, filter: &str, page: u32) -> Result<Page<Hit>, Error> {
        let number = if page > 1 { format!("&page={page}") } else { String::new() };
        let path = format!("/api/documents/?{what}fields=id,title,created,correspondent,document_type,tags&page_size={PAGE}{number}{filter}");
        let v = match self.get_json(&path) {
            Err(Error::NotFound) if page > 1 => return Ok(Page { items: Vec::new(), more: false }),
            other => other?,
        };
        let results = v["results"].as_array().ok_or_else(|| Error::Parse("no result list".into()))?;
        // (only the page number is used of `next`: its address is the server's and is never followed)
        Ok(Page { items: results.iter().filter_map(hit_of).take(PAGE).collect(), more: v["next"].is_string() && !results.is_empty() })
    }

    /// One document by its id, with the fields of the search and nothing else (DMS-059): the preview of a link reads it.
    pub(crate) fn document(&self, id: u64) -> Result<Hit, Error> {
        let v = self.get_json(&format!("/api/documents/{id}/?fields=id,title,created,correspondent,document_type,tags"))?;
        hit_of(&v).ok_or_else(|| Error::Parse("no document".into()))
    }

    /// The names of correspondents, document types or tags by id: every page of 1000 (`fields=id,name`, DMS-066).
    pub(crate) fn names(&self, kind: Names) -> Result<BTreeMap<u64, String>, Error> {
        let field = kind.field();
        let mut names = BTreeMap::new();
        for page in 1..=MAX_NAME_PAGES {
            let number = if page > 1 { format!("&page={page}") } else { String::new() };
            let v = match self.get_json(&format!("/api/{}/?page_size=1000&fields=id,{field}{number}", kind.path())) {
                Err(Error::NotFound) if page > 1 => return Ok(names),
                other => other?,
            };
            let results = v["results"].as_array().ok_or_else(|| Error::Parse("no result list".into()))?;
            let before = names.len();
            names.extend(results.iter().filter_map(|r| Some((id_of(&r["id"])?, crate::remote_text::plain_name(r[field].as_str()?)))));
            if !v["next"].is_string() || names.len() == before {
                return Ok(names);
            }
        }
        Err(Error::Parse("a list that does not end".into()))
    }

    /// The document with this checksum, if the server has one (DMS-020). The checksum must be 64 hex digits.
    pub(crate) fn find_by_checksum(&self, sha256: &str) -> Result<Option<(u64, String)>, Error> {
        if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::Refused("that is not a SHA-256 checksum".into()));
        }
        let v = self.get_json(&format!("/api/documents/?checksum__iexact={sha256}&fields=id,title&page_size=1"))?;
        let results = v["results"].as_array().ok_or_else(|| Error::Parse("no result list".into()))?;
        Ok(results.first().and_then(|r| Some((id_of(&r["id"])?, crate::remote_text::plain_name(r["title"].as_str().unwrap_or(""))))))
    }
}

/// An id from an answer: a positive whole number that is not absurd.
pub(crate) fn id_of(v: &Value) -> Option<u64> {
    v.as_u64().filter(|n| (1..=MAX_ID).contains(n))
}

fn hit_of(v: &Value) -> Option<Hit> {
    let id = id_of(&v["id"])?;
    let created = v["created"].as_str().unwrap_or("");
    // `2026-11-28` or `2026-11-28T10:00:00+01:00`: the date only, and only when it is one
    let created = created.get(..10).filter(|d| d.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })).unwrap_or("").to_string();
    Some(Hit {
        id,
        title: crate::remote_text::plain_name(v["title"].as_str().unwrap_or("")),
        created,
        correspondent: id_of(&v["correspondent"]),
        document_type: id_of(&v["document_type"]),
        tags: v["tags"].as_array().map(|a| a.iter().filter_map(id_of).collect()).unwrap_or_default(),
    })
}

/// A network error that another try may fix; a refusal of the address, a redirect to another server or a
/// too big answer will not change.
fn transient(e: &str) -> bool {
    !(e.contains("bigger than")
        || e.contains("not allowed")
        || e.contains("does not send")
        || e.contains("list of servers")
        || e.contains("may not connect")
        || e.contains("refusing")
        || e.contains("certificate")
        || e.contains("bad request method"))
}

/// The server's own words of an error answer (`{"detail": …}`) as one plain line, at most 200 characters.
fn server_words(body: &[u8]) -> String {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let text = v["detail"].as_str().or_else(|| v["error"].as_str()).unwrap_or("");
    crate::remote_text::plain_name(text).chars().take(200).collect()
}
