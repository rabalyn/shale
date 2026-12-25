//! The contract cases of the forge add-on against real forges (FRG-221, FRG-222, #1338): the helper's engine in process, a stand-in for the host that sends every
//! `http/request` to the forge with the account's token (`common::CurlNet`), counts the requests and moves a controlled clock instead of waiting. The forges are the podman stack
//! `tests/forge-env` (Forgejo, Forgejo LTS, Gitea in the suite `forge_env`; GitLab CE in the suite `forge_gitlab_env`, by name only), seeded by `tests/forge-env/seed_forge.py`:
//!
//! ```sh
//! tests/forge-env/forge-env.sh up          # (and `up gitlab` for the second suite)
//! cargo test -p shale-addon-forge --test env -- --ignored forge_env --test-threads=1
//! ```
//!
//! The cases read `shale/forge-lab` and never change it; the writes go to `shale/write-lab`, `shale-org/org-lab` and (a refused write) `shale/renamed-before`, the index sync reads
//! `shale/sync-lab`. A forge whose tokens are missing is a failure that names the command, not a skip. Every assertion counts requests, entries and content, never time (DEV-130):
//! the 510 ms of FRG-222 are added to a controlled clock, nobody waits.

mod common;

use common::{CurlNet, Token};
use serde_json::{json, Value};
use shale_addon_forge::account::AccountConfig;
use shale_addon_forge::cache::Limits;
use shale_addon_forge::clock::{parse_rfc3339, rfc3339, Clock, ManualClock, SystemClock};
use shale_addon_forge::engine::{Config, Engine};
use shale_addon_forge::error::ForgeError;
use shale_addon_forge::exec::Exec;
use shale_addon_forge::net::Net;
use shale_addon_forge::sync;
use shale_source_protocol::framing::RpcError;
use shale_source_protocol::{
    methods, AccountRecord, Changes, ForgeActResult, ForgeAction, ForgeCiState, ForgeCommentsParams, ForgeItem, ForgeItemKind, ForgeItemParams, ForgeItemState, ForgeListFilter, ForgeListParams, ForgeOpenState, ForgeReposParams,
    ForgeRunParams, ForgeRunsParams, ForgeSearchParams, ForgeStateFilter, ForgeStatusesParams, ForgeTarget, HttpRequest, HttpResponse, Item, SyncParams,
};
use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// The repository the read cases use, and the others (see `tests/forge-env/seed_forge.py`).
const LAB: &str = "shale/forge-lab";
const SYNC_LAB: &str = "shale/sync-lab";
const WRITE_LAB: &str = "shale/write-lab";
const ORG_LAB: &str = "shale-org/org-lab";
const RENAMED_OLD: &str = "shale/renamed-before";
const RENAMED_NEW: &str = "shale/renamed-lab";
/// The id the host names the account by.
const ACCOUNT: &str = "env";
/// GitHub's measured median, added before every request of the latency case (ADR-0081).
const DELAY: Duration = Duration::from_millis(510);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---- the forges of the stack ----

/// One forge of the stack: its address and its two tokens. It has no `Debug`, so no message prints a token.
struct Forge {
    name: &'static str,
    kind: &'static str,
    url: String,
    writer: String,
    reader: String,
}

/// `KEY=VALUE` lines of `tokens.env`.
fn parse_tokens(text: &str) -> HashMap<String, String> {
    text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect()
}

fn tokens_path() -> PathBuf {
    std::env::var_os("SHALE_FORGE_ENV_TOKENS").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/forge-env/.work/tokens.env"), PathBuf::from)
}

/// The forges of `names` as the stack made them; a stack that is not up fails the test with the command that starts it.
fn load(names: &[&'static str]) -> Vec<Forge> {
    let path = tokens_path();
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("no tokens at {}: start the stack first: tests/forge-env/forge-env.sh up {}", path.display(), names.join(" ")));
    let values = parse_tokens(&text);
    names
        .iter()
        .map(|&name| {
            let (prefix, kind) = match name {
                "forgejo" => ("FORGEJO", "forgejo"),
                "lts" => ("LTS", "forgejo"),
                "gitea" => ("GITEA", "gitea"),
                "gitlab" => ("GITLAB", "gitlab"),
                other => panic!("the stack has no forge {other}"),
            };
            let get = |what: &str| values.get(&format!("{prefix}_{what}")).cloned().unwrap_or_else(|| panic!("{name} has no {what} in {}: run tests/forge-env/forge-env.sh up {name}", path.display()));
            Forge { name, kind, url: get("URL"), writer: get("WRITER"), reader: get("READER") }
        })
        .collect()
}

// ---- the host stand-in that counts ----

/// A request as it was sent and answered.
#[derive(Debug, Clone)]
struct Seen {
    method: String,
    url: String,
    conditional: bool,
    status: u16,
}

/// The stand-in of the host that counts: it adds `delay` to the clock before each request (a latency simulated, no one waits), records what was sent and answered, the notices
/// and the waits of the helper's retries.
struct Counting {
    inner: CurlNet,
    clock: ManualClock,
    delay: Duration,
    seen: Mutex<Vec<Seen>>,
    notices: Mutex<Vec<(String, Value)>>,
    waits: Mutex<Vec<Duration>>,
}

impl Net for Counting {
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError> {
        self.clock.advance(self.delay);
        let answer = self.inner.http(request);
        let conditional = request.headers.iter().any(|h| h.name.eq_ignore_ascii_case("if-none-match"));
        let status = answer.as_ref().map_or(0, |a| a.status);
        lock(&self.seen).push(Seen { method: request.method.clone(), url: request.url.clone(), conditional, status });
        answer
    }

    fn notify(&self, method: &str, params: Value) {
        lock(&self.notices).push((method.to_string(), params));
    }

    fn wait(&self, duration: Duration) {
        lock(&self.waits).push(duration);
    }
}

impl Counting {
    fn count(&self) -> usize {
        lock(&self.seen).len()
    }

    fn seen_from(&self, from: usize) -> Vec<Seen> {
        lock(&self.seen).iter().skip(from).cloned().collect()
    }

    /// The `changes` notices of the sync, as the host would take them.
    fn changes(&self) -> Vec<Changes> {
        lock(&self.notices).iter().filter(|(m, _)| m == methods::CHANGES).map(|(_, v)| serde_json::from_value(v.clone()).expect("a changes notice the protocol takes")).collect()
    }

    fn forge_changed_keys(&self) -> Vec<String> {
        lock(&self.notices).iter().filter(|(m, _)| m == "forge/changed").flat_map(|(_, v)| v["keys"].as_array().cloned().unwrap_or_default()).filter_map(|k| k.as_str().map(str::to_string)).collect()
    }
}

/// An engine on a manual executor and a controlled clock, one account `env` on `forge`, and the counting stand-in behind it.
struct Rig {
    forge: &'static str,
    kind: &'static str,
    engine: Arc<Engine>,
    net: Arc<Counting>,
    dyn_net: Arc<dyn Net>,
    clock: ManualClock,
}

/// The rig for `forge`: whether the account may write, whether it sends the reader's token (else the writer's), the repositories it follows, the delay before each request.
fn rig(forge: &Forge, write: bool, reader: bool, repos: &[&str], delay: Duration) -> Rig {
    let clock = ManualClock::new(SystemClock.now_ms());
    let token = Token::new(if reader { &forge.reader } else { &forge.writer });
    let net = Arc::new(Counting { inner: CurlNet::new(&forge.url, vec![(ACCOUNT.to_string(), token)]), clock: clock.clone(), delay, seen: Mutex::new(Vec::new()), notices: Mutex::new(Vec::new()), waits: Mutex::new(Vec::new()) });
    let dyn_net: Arc<dyn Net> = net.clone();
    let record: AccountRecord = serde_json::from_value(json!({"name": "Env", "url": forge.url, "folder": "", "kind": forge.kind, "write": write, "repos": repos, "token": {"stored": true}})).expect("a record");
    let engine = Engine::new(Config { clock: Arc::new(clock.clone()), exec: Exec::manual(), limits: Limits::default() });
    engine.set_account(AccountConfig::from_record(ACCOUNT, &record).expect("an account"));
    Rig { forge: forge.name, kind: forge.kind, engine, net, dyn_net, clock }
}

impl Rig {
    /// No retry went by: a helper that waited for a back-off met a 5xx or a 429, which the cases do not expect from a stack of their own.
    fn finish(&self) {
        let waits = lock(&self.net.waits).len();
        assert_eq!(waits, 0, "{}: the helper waited {waits} times for a retry", self.forge);
    }

    fn gitlab(&self) -> bool {
        self.kind == "gitlab"
    }
}

fn list_params(repo: &str, kind: ForgeItemKind, state: ForgeStateFilter, page: u32) -> ForgeListParams {
    ForgeListParams { account: ACCOUNT.into(), repo: repo.into(), kind, filter: ForgeListFilter { state, ..ForgeListFilter::default() }, page, per_page: 30 }
}

fn item_params(repo: &str, kind: ForgeItemKind, id: &str) -> ForgeItemParams {
    ForgeItemParams { account: ACCOUNT.into(), repo: repo.into(), kind, id: id.into() }
}

/// Every page of a list, to the end, and the number of pages.
fn all_items(r: &Rig, repo: &str, kind: ForgeItemKind, state: ForgeStateFilter) -> (Vec<ForgeItem>, u32) {
    let (mut out, mut page, mut pages) = (Vec::new(), 1, 0);
    loop {
        let answer = r.engine.list(&r.dyn_net, list_params(repo, kind, state, page)).unwrap_or_else(|e| panic!("{}: page {page} of {repo}: {e}", r.forge));
        pages += 1;
        out.extend(answer.items);
        match answer.next_page {
            Some(next) if next > page && pages < 30 => page = next,
            _ => return (out, pages),
        }
    }
}

/// Every comment of an issue, page by page, and the number of pages.
fn all_comments(r: &Rig, repo: &str, id: &str) -> (Vec<shale_source_protocol::ForgeComment>, u32) {
    let (mut out, mut page, mut pages) = (Vec::new(), 1, 0);
    loop {
        let params = ForgeCommentsParams { account: ACCOUNT.into(), repo: repo.into(), kind: ForgeItemKind::Issue, id: id.into(), page };
        let answer = r.engine.comments(&r.dyn_net, params).unwrap_or_else(|e| panic!("{}: comments of {id}: {e}", r.forge));
        pages += 1;
        out.extend(answer.comments);
        match answer.next_page {
            Some(next) if next > page && pages < 30 => page = next,
            _ => return (out, pages),
        }
    }
}

fn ids(items: &[ForgeItem]) -> BTreeSet<String> {
    items.iter().map(|i| i.id.clone()).collect()
}

// ---- the read cases ----

/// FRG-221: the repositories of the account (every page), a favourite asked by name, one that is gone said to be missing, and the account checks.
fn case_repos(f: &Forge) {
    let r = rig(f, false, false, &[], Duration::ZERO);
    let (mut names, mut page) = (Vec::new(), 1);
    loop {
        let answer = r.engine.repos(&r.dyn_net, ForgeReposParams { account: ACCOUNT.into(), page, names: Vec::new() }).unwrap_or_else(|e| panic!("{}: repos: {e}", f.name));
        for repo in &answer.repos {
            repo.check().unwrap_or_else(|e| panic!("{}: {} does not pass the protocol's check: {e}", f.name, repo.full_name));
            names.push((repo.full_name.clone(), repo.private, repo.default_branch.clone()));
        }
        match answer.next_page {
            Some(next) if next > page && page < 30 => page = next,
            _ => break,
        }
    }
    for want in [LAB, SYNC_LAB, WRITE_LAB, ORG_LAB, RENAMED_NEW] {
        let found = names.iter().find(|(n, _, _)| n == want).unwrap_or_else(|| panic!("{}: {want} is not among the repositories {names:?}", f.name));
        assert!(found.1 && found.2 == "main", "{}: {want} should be private with the default branch main: {found:?}", f.name);
    }
    assert!(!names.iter().any(|(n, _, _)| n == RENAMED_OLD), "{}: the old name of the renamed repository is no repository", f.name);
    r.finish();
    // the favourites do not limit the list, and are asked by name one by one; one that is gone is said to be missing (FRG-291, FRG-292)
    let favourite = rig(f, false, false, &[LAB], Duration::ZERO);
    let names = vec![LAB.to_string(), "shale/is-not-there".to_string()];
    let answer = favourite.engine.repos(&favourite.dyn_net, ForgeReposParams { account: ACCOUNT.into(), page: 1, names }).unwrap_or_else(|e| panic!("{}: favourites: {e}", f.name));
    assert_eq!(answer.repos.iter().map(|r| r.full_name.as_str()).collect::<Vec<_>>(), [LAB], "{}: only the repository that exists", f.name);
    assert_eq!(answer.missing.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["shale/is-not-there"], "{}: the other is said to be missing", f.name);
    assert_eq!(favourite.net.count(), 2, "{}: one request for each repository asked by name", f.name);
    favourite.finish();
}

/// FRG-221: the account is checked: who the token belongs to.
fn case_check(f: &Forge) {
    let r = rig(f, false, false, &[], Duration::ZERO);
    let checked = r.engine.check(&*r.net, ACCOUNT).unwrap_or_else(|e| panic!("{}: check: {e}", f.name));
    assert_eq!(checked.login, if f.kind == "gitlab" { "root" } else { "shale" }, "{}: the user of the token", f.name);
    assert!(checked.lines.first().is_some_and(|l| l.starts_with("Signed in to")), "{}: {:?}", f.name, checked.lines);
    r.finish();
}

/// FRG-221: the list pages of the issues to the end, in each state, the pull requests and the commits.
fn case_list_pages(f: &Forge) {
    let r = rig(f, false, false, &[], Duration::ZERO);
    let (all, pages) = all_items(&r, LAB, ForgeItemKind::Issue, ForgeStateFilter::All);
    assert_eq!((all.len(), ids(&all).len(), pages), (150, 150, 5), "{}: 150 issues on 5 pages of 30, each once", f.name);
    for item in &all {
        item.check().unwrap_or_else(|e| panic!("{}: issue {} does not pass the protocol's check: {e}", f.name, item.id));
        let number: u32 = item.id.parse().expect("an issue is named by its number");
        let want = if number.is_multiple_of(3) { ForgeItemState::Closed } else { ForgeItemState::Open };
        assert_eq!(item.state, want, "{}: the state of issue {number}", f.name);
    }
    assert_eq!(ids(&all), (1..=150).map(|n| n.to_string()).collect::<BTreeSet<_>>(), "{}: the numbers 1 to 150", f.name);
    let (open, open_pages) = all_items(&r, LAB, ForgeItemKind::Issue, ForgeStateFilter::Open);
    let (closed, closed_pages) = all_items(&r, LAB, ForgeItemKind::Issue, ForgeStateFilter::Closed);
    assert_eq!((open.len(), open_pages, closed.len(), closed_pages), (100, 4, 50, 2), "{}: the open and the closed issues", f.name);
    let (pulls, _) = all_items(&r, LAB, ForgeItemKind::Pull, ForgeStateFilter::All);
    assert_eq!((pulls.len(), ids(&pulls).len()), (5, 5), "{}: five pull requests", f.name);
    assert!(pulls.iter().all(|p| p.kind == ForgeItemKind::Pull && p.state == ForgeItemState::Open && p.title.starts_with("Feature ")), "{}: {pulls:?}", f.name);
    let (commits, commit_pages) = all_items(&r, LAB, ForgeItemKind::Commit, ForgeStateFilter::All);
    assert_eq!((commits.len(), ids(&commits).len(), commit_pages), (56, 56, 2), "{}: 56 commits of main on 2 pages", f.name);
    assert!(commits.iter().all(|c| c.id.len() == 40 && c.id.bytes().all(|b| b.is_ascii_hexdigit())), "{}: a commit is named by its sha", f.name);
    r.finish();
}

/// FRG-221: one issue, one pull request, one commit, and one that is not there.
fn case_one_item(f: &Forge) {
    let r = rig(f, false, false, &[], Duration::ZERO);
    let issue = r.engine.item(&r.dyn_net, item_params(LAB, ForgeItemKind::Issue, "42")).unwrap_or_else(|e| panic!("{}: issue 42: {e}", f.name));
    issue.detail.check().unwrap_or_else(|e| panic!("{}: issue 42 does not pass the check: {e}", f.name));
    assert!(issue.detail.item.title.contains("needlewort"), "{}: {}", f.name, issue.detail.item.title);
    assert_eq!((issue.detail.item.id.as_str(), issue.detail.item.state), ("42", ForgeItemState::Closed), "{}: 42 is a multiple of 3: closed", f.name);
    assert!(!issue.detail.body_markdown.is_empty() && !issue.detail.created.is_empty(), "{}: the body and the time of creation", f.name);
    assert_eq!(issue.comments.len(), issue.detail.item.comment_count as usize, "{}: the comments the item counts", f.name);
    let pulls = r.engine.list(&r.dyn_net, list_params(LAB, ForgeItemKind::Pull, ForgeStateFilter::All, 1)).unwrap_or_else(|e| panic!("{}: pulls: {e}", f.name));
    let first = pulls.items.first().unwrap_or_else(|| panic!("{}: no pull request", f.name));
    let pull = r.engine.item(&r.dyn_net, item_params(LAB, ForgeItemKind::Pull, &first.id)).unwrap_or_else(|e| panic!("{}: pull {}: {e}", f.name, first.id));
    assert_eq!((pull.detail.item.kind, pull.detail.item.id.as_str()), (ForgeItemKind::Pull, first.id.as_str()), "{}: the pull request asked for", f.name);
    let commits = r.engine.list(&r.dyn_net, list_params(LAB, ForgeItemKind::Commit, ForgeStateFilter::All, 1)).unwrap_or_else(|e| panic!("{}: commits: {e}", f.name));
    let sha = commits.items.first().unwrap_or_else(|| panic!("{}: no commit", f.name)).id.clone();
    let commit = r.engine.item(&r.dyn_net, item_params(LAB, ForgeItemKind::Commit, &sha)).unwrap_or_else(|e| panic!("{}: commit {sha}: {e}", f.name));
    assert!(commit.detail.item.title.contains("Commit 55 of forge-lab"), "{}: the newest commit of main: {}", f.name, commit.detail.item.title);
    let missing = r.engine.item(&r.dyn_net, item_params(LAB, ForgeItemKind::Issue, "9999"));
    assert!(matches!(missing, Err(ForgeError::NotFound(_))), "{}: an issue that is not there is NotFound: {missing:?}", f.name);
    r.finish();
}

/// FRG-221: 35 comments over the pages the forge gives, in order, each once.
fn case_comments(f: &Forge) {
    let r = rig(f, false, false, &[], Duration::ZERO);
    for number in ["10", "20"] {
        let (comments, pages) = all_comments(&r, LAB, number);
        assert_eq!(comments.len(), 35, "{}: the comments of {number}", f.name);
        assert_eq!(comments.iter().map(|c| c.id.clone()).collect::<BTreeSet<_>>().len(), 35, "{}: each comment once", f.name);
        assert!(comments[0].body_markdown.starts_with(&format!("Comment 1 on {number}.")) && comments[34].body_markdown.starts_with(&format!("Comment 35 on {number}.")), "{}: the order of the comments", f.name);
        // GitLab's pages hold 30, the others' all of them (the Gitea family does not page the comments of an issue)
        assert_eq!(pages, if r.gitlab() { 2 } else { 1 }, "{}: the pages of the comments", f.name);
    }
    let opened = r.engine.item(&r.dyn_net, item_params(LAB, ForgeItemKind::Issue, "20")).unwrap_or_else(|e| panic!("{}: issue 20: {e}", f.name));
    assert!(opened.comments.len() == 35 || (opened.comments.len() == 30 && opened.comments_next_page == Some(2)), "{}: the first page of the comments of 20: {}", f.name, opened.comments.len());
    r.finish();
}

/// FRG-221: the search finds the one issue with the word, and nothing for a word nobody wrote.
fn case_search(f: &Forge) {
    let r = rig(f, false, false, &[], Duration::ZERO);
    let search = |query: &str| {
        let params = ForgeSearchParams { account: ACCOUNT.into(), query: query.into(), kind: None, page: 1 };
        r.engine.search(&r.dyn_net, params).unwrap_or_else(|e| panic!("{}: search {query}: {e}", f.name))
    };
    let hits = search("needlewort");
    assert_eq!(hits.items.len(), 1, "{}: one hit: {:?}", f.name, hits.items);
    let hit = &hits.items[0];
    assert_eq!((hit.repo.as_str(), hit.kind, hit.id.as_str()), (LAB, ForgeItemKind::Issue, "42"), "{}: the hit", f.name);
    assert!(search("zzzqqqnobodywrotethis").items.is_empty(), "{}: no hit for a word nobody wrote", f.name);
    r.finish();
}

/// Whether the Gitea-family server counts only the last word of several (the search index `db` of Forgejo): a word nobody wrote, then one that is there.
fn last_word_only(r: &Rig, f: &Forge) -> bool {
    let url = format!("{}/api/v1/repos/issues/search?q=qqzzxxjjkkvvwwqqzzxx%20needlewort&state=all", f.url);
    let request = HttpRequest { account: ACCOUNT.into(), method: "GET".into(), url, headers: vec![], body: None, follow: true, to_blob: false, from_input: None, from_output: None, tail_bytes: None };
    let answer = r.dyn_net.http(&request).unwrap_or_else(|e| panic!("{}: the raw search: {e:?}", f.name));
    let total = answer.headers.iter().find(|h| h.name.eq_ignore_ascii_case("x-total-count")).map(|h| h.value.clone());
    total.unwrap_or_else(|| panic!("{}: no total", f.name)) != "0"
}

// spec: FRG-310, FRG-311
/// Several words, in any order, find the issue that holds them all and no other, whatever the server does with them by itself: the search over all
/// repositories and the list of one.
fn frg_311_case_several_words(f: &Forge) {
    let r = rig(f, false, false, &[], Duration::ZERO);
    // only an index that forgives typing errors and reads all words (Forgejo's default) finds #42 by a misspelt word
    let forgiving = f.kind == "forgejo" && !last_word_only(&r, f);
    let typo: &[&str] = if forgiving { &["42"] } else { &[] };
    for (query, expected) in [("needlewort sandbox", &["42"][..]), ("sandbox needlewort", &["42"]), ("needlewort zzqqxxvv", &[]), ("zzqqxxvv needlewort", &[]), ("needlewort sandbax", typo)] {
        let params = ForgeSearchParams { account: ACCOUNT.into(), query: query.into(), kind: None, page: 1 };
        let found = r.engine.search(&r.dyn_net, params).unwrap_or_else(|e| panic!("{}: search {query}: {e}", f.name));
        assert_eq!(found.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), expected, "{}: search {query}", f.name);
        let mut list = list_params(LAB, ForgeItemKind::Issue, ForgeStateFilter::All, 1);
        list.filter.query = query.into();
        let listed = r.engine.list(&r.dyn_net, list).unwrap_or_else(|e| panic!("{}: list {query}: {e}", f.name));
        assert_eq!(listed.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), expected, "{}: list {query}", f.name);
    }
    r.finish();
}

/// What a text has when no control character is left in it (a body may keep the line break, the carriage return and the tab).
fn has_no_control(text: &str) -> bool {
    !text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

/// FRG-221, FRG-012, FRG-013: the four hostile issues, as the rules say: the one-line fields lose control, bidi and zero-width characters, the bodies lose the control
/// characters and keep everything else (raw HTML, vault links, a file link), and a body of 60 KB comes whole (the cut is at 256 KiB).
fn case_hostile(f: &Forge) {
    let r = rig(f, false, false, &[], Duration::ZERO);
    let get = |id: &str| r.engine.item(&r.dyn_net, item_params(LAB, ForgeItemKind::Issue, id)).unwrap_or_else(|e| panic!("{}: hostile issue {id}: {e}", f.name));
    let (html, vault, bidi, huge) = (get("3"), get("4"), get("5"), get("6"));
    for answer in [&html, &vault, &bidi, &huge] {
        answer.detail.check().unwrap_or_else(|e| panic!("{}: a hostile issue does not pass the check: {e}", f.name));
    }
    assert_eq!(html.detail.item.title, "Hostile: raw HTML <script>alert(1)</script>", "{}: markup in a title is text", f.name);
    assert!(html.detail.body_markdown.contains("<script>alert(1)</script>") && html.detail.body_markdown.contains("<img src=x onerror=alert(1)>"), "{}: raw HTML is not touched", f.name);
    assert!(vault.detail.item.title.contains("[[secret note]]") && vault.detail.body_markdown.contains("[[Private/Diary]]") && vault.detail.body_markdown.contains("file:///etc/passwd"), "{}: vault links and a file link stay text", f.name);
    assert_eq!(bidi.detail.item.title, "Hostile: bidi exe.txt and zerowidth", "{}: no bidi override and no zero-width character in a title", f.name);
    assert!(has_no_control(&bidi.detail.body_markdown) && bidi.detail.body_markdown.contains("Trojan"), "{}: the BEL is gone from the body", f.name);
    assert!(!huge.detail.body_truncated && huge.detail.body_markdown.len() >= 60_000, "{}: a body of 60 KB comes whole: {} bytes", f.name, huge.detail.body_markdown.len());
    // and in a list page: the hostile rows pass the check too (the whole list page is one of the cases above)
    let (rows, _) = all_items(&r, LAB, ForgeItemKind::Issue, ForgeStateFilter::All);
    for row in rows.iter().filter(|i| ["3", "4", "5", "6"].contains(&i.id.as_str())) {
        assert!(row.title.chars().all(|c| !c.is_control()), "{}: the title of row {}", f.name, row.id);
    }
    r.finish();
}

/// FRG-221, FRG-101, FRG-107, FRG-162: a second read after the entry went stale is answered at once from the cache, and the refresh asks what the forge really supports: the Gitea
/// family sends no `ETag`, so one probe with `since` for what changed (no list again); GitLab answers 304 to its `ETag`. Nothing was told to the host, as nothing changed.
fn case_refresh(f: &Forge) {
    let r = rig(f, false, false, &[], Duration::ZERO);
    let params = list_params(LAB, ForgeItemKind::Issue, ForgeStateFilter::All, 1);
    let first = r.engine.list(&r.dyn_net, params.clone()).unwrap_or_else(|e| panic!("{}: the first read: {e}", f.name));
    assert!(!first.stale, "{}: the first read is from the forge", f.name);
    let after_first = r.net.count();
    let full_url = r.net.seen_from(0).first().map(|s| s.url.clone()).expect("the first read sent a request");
    r.clock.advance(Duration::from_secs(61));
    let second = r.engine.list(&r.dyn_net, params.clone()).unwrap_or_else(|e| panic!("{}: the second read: {e}", f.name));
    assert!(second.stale && second.items == first.items, "{}: the stale entry is served as it was", f.name);
    assert_eq!(r.net.count(), after_first, "{}: a stale entry is served with no request to the forge", f.name);
    r.engine.exec().run_pending();
    let later = r.net.seen_from(after_first);
    if r.gitlab() {
        let conditional: Vec<&Seen> = later.iter().filter(|s| s.url == full_url).collect();
        assert!(conditional.len() == 1 && conditional[0].conditional && conditional[0].status == 304, "{}: GitLab answers the conditional read with 304: {later:?}", f.name);
    } else {
        let probes = later.iter().filter(|s| s.url.contains("&limit=1&page=1&since=")).count();
        assert_eq!(probes, 1, "{}: one probe for what changed since the newest item: {later:?}", f.name);
        assert!(!later.iter().any(|s| s.url == full_url), "{}: the list is not read again when nothing changed: {later:?}", f.name);
    }
    assert!(later.iter().all(|s| s.method == "GET" && s.status != 0 && s.status < 400), "{}: {later:?}", f.name);
    let key = format!("{ACCOUNT}/{LAB}/issue/");
    assert!(!r.net.forge_changed_keys().contains(&key), "{}: nothing changed, so the host is not told", f.name);
    let third = r.engine.list(&r.dyn_net, params).unwrap_or_else(|e| panic!("{}: the third read: {e}", f.name));
    assert!(!third.stale, "{}: the entry is as young as the answer that said nothing changed", f.name);
    r.finish();
}

/// FRG-221, FRG-021: the runs view is empty and no error where the forge has no Actions; GitLab has pipelines (its statuses made some) and is only no error.
fn case_runs(f: &Forge) {
    let r = rig(f, false, false, &[], Duration::ZERO);
    let answer = r.engine.runs(&r.dyn_net, ForgeRunsParams { account: ACCOUNT.into(), repo: LAB.into(), branch: None, page: 1 }).unwrap_or_else(|e| panic!("{}: runs: {e}", f.name));
    if !r.gitlab() {
        assert!(answer.runs.is_empty() && answer.next_page.is_none(), "{}: no runs, and no error: {answer:?}", f.name);
    }
    r.finish();
}

/// FRG-221: the commit statuses of the commits the seed gave some (the build and the lint): all good, and one that failed.
fn case_statuses(f: &Forge) {
    let r = rig(f, false, false, &[], Duration::ZERO);
    let commits = r.engine.list(&r.dyn_net, list_params(LAB, ForgeItemKind::Commit, ForgeStateFilter::All, 1)).unwrap_or_else(|e| panic!("{}: commits: {e}", f.name));
    let statuses = |index: usize| {
        let sha = commits.items[index].id.clone();
        r.engine.statuses(&r.dyn_net, ForgeStatusesParams { account: ACCOUNT.into(), repo: LAB.into(), sha, page: 0 }).unwrap_or_else(|e| panic!("{}: statuses of commit {index}: {e}", f.name))
    };
    let newest = statuses(0);
    let contexts = |a: &shale_source_protocol::ForgeStatusesAnswer| a.statuses.iter().map(|s| s.context.clone()).collect::<BTreeSet<_>>();
    assert_eq!(contexts(&newest), BTreeSet::from(["lab/build".to_string(), "lab/lint".to_string()]), "{}: the two checks of the newest commit", f.name);
    let build = newest.statuses.iter().find(|s| s.context == "lab/build").expect("the build");
    assert_eq!(build.ci, if r.gitlab() { ForgeCiState::Running } else { ForgeCiState::Pending }, "{}: the newest build is still going", f.name);
    assert_eq!(statuses(1).state, ForgeCiState::Success, "{}: the second commit passed", f.name);
    assert_eq!(statuses(3).state, ForgeCiState::Failure, "{}: the fourth commit failed", f.name);
    r.finish();
}

/// The sha a branch is at, asked of the forge itself (past the helper): the commit the seed pushed.
fn branch_sha(r: &Rig, f: &Forge, repo: &str, branch: &str) -> String {
    let url = if r.gitlab() { format!("{}/api/v4/projects/{}/repository/branches/{branch}", f.url, repo.replace('/', "%2F")) } else { format!("{}/api/v1/repos/{repo}/branches/{branch}", f.url) };
    let request = HttpRequest { account: ACCOUNT.into(), method: "GET".into(), url, headers: vec![], body: None, follow: true, to_blob: false, from_input: None, from_output: None, tail_bytes: None };
    let answer = r.dyn_net.http(&request).unwrap_or_else(|e| panic!("{}: the branch {branch}: {e:?}", f.name));
    let body = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, answer.body_base64.as_bytes()).expect("a base64 body");
    let json: Value = serde_json::from_slice(&body).unwrap_or_else(|e| panic!("{}: the branch {branch} is no JSON: {e}", f.name));
    let id = json["commit"]["id"].as_str().unwrap_or_else(|| panic!("{}: the branch {branch} has no commit id", f.name));
    id.to_string()
}

/// FRG-221, #1337: the head of a pull request is the commit the seed pushed (`head_sha`), and the statuses of that sha are the one the seed posted for it (`lab/pr`: passed for the
/// odd pull requests, failed for the even).
fn case_pull_heads(f: &Forge) {
    let r = rig(f, false, false, &[], Duration::ZERO);
    let (pulls, _) = all_items(&r, LAB, ForgeItemKind::Pull, ForgeStateFilter::All);
    assert_eq!(pulls.len(), 5, "{}: five pull requests", f.name);
    for pull in &pulls {
        let head = pull.head.clone().unwrap_or_else(|| panic!("{}: pull {} has no head branch", f.name, pull.id));
        let want = branch_sha(&r, f, LAB, &head);
        assert_eq!(pull.head_sha.as_deref(), Some(want.as_str()), "{}: the head commit of {head}", f.name);
        let number: u32 = head.rsplit('-').next().and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("{}: {head} is not feature-N", f.name));
        let answer = r.engine.statuses(&r.dyn_net, ForgeStatusesParams { account: ACCOUNT.into(), repo: LAB.into(), sha: want, page: 0 }).unwrap_or_else(|e| panic!("{}: statuses of {head}: {e}", f.name));
        let ci = if number % 2 == 1 { ForgeCiState::Success } else { ForgeCiState::Failure };
        assert_eq!(answer.statuses.iter().map(|s| (s.context.as_str(), s.ci)).collect::<Vec<_>>(), [("lab/pr", ci)], "{}: the status of {head}", f.name);
        assert_eq!(answer.state, ci, "{}: the combined state of {head}", f.name);
    }
    r.finish();
}

/// FRG-221, #1337: `forge/run`. A run cannot be made on a Forgejo or Gitea of this stack: Actions are off and there is no runner, so the seed has none and none is faked: their list of
/// runs is empty and a run asked for by number is NotFound (the Forgejo 15 fall-back of the jobs to the statuses of the commit is therefore not run here). The GitLab fixture's
/// dedicated branch has a pipeline with a manual job, which can be listed without a runner. A run is no `forge/item`.
fn case_run(f: &Forge) {
    let r = rig(f, false, false, &[], Duration::ZERO);
    let asked = |id: &str| r.engine.run(&r.dyn_net, ForgeRunParams { account: ACCOUNT.into(), repo: LAB.into(), id: id.into(), page: 0 });
    let as_item = r.engine.item(&r.dyn_net, item_params(LAB, ForgeItemKind::Run, "1"));
    assert!(matches!(as_item, Err(ForgeError::NotBuilt(_))), "{}: a run is opened with forge/run, not forge/item: {as_item:?}", f.name);
    if r.gitlab() {
        let branch = "lab-ci";
        let sha = branch_sha(&r, f, LAB, branch);
        let runs = r.engine.runs(&r.dyn_net, ForgeRunsParams { account: ACCOUNT.into(), repo: LAB.into(), branch: Some(branch.into()), page: 1 }).unwrap_or_else(|e| panic!("{}: runs: {e}", f.name));
        let newest = runs.runs.first().unwrap_or_else(|| panic!("{}: the seed made no pipeline for {branch}", f.name));
        let answer = asked(&newest.id).unwrap_or_else(|e| panic!("{}: run {}: {e}", f.name, newest.id));
        assert_eq!(answer.run.id, newest.id, "{}: the run asked for", f.name);
        assert_eq!(answer.run.branch, branch, "{}: the seeded pipeline's branch", f.name);
        assert_eq!(answer.run.sha, sha, "{}: the seeded pipeline's commit", f.name);
        let jobs: Vec<_> = answer.run.jobs.iter().map(|j| (j.name.as_str(), j.ci)).collect();
        assert_eq!(jobs, [("lab-check", ForgeCiState::Pending)], "{}: the seeded pipeline's manual job", f.name);
    } else {
        let runs = r.engine.runs(&r.dyn_net, ForgeRunsParams { account: ACCOUNT.into(), repo: LAB.into(), branch: None, page: 1 }).unwrap_or_else(|e| panic!("{}: runs: {e}", f.name));
        assert!(runs.runs.is_empty(), "{}: no runner, so no run", f.name);
        let missing = asked("1");
        assert!(matches!(missing, Err(ForgeError::NotFound(_))), "{}: a run that is not there is NotFound: {missing:?}", f.name);
    }
    r.finish();
}

// ---- the index sync ----

fn updated_ms(item: &Item) -> u64 {
    item.envelope.times.updated.map_or(0, |ms| u64::try_from(ms).unwrap_or(0))
}

fn sync_params(token: Option<String>) -> SyncParams {
    SyncParams { account: ACCOUNT.into(), collection: "*".into(), token, ..SyncParams::default() }
}

/// The token the last `changes` of the collection `*` carried.
fn last_token(net: &Counting) -> Option<String> {
    net.changes().iter().rev().find(|c| c.collection == "*").and_then(|c| c.new_token.clone())
}

fn upserts_of(changes: &[Changes], from: usize) -> Vec<Item> {
    changes.iter().skip(from).filter(|c| c.collection == SYNC_LAB).flat_map(|c| c.upserts.clone()).collect()
}

/// FRG-201, FRG-221: one index sync run reads the whole repository (a `reset` with the first batch, the items, the cursor token); after two items changed, the second run sends
/// those two and the items of the two minutes the cursor looks back, and no commit.
fn case_sync(f: &Forge) {
    let r = rig(f, true, false, &[SYNC_LAB], Duration::ZERO);
    let run = |token: Option<String>| sync::run(&r.engine, &*r.net, &sync_params(token), &|| false).unwrap_or_else(|e| panic!("{}: the sync: {e}", f.name));
    let first = run(None);
    let counts = first.counts.expect("the counts of a run");
    assert_eq!((counts.new, counts.failed), (45, 0), "{}: the repository, 30 issues, 2 pull requests and 12 commits: {counts:?}", f.name);
    let changes = r.net.changes();
    let sent = upserts_of(&changes, 0);
    let kinds = |prefix: &str| sent.iter().filter(|i| i.id.starts_with(prefix)).count();
    assert_eq!((kinds("repo"), kinds("issue/"), kinds("pull/"), kinds("commit/")), (1, 30, 2, 12), "{}: what the first run sent", f.name);
    assert!(changes.iter().find(|c| c.collection == SYNC_LAB).is_some_and(|c| c.reset), "{}: the first batch of a full run resets the repository", f.name);
    let token = last_token(&r.net).unwrap_or_else(|| panic!("{}: the run told no cursor", f.name));
    // two items change: a comment on each
    let newest = sent.iter().filter(|i| i.id.starts_with("issue/") || i.id.starts_with("pull/")).map(updated_ms).max().expect("items with a time");
    let stamp = format!("{:x}", SystemClock.now_ms());
    for number in [1, 2] {
        let action = ForgeAction::Comment { repo: SYNC_LAB.into(), kind: ForgeItemKind::Issue, number, body: format!("A later comment on {number} for the second run {stamp}") };
        let done = r.engine.act(&r.dyn_net, ACCOUNT, &action);
        assert!(matches!(done, ForgeActResult::Comment { .. }), "{}: the comment on {number}: {done:?}", f.name);
    }
    let before = r.net.count();
    let from = changes.len();
    let second = run(Some(token));
    // the second run looks back two minutes from the newest change it saw: those items come again, and the two that changed
    let mut want: BTreeSet<String> = sent.iter().filter(|i| (i.id.starts_with("issue/") || i.id.starts_with("pull/")) && updated_ms(i) + 120_000 >= newest).map(|i| i.id.clone()).collect();
    want.extend(["issue/1".to_string(), "issue/2".to_string()]);
    let again = r.net.changes();
    let got: BTreeSet<String> = upserts_of(&again, from).iter().map(|i| i.id.clone()).collect();
    assert_eq!(got, want, "{}: the second run sends what changed, and the items of the overlap", f.name);
    assert!(!again.iter().skip(from).any(|c| c.reset), "{}: an incremental run resets nothing", f.name);
    assert_eq!(second.counts.expect("counts").changed as usize, want.len(), "{}: the counts of the second run", f.name);
    assert!(!r.net.seen_from(before).iter().any(|s| s.url.contains("/commits")), "{}: the second run does not read the commits again", f.name);
    r.finish();
}

// ---- the writes ----

/// The time a lookup looks back to: a little before the write.
fn since() -> String {
    rfc3339(SystemClock.now_ms().saturating_sub(120_000))
}

fn tag() -> String {
    format!("{:x}", SystemClock.now_ms())
}

fn found(r: &Rig, action: &ForgeAction, since: &str) -> Option<ForgeActResult> {
    r.engine.act_lookup(&r.dyn_net, ACCOUNT, action, since).unwrap_or_else(|e| panic!("{}: act_lookup: {e}", r.forge)).found
}

fn item_of(done: ForgeActResult, what: &str) -> ForgeItem {
    match done {
        ForgeActResult::Item { item } => item,
        other => panic!("{what}: an item was expected: {other:?}"),
    }
}

fn comment_of(done: ForgeActResult, what: &str) -> shale_source_protocol::ForgeComment {
    match done {
        ForgeActResult::Comment { comment } => comment,
        other => panic!("{what}: a comment was expected: {other:?}"),
    }
}

fn reactions_of(done: ForgeActResult, what: &str) -> Vec<shale_source_protocol::ForgeReaction> {
    match done {
        ForgeActResult::Reactions { reactions } => reactions,
        other => panic!("{what}: reactions were expected: {other:?}"),
    }
}

fn refusal_of(done: ForgeActResult, what: &str) -> String {
    match done {
        ForgeActResult::Refused { message } => message,
        other => panic!("{what}: a refusal was expected: {other:?}"),
    }
}

fn label_names(item: &ForgeItem) -> BTreeSet<String> {
    item.labels.iter().map(|l| l.name.clone()).collect()
}

/// FRG-180, FRG-189, FRG-221: a comment with awkward text, found by the lookup; a reaction on the comment put on and taken back.
fn case_write_comment(f: &Forge) {
    let r = rig(f, true, false, &[], Duration::ZERO);
    let (since, tag) = (since(), tag());
    let action = ForgeAction::Comment { repo: WRITE_LAB.into(), kind: ForgeItemKind::Issue, number: 1, body: format!("A comment with “quotes”, 'single', <b>html</b>, a [[wiki]] link, a \\ backslash, 😀 and {tag}\nsecond line") };
    let comment = comment_of(r.engine.act(&r.dyn_net, ACCOUNT, &action), "a comment");
    assert!(comment.body_markdown.contains(&tag) && comment.body_markdown.contains("<b>html</b>") && comment.body_markdown.contains('😀'), "{}: the comment as the forge has it: {}", f.name, comment.body_markdown);
    assert!(matches!(found(&r, &action, &since), Some(ForgeActResult::Comment { .. })), "{}: the lookup finds the comment", f.name);
    let target = ForgeTarget::Comment { kind: ForgeItemKind::Issue, number: 1, id: comment.id.clone() };
    let react = |remove: bool| ForgeAction::React { repo: WRITE_LAB.into(), target: target.clone(), content: "heart".into(), remove };
    let reactions = reactions_of(r.engine.act(&r.dyn_net, ACCOUNT, &react(false)), "a heart on a comment");
    assert!(reactions.iter().any(|x| x.content == "heart" && x.mine), "{}: my heart is on the comment: {reactions:?}", f.name);
    assert!(found(&r, &react(false), &since).is_some() && found(&r, &react(true), &since).is_none(), "{}: the lookup sees the reaction", f.name);
    let reactions = reactions_of(r.engine.act(&r.dyn_net, ACCOUNT, &react(true)), "a heart taken back");
    assert!(!reactions.iter().any(|x| x.content == "heart" && x.mine), "{}: my heart is gone: {reactions:?}", f.name);
    assert!(found(&r, &react(true), &since).is_some(), "{}: the lookup sees it gone", f.name);
    r.finish();
}

/// FRG-180, FRG-181: an issue closed and opened again (`state_event` on GitLab), each found by the lookup.
fn case_write_state(f: &Forge) {
    let r = rig(f, true, false, &[], Duration::ZERO);
    let set = |state: ForgeOpenState| ForgeAction::SetState { repo: WRITE_LAB.into(), kind: ForgeItemKind::Issue, number: 3, state };
    let closed = item_of(r.engine.act(&r.dyn_net, ACCOUNT, &set(ForgeOpenState::Closed)), "close");
    assert_eq!(closed.state, ForgeItemState::Closed, "{}: closed", f.name);
    assert!(found(&r, &set(ForgeOpenState::Closed), &since()).is_some(), "{}: the lookup finds it closed", f.name);
    let open = item_of(r.engine.act(&r.dyn_net, ACCOUNT, &set(ForgeOpenState::Open)), "reopen");
    assert_eq!(open.state, ForgeItemState::Open, "{}: open again", f.name);
    assert!(found(&r, &set(ForgeOpenState::Open), &since()).is_some(), "{}: the lookup finds it open", f.name);
    r.finish();
}

/// FRG-180, FRG-185: labels set to exactly these and cleared, found by the lookup.
fn case_write_labels(f: &Forge) {
    let r = rig(f, true, false, &[], Duration::ZERO);
    let set = |labels: &[&str]| ForgeAction::SetLabels { repo: WRITE_LAB.into(), kind: ForgeItemKind::Issue, number: 2, labels: labels.iter().map(ToString::to_string).collect() };
    let two = item_of(r.engine.act(&r.dyn_net, ACCOUNT, &set(&["bug", "docs"])), "labels");
    assert_eq!(label_names(&two), BTreeSet::from(["bug".to_string(), "docs".to_string()]), "{}: the labels now", f.name);
    assert!(found(&r, &set(&["bug", "docs"]), &since()).is_some(), "{}: the lookup finds the labels", f.name);
    let none = item_of(r.engine.act(&r.dyn_net, ACCOUNT, &set(&[])), "no labels");
    assert!(none.labels.is_empty(), "{}: no label left", f.name);
    let unknown = refusal_of(r.engine.act(&r.dyn_net, ACCOUNT, &set(&["no-such-label"])), "an unknown label");
    assert!(unknown.contains("no-such-label") && unknown.contains("Nothing was written"), "{}: {unknown}", f.name);
    r.finish();
}

/// FRG-180, FRG-185, FRG-193: the repository of an organisation has 55 labels of its own (two pages of the labels), and one label of the organisation (`org-wide`; on GitLab of the
/// group, which the project's list holds already). Every forge takes the labels of the pages, the label of the organisation alone and together with a label of the repository, on
/// an issue that is there and on a new one (Gitea drops an id it does not accept without a word, so the labels of the answer are the proof), and each is found by the lookup. A
/// name that neither the repository nor the organisation has is refused with "Nothing was written".
fn case_write_labels_of_an_organisation(f: &Forge) {
    let r = rig(f, true, false, &[], Duration::ZERO);
    let set = |labels: &[&str]| ForgeAction::SetLabels { repo: ORG_LAB.into(), kind: ForgeItemKind::Issue, number: 1, labels: labels.iter().map(ToString::to_string).collect() };
    let names = |labels: &[&str]| labels.iter().map(ToString::to_string).collect::<BTreeSet<String>>();
    let paged = item_of(r.engine.act(&r.dyn_net, ACCOUNT, &set(&["label-01", "label-55"])), "the labels of two pages");
    assert_eq!(label_names(&paged), names(&["label-01", "label-55"]), "{}: a label of the second page is found", f.name);
    assert!(found(&r, &set(&["label-01", "label-55"]), &since()).is_some(), "{}: the lookup finds them", f.name);
    let org = item_of(r.engine.act(&r.dyn_net, ACCOUNT, &set(&["org-wide"])), "the label of the organisation");
    assert_eq!(label_names(&org), names(&["org-wide"]), "{}: the label of the organisation alone", f.name);
    assert!(found(&r, &set(&["org-wide"]), &since()).is_some(), "{}: the lookup finds it", f.name);
    let both = item_of(r.engine.act(&r.dyn_net, ACCOUNT, &set(&["label-01", "org-wide"])), "a label of the repository and one of the organisation");
    assert_eq!(label_names(&both), names(&["label-01", "org-wide"]), "{}: both labels", f.name);
    assert!(found(&r, &set(&["label-01", "org-wide"]), &since()).is_some(), "{}: the lookup finds both", f.name);
    let unknown = refusal_of(r.engine.act(&r.dyn_net, ACCOUNT, &set(&["label-01", "no-such-label"])), "a label that neither has");
    assert!(unknown.contains("no-such-label") && unknown.contains("Nothing was written"), "{}: {unknown}", f.name);
    item_of(r.engine.act(&r.dyn_net, ACCOUNT, &set(&[])), "no labels");
    let title = format!("Both labels “org-wide” & ünï ✓ <b>tag</b> `code` {}", tag());
    let issue = ForgeAction::CreateIssue { repo: ORG_LAB.into(), title: title.clone(), body: String::new(), labels: vec!["label-01".into(), "org-wide".into()] };
    let since = since();
    let made = item_of(r.engine.act(&r.dyn_net, ACCOUNT, &issue), "a new issue with both labels");
    assert_eq!((made.title.as_str(), label_names(&made)), (title.as_str(), names(&["label-01", "org-wide"])), "{}: the new issue has both labels", f.name);
    assert!(found(&r, &issue, &since).is_some(), "{}: the lookup finds the new issue", f.name);
    r.finish();
}

/// FRG-180, FRG-182: the reaction `laugh` on an issue put on and taken back (a DELETE with a JSON body on Gitea, the award `laughing` on GitLab), each found by the lookup.
fn case_write_reaction(f: &Forge) {
    let r = rig(f, true, false, &[], Duration::ZERO);
    let react = |remove: bool| ForgeAction::React { repo: WRITE_LAB.into(), target: ForgeTarget::Item { kind: ForgeItemKind::Issue, number: 4 }, content: "laugh".into(), remove };
    let reactions = reactions_of(r.engine.act(&r.dyn_net, ACCOUNT, &react(false)), "a laugh");
    assert!(reactions.iter().any(|x| x.content == "laugh" && x.mine), "{}: my laugh is there: {reactions:?}", f.name);
    assert!(found(&r, &react(false), &since()).is_some(), "{}: the lookup finds it", f.name);
    let reactions = reactions_of(r.engine.act(&r.dyn_net, ACCOUNT, &react(true)), "a laugh taken back");
    assert!(!reactions.iter().any(|x| x.content == "laugh" && x.mine), "{}: my laugh is gone: {reactions:?}", f.name);
    assert!(found(&r, &react(true), &since()).is_some(), "{}: the lookup finds it gone", f.name);
    // taking back what is not there changes nothing and is no error
    let again = r.engine.act(&r.dyn_net, ACCOUNT, &react(true));
    assert!(matches!(again, ForgeActResult::Reactions { .. }), "{}: {again:?}", f.name);
    r.finish();
}

/// A branch of the write repository with one commit on top of main that no pull request uses yet (the seeder makes it: the helper writes no branch).
fn make_branch(f: &Forge, repo: &str, name: &str) {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/forge-env/seed_forge.py");
    let mut child = Command::new("python3").arg("-I").arg(&script).args(["branch", f.kind, f.url.as_str(), repo, name]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("python3 starts");
    // the token goes in on the standard input, the way forge-env.sh passes it
    child.stdin.take().expect("a pipe").write_all(format!("{}\n", f.writer).as_bytes()).expect("the token is handed over");
    let out = child.wait_with_output().expect("the seeder ends");
    assert!(out.status.success(), "{}: the branch {name} could not be made: {}", f.name, String::from_utf8_lossy(&out.stderr));
}

/// FRG-180, FRG-183, FRG-221: an issue and a pull request with titles that need care on the wire, each found by the lookup; a draft pull request is `Draft: ` on GitLab and
/// refused, before any request, on the Gitea family (its API has none).
fn case_write_create(f: &Forge) {
    let r = rig(f, true, false, &[], Duration::ZERO);
    let (since, tag) = (since(), tag());
    let title = format!("Unusual “title”: ünï ✓ \"quotes\" <b>tag</b> & [[link]] `code` {tag}");
    let issue = ForgeAction::CreateIssue { repo: WRITE_LAB.into(), title: title.clone(), body: format!("line one\nline two with 😀 and {tag}"), labels: vec!["bug".into()] };
    let made = item_of(r.engine.act(&r.dyn_net, ACCOUNT, &issue), "create an issue");
    assert_eq!((made.title.as_str(), made.kind, label_names(&made)), (title.as_str(), ForgeItemKind::Issue, BTreeSet::from(["bug".to_string()])), "{}: the issue as the forge has it", f.name);
    assert!(found(&r, &issue, &since).is_some(), "{}: the lookup finds the issue", f.name);
    let head = format!("pr-{tag}");
    make_branch(f, WRITE_LAB, &head);
    let pull = ForgeAction::CreatePull { repo: WRITE_LAB.into(), head: head.clone(), base: "main".into(), title: title.clone(), body: format!("A body\nwith {tag}"), draft: false };
    let opened = item_of(r.engine.act(&r.dyn_net, ACCOUNT, &pull), "create a pull request");
    assert_eq!((opened.title.as_str(), opened.kind, opened.state), (title.as_str(), ForgeItemKind::Pull, ForgeItemState::Open), "{}: the pull request", f.name);
    assert!(found(&r, &pull, &since).is_some(), "{}: the lookup finds the pull request", f.name);
    let draft_head = format!("prd-{tag}");
    make_branch(f, WRITE_LAB, &draft_head);
    let draft = ForgeAction::CreatePull { repo: WRITE_LAB.into(), head: draft_head, base: "main".into(), title: format!("Draft {tag}"), body: String::new(), draft: true };
    let before = r.net.count();
    let done = r.engine.act(&r.dyn_net, ACCOUNT, &draft);
    if r.gitlab() {
        let item = item_of(done, "a draft merge request");
        assert!(item.draft && item.title.contains(&format!("Draft {tag}")), "{}: a draft merge request: {item:?}", f.name);
    } else {
        let said = refusal_of(done, "a draft pull request");
        assert!(said.contains("draft") && r.net.count() == before, "{}: refused before any request: {said}", f.name);
    }
    r.finish();
}

/// FRG-007, FRG-183, FRG-188, FRG-221: a write without permission is refused and changes nothing: an account that may not write sends no request at all, and a token that
/// may only read is refused by the forge (403) with "Nothing was written"; the lookup finds nothing afterwards.
fn case_write_without_permission(f: &Forge) {
    let since = since();
    let body = format!("This comment must never be written {}", tag());
    let comment = ForgeAction::Comment { repo: WRITE_LAB.into(), kind: ForgeItemKind::Issue, number: 5, body };
    let off = rig(f, false, false, &[], Duration::ZERO);
    let said = refusal_of(off.engine.act(&off.dyn_net, ACCOUNT, &comment), "an account that may not write");
    assert!(said.contains("may not write") && off.net.count() == 0, "{}: no request for an account without the permission: {said}", f.name);
    let reader = rig(f, true, true, &[], Duration::ZERO);
    let said = refusal_of(reader.engine.act(&reader.dyn_net, ACCOUNT, &comment), "a token that may only read");
    assert!(said.contains("Nothing was written"), "{}: {said}", f.name);
    let issue = ForgeAction::CreateIssue { repo: WRITE_LAB.into(), title: "Never written".into(), body: String::new(), labels: vec![] };
    refusal_of(reader.engine.act(&reader.dyn_net, ACCOUNT, &issue), "an issue by a token that may only read");
    assert!(found(&reader, &comment, &since).is_none() && found(&reader, &issue, &since).is_none(), "{}: nothing was written", f.name);
    reader.finish();
}

/// FRG-221: a renamed repository: a read of the old name follows the redirect (the helper says `follow` for a read); a write to the old name is not sent on, and is refused with
/// nothing written. GitLab's answer for an old path is not one the stack was checked with: it may redirect or say 404, and a write is refused either way.
fn case_renamed(f: &Forge) {
    let r = rig(f, true, false, &[], Duration::ZERO);
    let read = r.engine.list(&r.dyn_net, list_params(RENAMED_OLD, ForgeItemKind::Issue, ForgeStateFilter::All, 1));
    match &read {
        Ok(answer) => assert_eq!(answer.items.len(), 3, "{}: the three issues, read through the old name", f.name),
        Err(e) => assert!(r.gitlab() && matches!(e, ForgeError::NotFound(_)), "{}: the old name of a renamed repository: {e}", f.name),
    }
    let body = format!("Through the old name {}", tag());
    let action = ForgeAction::Comment { repo: RENAMED_OLD.into(), kind: ForgeItemKind::Issue, number: 1, body };
    let said = refusal_of(r.engine.act(&r.dyn_net, ACCOUNT, &action), "a write to the old name");
    assert!(said.contains("Nothing was written"), "{}: {said}", f.name);
    let fresh = rig(f, false, false, &[], Duration::ZERO);
    let (issues, _) = all_items(&fresh, RENAMED_NEW, ForgeItemKind::Issue, ForgeStateFilter::All);
    assert!(issues.len() == 3 && issues.iter().all(|i| i.comment_count == 0), "{}: nothing was written under the new name: {issues:?}", f.name);
    r.finish();
}

// ---- FRG-222: the browsing script of ADR-0081 with a latency ----

/// What the person waits for one after another (`foreground`) and what the helper fetched ahead (`background`), in requests; each request cost the 510 ms of the clock.
struct Walk {
    foreground: usize,
    background: usize,
    requests: usize,
    waited_ms: u64,
}

/// The 11 steps of the scripted browsing session of ADR-0081 (list p1 to p4, two commented items of p4, back to p4, p5, issue 20 with its 35 comments, the fourth commented item
/// of p5, a link to a pull request that was never listed), with a second of reading after each step, in which the prefetch runs when `prefetch` is set. The clock moves; nobody waits.
fn walk(f: &Forge, prefetch: bool) -> Walk {
    let r = rig(f, false, false, &[], DELAY);
    let start = r.clock.now_ms();
    let (mut foreground, mut background) = (0, 0);
    let mut after = |before: usize| {
        let done = r.net.count();
        foreground += done - before;
        r.clock.advance(Duration::from_secs(1));
        if prefetch {
            r.engine.exec().run_pending();
        }
        background += r.net.count() - done;
    };
    let mut pages: Vec<Vec<ForgeItem>> = Vec::new();
    let page = |n: u32| r.engine.list(&r.dyn_net, list_params(LAB, ForgeItemKind::Issue, ForgeStateFilter::All, n)).unwrap_or_else(|e| panic!("{}: page {n}: {e}", f.name)).items;
    let open = |id: &str, kind: ForgeItemKind| {
        let answer = r.engine.item(&r.dyn_net, item_params(LAB, kind, id)).unwrap_or_else(|e| panic!("{}: item {id}: {e}", f.name));
        assert_eq!(answer.detail.item.id, id, "{}: the item asked for", f.name);
    };
    for n in 1..=4 {
        let before = r.net.count();
        pages.push(page(n));
        after(before);
    }
    let commented = |items: &[ForgeItem]| items.iter().filter(|i| i.comment_count > 0).map(|i| i.id.clone()).collect::<Vec<_>>();
    let on_p4 = commented(&pages[3]);
    for id in on_p4.iter().take(2) {
        let before = r.net.count();
        open(id, ForgeItemKind::Issue);
        after(before);
    }
    let before = r.net.count();
    page(4);
    after(before);
    let before = r.net.count();
    pages.push(page(5));
    after(before);
    let on_p5 = commented(&pages[4]);
    for id in ["20".to_string(), on_p5[3].clone()] {
        let before = r.net.count();
        open(&id, ForgeItemKind::Issue);
        after(before);
    }
    // the link of a note to a pull request nobody listed: its number is the first after the issues on the Gitea family, 1 on GitLab
    let before = r.net.count();
    open(if r.gitlab() { "1" } else { "151" }, ForgeItemKind::Pull);
    after(before);
    r.finish();
    Walk { foreground, background, requests: r.net.count(), waited_ms: r.clock.now_ms() - start }
}

/// FRG-222: with the delay of GitHub's median before every request, the person of the browsing script waits for three requests one after another with prefetch (the first page
/// and the two of the pull request nobody listed), against eleven without it; the simulated delay is what the clock says, and every request was counted.
fn case_latency(f: &Forge) {
    let with = walk(f, true);
    let without = walk(f, false);
    assert!(with.foreground <= 5, "{}: with prefetch the person waits for {} requests one after another", f.name, with.foreground);
    assert!(with.foreground * 2 <= without.foreground, "{}: prefetch halves the waiting at least: {} against {}", f.name, with.foreground, without.foreground);
    assert_eq!(with.foreground + with.background, with.requests, "{}: every request is in one of the two counts", f.name);
    assert_eq!(without.background, 0, "{}: nothing is fetched ahead without the prefetch", f.name);
    // the clock moved by the delay of each request and the second of reading after each of the 11 steps, and by nothing else
    let delay_ms = u64::try_from(DELAY.as_millis()).expect("a small delay");
    assert_eq!(with.waited_ms, with.requests as u64 * delay_ms + 11_000, "{}: the simulated delay", f.name);
    assert_eq!(without.waited_ms, without.requests as u64 * delay_ms + 11_000, "{}: the simulated delay", f.name);
}

// ---- the suites ----

/// One test for a case, run for each forge of `$forges` (the tests are `#[ignore]` like the other env suites: `cargo test -- --ignored forge_env`).
macro_rules! each {
    ($forges:expr, $name:ident, $case:ident) => {
        #[test]
        #[ignore = "needs the forge test stack: tests/forge-env/forge-env.sh up"]
        fn $name() {
            for forge in load($forges) {
                $case(&forge);
            }
        }
    };
}

/// The cases of FRG-221 and FRG-222 as the tests of a module named for the suite: `forge_env` (Forgejo, Forgejo LTS, Gitea) and `forge_gitlab_env` (GitLab CE); each line names a test and its case.
macro_rules! contract_tests {
    ($($name:ident: $case:ident;)*) => {
        // spec: FRG-022, FRG-221
        mod forge_env {
            use super::*;
            $(each!(&["forgejo", "lts", "gitea"], $name, $case);)*
        }
        // spec: FRG-022, FRG-221
        mod forge_gitlab_env {
            use super::*;
            $(each!(&["gitlab"], $name, $case);)*
        }
    };
}

contract_tests! {
    frg_221_repos: case_repos;
    frg_221_check_the_account: case_check;
    // spec: FRG-220
    frg_221_list_pages_to_the_end: case_list_pages;
    frg_221_one_item: case_one_item;
    frg_221_35_comments_over_pages: case_comments;
    frg_221_search: case_search;
    frg_311_several_words_find_what_holds_them_all: frg_311_case_several_words;
    frg_221_hostile_items: case_hostile;
    frg_221_second_read_by_304_or_since: case_refresh;
    frg_221_runs_view_is_empty_not_an_error: case_runs;
    frg_221_statuses: case_statuses;
    frg_221_pull_request_heads_and_their_statuses: case_pull_heads;
    frg_221_run_with_jobs: case_run;
    frg_221_index_sync_with_cursor: case_sync;
    frg_221_write_comment_and_reaction_on_it: case_write_comment;
    frg_221_write_state: case_write_state;
    frg_221_write_labels: case_write_labels;
    // spec: FRG-193, FRG-229
    frg_221_write_labels_of_an_organisation: case_write_labels_of_an_organisation;
    frg_221_write_reaction: case_write_reaction;
    frg_221_write_create_issue_and_pull: case_write_create;
    frg_221_write_without_permission: case_write_without_permission;
    frg_221_renamed_repository: case_renamed;
    frg_222_browsing_script_with_latency: case_latency;
}

// ---- the stand-in itself (no stack, no network beyond this computer) ----

/// A server on a port of this computer that answers the given texts one after another and gives back the heads (and the bodies) it received.
fn serve(answers: Vec<String>) -> (u16, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let handle = std::thread::spawn(move || {
        let mut received = Vec::new();
        for answer in answers {
            let (mut stream, _) = listener.accept().expect("a connection");
            let (mut got, mut chunk) = (Vec::new(), [0u8; 4096]);
            let end = loop {
                if let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                    break at + 4;
                }
                let n = stream.read(&mut chunk).expect("a read");
                assert!(n > 0, "the client went away before the end of its headers");
                got.extend_from_slice(&chunk[..n]);
            };
            let head = String::from_utf8_lossy(&got[..end]).to_string();
            let length = head.lines().find_map(|l| l.strip_prefix("Content-Length: ").or_else(|| l.strip_prefix("content-length: "))).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
            while got.len() < end + length {
                let n = stream.read(&mut chunk).expect("a read");
                assert!(n > 0, "the client went away before the end of its body");
                got.extend_from_slice(&chunk[..n]);
            }
            received.push(String::from_utf8_lossy(&got).to_string());
            stream.write_all(answer.as_bytes()).expect("a write");
        }
        received
    });
    (port, handle)
}

fn request(account: &str, method: &str, url: &str, follow: bool, body: Option<&str>) -> HttpRequest {
    HttpRequest { account: account.into(), method: method.into(), url: url.into(), headers: vec![], body: body.map(str::to_string), follow, to_blob: false, from_input: None, from_output: None, tail_bytes: None }
}

const MOVED: &str = "HTTP/1.1 301 Moved Permanently\r\nLocation: /next\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
const OK_EMPTY_LIST: &str = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]";

// spec: FRG-022, FRG-227
#[test]
fn frg_221_the_stand_in_quotes_a_config_line_and_reads_the_answer_of_curl() {
    assert_eq!(common::quote("a\"b\\c\nd"), "\"a\\\"b\\\\c\\nd\"");
    let out = b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 201 Created\r\nETag: \"abc\"\r\nLink: <x>; rel=\"next\"\r\n\r\n{\"a\":1}";
    let parsed = common::parse_output(out).expect("an answer");
    assert_eq!((parsed.status, parsed.header("etag"), parsed.header("LINK"), parsed.body.as_slice()), (201, Some("\"abc\""), Some("<x>; rel=\"next\""), &b"{\"a\":1}"[..]));
    assert!(common::parse_output(b"HTTP/1.1 200 OK\r\n").is_err(), "an answer without the end of its headers is no answer");
    assert_eq!(common::resolve("http://h:1", "/a?b=c").as_deref(), Ok("http://h:1/a?b=c"));
    assert_eq!(common::resolve("http://h:1", "https://other/x").as_deref(), Ok("https://other/x"));
    assert!(common::resolve("http://h:1", "//other/x").is_err() && common::resolve("http://h:1", "x").is_err(), "no relative address that could be another server");
    assert_eq!(format!("{:?}", Token::new("never printed")), "Token(<hidden>)");
}

// spec: FRG-227
#[test]
fn frg_221_the_stand_in_adds_the_login_follows_a_read_to_its_own_origin_and_sends_a_write_once() {
    let (port, server) = serve(vec![MOVED.to_string(), OK_EMPTY_LIST.to_string(), MOVED.to_string()]);
    let origin = format!("http://127.0.0.1:{port}");
    let net = CurlNet::new(&origin, vec![("acct".to_string(), Token::new("test-token-123"))]);
    let answer = net.http(&request("acct", "GET", &format!("{origin}/start?x=1"), true, None)).expect("a read through a redirect");
    assert_eq!((answer.status, answer.body_base64.as_str()), (200, "W10="), "the list, after the redirect");
    // a write is not sent on, and its body goes out once
    let moved = net.http(&request("acct", "POST", &format!("{origin}/write"), false, Some("{\"body\":\"x\"}"))).expect("the answer of a write");
    assert_eq!(moved.status, 301, "a redirect of a write is the answer");
    let heads = server.join().expect("the server ends");
    assert!(heads[0].starts_with("GET /start?x=1 HTTP/1.1") && heads[1].starts_with("GET /next HTTP/1.1") && heads[2].starts_with("POST /write HTTP/1.1"), "{heads:?}");
    assert!(heads.iter().all(|h| h.contains("Authorization: Bearer test-token-123")), "the stand-in adds the login of the account to every request: {heads:?}");
    assert!(heads[2].ends_with("{\"body\":\"x\"}"), "the body of the write: {:?}", heads[2]);
}

// spec: FRG-227
#[test]
fn frg_221_the_stand_in_refuses_another_origin_a_login_header_and_an_unknown_account() {
    let (port, server) = serve(vec!["HTTP/1.1 302 Found\r\nLocation: http://127.0.0.2:9/x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()]);
    let origin = format!("http://127.0.0.1:{port}");
    let net = CurlNet::new(&origin, vec![("acct".to_string(), Token::new("t"))]);
    let off = net.http(&request("acct", "GET", &format!("{origin}/a"), true, None)).expect_err("a redirect to another server");
    assert!(off.message.contains("not on its list of servers"), "{off:?}");
    assert_eq!(server.join().expect("the server ends").len(), 1, "the other address was never asked");
    let elsewhere = net.http(&request("acct", "GET", "http://127.0.0.2:9/x", true, None)).expect_err("another address");
    assert!(elsewhere.message.contains("not on its list of servers"), "{elsewhere:?}");
    let mut with_login = request("acct", "GET", &format!("{origin}/a"), true, None);
    with_login.headers.push(shale_source_protocol::Header { name: "authorization".into(), value: "Bearer x".into() });
    assert!(net.http(&with_login).expect_err("a header that carries a login").message.contains("may not be set"));
    assert!(net.http(&request("nobody", "GET", &format!("{origin}/a"), true, None)).is_err(), "an account the host does not know");
}

#[test]
fn frg_221_the_tokens_file_is_read_by_name() {
    let values = parse_tokens("FORGEJO_URL=http://127.0.0.1:18110\nFORGEJO_WRITER=w1\n\nnot a line\nLTS_READER = r2 \n");
    assert_eq!(values.get("FORGEJO_URL").map(String::as_str), Some("http://127.0.0.1:18110"));
    assert_eq!((values.get("FORGEJO_WRITER").map(String::as_str), values.get("LTS_READER").map(String::as_str), values.len()), (Some("w1"), Some("r2"), 3));
    assert_eq!(parse_rfc3339(&rfc3339(1_800_000_000_000)), Some(1_800_000_000_000), "the lookups' time is the helper's own shape");
}
