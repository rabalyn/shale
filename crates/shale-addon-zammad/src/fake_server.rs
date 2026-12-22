//! A pretend Zammad server (ZAM-086, EXT-109): the answers of the measured shapes of Zammad 7.2.2
//! (`docs/zammad-api-findings.md`), as a function of the `http/request` the add-on sends, so the fake host of the tests
//! (and the host-side suite, behind the `fake` feature) answers the add-on's requests from it without a socket. It checks the
//! token the way Zammad does, from the `Authorization` header that the real host adds (EXT-094): the search by `query`,
//! `page`, `per_page`, `sort_by=id&order_by=asc`, `limit`, `only_total_count`; `404` for a deleted ticket, `403` for one the
//! token may not read, `429` with `Retry-After`, a `Date` header on every answer, tags in their own call.
//!
//! The search understands only what the tests need: `*`, `tags:NAME`, `title:*WORD*`, `state.name:NAME`, each optionally
//! wrapped in `(…)` and followed by ` AND updated_at:[ISO TO *]`; a query starting with `BAD(` is refused with `422` like a
//! broken syntax.

use serde_json::{json, Value};
use shale_source_protocol::{Header, HttpRequest, HttpResponse};
use std::collections::{HashMap, HashSet};

/// The token the server accepts.
pub const TOKEN: &str = "tok-zammad-ok";

/// What the pretend server holds and how it misbehaves; the tests change it between the add-on's calls.
#[derive(Default)]
pub struct FakeZammad {
    pub tickets: Vec<Value>,
    pub tags: HashMap<u64, Vec<String>>,
    pub articles: HashMap<u64, Vec<Value>>,
    pub attachments: HashMap<(u64, u64, u64), Vec<u8>>,
    /// tickets that were deleted: `404`
    pub removed: HashSet<u64>,
    /// tickets the token may not read: `403`
    pub forbidden: HashSet<u64>,
    /// `users/{id}` answers `403`
    pub forbid_users: bool,
    /// the users the server knows (`users/{id}`); any other id answers a made-up person
    pub users: HashMap<u64, Value>,
    /// users that are gone: `users/{id}` answers `404`
    pub users_gone: HashSet<u64>,
    /// `users/search` answers `422` (a server that cannot take the range query, ZAM-062)
    pub users_search_refused: bool,
    pub forbid_tags: bool,
    /// what `ticket_states` answers with (200): Zammad's six states by default, any other JSON for a test (ZAM-059)
    pub states: Value,
    /// `ticket_states` answers this status instead (403, 500)
    pub states_status: Option<u16>,
    pub forbid_attachments: bool,
    /// tickets the search lists but whose articles and tags answer `404` (deleted just now)
    pub articles_gone: HashSet<u64>,
    /// the next this many answers are `429` (with `Retry-After` when set)
    pub throttle: u32,
    pub retry_after: Option<u64>,
    /// the next this many answers are `503`
    pub fail_503: u32,
    /// the search has no index: a range query is refused with `422`
    pub no_index: bool,
    /// the search takes a range query but does not apply it: every ticket of the query comes back (a server that ignores the range)
    pub ignore_range: bool,
    /// the search answers `{tickets: [ids], assets: {Ticket: {...}}}`
    pub assets_shape: bool,
    /// the search ignores `page` (always the first page)
    pub ignore_page: bool,
    /// the most tickets a page holds, whatever `per_page` says
    pub page_cap: Option<usize>,
    /// the `Date` header (empty: `Sat, 28 Nov 2026 17:28:00 GMT`)
    pub date: String,
    /// the server cannot be reached: the request itself fails
    pub unreachable: bool,
    /// `METHOD path?query` of every request, in order
    pub requests: Vec<String>,
    /// the `Authorization` header of every request (empty when there was none)
    pub auth_seen: Vec<String>,
}

impl FakeZammad {
    pub fn new() -> FakeZammad {
        FakeZammad { date: "Sat, 28 Nov 2026 17:28:00 GMT".into(), states: standard_states(), ..FakeZammad::default() }
    }

    /// A ticket as the server holds it (`updated_at` like `2026-11-28T17:00:00.000Z`).
    pub fn add_ticket(&mut self, id: u64, title: &str, state: &str, updated_at: &str, tags: &[&str]) {
        self.tickets.push(json!({"id": id, "number": format!("{}", 10000 + id), "title": title, "state": state, "group": "1st Level", "updated_at": updated_at, "article_count": 1}));
        self.tags.insert(id, tags.iter().map(|t| t.to_string()).collect());
    }

    pub fn add_article(&mut self, ticket: u64, article: Value) {
        self.articles.entry(ticket).or_default().push(article);
    }

    /// Answers one request as the server would; `Err` is a request that got no answer at all.
    pub fn handle(&mut self, request: &HttpRequest) -> Result<HttpResponse, String> {
        if self.unreachable {
            return Err("could not connect to the server".into());
        }
        let target = request.url.split_once("://").map_or(request.url.as_str(), |(_, rest)| rest.find('/').map_or("", |i| &rest[i..]));
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let auth = request.headers.iter().find(|h| h.name.eq_ignore_ascii_case("authorization")).map(|h| h.value.clone()).unwrap_or_default();
        self.requests.push(format!("{} {target}", request.method));
        self.auth_seen.push(auth.clone());
        let date = if self.date.is_empty() { "Sat, 28 Nov 2026 17:28:00 GMT".to_string() } else { self.date.clone() };
        let reply = self.answer(&request.method, path, query, &auth);
        let mut headers = vec![Header { name: "Date".into(), value: date }, Header { name: "Content-Type".into(), value: reply.ctype.into() }];
        headers.extend(reply.headers.into_iter().map(|(name, value)| Header { name, value }));
        use base64::Engine as _;
        Ok(HttpResponse { status: reply.status, headers, body_base64: base64::engine::general_purpose::STANDARD.encode(&reply.body), blob: None, large: None, tail_of: None })
    }

    /// The requests so far.
    pub fn requests(&self) -> &[String] {
        &self.requests
    }

    fn answer(&mut self, method: &str, path: &str, query: &str, auth: &str) -> Reply {
        if self.throttle > 0 {
            self.throttle -= 1;
            let mut r = error_reply(429, "Too many requests");
            if let Some(s) = self.retry_after {
                r.headers.push(("Retry-After".into(), s.to_string()));
            }
            return r;
        }
        if self.fail_503 > 0 {
            self.fail_503 -= 1;
            return error_reply(503, "Service unavailable");
        }
        if auth != format!("Token token={TOKEN}") {
            return error_reply(401, "Authentication required");
        }
        // the add-on only reads: anything else is refused (and shows in the request list)
        if method != "GET" {
            return error_reply(405, "Method not allowed");
        }
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let id_of = |s: &&str| s.parse::<u64>().ok();
        match parts.as_slice() {
            ["api", "v1", "users", "me"] => json_reply(200, json!({"id": 7, "login": "julia", "firstname": "Julia", "lastname": "Agent", "roles": ["Agent"], "role_ids": [2]})),
            ["api", "v1", "users", "search"] => self.users_search(query),
            ["api", "v1", "users", id] if id_of(id).is_some() => {
                if self.forbid_users {
                    return error_reply(403, "Not authorized");
                }
                if id_of(id).is_some_and(|n| self.users_gone.contains(&n)) {
                    return error_reply(404, "Couldn't find User");
                }
                match id_of(id).and_then(|n| self.users.get(&n)) {
                    Some(u) => json_reply(200, u.clone()),
                    None => json_reply(200, json!({"id": id_of(id), "name": "Somebody", "email": "somebody@example.com"})),
                }
            }
            ["api", "v1", "tickets", "search"] => self.search(query),
            ["api", "v1", "tickets", id] => match id_of(id) {
                Some(n) => self.ticket(n),
                None => error_reply(404, "Not found"),
            },
            ["api", "v1", "ticket_articles", "by_ticket", id] => match id_of(id) {
                Some(n) if self.removed.contains(&n) || self.articles_gone.contains(&n) => error_reply(404, "Couldn't find Ticket"),
                Some(n) if self.forbidden.contains(&n) => error_reply(403, "Not authorized"),
                Some(n) => json_reply(200, Value::Array(self.articles.get(&n).cloned().unwrap_or_default())),
                None => error_reply(404, "Not found"),
            },
            ["api", "v1", "ticket_states"] => match self.states_status {
                Some(code) => error_reply(code, "Not authorized"),
                None => json_reply(200, self.states.clone()),
            },
            ["api", "v1", "tags"] => {
                let n = param(query, "o_id").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
                if self.forbid_tags {
                    error_reply(403, "Not authorized")
                } else if self.removed.contains(&n) || self.articles_gone.contains(&n) {
                    error_reply(404, "Couldn't find Ticket")
                } else if self.forbidden.contains(&n) {
                    error_reply(403, "Not authorized")
                } else {
                    json_reply(200, json!({"tags": self.tags.get(&n).cloned().unwrap_or_default()}))
                }
            }
            ["api", "v1", "ticket_attachment", ..] if self.forbid_attachments => error_reply(403, "Not authorized"),
            ["api", "v1", "ticket_attachment", t, a, f] => match (id_of(t), id_of(a), id_of(f)) {
                (Some(t), Some(a), Some(f)) => match self.attachments.get(&(t, a, f)) {
                    Some(bytes) => Reply { status: 200, headers: vec![("Content-Disposition".into(), "attachment; filename=\"file.bin\"".into())], ctype: "application/octet-stream", body: bytes.clone() },
                    None => error_reply(404, "Couldn't find attachment"),
                },
                _ => error_reply(404, "Not found"),
            },
            _ => error_reply(404, "Not found"),
        }
    }

    /// `users/search?query=updated_at:[<time> TO *]`: the users whose `updated_at` is not before the time, by id, one page (ZAM-062).
    fn users_search(&self, query: &str) -> Reply {
        if self.forbid_users {
            return error_reply(403, "Not authorized");
        }
        if self.users_search_refused {
            return error_reply(422, "Unable to parse the search query");
        }
        let q = param(query, "query").unwrap_or_default();
        let since = q.strip_prefix("updated_at:[").and_then(|r| r.split_once(" TO ")).map(|(from, _)| from.to_string()).unwrap_or_default();
        let mut ids: Vec<u64> = self.users.iter().filter(|(_, u)| u["updated_at"].as_str().is_some_and(|t| t.get(..19) >= since.get(..19))).map(|(id, _)| *id).collect();
        ids.sort_unstable();
        let per_page = param(query, "per_page").and_then(|v| v.parse::<usize>().ok()).unwrap_or(100).max(1);
        let page = param(query, "page").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).max(1);
        let shown: Vec<Value> = ids.into_iter().skip((page - 1) * per_page).take(per_page).map(|id| self.users[&id].clone()).collect();
        json_reply(200, Value::Array(shown))
    }

    fn ticket(&self, id: u64) -> Reply {
        if self.removed.contains(&id) {
            return error_reply(404, "Couldn't find Ticket");
        }
        if self.forbidden.contains(&id) {
            return error_reply(403, "Not authorized");
        }
        match self.tickets.iter().find(|t| t["id"] == id) {
            Some(t) => json_reply(200, with_state_id(t)),
            None => error_reply(404, "Couldn't find Ticket"),
        }
    }

    /// Does the ticket match the query (the small language of the module's comment)?
    fn matches(&self, t: &Value, base: &str) -> bool {
        let base = base.trim().trim_start_matches('(').trim_end_matches(')').trim();
        let id = t["id"].as_u64().unwrap_or(0);
        if base == "*" {
            true
        } else if let Some(tag) = base.strip_prefix("tags:") {
            self.tags.get(&id).is_some_and(|ts| ts.iter().any(|x| x == tag))
        } else if let Some(word) = base.strip_prefix("title:") {
            t["title"].as_str().unwrap_or("").to_lowercase().contains(&word.trim_matches('*').to_lowercase())
        } else if let Some(state) = base.strip_prefix("state.name:") {
            t["state"] == state
        } else {
            false
        }
    }

    fn search(&self, query: &str) -> Reply {
        let q = param(query, "query").unwrap_or_default();
        if q.starts_with("BAD(") {
            return error_reply(422, "Unable to parse the search query");
        }
        let (base, since) = match q.split_once(" AND updated_at:[") {
            Some((base, range)) => (base.to_string(), range.split_once(" TO ").map(|(from, _)| from.to_string())),
            None => (q.clone(), None),
        };
        if since.is_some() && self.no_index {
            return error_reply(422, "Unable to parse the search query");
        }
        let mut found: Vec<&Value> = self
            .tickets
            .iter()
            .filter(|t| !self.removed.contains(&t["id"].as_u64().unwrap_or(0)) && !self.forbidden.contains(&t["id"].as_u64().unwrap_or(0)))
            .filter(|t| self.matches(t, &base))
            .filter(|t| self.ignore_range || since.as_ref().is_none_or(|s| t["updated_at"].as_str().unwrap_or("").get(..19) >= s.get(..19)))
            .collect();
        if param(query, "order_by").as_deref() == Some("asc") {
            found.sort_by_key(|t| t["id"].as_u64());
        } else {
            found.sort_by_key(|t| std::cmp::Reverse(t["id"].as_u64()));
        }
        if param(query, "only_total_count").as_deref() == Some("true") {
            return json_reply(200, json!({"total_count": found.len()}));
        }
        let per_page = param(query, "limit").or_else(|| param(query, "per_page")).and_then(|v| v.parse::<usize>().ok()).unwrap_or(100);
        let per_page = self.page_cap.map_or(per_page, |c| per_page.min(c));
        let page = if self.ignore_page { 1 } else { param(query, "page").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).max(1) };
        let shown: Vec<Value> = found.into_iter().skip((page - 1) * per_page).take(per_page).map(with_state_id).collect();
        if self.assets_shape {
            let ids: Vec<Value> = shown.iter().map(|t| t["id"].clone()).collect();
            let assets: serde_json::Map<String, Value> = shown.iter().map(|t| (t["id"].to_string(), t.clone())).collect();
            return json_reply(200, json!({"tickets": ids, "tickets_count": shown.len(), "assets": {"Ticket": assets}}));
        }
        json_reply(200, Value::Array(shown))
    }
}

/// The ticket as the server sends it: with the `state_id` of the state its `state` names, unless a test set one (a ticket of the tests changes
/// its `state` by name, and the id follows).
fn with_state_id(t: &Value) -> Value {
    let mut t = t.clone();
    if t.get("state_id").is_none() {
        if let Some(id) = standard_states().as_array().and_then(|l| l.iter().find(|s| s["name"] == t["state"])).map(|s| s["id"].clone()) {
            t["state_id"] = id;
        }
    }
    t
}

/// Zammad's six states as `GET /api/v1/ticket_states` answers them: the type of each is `state_type_id` (1 new, 2 open, 3 pending reminder,
/// 4 pending action, 5 closed, 6 merged).
pub fn standard_states() -> Value {
    json!([
        {"id": 1, "name": "new", "state_type_id": 1},
        {"id": 2, "name": "open", "state_type_id": 2},
        {"id": 3, "name": "pending reminder", "state_type_id": 3},
        {"id": 4, "name": "closed", "state_type_id": 5},
        {"id": 5, "name": "merged", "state_type_id": 6},
        {"id": 6, "name": "pending close", "state_type_id": 4}
    ])
}

/// `%XX` and `+` of a query string value.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if b.get(i + 1..i + 3).is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit)) => {
                out.push(u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("0"), 16).unwrap_or(0));
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn param(query: &str, key: &str) -> Option<String> {
    query.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| *k == key).map(|(_, v)| percent_decode(v))
}

struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    ctype: &'static str,
    body: Vec<u8>,
}

fn json_reply(status: u16, v: Value) -> Reply {
    Reply { status, headers: Vec::new(), ctype: "application/json; charset=utf-8", body: v.to_string().into_bytes() }
}

fn error_reply(status: u16, message: &str) -> Reply {
    json_reply(status, json!({"error": message, "error_human": message}))
}
