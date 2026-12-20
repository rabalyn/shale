//! The Zammad REST client (ADR-0054 §1): read requests only, and every one of them goes out as `http/request` to the host
//! (EXT-062, EXT-094): the host adds `Authorization: Token token=…` for this account's server alone and checks the address
//! against the account's grant, so the add-on never sees the token. The facts it relies on were measured on Zammad 7.2.2
//! (`docs/zammad-api-findings.md`).

use crate::clock::{iso_utc, parse_http_date};
use base64::Engine as _;
use serde_json::Value;
use sha2::{Digest, Sha256};
use shale_addon_sdk::host::Host;
use shale_source_protocol::{methods, Header, HttpChunk, HttpRead, HttpRequest, HttpResponse, LargeBody};
use std::collections::HashSet;
use std::time::Duration;

/// The biggest JSON answer read (a page of 100 expanded tickets is far below).
const MAX_JSON_BYTES: usize = 30_000_000;
/// Retries after the first try of a request (ZAM-006).
const MAX_RETRIES: u32 = 5;
/// The longest a `Retry-After` is obeyed, in seconds.
const MAX_RETRY_AFTER: u64 = 300;
/// The longest back-off without a `Retry-After`, in seconds.
const MAX_BACKOFF: u64 = 30;
/// More pages than this end a query (a guard against a server that never stops).
const MAX_PAGES: usize = 10_000;

/// The HTTP methods the client can send (ZAM-004): Shale never writes to Zammad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
}

impl Method {
    /// Every method the client can send (ZAM-004: the test that lists them).
    #[cfg(test)]
    pub(crate) const ALL: [Method; 1] = [Method::Get];

    pub fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
        }
    }
}

/// Why a request did not give an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// the address is not one Shale sends a token to
    Setup(String),
    /// the server refused the token (401)
    Unauthorized,
    /// 404 or 403 on a ticket: deleted, or the token may not read it any more (indistinguishable, findings §4)
    Removed,
    /// any other status the server answered with (after the retries), with Zammad's own words
    Status { code: u16, message: String },
    /// no answer: not reachable, a certificate that is not trusted, a timeout, a refusal of the host (in words)
    Network(String),
    /// an answer that is no Zammad answer
    Parse(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Setup(m) | Error::Network(m) => f.write_str(m),
            Error::Unauthorized => f.write_str("Zammad refused the token. Check that it is correct, not expired and has the permission ticket.agent."),
            Error::Removed => f.write_str("The ticket was deleted in Zammad or is no longer accessible."),
            Error::Status { code, message } if message.is_empty() => write!(f, "Zammad answered with status {code}."),
            Error::Status { code, message } => write!(f, "Zammad answered with status {code}: {message}"),
            Error::Parse(m) => write!(f, "The answer does not look like Zammad's ({m}). Check the address."),
        }
    }
}

/// What is wrong with an address the token would go to, in a sentence: https, or http on this computer; no user name.
fn check_url(url: &str) -> Result<(), String> {
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("the address must not hold a space or a control character".into());
    }
    let Some((scheme, rest)) = url.split_once("://") else { return Err("the address must start with https://".into()) };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return Err("the address must not hold a user name or a password".into());
    }
    let host = if authority.starts_with('[') { authority.split_inclusive(']').next().unwrap_or("") } else { authority.split(':').next().unwrap_or("") };
    if host.is_empty() {
        return Err("the address has no server name".into());
    }
    match scheme.to_ascii_lowercase().as_str() {
        "https" => Ok(()),
        "http" if host == "localhost" || host == "127.0.0.1" || host == "[::1]" || host.ends_with(".localhost") => Ok(()),
        "http" => Err("the address must be https (http only on this computer)".into()),
        _ => Err("the address must start with https://".into()),
    }
}

/// The address Shale sends a token to: no query, no fragment, no trailing slash.
fn clean_base(url: &str) -> Result<String, Error> {
    let url = url.trim().trim_end_matches('/');
    check_url(url).map_err(Error::Setup)?;
    if url.contains(['?', '#']) {
        return Err(Error::Setup("the address of the Zammad server must not hold a query or a fragment".into()));
    }
    Ok(url.to_string())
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

/// A ticket as the search and `tickets/{id}?expand=true` give it.
#[derive(Clone, Debug, PartialEq)]
pub struct Ticket {
    pub id: u64,
    pub number: String,
    pub title: String,
    /// the name of the state (`open`, `closed`, `merged`)
    pub state: String,
    pub updated_at: String,
    /// everything the server sent
    pub raw: Value,
}

impl Ticket {
    fn from_value(v: &Value) -> Result<Ticket, Error> {
        let id = v["id"].as_u64().ok_or_else(|| Error::Parse("a ticket without an id".into()))?;
        let text = |k: &str| match &v[k] {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => String::new(),
        };
        Ok(Ticket { id, number: text("number"), title: text("title"), state: text("state"), updated_at: text("updated_at"), raw: v.clone() })
    }
}

/// One file of an article.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub id: u64,
    pub filename: String,
    pub size: u64,
    /// an image of the text (a pasted picture, a signature logo): it has a `Content-ID` or is `inline` (findings §6)
    pub inline: bool,
    /// the `Content-ID` of its preferences without the `<>`; empty when it has none: an `<img src="cid:…">` of the body names it (ZAM-058)
    pub content_id: String,
    /// the `Mime-Type` of its preferences, lower case; empty when the server did not say
    pub mime: String,
}

/// One article (a message of the ticket).
#[derive(Clone, Debug, PartialEq)]
pub struct Article {
    pub id: u64,
    pub sender: String,
    /// `email`, `phone`, `note`, `web`, `sms`, `chat` …
    pub kind: String,
    pub from: String,
    pub to: String,
    pub cc: String,
    pub subject: String,
    /// the login of the author as `expand=true` gives it
    pub created_by: String,
    /// the Zammad user who wrote it (`created_by_id`); the system user is 1 (ZAM-056, ZAM-061)
    pub created_by_id: Option<u64>,
    pub internal: bool,
    pub content_type: String,
    pub body: String,
    pub created_at: String,
    pub attachments: Vec<Attachment>,
}

impl Article {
    fn from_value(v: &Value) -> Result<Article, Error> {
        let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let attachments = v["attachments"].as_array().map_or_else(Vec::new, |a| {
            a.iter()
                .filter_map(|x| {
                    let size = x["size"].as_u64().or_else(|| x["size"].as_str().and_then(|s| s.parse().ok())).unwrap_or(0);
                    let pref = |k: &str| x["preferences"][k].as_str().unwrap_or("").trim().to_string();
                    let content_id = pref("Content-ID").trim_matches(['<', '>']).trim().to_string();
                    let inline = !content_id.is_empty() || pref("Content-Disposition").eq_ignore_ascii_case("inline");
                    Some(Attachment { id: x["id"].as_u64()?, filename: x["filename"].as_str().unwrap_or("").to_string(), size, inline, content_id, mime: pref("Mime-Type").to_ascii_lowercase() })
                })
                .collect()
        });
        Ok(Article {
            id: v["id"].as_u64().ok_or_else(|| Error::Parse("an article without an id".into()))?,
            sender: text("sender"),
            kind: text("type"),
            from: text("from"),
            to: text("to"),
            cc: text("cc"),
            subject: text("subject"),
            created_by: text("created_by"),
            created_by_id: v["created_by_id"].as_u64(),
            internal: v["internal"].as_bool().unwrap_or(false),
            content_type: text("content_type"),
            body: text("body"),
            created_at: text("created_at"),
            attachments,
        })
    }
}

/// The user of the token (`users/me`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Me {
    pub id: u64,
    pub login: String,
    pub name: String,
    pub roles: Vec<String>,
}

impl Me {
    /// Whether the roles let the token read tickets as an agent (the token's own permissions are not readable with it).
    pub fn can_read_tickets(&self) -> bool {
        self.roles.iter().any(|r| r == "Agent" || r == "Admin")
    }
}

/// The tickets of a search, and the server's clock at the start of it.
#[derive(Debug, PartialEq)]
pub struct Searched {
    pub tickets: Vec<Ticket>,
    /// the `Date` header of the first answer, in seconds since 1970: the start of the run is the sync point (findings §3)
    pub server_time: Option<i64>,
}

/// The tickets of one answer of `tickets/search`: a list of tickets (`expand=true`), or `{tickets: [ids], assets: …}`.
fn tickets_of(v: &Value) -> Result<Vec<Ticket>, Error> {
    let list = match v {
        Value::Array(a) => a.as_slice(),
        Value::Object(o) => match o.get("tickets").or_else(|| o.get("records")).and_then(Value::as_array) {
            Some(a) => a.as_slice(),
            None => return Err(Error::Parse("no ticket list".into())),
        },
        _ => return Err(Error::Parse("no ticket list".into())),
    };
    list.iter()
        .filter_map(|item| match item {
            Value::Object(_) => Some(Ticket::from_value(item)),
            Value::Number(n) => {
                let id = n.as_u64()?;
                v["assets"]["Ticket"].get(id.to_string()).map(Ticket::from_value)
            }
            _ => None,
        })
        .collect()
}

#[derive(Debug)]
struct Reply {
    body: Vec<u8>,
    server_time: Option<i64>,
}

fn header<'a>(r: &'a HttpResponse, name: &str) -> Option<&'a str> {
    r.headers.iter().find(|h| h.name.eq_ignore_ascii_case(name)).map(|h| h.value.as_str())
}

/// The client of one Zammad account: the account's id (the host names the grant and the credentials by it) and the
/// address of its server.
#[derive(Clone, Debug)]
pub struct Client {
    account: String,
    base: String,
}

impl Client {
    /// A client for `base` (https, or http on this computer) of the account `account`.
    pub fn new(account: &str, base: &str) -> Result<Client, Error> {
        Ok(Client { account: account.to_string(), base: clean_base(base)? })
    }

    /// The address of the server, without a trailing slash.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// How long to wait before try number `attempt` + 1: `Retry-After` when the server named one, else 1 s, 2 s, 4 s ….
    fn delay(attempt: u32, retry_after: Option<&str>) -> Duration {
        match retry_after.and_then(|r| r.trim().parse::<u64>().ok()) {
            Some(secs) => Duration::from_secs(secs.min(MAX_RETRY_AFTER)),
            None => Duration::from_secs((1u64 << attempt.min(10)).min(MAX_BACKOFF)),
        }
    }

    /// The request for `path`, without credentials: the host adds them (EXT-094).
    pub(crate) fn http_request(&self, path: &str, accept: &str, to_blob: bool) -> HttpRequest {
        HttpRequest {
            account: self.account.clone(),
            method: Method::Get.as_str().into(),
            url: format!("{}{path}", self.base),
            headers: vec![Header { name: "Accept".into(), value: accept.into() }, Header { name: "User-Agent".into(), value: "Shale".into() }],
            body: None,
            follow: true,
            to_blob,
            from_input: None,
            from_output: None,
            tail_bytes: None,
        }
    }

    /// The request of a file of an article, for the host to run into its spool (EXT-101): lazy, when its section is new or changed.
    pub fn attachment_request(&self, ticket: u64, article: u64, attachment: u64) -> HttpRequest {
        self.http_request(&attachment_path(ticket, article, attachment), "*/*", true)
    }

    /// One read request with the retries of ZAM-006: 429, 5xx and network errors are tried again up to `retries` times,
    /// with `Retry-After` honoured.
    fn get_with(&self, host: &mut dyn Host, path: &str, retries: u32) -> Result<Reply, Error> {
        let request = serde_json::to_value(self.http_request(path, "application/json", false)).map_err(|e| Error::Setup(e.to_string()))?;
        let mut attempt = 0;
        loop {
            let answer = match host.call(methods::HTTP_REQUEST, request.clone()) {
                Ok(v) => serde_json::from_value::<HttpResponse>(v).map_err(|e| format!("the host's answer is not an HTTP answer ({e})")),
                Err(e) => Err(e.message),
            };
            let retry_after = match &answer {
                Ok(r) if r.status == 429 || r.status >= 500 => Some(header(r, "Retry-After").map(str::to_string)),
                Err(e) if transient(e) => Some(None),
                _ => None,
            };
            if let (Some(retry_after), true) = (&retry_after, attempt < retries) {
                host.wait(Client::delay(attempt, retry_after.as_deref()));
                attempt += 1;
                continue;
            }
            let r = answer.map_err(Error::Network)?;
            let body = match &r.large {
                Some(large) => read_large(host, large)?,
                None => base64::engine::general_purpose::STANDARD.decode(r.body_base64.as_bytes()).map_err(|_| Error::Parse("the body is not base64".into()))?,
            };
            if body.len() > MAX_JSON_BYTES {
                return Err(Error::Network("the answer is bigger than the limit".into()));
            }
            return match r.status {
                200..=299 => Ok(Reply { server_time: header(&r, "Date").and_then(parse_http_date), body }),
                401 => Err(Error::Unauthorized),
                code => Err(Error::Status { code, message: zammad_words(&body) }),
            };
        }
    }

    fn get_json(&self, host: &mut dyn Host, path: &str) -> Result<(Value, Option<i64>), Error> {
        let r = self.get_with(host, path, MAX_RETRIES)?;
        let v = serde_json::from_slice(&r.body).map_err(|_| Error::Parse("not JSON".into()))?;
        Ok((v, r.server_time))
    }

    /// The check of the account: the user of the token (ZAM-002).
    pub fn me(&self, host: &mut dyn Host) -> Result<Me, Error> {
        let (v, _) = self.get_json(host, "/api/v1/users/me?expand=true")?;
        let id = v["id"].as_u64().ok_or_else(|| Error::Parse("no user id".into()))?;
        let text = |k: &str| v[k].as_str().unwrap_or("").trim().to_string();
        let roles = v["roles"].as_array().map(|a| a.iter().filter_map(|r| r.as_str().map(str::to_string)).collect()).unwrap_or_default();
        let name = [text("firstname"), text("lastname")].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" ");
        Ok(Me { id, login: text("login"), name, roles })
    }

    fn search_path(query: &str, extra: &str) -> String {
        format!("/api/v1/tickets/search?query={}&expand=true&sort_by=id&order_by=asc{extra}", encode(query))
    }

    /// One page of a search in a stable order (`sort_by=id`, measured; `updated_at` skips and repeats under change).
    pub fn search_page(&self, host: &mut dyn Host, query: &str, page: usize, per_page: usize) -> Result<Searched, Error> {
        let (v, server_time) = self.get_json(host, &Client::search_path(query, &format!("&page={page}&per_page={per_page}")))?;
        Ok(Searched { tickets: tickets_of(&v)?, server_time })
    }

    /// All tickets of a query, page after page by ascending id. A page without a new ticket ends it (a
    /// server that ignores `page` would repeat the first one for ever), so does an empty page; a
    /// page shorter than asked does not (the server may cap `per_page`).
    pub fn search_all(&self, host: &mut dyn Host, query: &str, per_page: usize) -> Result<Searched, Error> {
        let mut seen = HashSet::new();
        let mut tickets = Vec::new();
        let mut server_time = None;
        for page in 1..=MAX_PAGES {
            let got = self.search_page(host, query, page, per_page)?;
            server_time = server_time.or(got.server_time);
            let before = tickets.len();
            for t in got.tickets {
                if seen.insert(t.id) {
                    tickets.push(t);
                }
            }
            if tickets.len() == before {
                break;
            }
        }
        Ok(Searched { tickets, server_time })
    }

    /// The first `n` tickets of a query.
    pub fn search_first(&self, host: &mut dyn Host, query: &str, n: usize) -> Result<Vec<Ticket>, Error> {
        let (v, _) = self.get_json(host, &Client::search_path(query, &format!("&limit={n}")))?;
        let mut tickets = tickets_of(&v)?;
        tickets.truncate(n);
        Ok(tickets)
    }

    /// How many tickets a query finds (`only_total_count`, measured: `{"total_count": N}`).
    pub fn count(&self, host: &mut dyn Host, query: &str) -> Result<u64, Error> {
        let (v, _) = self.get_json(host, &format!("/api/v1/tickets/search?query={}&only_total_count=true", encode(query)))?;
        v["total_count"].as_u64().ok_or_else(|| Error::Parse("no total_count".into()))
    }

    /// Whether the server searches with its full syntax (an index): a probe with the range query of the
    /// incremental sync. A server that refuses it only has the plain database search (ZAM-019, untested on a real one).
    pub fn has_search_index(&self, host: &mut dyn Host) -> Result<bool, Error> {
        let path = Client::search_path(&crate::query::since("*", 946_684_800), "&limit=1");
        match self.get_with(host, &path, 0) {
            Ok(_) => Ok(true),
            Err(Error::Status { code: 400 | 422 | 500 | 501 | 503, .. }) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// 404 and 403 of a ticket call are one answer (findings §4): removed or no longer accessible.
    fn or_removed<T>(r: Result<T, Error>) -> Result<T, Error> {
        match r {
            Err(Error::Status { code: 403 | 404, .. }) => Err(Error::Removed),
            r => r,
        }
    }

    /// A ticket by id (the retention reads the people of a ticket it has to anonymize, ZAM-048).
    pub fn ticket(&self, host: &mut dyn Host, id: u64) -> Result<Ticket, Error> {
        let (v, _) = Client::or_removed(self.get_json(host, &format!("/api/v1/tickets/{id}?expand=true")))?;
        Ticket::from_value(&v)
    }

    /// The states of the server with their type (`state_type_id`), for the type of a ticket's state (ZAM-059). Any agent token may read them.
    pub fn ticket_states(&self, host: &mut dyn Host) -> Result<Value, Error> {
        Ok(self.get_json(host, "/api/v1/ticket_states")?.0)
    }

    /// The tags of a ticket: not part of the ticket, one request each (findings §6).
    pub fn tags(&self, host: &mut dyn Host, ticket: u64) -> Result<Vec<String>, Error> {
        // (a 403 here is not mapped to "removed": the ticket itself was read before, and a token can lack the right to read tags, ZAM-008)
        let (v, _) = self.get_json(host, &format!("/api/v1/tags?object=Ticket&o_id={ticket}"))?;
        let list = v.as_array().or_else(|| v["tags"].as_array()).ok_or_else(|| Error::Parse("no tag list".into()))?;
        Ok(list.iter().filter_map(|t| t.as_str().map(str::to_string)).collect())
    }

    /// The articles of a ticket, oldest first.
    pub fn articles(&self, host: &mut dyn Host, ticket: u64) -> Result<Vec<Article>, Error> {
        let (v, _) = Client::or_removed(self.get_json(host, &format!("/api/v1/ticket_articles/by_ticket/{ticket}?expand=true")))?;
        v.as_array().ok_or_else(|| Error::Parse("no article list".into()))?.iter().map(Article::from_value).collect()
    }

    /// A user, with the names of the roles and of the organisation (`expand=true`, ZAM-061; every user is readable for an agent,
    /// findings §1). A token without the right gives `Status { code: 403 }`.
    pub fn user(&self, host: &mut dyn Host, id: u64) -> Result<Value, Error> {
        Ok(self.get_json(host, &format!("/api/v1/users/{id}?expand=true"))?.0)
    }

    /// The users changed since `since` (seconds since 1970) in one search, page after page: `users/search?query=updated_at:[<time> TO *]`
    /// (ZAM-062). **Measured for tickets only** (findings section 3); for users it is the same query syntax of Zammad's search, but the
    /// findings did not try it, so a server that refuses it gives an error and the caller falls back to reading the contacts one by one.
    pub fn users_since(&self, host: &mut dyn Host, since: i64, per_page: usize) -> Result<Vec<Value>, Error> {
        let query = format!("updated_at:[{} TO *]", iso_utc(since));
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for page in 1..=MAX_PAGES {
            let (v, _) = self.get_json(host, &format!("/api/v1/users/search?query={}&expand=true&per_page={per_page}&page={page}", encode(&query)))?;
            let list = v.as_array().ok_or_else(|| Error::Parse("no user list".into()))?;
            let before = out.len();
            for u in list {
                if u["id"].as_u64().is_some_and(|id| seen.insert(id)) {
                    out.push(u.clone());
                }
            }
            if out.len() == before || list.len() < per_page {
                break;
            }
        }
        Ok(out)
    }
}

/// A big answer the host kept (EXT-110): read from the start in the host's chunks until `eof`, then the size and the SHA-256 the host
/// announced are checked, so a body that is cut or changed on the way is an error and never half a list.
fn read_large(host: &mut dyn Host, large: &LargeBody) -> Result<Vec<u8>, Error> {
    if large.size > MAX_JSON_BYTES as u64 {
        return Err(Error::Network("the answer is bigger than the limit".into()));
    }
    let mut body: Vec<u8> = Vec::with_capacity(large.size as usize);
    loop {
        let params = serde_json::to_value(HttpRead { handle: large.handle, offset: body.len() as u64 }).map_err(|e| Error::Setup(e.to_string()))?;
        let value = host.call(methods::HTTP_READ, params).map_err(|e| Error::Network(e.message))?;
        let chunk: HttpChunk = serde_json::from_value(value).map_err(|e| Error::Network(format!("the host's answer is not a chunk ({e})")))?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(chunk.data_base64.as_bytes()).map_err(|_| Error::Parse("a chunk is not base64".into()))?;
        if bytes.is_empty() && !chunk.eof {
            return Err(Error::Network("the host sent an empty chunk before the end of the answer".into()));
        }
        body.extend_from_slice(&bytes);
        if body.len() as u64 > large.size {
            return Err(Error::Network("the answer is longer than the host said".into()));
        }
        if chunk.eof {
            break;
        }
    }
    let hash: String = Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect();
    if body.len() as u64 != large.size || hash != large.sha256 {
        return Err(Error::Network("the answer is not what the host announced (size or hash)".into()));
    }
    Ok(body)
}

/// The path of the download of an attachment.
pub fn attachment_path(ticket: u64, article: u64, attachment: u64) -> String {
    format!("/api/v1/ticket_attachment/{ticket}/{article}/{attachment}")
}

/// A network error that another try may fix; a refusal of the address, a redirect to another server or a
/// too big answer will not change.
fn transient(e: &str) -> bool {
    // a refusal of the grant or of a redirect (EXT-042, SEC-051) is the same on every try
    let refused = e.contains("may not connect") || e.contains("not on its list of servers");
    !(refused || e.contains("bigger than") || e.contains("not allowed") || e.contains("does not send") || e.contains("refusing") || e.contains("certificate") || e.contains("bad request method") || e.contains("not an HTTP answer"))
}

/// Zammad's own words of an error answer (`error_human`, else `error`), short and without line breaks.
fn zammad_words(body: &[u8]) -> String {
    let Ok(v) = serde_json::from_slice::<Value>(body) else { return String::new() };
    let text = v["error_human"].as_str().or_else(|| v["error"].as_str()).unwrap_or("");
    text.chars().filter(|c| !c.is_control()).take(200).collect()
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
