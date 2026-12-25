//! A pretend Gitea family server (FRG-166, DEV-130): the answers of `/api/v1` of Forgejo 17, Forgejo 15 (LTS) and Gitea 1.27 as a function of the `http/request` the add-on
//! sends, from files recorded from the local lab containers (150 issues, five pull requests, 61 commits, the hostile items) with read-only `GET` requests and trimmed to the
//! fields the helper reads, the server's address, the owner and the avatars replaced (`tests/fixtures/gitea/`). It answers the way these forges do: `limit` and `page`, a
//! `Link` header with `rel="next"` while there is a next page, `X-Total-Count`, no `ETag` and no `Last-Modified`, `since` on an issue list, the comments of an issue all in one
//! answer, and a 404 that is the plain text `404 page not found`. The recorded pages stand for the pages 1 and 2 of the open issues (the real pages 1 and 4, which hold the
//! hostile ones). Forgejo 15 has only the files that differ from Forgejo 17 (version, user, repositories, runs, the status of a commit, the first page of issues); it answers
//! the rest with Forgejo 17's.
//!
//! It knows no token: the real host adds `Authorization` and the add-on never sends one, so a request that carries one is a failure the tests look for (`headers_seen`).

use crate::net::Net;
use base64::Engine as _;
use serde_json::Value;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{Header, HttpRequest, HttpResponse};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// The address of the pretend forge, as the account names it.
pub const SITE: &str = "https://forge.example";
const API: &str = "https://forge.example/api/v1";
/// The repository of the fixtures (the same name as the GitHub fixtures).
pub use crate::fake_server::{HEAD_SHA, REPO};

/// Which forge answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavour {
    Forgejo17,
    Forgejo15,
    Gitea127,
}

/// The files only Forgejo 17 and Gitea 1.27 have.
struct Full {
    issues_p2: &'static str,
    issue_20: &'static str,
    issue_3: &'static str,
    issue_4: &'static str,
    issue_5: &'static str,
    issue_6: &'static str,
    comments_20: &'static str,
    comments_3: &'static str,
    comments_5: &'static str,
    comments_6: &'static str,
    pulls_p1: &'static str,
    pull_155: &'static str,
    commits_p1: &'static str,
    commits_p2: &'static str,
    commit_head: &'static str,
    search: &'static str,
    repo: &'static str,
}

/// The files of one forge.
struct Files {
    version: &'static str,
    user: &'static str,
    repos: &'static str,
    runs: &'static str,
    status_head: &'static str,
    issues_p1: &'static str,
    meta: &'static str,
    full: &'static Full,
}

macro_rules! fixture {
    ($dir:literal, $name:literal) => {
        include_str!(concat!("../tests/fixtures/gitea/", $dir, "/", $name, ".json"))
    };
}

macro_rules! full {
    ($dir:literal) => {
        Full {
            issues_p2: fixture!($dir, "issues_p2"),
            issue_20: fixture!($dir, "issue_20"),
            issue_3: fixture!($dir, "issue_3"),
            issue_4: fixture!($dir, "issue_4"),
            issue_5: fixture!($dir, "issue_5"),
            issue_6: fixture!($dir, "issue_6"),
            comments_20: fixture!($dir, "comments_20"),
            comments_3: fixture!($dir, "comments_3"),
            comments_5: fixture!($dir, "comments_5"),
            comments_6: fixture!($dir, "comments_6"),
            pulls_p1: fixture!($dir, "pulls_p1"),
            pull_155: fixture!($dir, "pull_155"),
            commits_p1: fixture!($dir, "commits_p1"),
            commits_p2: fixture!($dir, "commits_p2"),
            commit_head: fixture!($dir, "commit_head"),
            search: fixture!($dir, "search"),
            repo: fixture!($dir, "repo"),
        }
    };
}

macro_rules! files {
    ($dir:literal, $full:expr) => {
        Files {
            version: fixture!($dir, "version"),
            user: fixture!($dir, "user"),
            repos: fixture!($dir, "repos"),
            runs: fixture!($dir, "runs"),
            status_head: fixture!($dir, "status_head"),
            issues_p1: fixture!($dir, "issues_p1"),
            meta: fixture!($dir, "meta"),
            full: $full,
        }
    };
}

static FORGEJO17_FULL: Full = full!("forgejo17");
static GITEA127_FULL: Full = full!("gitea127");
static FORGEJO17: Files = files!("forgejo17", &FORGEJO17_FULL);
static FORGEJO15: Files = files!("forgejo15", &FORGEJO17_FULL);
static GITEA127: Files = files!("gitea127", &GITEA127_FULL);

/// What the pretend server holds and how it misbehaves; the tests change it between the add-on's calls.
pub struct FakeGitea {
    pub flavour: Flavour,
    /// `METHOD path?query` of every request, in order.
    pub requests: Vec<String>,
    /// The headers of every request, in order.
    pub headers_seen: Vec<Vec<(String, String)>>,
    /// A body that replaces the answer of a request, by its `path?query` or by its path alone, for the tests that change the data between two asks.
    pub overrides: HashMap<String, String>,
    /// The forge counts this many more items changed since a time than the recorded ones.
    pub since_extra: u64,
    /// `actions/runs` answers `404` (an instance or a repository without Actions).
    pub no_actions: bool,
    /// The server cannot be reached: the request itself fails.
    pub unreachable: bool,
    /// The `Link` header does not reach the add-on (a proxy that drops it).
    pub strip_link: bool,
    /// Every answer is this status with this body.
    pub failure: Option<(u16, String)>,
    /// A Forgejo before 11: it refuses the list of repositories ordered by `alphabetically` with a `422`.
    pub old_repo_order: bool,
}

fn query_of(query: &str, name: &str) -> Option<String> {
    query.split('&').find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| v.to_string()))
}

/// The recorded first page of the open issues of a forge, as the forge sent it (for the tests that change one item of it).
pub fn issues_page_one(flavour: Flavour) -> String {
    FakeGitea::new(flavour).files().issues_p1.to_string()
}

/// The page `n` (counting from 1) of a recorded list, `[]` beyond the last.
fn page_of<'a>(pages: &[&'a str], page: usize) -> &'a str {
    pages.get(page.saturating_sub(1)).copied().unwrap_or("[]")
}

/// What a route answers: the body, the number of pages the recorded pages stand for, and the `X-Total-Count` the forge reported.
struct Routed {
    body: String,
    pages: usize,
    total: Option<u64>,
}

impl FakeGitea {
    pub fn new(flavour: Flavour) -> FakeGitea {
        FakeGitea { flavour, requests: vec![], headers_seen: vec![], overrides: HashMap::new(), since_extra: 0, no_actions: false, unreachable: false, strip_link: false, failure: None, old_repo_order: false }
    }

    /// How many requests started with `prefix` (`GET /repos/...`).
    pub fn count(&self, prefix: &str) -> usize {
        self.requests.iter().filter(|r| r.starts_with(prefix)).count()
    }

    fn files(&self) -> &'static Files {
        match self.flavour {
            Flavour::Forgejo17 => &FORGEJO17,
            Flavour::Forgejo15 => &FORGEJO15,
            Flavour::Gitea127 => &GITEA127,
        }
    }

    /// The `X-Total-Count` the forge reported for a recorded answer.
    fn meta(&self, name: &str) -> Option<u64> {
        serde_json::from_str::<Value>(self.files().meta).ok()?.get(name)?.as_str()?.parse().ok()
    }

    /// The issues that changed at or after `since`, newest first, of the recorded pages.
    fn since(&self, since: &str, limit: usize) -> Routed {
        let all: Vec<Value> = [self.files().issues_p1, self.files().full.issues_p2].iter().flat_map(|p| serde_json::from_str::<Vec<Value>>(p).unwrap_or_default()).collect();
        let changed: Vec<Value> = all.into_iter().filter(|i| i["updated_at"].as_str().is_some_and(|t| t >= since)).collect();
        let total = changed.len() as u64 + self.since_extra;
        Routed { body: serde_json::to_string(&changed.into_iter().take(limit).collect::<Vec<_>>()).unwrap_or_default(), pages: 1, total: Some(total) }
    }

    fn issues(&self, query: &str, page: usize, limit: usize) -> Routed {
        let f = self.files();
        if let Some(since) = query_of(query, "since") {
            return self.since(&since.replace("%3A", ":"), limit);
        }
        if query_of(query, "type").as_deref() == Some("pulls") {
            return Routed { body: f.full.pulls_p1.to_string(), pages: 1, total: self.meta("pulls_p1") };
        }
        // the recorded pages stand for the first two of four; the forge counts the items of the two, so the second is the last
        let recorded: usize = [f.issues_p1, f.full.issues_p2].iter().map(|p| serde_json::from_str::<Vec<Value>>(p).map_or(0, |l| l.len())).sum();
        Routed { body: page_of(&[f.issues_p1, f.full.issues_p2], page).to_string(), pages: 2, total: Some(recorded as u64) }
    }

    /// The answer for `path` and `query` below `/api/v1`; `None` is a 404.
    fn route(&self, path: &str, query: &str) -> Option<Routed> {
        let f = self.files();
        let page: usize = query_of(query, "page").and_then(|p| p.parse().ok()).unwrap_or(1);
        let limit: usize = query_of(query, "limit").and_then(|p| p.parse().ok()).unwrap_or(30).min(50);
        let one = |body: &str| Some(Routed { body: body.to_string(), pages: 1, total: None });
        if let Some(rest) = path.strip_prefix(&format!("/repos/{REPO}")) {
            let parts: Vec<&str> = rest.trim_start_matches('/').split('/').collect();
            let number: Option<u64> = parts.get(1).and_then(|n| n.parse().ok());
            return match parts.as_slice() {
                [""] => one(f.full.repo),
                ["issues"] => Some(self.issues(query, page, limit)),
                ["issues", _] => match number? {
                    20 => one(f.full.issue_20),
                    3 => one(f.full.issue_3),
                    4 => one(f.full.issue_4),
                    5 => one(f.full.issue_5),
                    6 => one(f.full.issue_6),
                    _ => None,
                },
                ["issues", _, "comments"] => {
                    let (body, name) = match number? {
                        20 => (f.full.comments_20, "comments_20"),
                        3 => (f.full.comments_3, "comments_3"),
                        5 => (f.full.comments_5, "comments_5"),
                        6 => (f.full.comments_6, "comments_6"),
                        _ => ("[]", ""),
                    };
                    Some(Routed { body: body.to_string(), pages: 1, total: self.meta(name) })
                }
                ["pulls"] => Some(Routed { body: f.full.pulls_p1.to_string(), pages: 1, total: self.meta("pulls_p1") }),
                ["pulls", "155"] => one(f.full.pull_155),
                ["commits"] => Some(Routed { body: page_of(&[f.full.commits_p1, f.full.commits_p2], page).to_string(), pages: 3, total: self.meta("commits_p1") }),
                ["git", "commits", sha] if *sha == HEAD_SHA => one(f.full.commit_head),
                ["commits", sha, "status"] if *sha == HEAD_SHA => Some(Routed { body: f.status_head.to_string(), pages: 1, total: self.meta("status_head") }),
                ["actions", "runs"] if !self.no_actions => Some(Routed { body: f.runs.to_string(), pages: 1, total: self.meta("runs") }),
                _ => None,
            };
        }
        match path {
            "/version" => one(f.version),
            "/user" => one(f.user),
            "/user/repos" => Some(Routed { body: f.repos.to_string(), pages: 1, total: self.meta("repos") }),
            "/repos/issues/search" => Some(Routed { body: f.full.search.to_string(), pages: 1, total: self.meta("search") }),
            _ => None,
        }
    }

    fn reply(&self, status: u16, headers: Vec<Header>, body: &str) -> HttpResponse {
        HttpResponse { status, headers, body_base64: base64::engine::general_purpose::STANDARD.encode(body), blob: None, large: None, tail_of: None }
    }

    fn not_found(&self) -> HttpResponse {
        self.reply(404, vec![Header { name: "Content-Type".into(), value: "text/plain; charset=utf-8".into() }], "404 page not found")
    }

    /// The headers of an answer: the paging ones of Gitea and Forgejo, and no `ETag`.
    fn headers(&self, path: &str, query: &str, routed: &Routed) -> Vec<Header> {
        let mut headers = vec![Header { name: "Content-Type".into(), value: "application/json;charset=utf-8".into() }];
        let page: usize = query_of(query, "page").and_then(|p| p.parse().ok()).unwrap_or(1);
        let limit = query_of(query, "limit").unwrap_or_else(|| "30".into());
        if let Some(total) = routed.total {
            headers.push(Header { name: "X-Total-Count".into(), value: total.to_string() });
        }
        if page < routed.pages && !self.strip_link {
            let link = |p: usize, rel: &str| format!("<{API}{path}?limit={limit}&page={p}>; rel=\"{rel}\"");
            headers.push(Header { name: "Link".into(), value: format!("{},{}", link(page + 1, "next"), link(routed.pages, "last")) });
        }
        headers
    }

    /// The answer to one request, as Gitea or Forgejo gives it.
    pub fn respond(&mut self, req: &HttpRequest) -> Result<HttpResponse, RpcError> {
        self.headers_seen.push(req.headers.iter().map(|h| (h.name.clone(), h.value.clone())).collect());
        self.requests.push(format!("{} {}", req.method, req.url.strip_prefix(API).unwrap_or(&req.url)));
        let Some(target) = req.url.strip_prefix(API) else { return Err(RpcError::new(INTERNAL_ERROR, "the account may not connect to this host: it is not granted")) };
        if self.unreachable {
            return Err(RpcError::new(INTERNAL_ERROR, "could not reach the server (timed out)"));
        }
        if let Some((status, body)) = self.failure.clone() {
            return Ok(self.reply(status, vec![], &body));
        }
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        if self.old_repo_order && path == "/user/repos" && query.contains("order_by=alphabetically") {
            return Ok(self.reply(422, vec![], "{\"message\":\"Invalid order_by\"}"));
        }
        if let Some(job) = crate::fake_logs::job_of(path).filter(|_| path.starts_with(&format!("/repos/{REPO}/actions/jobs/"))) {
            return crate::fake_logs::reply(req, job);
        }
        let routed = match self.overrides.get(target).or_else(|| self.overrides.get(path)) {
            Some(body) => {
                // (the count of what changed since a time is what a list's validator is checked with, FRG-162)
                let total = query.contains("since=").then(|| serde_json::from_str::<Vec<Value>>(body).map_or(0, |list| list.len() as u64));
                Some(Routed { body: body.clone(), pages: 1, total })
            }
            None => self.route(path, query),
        };
        let Some(routed) = routed else { return Ok(self.not_found()) };
        let headers = self.headers(path, query, &routed);
        Ok(self.reply(200, headers, &routed.body))
    }
}

/// The pretend host of the tests: a [`Net`] that answers `http/request` from the pretend Gitea family server, counts the requests, records the notices and the waits (it never
/// waits).
pub struct FakeGiteaNet {
    server: Mutex<FakeGitea>,
    notices: Mutex<Vec<(String, Value)>>,
    waits: Mutex<Vec<Duration>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl FakeGiteaNet {
    pub fn new(flavour: Flavour) -> std::sync::Arc<FakeGiteaNet> {
        std::sync::Arc::new(FakeGiteaNet { server: Mutex::new(FakeGitea::new(flavour)), notices: Mutex::new(vec![]), waits: Mutex::new(vec![]) })
    }

    /// The pretend server, to set up and to look at.
    pub fn server<R>(&self, f: impl FnOnce(&mut FakeGitea) -> R) -> R {
        f(&mut lock(&self.server))
    }

    /// `METHOD path?query` of every request so far.
    pub fn requests(&self) -> Vec<String> {
        self.server(|s| s.requests.clone())
    }

    pub fn count(&self) -> usize {
        self.server(|s| s.requests.len())
    }

    pub fn notices(&self) -> Vec<(String, Value)> {
        lock(&self.notices).clone()
    }

    pub fn waits(&self) -> Vec<Duration> {
        lock(&self.waits).clone()
    }
}

impl Net for FakeGiteaNet {
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError> {
        self.server(|s| s.respond(request))
    }

    fn notify(&self, method: &str, params: Value) {
        lock(&self.notices).push((method.to_string(), params));
    }

    fn wait(&self, duration: Duration) {
        lock(&self.waits).push(duration);
    }
}
