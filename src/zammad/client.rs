//! The Zammad REST client (ADR-0054 §1): read requests only, through the host's connection service
//! (`connect::http`, EXT-042, EXT-060) over the same `curl` chokepoint as CalDAV and the social accounts
//! (https only, limited redirects, size limits, a timeout; the token is added there as
//! `Authorization: Token token=…` on curl's standard input, never on the command line, and only for this server). The facts it relies on were measured on Zammad 7.2.2 (`docs/zammad-api-findings.md`).

use crate::connect::http::HttpRequest;
use crate::connect::{self, ConnectAccount, Credentials, Grant};
use crate::http_curl;
use crate::secret::Secret;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

/// The biggest JSON answer read (a page of 100 expanded tickets is far below).
const MAX_JSON_BYTES: u64 = 30_000_000;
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
pub(crate) enum Method {
    Get,
}

impl Method {
    /// Every method the client can send (ZAM-004: the test that lists them).
    #[cfg(test)]
    pub(crate) const ALL: [Method; 1] = [Method::Get];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
        }
    }
}

/// Why a request did not give an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Error {
    /// the address is not one Shale sends a token to, or the token is empty
    Setup(String),
    /// the server refused the token (401)
    Unauthorized,
    /// 404 or 403 on a ticket: deleted, or the token may not read it any more (indistinguishable, findings §4)
    Removed,
    /// any other status the server answered with (after the retries), with Zammad's own words
    Status { code: u16, message: String },
    /// no answer: not reachable, a certificate that is not trusted, a timeout (in words)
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

/// The address Shale sends a token to: https, or http on this computer; no user name; no trailing slash.
fn clean_base(url: &str) -> Result<String, Error> {
    let url = url.trim().trim_end_matches('/');
    http_curl::check_url(url).map_err(Error::Setup)?;
    if url.contains(['?', '#']) {
        return Err(Error::Setup("the address of the Zammad server must not hold a query or a fragment".into()));
    }
    Ok(url.to_string())
}

/// A text for a query string or a path part: everything but the unreserved characters in `%XX`.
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

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The seconds since 1970 of an HTTP `Date` header (`Sat, 28 Nov 2026 17:28:00 GMT`).
pub(crate) fn parse_http_date(s: &str) -> Option<i64> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    let [_, day, month, year, time, zone] = parts[..] else { return None };
    if zone != "GMT" && zone != "UTC" {
        return None;
    }
    let (day, year): (u32, i32) = (day.parse().ok()?, year.parse().ok()?);
    let month = MONTHS.iter().position(|m| m.eq_ignore_ascii_case(month))? as u32 + 1;
    let mut t = time.split(':').map(|p| p.parse::<i64>().ok());
    let (h, m, sec) = (t.next()??, t.next()??, t.next()??);
    if t.next().is_some() || !(1..=31).contains(&day) || !(0..24).contains(&h) || !(0..60).contains(&m) || !(0..61).contains(&sec) {
        return None;
    }
    Some(crate::time::days_from_civil(year, month, day) * 86_400 + h * 3600 + m * 60 + sec)
}

/// The seconds since 1970 as `2026-11-28T17:28:00Z`, the form the range query takes (findings §3).
pub(crate) fn iso_utc(secs: i64) -> String {
    let (y, m, d) = crate::time::civil_from_days(secs.div_euclid(86_400));
    let rest = secs.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// The seconds since 1970 of a timestamp as Zammad writes it (`2026-11-28T17:28:00.000Z`).
pub(crate) fn parse_iso_utc(s: &str) -> Option<i64> {
    let (date, time) = s.trim().strip_suffix('Z')?.split_once('T')?;
    let day = crate::time::parse_ymd(date)?;
    let mut t = time.split(':');
    let (h, m): (i64, i64) = (t.next()?.parse().ok()?, t.next()?.parse().ok()?);
    let sec: i64 = t.next()?.split('.').next()?.parse().ok()?;
    ((0..24).contains(&h) && (0..60).contains(&m) && (0..61).contains(&sec)).then_some(day * 86_400 + h * 3600 + m * 60 + sec)
}

/// A ticket as the search and `tickets/{id}?expand=true` give it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Ticket {
    pub(crate) id: u64,
    pub(crate) number: String,
    pub(crate) title: String,
    /// the name of the state (`open`, `closed`, `merged`)
    pub(crate) state: String,
    pub(crate) updated_at: String,
    /// the tags: not part of a ticket, one more request each (`Client::fill_tags`)
    pub(crate) tags: Vec<String>,
    /// everything the server sent
    pub(crate) raw: Value,
}

impl Ticket {
    fn from_value(v: &Value) -> Result<Ticket, Error> {
        let id = v["id"].as_u64().ok_or_else(|| Error::Parse("a ticket without an id".into()))?;
        let text = |k: &str| match &v[k] {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => String::new(),
        };
        Ok(Ticket { id, number: text("number"), title: text("title"), state: text("state"), updated_at: text("updated_at"), tags: Vec::new(), raw: v.clone() })
    }

    /// Merged into another ticket (its articles moved there, findings §4). The marks of a vanished or
    /// merged ticket are a later phase (ZAM-042, ZAM-043); until then only the tests use this.
    #[cfg(test)]
    pub(crate) fn is_merged(&self) -> bool {
        self.state == "merged"
    }
}

/// A ticket and, when it was merged, the ticket it was merged into (a later phase uses it, see `is_merged`).
#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Fetched {
    pub(crate) ticket: Ticket,
    /// the `parent` link of a merged ticket; None when it is not merged or the token may not read links
    pub(crate) merged_into: Option<u64>,
}

/// One file of an article.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Attachment {
    pub(crate) id: u64,
    pub(crate) filename: String,
    pub(crate) size: u64,
    /// an image of the text (a pasted picture, a signature logo): it has a `Content-ID` or is `inline` (findings §6)
    pub(crate) inline: bool,
    /// the `Content-ID` of its preferences without the `<>`; empty when it has none: an `<img src="cid:…">` of the body names it (ZAM-058)
    pub(crate) content_id: String,
    /// the `Mime-Type` of its preferences, lower case; empty when the server did not say
    pub(crate) mime: String,
}

/// One article (a message of the ticket).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Article {
    pub(crate) id: u64,
    pub(crate) sender: String,
    /// `email`, `phone`, `note`, `web`, `sms`, `chat` …
    pub(crate) kind: String,
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) cc: String,
    pub(crate) subject: String,
    /// the login of the author as `expand=true` gives it
    pub(crate) created_by: String,
    /// the Zammad user who wrote it (`created_by_id`); the system user is 1 (ZAM-061)
    pub(crate) created_by_id: Option<u64>,
    pub(crate) internal: bool,
    pub(crate) content_type: String,
    pub(crate) body: String,
    pub(crate) created_at: String,
    pub(crate) attachments: Vec<Attachment>,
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

    /// The body as Markdown (ZAM-024); the pictures of the text are put where their `<img>` is (ZAM-058).
    pub(crate) fn markdown(&self, inline: &[super::body::Inline]) -> super::body::Body {
        super::body::body_to_markdown(&self.body, &self.content_type, inline)
    }
}

/// The user of the token (`users/me`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Me {
    pub(crate) id: u64,
    pub(crate) login: String,
    pub(crate) name: String,
    pub(crate) roles: Vec<String>,
}

impl Me {
    /// Whether the roles let the token read tickets as an agent (the token's own permissions are not readable with it).
    pub(crate) fn can_read_tickets(&self) -> bool {
        self.roles.iter().any(|r| r == "Agent" || r == "Admin")
    }
}

/// The tickets of a search, and the server's clock at the start of it.
#[derive(Debug, PartialEq)]
pub(crate) struct Searched {
    pub(crate) tickets: Vec<Ticket>,
    /// the `Date` header of the first answer, in seconds since 1970: the start of the run is the sync point (findings §3)
    pub(crate) server_time: Option<i64>,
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

/// The client of one Zammad account.
#[derive(Clone)]
pub(crate) struct Client {
    base: String,
    token: Secret,
    /// how the client waits between two tries (tests do not wait)
    pause: Arc<dyn Fn(Duration) + Send + Sync>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("base", &self.base).field("token", &http_curl::redacted(self.token.expose())).finish()
    }
}

impl Client {
    /// The server's address (what a saved file's download mark names, SEC-091).
    pub(crate) fn base(&self) -> &str {
        &self.base
    }

    /// A client for `base` (https, or http on this computer) with a user token.
    pub(crate) fn new(base: &str, token: Secret) -> Result<Client, Error> {
        let base = clean_base(base)?;
        if token.expose().trim().is_empty() || token.expose().chars().any(char::is_control) {
            return Err(Error::Setup("the token is empty or holds a control character".into()));
        }
        Ok(Client { base, token, pause: Arc::new(std::thread::sleep) })
    }

    /// The client of a saved account: its token from the keyring, else the one kept for this run, else the settings file's (ZAM-003).
    pub(crate) fn for_account(base: &str, account: &str, token_in_file: &Secret) -> Result<Client, Error> {
        let base = clean_base(base)?;
        Client::new(&base, crate::secrets::zammad_secret(&base, account, token_in_file))
    }

    /// Tests: a client that records its waits instead of sleeping.
    #[cfg(test)]
    pub(crate) fn with_pause(mut self, pause: impl Fn(Duration) + Send + Sync + 'static) -> Client {
        self.pause = Arc::new(pause);
        self
    }

    /// How long to wait before try number `attempt` + 1: `Retry-After` when the server named one, else 1 s, 2 s, 4 s ….
    fn delay(attempt: u32, retry_after: Option<&str>) -> Duration {
        match retry_after.and_then(|r| r.trim().parse::<u64>().ok()) {
            Some(secs) => Duration::from_secs(secs.min(MAX_RETRY_AFTER)),
            None => Duration::from_secs((1u64 << attempt.min(10)).min(MAX_BACKOFF)),
        }
    }

    /// One read request with the retries of ZAM-006: 429, 5xx and network errors are tried again
    /// up to `retries` times, with `Retry-After` honoured.
    fn get_with(&self, path: &str, retries: u32, max_bytes: u64) -> Result<Reply, Error> {
        let url = format!("{}{path}", self.base);
        // the host's connection service (EXT-042, EXT-060) adds `Authorization: Token token=…` for this server only
        let account = ConnectAccount { grant: Grant::new().own_url(&self.base).map_err(Error::Setup)?, credentials: Credentials::token(self.token.expose()) };
        let req = HttpRequest::new(Method::Get.as_str(), &url).header("Accept", "application/json").header("User-Agent", "Shale").max_bytes(max_bytes);
        let mut attempt = 0;
        loop {
            let answer = connect::http::request(&account, &req);
            let retry_after = match &answer {
                Ok(r) if r.status == 429 || r.status >= 500 => Some(r.header("Retry-After").map(str::to_string)),
                Err(e) if transient(e) => Some(None),
                _ => None,
            };
            if let (Some(retry_after), true) = (&retry_after, attempt < retries) {
                (self.pause)(Client::delay(attempt, retry_after.as_deref()));
                attempt += 1;
                continue;
            }
            let r = answer.map_err(Error::Network)?;
            return match r.status {
                200..=299 => Ok(Reply { server_time: r.header("Date").and_then(parse_http_date), body: r.body }),
                401 => Err(Error::Unauthorized),
                code => Err(Error::Status { code, message: zammad_words(&r.body) }),
            };
        }
    }

    fn get(&self, path: &str) -> Result<Reply, Error> {
        self.get_with(path, MAX_RETRIES, MAX_JSON_BYTES)
    }

    fn get_json(&self, path: &str) -> Result<(Value, Option<i64>), Error> {
        let r = self.get(path)?;
        let v = serde_json::from_slice(&r.body).map_err(|_| Error::Parse("not JSON".into()))?;
        Ok((v, r.server_time))
    }

    /// The check of the account: the user of the token (ZAM-002).
    pub(crate) fn me(&self) -> Result<Me, Error> {
        let (v, _) = self.get_json("/api/v1/users/me?expand=true")?;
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
    pub(crate) fn search_page(&self, query: &str, page: usize, per_page: usize) -> Result<Searched, Error> {
        let (v, server_time) = self.get_json(&Client::search_path(query, &format!("&page={page}&per_page={per_page}")))?;
        Ok(Searched { tickets: tickets_of(&v)?, server_time })
    }

    /// All tickets of a query, page after page by ascending id. A page without a new ticket ends it (a
    /// server that ignores `page` would repeat the first one for ever), so does an empty page; a
    /// page shorter than asked does not (the server may cap `per_page`).
    pub(crate) fn search_all(&self, query: &str, per_page: usize) -> Result<Searched, Error> {
        let mut seen = HashSet::new();
        let mut tickets = Vec::new();
        let mut server_time = None;
        for page in 1..=MAX_PAGES {
            let got = self.search_page(query, page, per_page)?;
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
    pub(crate) fn search_first(&self, query: &str, n: usize) -> Result<Vec<Ticket>, Error> {
        let (v, _) = self.get_json(&Client::search_path(query, &format!("&limit={n}")))?;
        let mut tickets = tickets_of(&v)?;
        tickets.truncate(n);
        Ok(tickets)
    }

    /// How many tickets a query finds (`only_total_count`, measured: `{"total_count": N}`).
    pub(crate) fn count(&self, query: &str) -> Result<u64, Error> {
        let (v, _) = self.get_json(&format!("/api/v1/tickets/search?query={}&only_total_count=true", encode(query)))?;
        v["total_count"].as_u64().ok_or_else(|| Error::Parse("no total_count".into()))
    }

    /// Whether the server searches with its full syntax (an index): a probe with the range query of the
    /// incremental sync. A server that refuses it only has the plain database search (ZAM-019, untested on a real one).
    pub(crate) fn has_search_index(&self) -> Result<bool, Error> {
        let path = Client::search_path(&super::query::since("*", 946_684_800), "&limit=1");
        match self.get_with(&path, 0, MAX_JSON_BYTES) {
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

    /// A ticket by id, with the ticket it was merged into when it is merged (the check of a ticket that
    /// a run no longer finds, ZAM-042: a later phase).
    #[cfg(test)]
    pub(crate) fn fetch(&self, id: u64) -> Result<Fetched, Error> {
        let (v, _) = Client::or_removed(self.get_json(&format!("/api/v1/tickets/{id}?expand=true")))?;
        let ticket = Ticket::from_value(&v)?;
        let merged_into = if ticket.is_merged() { self.merged_into(id)? } else { None };
        Ok(Fetched { ticket, merged_into })
    }

    /// The target of a merge: the `parent` link of the merged ticket. A token that may not read links gives None.
    #[cfg(test)]
    fn merged_into(&self, id: u64) -> Result<Option<u64>, Error> {
        let v = match self.get_json(&format!("/api/v1/links?link_object=Ticket&link_object_value={id}")) {
            Ok((v, _)) => v,
            Err(Error::Status { code: 403 | 404, .. }) => return Ok(None),
            Err(e) => return Err(e),
        };
        let links = v.as_array().or_else(|| v["links"].as_array()).cloned().unwrap_or_default();
        Ok(links.iter().find(|l| l["link_type"] == "parent" && l["link_object"] == "Ticket").and_then(|l| l["link_object_value"].as_u64().or_else(|| l["link_object_value"].as_str().and_then(|s| s.parse().ok()))))
    }

    /// The tags of a ticket: not part of the ticket, one request each (findings §6).
    pub(crate) fn tags(&self, ticket: u64) -> Result<Vec<String>, Error> {
        // (a 403 here is not mapped to "removed": the ticket itself was read before, and a token can lack the right to read tags, ZAM-008)
        let (v, _) = self.get_json(&format!("/api/v1/tags?object=Ticket&o_id={ticket}"))?;
        let list = v.as_array().or_else(|| v["tags"].as_array()).ok_or_else(|| Error::Parse("no tag list".into()))?;
        Ok(list.iter().filter_map(|t| t.as_str().map(str::to_string)).collect())
    }

    /// Put the tags into a ticket (the sync asks for the tags itself and keeps them apart from the ticket).
    #[cfg(test)]
    pub(crate) fn fill_tags(&self, ticket: &mut Ticket) -> Result<(), Error> {
        ticket.tags = self.tags(ticket.id)?;
        Ok(())
    }

    /// The articles of a ticket, oldest first.
    pub(crate) fn articles(&self, ticket: u64) -> Result<Vec<Article>, Error> {
        let (v, _) = Client::or_removed(self.get_json(&format!("/api/v1/ticket_articles/by_ticket/{ticket}?expand=true")))?;
        v.as_array().ok_or_else(|| Error::Parse("no article list".into()))?.iter().map(Article::from_value).collect()
    }

    /// A user (every user is readable for an agent, findings §1), expanded so that the roles and the organisation
    /// come with their names (ZAM-061). A token without the right gives `Status { code: 403 }`.
    pub(crate) fn user(&self, id: u64) -> Result<Value, Error> {
        Ok(self.get_json(&format!("/api/v1/users/{id}?expand=true"))?.0)
    }

    /// The users changed since `since` (UTC seconds), expanded, by the search with the range query of the incremental
    /// sync (`updated_at:[<time>Z TO *]`, ZAM-062). **Measured for tickets only** (findings section 3); for users it is
    /// the same query syntax of Zammad's search, but the findings did not try it, so a server that refuses it gives an
    /// error and the caller falls back to reading the contacts one by one (at most once a day).
    pub(crate) fn users_since(&self, since: i64, per_page: usize) -> Result<Vec<Value>, Error> {
        let query = format!("updated_at:[{} TO *]", iso_utc(since));
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for page in 1..=MAX_PAGES {
            let (v, _) = self.get_json(&format!("/api/v1/users/search?query={}&expand=true&per_page={per_page}&page={page}", encode(&query)))?;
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

    /// An organisation (the notes of the organisations are a later phase, ZAM-061).
    #[cfg(test)]
    pub(crate) fn organization(&self, id: u64) -> Result<Value, Error> {
        Ok(self.get_json(&format!("/api/v1/organizations/{id}"))?.0)
    }

    /// The bytes of an attachment, at most `max_bytes` (a bigger one is an error).
    pub(crate) fn attachment(&self, ticket: u64, article: u64, attachment: u64, max_bytes: u64) -> Result<Vec<u8>, Error> {
        Client::or_removed(self.get_with(&format!("/api/v1/ticket_attachment/{ticket}/{article}/{attachment}"), MAX_RETRIES, max_bytes)).map(|r| r.body)
    }
}

/// A network error that another try may fix; a refusal of the address, a redirect to another server or a
/// too big answer will not change.
fn transient(e: &str) -> bool {
    // a refusal of the grant or of a redirect (EXT-042, SEC-051) is the same on every try
    let refused = e.contains("may not connect") || e.contains("not on its list of servers");
    !(refused || e.contains("bigger than") || e.contains("not allowed") || e.contains("does not send") || e.contains("refusing") || e.contains("certificate") || e.contains("bad request method"))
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
