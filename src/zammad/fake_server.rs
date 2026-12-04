//! A pretend Zammad server for the tests of the client (ZAM-086), made like `social/fake_server.rs`:
//! plain HTTP on 127.0.0.1 (the only place where Shale accepts `http://`). It checks the token the
//! way Zammad does and answers with the shapes measured on Zammad 7.2.2 (`docs/zammad-api-findings.md`):
//! the search by `query`, `page`, `per_page`, `sort_by=id&order_by=asc`, `limit`, `only_total_count`;
//! `404` for a deleted ticket, `403` for one the token may not read, `429` with `Retry-After`, a
//! `Date` header on every answer, tags in their own call, a merged ticket with its `parent` link.
//!
//! The search understands only what the tests need: `*`, `tags:NAME`, `title:*WORD*`,
//! `state.name:NAME`, each optionally wrapped in `(…)` and followed by ` AND updated_at:[ISO TO *]`;
//! a query starting with `BAD(` is refused with `422` like a broken syntax.

use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The token the server accepts.
pub(crate) const TOKEN: &str = "tok-zammad-ok";

/// What the pretend server holds and how it misbehaves; the tests change it while the server runs.
pub(crate) struct State {
    pub(crate) tickets: Vec<Value>,
    pub(crate) tags: HashMap<u64, Vec<String>>,
    pub(crate) articles: HashMap<u64, Vec<Value>>,
    /// links of a ticket: `(link_type, other ticket)`
    pub(crate) links: HashMap<u64, Vec<(String, u64)>>,
    pub(crate) attachments: HashMap<(u64, u64, u64), Vec<u8>>,
    /// tickets that were deleted: `404`
    pub(crate) removed: HashSet<u64>,
    /// tickets the token may not read: `403`
    pub(crate) forbidden: HashSet<u64>,
    /// `users/{id}` and `organizations/{id}` answer `403`
    pub(crate) forbid_users: bool,
    /// `users/search` answers `422` (a server that cannot take the range query)
    pub(crate) users_search_refused: bool,
    /// the users the server knows (`users/{id}`); any other id answers a made-up person
    pub(crate) users: HashMap<u64, Value>,
    pub(crate) forbid_tags: bool,
    pub(crate) forbid_links: bool,
    pub(crate) forbid_attachments: bool,
    /// tickets the search lists but whose articles and tags answer `404` (deleted just now)
    pub(crate) articles_gone: HashSet<u64>,
    /// the next this many answers are `429` (with `Retry-After` when set)
    pub(crate) throttle: u32,
    pub(crate) retry_after: Option<u64>,
    /// the next this many answers are `503`
    pub(crate) fail_503: u32,
    /// the search has no index: a range query is refused with `422`
    pub(crate) no_index: bool,
    /// the search answers `{tickets: [ids], assets: {Ticket: {...}}}`
    pub(crate) assets_shape: bool,
    /// the search ignores `page` (always the first page)
    pub(crate) ignore_page: bool,
    /// the most tickets a page holds, whatever `per_page` says
    pub(crate) page_cap: Option<usize>,
    /// the `Date` header
    pub(crate) date: String,
    /// every answer is a `302` to this address
    pub(crate) redirect_to: Option<String>,
    /// `METHOD path?query` of every request, in order
    pub(crate) requests: Vec<String>,
    /// the `Authorization` header of every request (empty when there was none)
    pub(crate) auth_seen: Vec<String>,
}

impl State {
    /// A ticket as the server holds it (`updated_at` like `2026-11-28T17:00:00.000Z`).
    pub(crate) fn add_ticket(&mut self, id: u64, title: &str, state: &str, updated_at: &str, tags: &[&str]) {
        self.tickets.push(json!({"id": id, "number": format!("{}", 10000 + id), "title": title, "state": state, "group": "1st Level", "updated_at": updated_at, "article_count": 1}));
        self.tags.insert(id, tags.iter().map(|t| t.to_string()).collect());
    }

    pub(crate) fn add_article(&mut self, ticket: u64, article: Value) {
        self.articles.entry(ticket).or_default().push(article);
    }
}

pub(crate) struct FakeZammad {
    pub(crate) port: u16,
    pub(crate) state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl FakeZammad {
    pub(crate) fn start() -> FakeZammad {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(State {
            tickets: Vec::new(),
            tags: HashMap::new(),
            articles: HashMap::new(),
            links: HashMap::new(),
            attachments: HashMap::new(),
            removed: HashSet::new(),
            forbidden: HashSet::new(),
            forbid_users: false,
            users_search_refused: false,
            users: HashMap::new(),
            forbid_tags: false,
            forbid_links: false,
            forbid_attachments: false,
            articles_gone: HashSet::new(),
            throttle: 0,
            retry_after: None,
            fail_503: 0,
            no_index: false,
            assets_shape: false,
            ignore_page: false,
            page_cap: None,
            date: "Sat, 28 Nov 2026 17:28:00 GMT".into(),
            redirect_to: None,
            requests: Vec::new(),
            auth_seen: Vec::new(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (st, sp) = (state.clone(), stop.clone());
        let join = std::thread::spawn(move || {
            while !sp.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((s, _)) => {
                        let st = st.clone();
                        std::thread::spawn(move || {
                            let _ = s.set_nonblocking(false);
                            serve(s, &st);
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(3)),
                }
            }
        });
        FakeZammad { port, state, stop, join: Some(join) }
    }

    pub(crate) fn address(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// The requests so far.
    pub(crate) fn requests(&self) -> Vec<String> {
        self.state.lock().unwrap().requests.clone()
    }
}

impl Drop for FakeZammad {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

/// `%XX` and `+` of a query string value.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if b.get(i + 1..i + 3).is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit)) => {
                out.push(u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap(), 16).unwrap());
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

fn write_reply(s: &mut TcpStream, date: &str, r: Reply) {
    let mut head = format!("HTTP/1.1 {} X\r\nDate: {date}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n", r.status, r.ctype, r.body.len());
    for (k, v) in &r.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(&r.body);
}

fn serve(mut s: TcpStream, st: &Arc<Mutex<State>>) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    let end = loop {
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p;
        }
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let head = String::from_utf8_lossy(&buf[..end]).into_owned();
    let auth = head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("authorization")).map(|(_, v)| v.trim().to_string())).unwrap_or_default();
    let mut first = head.lines().next().unwrap_or("").split(' ');
    let (method, target) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut g = st.lock().unwrap();
    g.requests.push(format!("{method} {target}"));
    g.auth_seen.push(auth.clone());
    let date = g.date.clone();
    let reply = answer(&mut g, method, path, query, &auth);
    drop(g);
    write_reply(&mut s, &date, reply);
}

fn answer(g: &mut State, method: &str, path: &str, query: &str, auth: &str) -> Reply {
    if let Some(to) = &g.redirect_to {
        return Reply { status: 302, headers: vec![("Location".into(), format!("{to}{path}"))], ctype: "text/plain", body: Vec::new() };
    }
    if g.throttle > 0 {
        g.throttle -= 1;
        let mut r = error_reply(429, "Too many requests");
        if let Some(s) = g.retry_after {
            r.headers.push(("Retry-After".into(), s.to_string()));
        }
        return r;
    }
    if g.fail_503 > 0 {
        g.fail_503 -= 1;
        return error_reply(503, "Service unavailable");
    }
    if auth != format!("Token token={TOKEN}") {
        return error_reply(401, "Authentication required");
    }
    // Shale only reads: anything else is refused (and shows in the request list)
    if method != "GET" {
        return error_reply(405, "Method not allowed");
    }
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let id_of = |s: &&str| s.parse::<u64>().ok();
    match parts.as_slice() {
        ["api", "v1", "users", "me"] => json_reply(200, json!({"id": 7, "login": "julia", "firstname": "Julia", "lastname": "Agent", "roles": ["Agent"], "role_ids": [2]})),
        ["api", "v1", "users", "search"] => {
            if g.forbid_users {
                return error_reply(403, "Not authorized");
            }
            if g.users_search_refused {
                return error_reply(422, "Unable to parse the search query");
            }
            // `updated_at:[<time> TO *]`: the users whose `updated_at` is not before the time, by id, one page
            let q = param(query, "query").unwrap_or_default();
            let since = q.split("updated_at:[").nth(1).and_then(|r| r.split(" TO").next()).unwrap_or("").to_string();
            let per = param(query, "per_page").and_then(|v| v.parse::<usize>().ok()).unwrap_or(100).max(1);
            let page = param(query, "page").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).max(1);
            let mut ids: Vec<u64> = g.users.iter().filter(|(_, u)| u["updated_at"].as_str().is_some_and(|t| t >= since.as_str())).map(|(i, _)| *i).collect();
            ids.sort_unstable();
            let list: Vec<Value> = ids.into_iter().skip((page - 1) * per).take(per).map(|i| g.users[&i].clone()).collect();
            json_reply(200, Value::Array(list))
        }
        ["api", "v1", "users", id] | ["api", "v1", "organizations", id] if id_of(id).is_some() => {
            if g.forbid_users {
                return error_reply(403, "Not authorized");
            }
            match id_of(id).and_then(|n| g.users.get(&n)) {
                Some(u) => json_reply(200, u.clone()),
                None => json_reply(200, json!({"id": id_of(id), "name": "Somebody", "email": "somebody@example.com"})),
            }
        }
        ["api", "v1", "tickets", "search"] => search(g, query),
        ["api", "v1", "tickets", id] => match id_of(id) {
            Some(n) => ticket(g, n),
            None => error_reply(404, "Not found"),
        },
        ["api", "v1", "ticket_articles", "by_ticket", id] => match id_of(id) {
            Some(n) if g.removed.contains(&n) || g.articles_gone.contains(&n) => error_reply(404, "Couldn't find Ticket"),
            Some(n) if g.forbidden.contains(&n) => error_reply(403, "Not authorized"),
            Some(n) => json_reply(200, Value::Array(g.articles.get(&n).cloned().unwrap_or_default())),
            None => error_reply(404, "Not found"),
        },
        ["api", "v1", "tags"] => {
            let n = param(query, "o_id").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
            if g.forbid_tags {
                error_reply(403, "Not authorized")
            } else if g.removed.contains(&n) || g.articles_gone.contains(&n) {
                error_reply(404, "Couldn't find Ticket")
            } else if g.forbidden.contains(&n) {
                error_reply(403, "Not authorized")
            } else {
                json_reply(200, json!({"tags": g.tags.get(&n).cloned().unwrap_or_default()}))
            }
        }
        ["api", "v1", "links"] => {
            let n = param(query, "link_object_value").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
            if g.forbid_links {
                return error_reply(403, "Not authorized");
            }
            let links: Vec<Value> = g.links.get(&n).map(|l| l.iter().map(|(t, o)| json!({"link_type": t, "link_object": "Ticket", "link_object_value": o})).collect()).unwrap_or_default();
            json_reply(200, Value::Array(links))
        }
        ["api", "v1", "ticket_attachment", ..] if g.forbid_attachments => error_reply(403, "Not authorized"),
        ["api", "v1", "ticket_attachment", t, a, f] => match (id_of(t), id_of(a), id_of(f)) {
            (Some(t), Some(a), Some(f)) => match g.attachments.get(&(t, a, f)) {
                Some(bytes) => Reply { status: 200, headers: vec![("Content-Disposition".into(), "attachment; filename=\"file.bin\"".into())], ctype: "application/octet-stream", body: bytes.clone() },
                None => error_reply(404, "Couldn't find attachment"),
            },
            _ => error_reply(404, "Not found"),
        },
        _ => error_reply(404, "Not found"),
    }
}

fn ticket(g: &State, id: u64) -> Reply {
    if g.removed.contains(&id) {
        return error_reply(404, "Couldn't find Ticket");
    }
    if g.forbidden.contains(&id) {
        return error_reply(403, "Not authorized");
    }
    match g.tickets.iter().find(|t| t["id"] == id) {
        Some(t) => json_reply(200, t.clone()),
        None => error_reply(404, "Couldn't find Ticket"),
    }
}

/// Does the ticket match the query (the small language of the module's comment)?
fn matches(t: &Value, g: &State, base: &str) -> bool {
    let base = base.trim().trim_start_matches('(').trim_end_matches(')').trim();
    let id = t["id"].as_u64().unwrap_or(0);
    if base == "*" {
        true
    } else if let Some(tag) = base.strip_prefix("tags:") {
        g.tags.get(&id).is_some_and(|ts| ts.iter().any(|x| x == tag))
    } else if let Some(word) = base.strip_prefix("title:") {
        t["title"].as_str().unwrap_or("").to_lowercase().contains(&word.trim_matches('*').to_lowercase())
    } else if let Some(state) = base.strip_prefix("state.name:") {
        t["state"] == state
    } else {
        false
    }
}

fn search(g: &State, query: &str) -> Reply {
    let q = param(query, "query").unwrap_or_default();
    if q.starts_with("BAD(") {
        return error_reply(422, "Unable to parse the search query");
    }
    let (base, since) = match q.split_once(" AND updated_at:[") {
        Some((base, range)) => (base.to_string(), range.split_once(" TO ").map(|(from, _)| from.to_string())),
        None => (q.clone(), None),
    };
    if since.is_some() && g.no_index {
        return error_reply(422, "Unable to parse the search query");
    }
    let mut found: Vec<&Value> = g
        .tickets
        .iter()
        .filter(|t| !g.removed.contains(&t["id"].as_u64().unwrap_or(0)) && !g.forbidden.contains(&t["id"].as_u64().unwrap_or(0)))
        .filter(|t| matches(t, g, &base))
        .filter(|t| since.as_ref().is_none_or(|s| t["updated_at"].as_str().unwrap_or("").get(..19) >= s.get(..19)))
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
    let per_page = g.page_cap.map_or(per_page, |c| per_page.min(c));
    let page = if g.ignore_page { 1 } else { param(query, "page").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).max(1) };
    let shown: Vec<Value> = found.into_iter().skip((page - 1) * per_page).take(per_page).cloned().collect();
    if g.assets_shape {
        let ids: Vec<Value> = shown.iter().map(|t| t["id"].clone()).collect();
        let assets: serde_json::Map<String, Value> = shown.iter().map(|t| (t["id"].to_string(), t.clone())).collect();
        return json_reply(200, json!({"tickets": ids, "tickets_count": shown.len(), "assets": {"Ticket": assets}}));
    }
    json_reply(200, Value::Array(shown))
}
