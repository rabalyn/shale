//! The GitHub live smoke test (FRG-223, ADR-0081 decision 8, #1338): the helper's engine against the real GitHub, **opt-in and in no suite**. It runs only when the person sets
//! `SHALE_FORGE_LIVE_TOKEN_FILE` to the path of a file that holds the token of the test account and that nobody but its owner can read (mode 600); without the variable it says
//! "not run" and passes, and no env suite of `.forgejo/scripts/env-tests.sh`, no landing and no CI run names it (`tests/forge_env_files.rs` checks that).
//!
//! ```sh
//! SHALE_FORGE_LIVE_TOKEN_FILE=$HOME/.config/shale-test/github-lab.token \
//!   cargo test -p shale-addon-forge --test github_live -- --ignored
//! ```
//!
//! **The target is the constant [`LAB`] and nothing else**: every request goes through [`Guarded`], which refuses a request for any other repository (and any other route than
//! the few the test needs) before it leaves, and does not follow a redirect (so a renamed or moved repository cannot lead anywhere else). The test reads, and in one case makes
//! an issue "shale smoke test <time>" in the lab repository, comments on it and closes it. The token is read from the file once, goes to `curl` on its standard input like the
//! host's (`common::CurlNet`), is never an argument, never printed (its type hides it), and is not in any message of this file.

mod common;

use common::{CurlNet, Token};
use shale_addon_forge::account::AccountConfig;
use shale_addon_forge::cache::Limits;
use shale_addon_forge::clock::{rfc3339, Clock, ManualClock, SystemClock};
use shale_addon_forge::engine::{Config, Engine};
use shale_addon_forge::exec::Exec;
use shale_addon_forge::net::Net;
use shale_source_protocol::framing::{RpcError, INVALID_PARAMS};
use shale_source_protocol::{
    AccountRecord, ForgeActResult, ForgeAction, ForgeItemKind, ForgeItemParams, ForgeItemState, ForgeListFilter, ForgeListParams, ForgeOpenState, ForgeReposParams, ForgeRunsParams, ForgeStateFilter, ForgeStatusesParams, HttpRequest,
    HttpResponse,
};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

/// The variable that names the file with the token; the test does nothing without it.
const VARIABLE: &str = "SHALE_FORGE_LIVE_TOKEN_FILE";
/// The one repository the test touches.
const LAB: &str = "rabalyn/shale-forge-api-lab";
const ORIGIN: &str = "https://api.github.com";
const ACCOUNT: &str = "live";
/// The most requests the whole test sends: a count, so a loop that went wrong stops short of the account's quota.
const BUDGET: usize = 60;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether a file mode lets the group or others in (a token file must not).
fn mode_allows_others(mode: u32) -> bool {
    mode & 0o077 != 0
}

/// The file may be read by its owner alone (a regular file, mode 600).
#[cfg(unix)]
fn check_private(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let meta = std::fs::metadata(path).unwrap_or_else(|e| panic!("{VARIABLE} names {}: {e}", path.display()));
    assert!(meta.is_file(), "{VARIABLE} must name a regular file: {}", path.display());
    assert!(!mode_allows_others(meta.permissions().mode()), "{} can be read by others: run chmod 600 on it first", path.display());
}

#[cfg(not(unix))]
fn check_private(path: &std::path::Path) {
    panic!("the mode of {} cannot be checked on this system, so the token is not read: run the test on Linux or macOS", path.display());
}

/// The token of the file the variable names, or none when the variable is not set (the test is not run).
fn token_from_file() -> Option<Token> {
    let path = PathBuf::from(std::env::var_os(VARIABLE)?);
    check_private(&path);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{} cannot be read: {e}", path.display()));
    let token = text.trim();
    assert!(!token.is_empty() && !token.contains(char::is_whitespace), "{} must hold the token and nothing else", path.display());
    Some(Token::new(token))
}

/// Why a request may not leave, or nothing when it may: a read of the user or of the lab repository, or one of the three writes of the smoke test in the lab repository
/// (`POST /issues`, `POST /issues/<n>/comments`, `PATCH /issues/<n>`), on GitHub's API and nowhere else.
fn allowed(method: &str, url: &str) -> Result<(), String> {
    let Some(rest) = url.strip_prefix(ORIGIN).and_then(|r| r.strip_prefix('/')) else { return Err(format!("{url} is not on {ORIGIN}")) };
    let path = rest.split(['?', '#']).next().unwrap_or("");
    let segments: Vec<&str> = path.split('/').collect();
    if segments.iter().any(|s| s.is_empty() || matches!(*s, "." | "..") || s.contains(['%', '@', '\\'])) {
        return Err(format!("the path {path:?} is not a plain one"));
    }
    let lab = ["repos", "rabalyn", "shale-forge-api-lab"];
    let in_lab = segments.len() >= 3 && segments[..3] == lab;
    let number = |s: &&str| !s.is_empty() && s.len() <= 9 && s.bytes().all(|b| b.is_ascii_digit());
    let ok = match method {
        "GET" => segments == ["user"] || in_lab,
        "POST" => (in_lab && segments[3..] == ["issues"]) || (in_lab && segments.len() == 6 && segments[3] == "issues" && number(&segments[4]) && segments[5] == "comments"),
        "PATCH" => in_lab && segments.len() == 5 && segments[3] == "issues" && number(&segments[4]),
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(format!("{method} {path} is not one of the requests of the smoke test of {LAB}"))
    }
}

/// The only way the helper reaches GitHub in this test: refuses (before anything is sent, with an error the helper says in words) what [`allowed`] does not let through, counts
/// what it sent, and never follows a redirect.
struct Guarded {
    inner: CurlNet,
    sent: Mutex<Vec<String>>,
    refused: Mutex<Vec<String>>,
}

impl Net for Guarded {
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError> {
        if let Err(why) = allowed(&request.method, &request.url) {
            lock(&self.refused).push(why.clone());
            return Err(RpcError::new(INVALID_PARAMS, format!("the live test may not send this request: {why}")));
        }
        {
            let mut sent = lock(&self.sent);
            if sent.len() >= BUDGET {
                lock(&self.refused).push("the budget of requests is used up".to_string());
                return Err(RpcError::new(INVALID_PARAMS, "the live test has sent all the requests it may"));
            }
            sent.push(format!("{} {}", request.method, request.url));
        }
        let mut once = request.clone();
        once.follow = false;
        self.inner.http(&once)
    }

    fn notify(&self, _method: &str, _params: serde_json::Value) {}

    fn wait(&self, duration: std::time::Duration) {
        // the real wait of a retry (a secondary rate limit says how long), as the host's helper would
        std::thread::sleep(duration.min(std::time::Duration::from_secs(30)));
    }
}

struct Live {
    engine: Arc<Engine>,
    net: Arc<Guarded>,
    dyn_net: Arc<dyn Net>,
}

fn live(token: Token) -> Live {
    let net = Arc::new(Guarded { inner: CurlNet::new(ORIGIN, vec![(ACCOUNT.to_string(), token)]), sent: Mutex::new(Vec::new()), refused: Mutex::new(Vec::new()) });
    let dyn_net: Arc<dyn Net> = net.clone();
    let record: AccountRecord = serde_json::from_value(serde_json::json!({"name": "Live", "url": "https://github.com", "folder": "", "kind": "github", "write": true, "repos": [LAB], "token": {"stored": true}})).expect("a record");
    let engine = Engine::new(Config { clock: Arc::new(ManualClock::new(SystemClock.now_ms())), exec: Exec::manual(), limits: Limits::default() });
    engine.set_account(AccountConfig::from_record(ACCOUNT, &record).expect("an account"));
    Live { engine, net, dyn_net }
}

fn item_params(id: &str, kind: ForgeItemKind) -> ForgeItemParams {
    ForgeItemParams { account: ACCOUNT.into(), repo: LAB.into(), kind, id: id.into() }
}

/// The reads: who the token is, the repository, a page of issues, an item with its comments, a hostile issue, the commits, the CI of the newest and the runs.
fn read_the_lab(l: &Live) {
    let checked = l.engine.check(&*l.net, ACCOUNT).unwrap_or_else(|e| panic!("check: {e}"));
    assert!(!checked.login.is_empty(), "the user of the token");
    let repos = l.engine.repos(&l.dyn_net, ForgeReposParams { account: ACCOUNT.into(), page: 1, names: vec![LAB.into()] }).unwrap_or_else(|e| panic!("repos: {e}"));
    assert_eq!(repos.repos.iter().map(|r| r.full_name.as_str()).collect::<Vec<_>>(), [LAB], "only the lab repository is asked for");
    let params = ForgeListParams { account: ACCOUNT.into(), repo: LAB.into(), kind: ForgeItemKind::Issue, filter: ForgeListFilter { state: ForgeStateFilter::All, ..ForgeListFilter::default() }, page: 1, per_page: 30 };
    let page = l.engine.list(&l.dyn_net, params).unwrap_or_else(|e| panic!("list: {e}"));
    assert!(!page.items.is_empty() && page.items.iter().all(|i| i.check().is_ok()), "a page of issues that pass the protocol's check");
    let commented = page.items.iter().find(|i| i.comment_count > 0).map(|i| i.id.clone());
    if let Some(id) = commented {
        let item = l.engine.item(&l.dyn_net, item_params(&id, ForgeItemKind::Issue)).unwrap_or_else(|e| panic!("item {id}: {e}"));
        assert_eq!(item.detail.item.id, id, "the item asked for");
        assert!(!item.comments.is_empty(), "the comments of an issue that counts some");
    }
    // the lab repository holds the four hostile issues of the seed (#3 to #6); the title with bidi and zero-width characters comes clean
    let bidi = l.engine.item(&l.dyn_net, item_params("5", ForgeItemKind::Issue)).unwrap_or_else(|e| panic!("item 5: {e}"));
    assert_eq!(bidi.detail.item.title, "Hostile: bidi exe.txt and zerowidth", "no bidi override and no zero-width character in a title");
    let newest = ForgeListParams { account: ACCOUNT.into(), repo: LAB.into(), kind: ForgeItemKind::Commit, filter: ForgeListFilter::default(), page: 1, per_page: 30 };
    let commits = l.engine.list(&l.dyn_net, newest).unwrap_or_else(|e| panic!("commits: {e}"));
    let sha = commits.items.first().map(|c| c.id.clone()).expect("a commit in the lab repository");
    l.engine.statuses(&l.dyn_net, ForgeStatusesParams { account: ACCOUNT.into(), repo: LAB.into(), sha, page: 0 }).unwrap_or_else(|e| panic!("statuses: {e}"));
    l.engine.runs(&l.dyn_net, ForgeRunsParams { account: ACCOUNT.into(), repo: LAB.into(), branch: None, page: 1 }).unwrap_or_else(|e| panic!("runs: {e}"));
}

/// The one writing case: an issue "shale smoke test <time>", a comment on it, and closed again; read back past the cache.
fn write_the_smoke_issue(l: &Live, token: Token) {
    let title = format!("shale smoke test {}", rfc3339(SystemClock.now_ms()));
    let create = ForgeAction::CreateIssue { repo: LAB.into(), title: title.clone(), body: "Made by the opt-in live smoke test of Shale (FRG-223). It is closed again at once.".into(), labels: vec![] };
    let ForgeActResult::Item { item } = l.engine.act(&l.dyn_net, ACCOUNT, &create) else { panic!("the issue was not made") };
    assert_eq!(item.title, title, "the issue as GitHub has it");
    let number: u64 = item.id.parse().expect("an issue is named by its number");
    let comment = ForgeAction::Comment { repo: LAB.into(), kind: ForgeItemKind::Issue, number, body: "A comment of the smoke test.".into() };
    assert!(matches!(l.engine.act(&l.dyn_net, ACCOUNT, &comment), ForgeActResult::Comment { .. }), "the comment was not made");
    let close = ForgeAction::SetState { repo: LAB.into(), kind: ForgeItemKind::Issue, number, state: ForgeOpenState::Closed };
    let ForgeActResult::Item { item: closed } = l.engine.act(&l.dyn_net, ACCOUNT, &close) else { panic!("the issue was not closed") };
    assert_eq!(closed.state, ForgeItemState::Closed, "closed again");
    // read back by an engine that has no cache of it
    let fresh = live(token);
    let back = fresh.engine.item(&fresh.dyn_net, item_params(&item.id, ForgeItemKind::Issue)).unwrap_or_else(|e| panic!("the smoke issue: {e}"));
    assert_eq!((back.detail.item.state, back.comments.len()), (ForgeItemState::Closed, 1), "the issue as GitHub has it now: closed, with the one comment");
}

// spec: FRG-223
#[test]
#[ignore = "opt-in: needs SHALE_FORGE_LIVE_TOKEN_FILE and the real GitHub; no suite, no landing and no CI run starts it"]
fn frg_223_github_live_smoke_reads_the_lab_repository_and_writes_one_issue() {
    let Some(token) = token_from_file() else {
        println!("not run: {VARIABLE} is not set");
        return;
    };
    let l = live(token.clone());
    read_the_lab(&l);
    write_the_smoke_issue(&l, token);
    assert!(lock(&l.net.refused).is_empty(), "the guard refused requests: {:?}", lock(&l.net.refused));
    assert!(lock(&l.net.sent).len() <= BUDGET, "more requests than the budget");
}

// spec: FRG-223
#[test]
fn frg_223_the_guard_lets_through_the_lab_repository_and_nothing_else() {
    let lab = |rest: &str| format!("{ORIGIN}/repos/rabalyn/shale-forge-api-lab{rest}");
    for ok in [
        ("GET", format!("{ORIGIN}/user")),
        ("GET", lab("")),
        ("GET", lab("/issues?state=all&per_page=30&page=1")),
        ("GET", lab("/commits/abc/status")),
        ("POST", lab("/issues")),
        ("POST", lab("/issues/12/comments")),
        ("PATCH", lab("/issues/12")),
    ] {
        assert_eq!(allowed(ok.0, &ok.1), Ok(()), "{ok:?}");
    }
    for bad in [
        ("GET", format!("{ORIGIN}/repos/rabalyn/shale/issues")),
        ("GET", format!("{ORIGIN}/repos/rabalyn/shale-forge-api-lab-two/issues")),
        ("GET", format!("{ORIGIN}/repos/other/shale-forge-api-lab/issues")),
        ("GET", format!("{ORIGIN}/user/repos")),
        ("GET", format!("{ORIGIN}/search/issues?q=repo:rabalyn/shale")),
        ("GET", format!("{ORIGIN}/repos/rabalyn/shale-forge-api-lab/../shale/issues")),
        ("GET", format!("{ORIGIN}/repos/rabalyn/shale-forge-api-lab/%2e%2e/shale")),
        ("GET", "https://github.com/rabalyn/shale-forge-api-lab".to_string()),
        ("GET", "https://api.github.com.evil.example/user".to_string()),
        ("POST", format!("{ORIGIN}/repos/rabalyn/shale/issues")),
        ("POST", lab("/issues/12/labels")),
        ("POST", lab("/pulls")),
        ("PATCH", lab("")),
        ("PUT", lab("/issues/12/labels")),
        ("DELETE", lab("/issues/12/reactions/1")),
        ("DELETE", lab("/issues/12")),
    ] {
        assert!(allowed(bad.0, &bad.1).is_err(), "{bad:?} must be refused before it leaves");
    }
}

// spec: FRG-223
#[test]
fn frg_223_a_token_file_that_others_can_read_is_refused_and_the_guard_sends_nothing_it_refuses() {
    assert!(mode_allows_others(0o644) && mode_allows_others(0o640) && mode_allows_others(0o604) && !mode_allows_others(0o600) && !mode_allows_others(0o400));
    // a refused request is answered with an error at once, with no process started: the helper's account is a live one with no token that works
    let net = Guarded { inner: CurlNet::new(ORIGIN, vec![(ACCOUNT.to_string(), Token::new("not a token"))]), sent: Mutex::new(Vec::new()), refused: Mutex::new(Vec::new()) };
    let other =
        HttpRequest { account: ACCOUNT.into(), method: "GET".into(), url: format!("{ORIGIN}/repos/rabalyn/shale/issues"), headers: vec![], body: None, follow: true, to_blob: false, from_input: None, from_output: None, tail_bytes: None };
    let refused = net.http(&other).expect_err("another repository");
    assert!(refused.message.contains("may not send") && lock(&net.sent).is_empty() && lock(&net.refused).len() == 1, "{refused:?}");
}
