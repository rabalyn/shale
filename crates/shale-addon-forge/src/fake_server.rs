//! A pretend GitHub (FRG-109, DEV-130): the answers of `api.github.com` as a function of the `http/request` the add-on sends, from files recorded from the private lab
//! repository `rabalyn/shale-forge-api-lab` (150 issues, five pull requests, 61 commits, hostile items) with `gh api` and trimmed to the fields the helper reads, the owner and
//! the avatar addresses replaced (`tests/fixtures/github/`). It answers the way GitHub does: the page of a list from `page`, a `Link` header with `rel="next"` while there is a
//! next page, an `ETag` on every answer and a 304 for `If-None-Match`, the `x-ratelimit-*` headers, `404` with a `message`, `429` with `Retry-After` and `403` for a used-up quota.
//! The recorded pages stand for the pages 1, 2 and 3 of the issues (the real pages 1, 5 and 6, which hold the commented and the hostile ones); the comments of #20 are two pages.
//!
//! It knows no token: the real host adds `Authorization` and the add-on never sends one, so a request that carries one is a failure the tests look for (`headers_seen`).

use base64::Engine as _;
use serde_json::{json, Value};
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{Header, HttpRequest, HttpResponse};
use std::collections::HashMap;

/// The repository of the fixtures, as the add-on names it.
pub const REPO: &str = "labowner/forge-lab";
/// The newest commit of the fixtures.
pub const HEAD_SHA: &str = "81c708a5b8cee4a123da89ccea5a3cd50c1a0071";
const HOST: &str = "https://api.github.com";

const ISSUES: [&str; 3] = [include_str!("../tests/fixtures/github/issues_p1.json"), include_str!("../tests/fixtures/github/issues_p2.json"), include_str!("../tests/fixtures/github/issues_p3.json")];
const COMMITS: [&str; 2] = [include_str!("../tests/fixtures/github/commits_p1.json"), include_str!("../tests/fixtures/github/commits_p2.json")];
const COMMENTS_20: [&str; 2] = [include_str!("../tests/fixtures/github/comments_20_p1.json"), include_str!("../tests/fixtures/github/comments_20_p2.json")];

/// The fixture of an issue or its comments: `(number, body)`.
const ISSUE_BODIES: [(u64, &str); 3] = [(20, include_str!("../tests/fixtures/github/issue_20.json")), (3, include_str!("../tests/fixtures/github/issue_3.json")), (6, include_str!("../tests/fixtures/github/issue_6.json"))];
const COMMENT_BODIES: [(u64, &str); 3] = [(3, include_str!("../tests/fixtures/github/comments_3.json")), (5, include_str!("../tests/fixtures/github/comments_5.json")), (33, include_str!("../tests/fixtures/github/comments_33.json"))];
const PULLS: &str = include_str!("../tests/fixtures/github/pulls_p1.json");
const PULL_155: &str = include_str!("../tests/fixtures/github/pull_155.json");
const COMMIT_HEAD: &str = include_str!("../tests/fixtures/github/commit_head.json");
const STATUS_HEAD: &str = include_str!("../tests/fixtures/github/status_head.json");
const CHECKS_HEAD: &str = include_str!("../tests/fixtures/github/checks_head.json");
const RUNS: &str = include_str!("../tests/fixtures/github/runs.json");
const SEARCH: &str = include_str!("../tests/fixtures/github/search.json");
const REPOS: &str = include_str!("../tests/fixtures/github/repos.json");

/// What the pretend server holds and how it misbehaves; the tests change it between the add-on's calls.
#[derive(Default)]
pub struct FakeGithub {
    /// `METHOD path?query` of every request, in order.
    pub requests: Vec<String>,
    /// The headers of every request, in order.
    pub headers_seen: Vec<Vec<(String, String)>>,
    /// A body that replaces the answer of a request, by its `path?query` or by its path alone, for the tests that change the data between two asks.
    pub overrides: HashMap<String, String>,
    /// The next this many answers are `429` (with `Retry-After` when set).
    pub throttle: u32,
    pub retry_after: Option<u64>,
    /// The next this many answers are `503`.
    pub fail_503: u32,
    /// The next this many answers are `403` with `Retry-After`: GitHub's secondary rate limit.
    pub secondary: u32,
    /// The quota reported on every answer: `(remaining, reset in seconds since 1970)`.
    pub quota: Option<(u64, u64)>,
    /// Every answer is `403 API rate limit exceeded` (a used-up quota).
    pub exhausted: bool,
    /// Every request below this repository (`owner/name`) answers `403` that is no rate limit: a token that may not read it.
    pub forbid_repo: Option<String>,
    /// `check-runs` answers `403`.
    pub forbid_check_runs: bool,
    /// `actions/runs` answers `404` (a repository without Actions).
    pub no_actions: bool,
    /// The server cannot be reached: the request itself fails.
    pub unreachable: bool,
    /// Every answer is this status with this body (an error the forge words as it likes).
    pub failure: Option<(u16, String)>,
    /// How many open pull requests a list of them asked one a page (`per_page=1`) has, when it is not the fixtures' five.
    pub open_pulls: Option<usize>,
    /// The newest commit changes this many files, each with a patch of 4 KiB, when it is not the fixture's own.
    pub commit_files: Option<usize>,
}

/// A weak validator of a body, like GitHub's `W/"…"`.
fn etag_of(body: &str) -> String {
    let hash = body.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    format!("W/\"{hash:016x}\"")
}

fn query_of(query: &str, name: &str) -> Option<String> {
    query.split('&').find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| v.to_string()))
}

/// The page `n` (counting from 1) of a recorded list, `[]` beyond the last.
fn page_of(pages: &[&str], page: usize) -> String {
    pages.get(page.saturating_sub(1)).map_or_else(|| "[]".to_string(), |p| (*p).to_string())
}

impl FakeGithub {
    /// The page `page` of the open pull requests asked one a page, as GitHub answers it: the one pull request of the page, and a `Link` with the next and the last page while
    /// there are more; no `Link` at all for none or one.
    fn one_pull(&self, page: usize, path: &str) -> (String, Option<String>) {
        let all: Vec<Value> = serde_json::from_str(PULLS).unwrap_or_default();
        let total = self.open_pulls.unwrap_or(all.len());
        let body = match all.first() {
            Some(first) if (1..=total).contains(&page) => Value::Array(vec![first.clone()]).to_string(),
            _ => "[]".to_string(),
        };
        let link = (total > page).then(|| format!("<{HOST}{path}?state=open&per_page=1&page={}>; rel=\"next\", <{HOST}{path}?state=open&per_page=1&page={total}>; rel=\"last\"", page + 1));
        (body, link)
    }

    pub fn new() -> FakeGithub {
        FakeGithub::default()
    }

    /// The newest commit with [`FakeGithub::commit_files`] files, as GitHub answers it: at most 300 of them in one answer and no `Link`; asked with `per_page=1`, one file and
    /// a `Link` whose last page is the number of files.
    fn big_commit(&self, files: usize, query: &str, path: &str) -> (String, Option<String>) {
        let mut commit: Value = serde_json::from_str(COMMIT_HEAD).unwrap_or_default();
        let one = query_of(query, "per_page").as_deref() == Some("1");
        let patch = "+a line of a patch\n".repeat(216);
        commit["files"] = (0..files.min(if one { 1 } else { 300 })).map(|i| json!({"filename": format!("src/file{i}.rs"), "patch": patch})).collect();
        let link = (one && files > 1).then(|| format!("<{HOST}{path}?per_page=1&page=2>; rel=\"next\", <{HOST}{path}?per_page=1&page={files}>; rel=\"last\""));
        (commit.to_string(), link)
    }

    /// How many requests started with `prefix` (`GET /repos/...`).
    pub fn count(&self, prefix: &str) -> usize {
        self.requests.iter().filter(|r| r.starts_with(prefix)).count()
    }

    /// The answer body for `path` and `query`, and the `Link` header it has; `None` is a 404.
    fn route(&self, path: &str, query: &str) -> Option<(String, Option<String>)> {
        let page: usize = query_of(query, "page").and_then(|p| p.parse().ok()).unwrap_or(1);
        let linked = |pages: usize| (page < pages).then(|| format!("<{HOST}{path}?page={}>; rel=\"next\", <{HOST}{path}?page={pages}>; rel=\"last\"", page + 1));
        let rest = path.strip_prefix(&format!("/repos/{REPO}"));
        let parts: Vec<&str> = rest.unwrap_or("").trim_start_matches('/').split('/').collect();
        let number: Option<u64> = parts.get(1).and_then(|n| n.parse().ok());
        Some(match (path, rest.is_some(), parts.as_slice()) {
            ("/user", _, _) => (json!({"login": "labowner", "name": "Lab Owner"}).to_string(), None),
            ("/user/repos", _, _) => (REPOS.to_string(), None),
            ("/search/issues", _, _) => (SEARCH.to_string(), None),
            (_, true, [""]) => (serde_json::from_str::<Vec<Value>>(REPOS).ok()?.first()?.to_string(), None),
            (_, true, ["issues"]) => (page_of(&ISSUES, page), linked(ISSUES.len())),
            (_, true, ["issues", _]) => (ISSUE_BODIES.iter().find(|(n, _)| Some(*n) == number)?.1.to_string(), None),
            (_, true, ["issues", _, "comments"]) if number == Some(20) => (page_of(&COMMENTS_20, page), linked(COMMENTS_20.len())),
            (_, true, ["issues", _, "comments"]) => (COMMENT_BODIES.iter().find(|(n, _)| Some(*n) == number).map_or("[]", |c| c.1).to_string(), None),
            (_, true, ["pulls"]) if query_of(query, "per_page").as_deref() == Some("1") => self.one_pull(page, path),
            (_, true, ["pulls"]) => (PULLS.to_string(), None),
            (_, true, ["pulls", "155"]) => (PULL_155.to_string(), None),
            (_, true, ["commits"]) => (page_of(&COMMITS, page), linked(COMMITS.len())),
            (_, true, ["commits", sha]) if *sha == HEAD_SHA => match self.commit_files {
                Some(files) => self.big_commit(files, query, path),
                None => (COMMIT_HEAD.to_string(), None),
            },
            (_, true, ["commits", sha, "status"]) if *sha == HEAD_SHA => (STATUS_HEAD.to_string(), None),
            (_, true, ["commits", sha, "check-runs"]) if *sha == HEAD_SHA => (CHECKS_HEAD.to_string(), None),
            (_, true, ["commits", _, "comments"]) => ("[]".to_string(), None),
            (_, true, ["actions", "runs"]) if !self.no_actions => (RUNS.to_string(), None),
            _ => return None,
        })
    }

    fn reply(&self, status: u16, mut headers: Vec<Header>, body: &str) -> HttpResponse {
        if let Some((remaining, reset)) = self.quota {
            headers.push(Header { name: "X-RateLimit-Remaining".into(), value: remaining.to_string() });
            headers.push(Header { name: "X-RateLimit-Reset".into(), value: reset.to_string() });
        }
        HttpResponse { status, headers, body_base64: base64::engine::general_purpose::STANDARD.encode(body), blob: None, large: None, tail_of: None }
    }

    /// The answer to one request, as GitHub gives it.
    pub fn respond(&mut self, req: &HttpRequest) -> Result<HttpResponse, RpcError> {
        let seen: Vec<(String, String)> = req.headers.iter().map(|h| (h.name.clone(), h.value.clone())).collect();
        self.headers_seen.push(seen);
        self.requests.push(format!("{} {}", req.method, req.url.strip_prefix(HOST).unwrap_or(&req.url)));
        let Some(target) = req.url.strip_prefix(HOST) else { return Err(RpcError::new(INTERNAL_ERROR, "the account may not connect to this host: it is not granted")) };
        if self.unreachable {
            return Err(RpcError::new(INTERNAL_ERROR, "could not reach the server (timed out)"));
        }
        if let Some((status, body)) = self.failure.clone() {
            return Ok(self.reply(status, vec![], &body));
        }
        if self.throttle > 0 {
            self.throttle -= 1;
            let after = self.retry_after.map(|s| vec![Header { name: "Retry-After".into(), value: s.to_string() }]).unwrap_or_default();
            return Ok(self.reply(429, after, &json!({"message": "Too many requests"}).to_string()));
        }
        if self.secondary > 0 {
            self.secondary -= 1;
            let after = vec![Header { name: "Retry-After".into(), value: self.retry_after.unwrap_or(1).to_string() }];
            return Ok(self.reply(403, after, &json!({"message": "You have exceeded a secondary rate limit."}).to_string()));
        }
        if self.fail_503 > 0 {
            self.fail_503 -= 1;
            return Ok(self.reply(503, vec![], &json!({"message": "Service unavailable"}).to_string()));
        }
        if self.exhausted {
            let (remaining, reset) = (0, self.quota.map_or(0, |q| q.1));
            self.quota = Some((remaining, reset));
            return Ok(self.reply(403, vec![], &json!({"message": "API rate limit exceeded for user."}).to_string()));
        }
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        if let Some(job) = crate::fake_logs::job_of(path).filter(|_| path.starts_with(&format!("/repos/{REPO}/actions/jobs/"))) {
            return crate::fake_logs::reply(req, job);
        }
        if self.forbid_repo.as_ref().is_some_and(|r| path.starts_with(&format!("/repos/{r}"))) {
            return Ok(self.reply(403, vec![], &json!({"message": "Resource not accessible by personal access token"}).to_string()));
        }
        if self.forbid_check_runs && path.ends_with("/check-runs") {
            return Ok(self.reply(403, vec![], &json!({"message": "Resource not accessible by personal access token"}).to_string()));
        }
        let routed = match self.overrides.get(target).or_else(|| self.overrides.get(path)) {
            Some(body) => Some((body.clone(), None)),
            None => self.route(path, query),
        };
        let Some((body, link)) = routed else {
            return Ok(self.reply(404, vec![], &json!({"message": "Not Found"}).to_string()));
        };
        let etag = etag_of(&body);
        let mut headers = vec![Header { name: "ETag".into(), value: etag.clone() }, Header { name: "Content-Type".into(), value: "application/json; charset=utf-8".into() }];
        headers.extend(link.map(|value| Header { name: "Link".into(), value }));
        if req.headers.iter().any(|h| h.name.eq_ignore_ascii_case("if-none-match") && h.value == etag) {
            return Ok(self.reply(304, headers, ""));
        }
        Ok(self.reply(200, headers, &body))
    }
}
