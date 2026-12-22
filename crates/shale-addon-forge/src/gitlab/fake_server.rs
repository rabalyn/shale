//! A pretend GitLab (FRG-170, DEV-130): the answers of a GitLab CE 19.6 as a function of the `http/request` the add-on sends, from files recorded from the lab container
//! (`tests/fixtures/gitlab/`: the lab project with 150 issues, five merge requests, 61 commits, statuses and pipelines, and the hostile items), trimmed to the fields the
//! helper reads, with the address, the owner and the avatars replaced. It answers the way GitLab does: the page of a list from `page`, `X-Next-Page` (empty on the last
//! page), `X-Page`, `X-Per-Page`, `X-Total`, `X-Total-Pages` and a `Link`, a weak `ETag` on every answer and a 304 for `If-None-Match`, and a `404` with a `message`.
//! The recorded pages of the open issues are the four pages of a query of 30 a page; the closed ones are the first page of that query.
//!
//! It knows no token: the real host adds the login and the add-on never sends one, so a request that carries one is a failure the tests look for (`headers`). It counts
//! its requests (`requests`) and never waits; the add-on's waits are recorded by it as a [`Net`].

use crate::net::Net;
use base64::Engine as _;
use serde_json::Value;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{Header, HttpRequest, HttpResponse};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// The project of the fixtures, as the add-on names it (the path, never the id).
pub const REPO: &str = "labowner/forge-lab";
/// The newest commit of the fixtures.
pub const HEAD_SHA: &str = "81c708a5b8cee4a123da89ccea5a3cd50c1a0071";
/// The address of the instance.
pub const HOST: &str = "https://gitlab.example";

macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!("../../tests/fixtures/gitlab/", $name, ".json"))
    };
}

const ISSUES: [&str; 4] = [fixture!("issues_p1"), fixture!("issues_p2"), fixture!("issues_p3"), fixture!("issues_p4")];
const COMMITS: [&str; 2] = [fixture!("commits_p1"), fixture!("commits_p2")];
const NOTES_20: [&str; 2] = [fixture!("notes_20_p1"), fixture!("notes_20_p2")];

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the pretend server records and how it misbehaves; the tests change it between the add-on's calls.
#[derive(Default)]
struct State {
    requests: Vec<String>,
    headers: Vec<Vec<(String, String)>>,
    methods: Vec<String>,
    waits: Vec<Duration>,
    /// A body that replaces the answer of a request, by its `path?query` or by its path alone.
    overrides: HashMap<String, (String, Vec<Header>)>,
    /// A request whose path holds the key gets this status (and `{"message": …}` as its body).
    statuses: HashMap<String, u16>,
    /// The next this many answers are `429` with `Retry-After: 2`.
    throttle: u32,
    /// How many open merge requests a list of them asked one a page (`per_page=1`) has, when it is not the fixtures' five.
    open_mrs: Option<usize>,
    /// The `Link` of that list names no last page (GitLab leaves it out of a list of more than 10,000).
    hide_last: bool,
}

pub struct FakeGitlab {
    /// The path the API is below: `/api/v4`, or a prefix before it (FRG-176).
    prefix: String,
    state: Mutex<State>,
}

/// A weak validator of a body, like GitLab's `W/"…"`.
fn etag_of(body: &str) -> String {
    let hash = body.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    format!("W/\"{hash:016x}\"")
}

fn query_of(query: &str, name: &str) -> Option<String> {
    query.split('&').find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| v.to_string()))
}

/// The page `page` (from 1) of a recorded list, with the paging headers GitLab sends.
fn paged(pages: &[&str], page: usize, path: &str) -> (String, Vec<Header>) {
    let count = |p: &&str| serde_json::from_str::<Vec<Value>>(p).map_or(0, |v| v.len());
    let total: usize = pages.iter().map(count).sum();
    let body = pages.get(page.saturating_sub(1)).map_or_else(|| "[]".to_string(), |p| (*p).to_string());
    let next = if page < pages.len() { (page + 1).to_string() } else { String::new() };
    let mut headers = vec![
        Header { name: "X-Next-Page".into(), value: next.clone() },
        Header { name: "X-Page".into(), value: page.to_string() },
        Header { name: "X-Per-Page".into(), value: "30".into() },
        Header { name: "X-Total".into(), value: total.to_string() },
        Header { name: "X-Total-Pages".into(), value: pages.len().to_string() },
    ];
    let link = if next.is_empty() { format!("<{HOST}{path}?page=1>; rel=\"first\", <{HOST}{path}?page={}>; rel=\"last\"", pages.len()) } else { format!("<{HOST}{path}?page={next}>; rel=\"next\"") };
    headers.push(Header { name: "Link".into(), value: link });
    (body, headers)
}

/// The page `page` of the open merge requests asked one a page, as GitLab answers it: the one merge request of the page, a `Link` with the first page, the next one while there
/// is one and the last one unless `hide_last`, and no body for a page past the end.
fn one_mr(total: usize, hide_last: bool, page: usize, path: &str) -> (String, Vec<Header>) {
    let all: Vec<Value> = serde_json::from_str(fixture!("mrs_p1")).unwrap_or_default();
    let body = match all.first() {
        Some(first) if (1..=total).contains(&page) => Value::Array(vec![first.clone()]).to_string(),
        _ => "[]".to_string(),
    };
    let mut link = format!("<{HOST}{path}?page=1&per_page=1&state=opened>; rel=\"first\"");
    if page < total {
        link.push_str(&format!(", <{HOST}{path}?page={}&per_page=1&state=opened>; rel=\"next\"", page + 1));
    }
    if !hide_last {
        link.push_str(&format!(", <{HOST}{path}?page={}&per_page=1&state=opened>; rel=\"last\"", total.max(1)));
    }
    (body, vec![Header { name: "Link".into(), value: link }])
}

impl FakeGitlab {
    /// The open merge requests of a list asked one a page are this many from now on.
    pub fn open_merge_requests(&self, n: usize) {
        self.state(|s| s.open_mrs = Some(n));
    }

    /// The `Link` of that list names no last page from now on.
    pub fn hide_last_page(&self) {
        self.state(|s| s.hide_last = true);
    }

    /// A pretend GitLab whose API is at `<HOST><prefix>/api/v4`.
    pub fn new(prefix: &str) -> FakeGitlab {
        FakeGitlab { prefix: format!("{prefix}/api/v4"), state: Mutex::new(State::default()) }
    }

    fn state<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        f(&mut lock(&self.state))
    }

    /// `METHOD path?query` of every request so far.
    pub fn requests(&self) -> Vec<String> {
        self.state(|s| s.requests.clone())
    }

    pub fn total(&self) -> usize {
        self.state(|s| s.requests.len())
    }

    /// The methods of every request, in order.
    pub fn methods(&self) -> Vec<String> {
        self.state(|s| s.methods.clone())
    }

    /// The headers of every request, in order.
    pub fn headers(&self) -> Vec<Vec<(String, String)>> {
        self.state(|s| s.headers.clone())
    }

    pub fn waits(&self) -> Vec<Duration> {
        self.state(|s| s.waits.clone())
    }

    /// Answers `path` (or `path?query`) with this body from now on.
    pub fn answer(&self, path: &str, body: &str) {
        self.answer_with_headers(path, body, vec![]);
    }

    /// Answers `path` with this body and extra response headers.
    pub fn answer_with_headers(&self, path: &str, body: &str, headers: Vec<Header>) {
        self.state(|s| s.overrides.insert(path.to_string(), (body.to_string(), headers)));
    }

    /// Answers every request whose path holds `part` with this status.
    pub fn fail(&self, part: &str, status: u16) {
        self.state(|s| s.statuses.insert(part.to_string(), status));
    }

    pub fn throttle(&self, times: u32) {
        self.state(|s| s.throttle = times);
    }

    /// The recorded body and headers of a request below the API: `path` has the project as GitLab's clients write it (the path with `%2F`, or the id).
    fn route(&self, path: &str, query: &str) -> Option<(String, Vec<Header>)> {
        let page: usize = query_of(query, "page").and_then(|p| p.parse().ok()).unwrap_or(1);
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let plain = |body: &str| Some((body.to_string(), vec![]));
        let number: Option<u64> = parts.get(3).and_then(|n| n.parse().ok());
        match parts.as_slice() {
            ["user"] => plain(fixture!("user")),
            ["version"] => plain(fixture!("version")),
            ["projects"] => plain(fixture!("projects")),
            ["search"] if query_of(query, "scope").as_deref() == Some("issues") => plain(fixture!("search_issues")),
            ["search"] if query_of(query, "scope").as_deref() == Some("merge_requests") => plain(fixture!("search_mrs")),
            ["projects", id] if *id == "1" || *id == "labowner%2Fforge-lab" => plain(fixture!("project")),
            ["projects", id, rest @ ..] if *id == "1" || *id == "labowner%2Fforge-lab" => self.in_project(rest, query, page, number, path),
            _ => None,
        }
    }

    fn in_project(&self, rest: &[&str], query: &str, page: usize, number: Option<u64>, path: &str) -> Option<(String, Vec<Header>)> {
        let plain = |body: &str| Some((body.to_string(), vec![]));
        let state = query_of(query, "state").unwrap_or_default();
        match rest {
            ["issues"] if query_of(query, "search").is_some() => plain(fixture!("issues_search")),
            ["issues"] if state == "closed" => Some(paged(&[fixture!("issues_closed_p1")], page, path)),
            ["issues"] => Some(paged(&ISSUES, page, path)),
            ["issues", n] => plain(match n.parse::<u64>().ok()? {
                3 => fixture!("issue_3"),
                6 => fixture!("issue_6"),
                20 => fixture!("issue_20"),
                _ => return None,
            }),
            ["issues", _, "notes"] if number == Some(20) => Some(paged(&NOTES_20, page, path)),
            ["issues", n, "notes"] => plain(match n.parse::<u64>().ok()? {
                3 => fixture!("notes_3"),
                6 => fixture!("notes_6"),
                _ => "[]",
            }),
            ["issues", "20", "award_emoji"] => plain(fixture!("award_20")),
            ["issues" | "merge_requests", _, "award_emoji"] => plain("[]"),
            ["merge_requests"] if query_of(query, "per_page").as_deref() == Some("1") => {
                let (total, hide_last) = self.state(|s| (s.open_mrs, s.hide_last));
                Some(one_mr(total.unwrap_or(5), hide_last, page, path))
            }
            ["merge_requests"] => Some(paged(&[fixture!("mrs_p1")], page, path)),
            ["merge_requests", "5"] => plain(fixture!("mr_5")),
            ["merge_requests", _, "notes"] => plain("[]"),
            ["repository", "commits"] => Some(paged(&COMMITS, page, path)),
            ["repository", "commits", sha] if *sha == HEAD_SHA => plain(fixture!("commit_head")),
            ["repository", "commits", sha, "statuses"] if *sha == HEAD_SHA => plain(fixture!("statuses_head")),
            ["repository", "commits", _, "comments"] => plain("[]"),
            ["pipelines"] => Some(paged(&[fixture!("pipelines")], page, path)),
            ["pipelines", "1"] => plain(fixture!("pipeline_1")),
            ["pipelines", _, "jobs"] => plain("[]"),
            _ => None,
        }
    }

    fn reply(&self, status: u16, headers: Vec<Header>, body: &str) -> HttpResponse {
        HttpResponse { status, headers, body_base64: base64::engine::general_purpose::STANDARD.encode(body), blob: None, large: None, tail_of: None }
    }

    /// The answer to one request, as GitLab gives it.
    fn respond(&self, req: &HttpRequest) -> Result<HttpResponse, RpcError> {
        self.state(|s| {
            s.headers.push(req.headers.iter().map(|h| (h.name.clone(), h.value.clone())).collect());
            s.methods.push(req.method.clone());
        });
        let base = format!("{HOST}{}", self.prefix);
        let Some(target) = req.url.strip_prefix(&base) else {
            self.state(|s| s.requests.push(format!("{} {}", req.method, req.url)));
            return Err(RpcError::new(INTERNAL_ERROR, "the account may not connect to this host: it is not granted"));
        };
        self.state(|s| s.requests.push(format!("{} {target}", req.method)));
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        if let Some(job) = crate::fake_logs::job_of(path).filter(|_| path.contains("/jobs/")) {
            return crate::fake_logs::reply(req, job);
        }
        let (throttled, forced) = self.state(|s| {
            let throttled = s.throttle > 0;
            s.throttle = s.throttle.saturating_sub(1);
            (throttled, s.statuses.iter().find(|(part, _)| path.contains(part.as_str())).map(|(_, code)| *code))
        });
        if throttled {
            return Ok(self.reply(429, vec![Header { name: "Retry-After".into(), value: "2".into() }], "{\"message\": \"Retry later\"}"));
        }
        if let Some(code) = forced {
            return Ok(self.reply(code, vec![], "{\"message\": \"nothing here\"}"));
        }
        let over = self.state(|s| s.overrides.get(target).or_else(|| s.overrides.get(path)).cloned());
        let Some((body, mut headers)) = over.or_else(|| self.route(path, query)) else {
            return Ok(self.reply(404, vec![], "{\"message\": \"404 Not Found\"}"));
        };
        let etag = etag_of(&body);
        headers.push(Header { name: "ETag".into(), value: etag.clone() });
        headers.push(Header { name: "Content-Type".into(), value: "application/json".into() });
        if req.headers.iter().any(|h| h.name.eq_ignore_ascii_case("if-none-match") && h.value == etag) {
            return Ok(self.reply(304, headers, ""));
        }
        Ok(self.reply(200, headers, &body))
    }
}

impl Net for FakeGitlab {
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError> {
        self.respond(request)
    }

    fn notify(&self, _method: &str, _params: Value) {}

    fn wait(&self, duration: Duration) {
        self.state(|s| s.waits.push(duration));
    }
}
