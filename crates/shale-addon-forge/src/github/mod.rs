//! The GitHub backend (FRG-108): GitHub's REST API as the plain types of the protocol. It sends `Accept: application/vnd.github+json` and `X-GitHub-Api-Version: 2022-11-28`
//! on every request (`client`), lists issues without the pull requests GitHub mixes into them and pull requests from `/pulls`, pages by number (`page.rs`), sends the `ETag`
//! it has with `If-None-Match` (FRG-107) and reads the CI state of a commit from its statuses and its check runs. GitHub's list of issues and of pull requests holds each
//! item's body, so the details of a page come with it ([`Listed`]).

pub(crate) mod lookup;
pub(crate) mod map;
pub(crate) mod write;

use crate::account::Checked;
use crate::backend::{named_repos, Backend, Cx, Fetch, Listed};
use crate::cache::RepoCounts;
use crate::client::{encode, Reply};
use crate::error::ForgeError;
use crate::page::{count_of_one_per_page, link_last_page, next_page};
use map::Ctx;
use serde_json::Value;
use shale_source_protocol::{
    ForgeActResult, ForgeAction, ForgeCommentsAnswer, ForgeCommentsParams, ForgeItemDetail, ForgeItemKind, ForgeItemParams, ForgeJobLogAnswer, ForgeJobLogParams, ForgeLabelJoin, ForgeListAnswer, ForgeListFilter, ForgeListParams,
    ForgeReposAnswer, ForgeReposParams, ForgeRunAnswer, ForgeRunParams, ForgeRunsAnswer, ForgeRunsParams, ForgeSearchParams, ForgeStateFilter, ForgeStatusesAnswer, ForgeStatusesParams,
};

/// The number of files of a commit that was asked with `per_page=1` (FRG-280): the number of the last page the `Link` header names; without a header the files of the
/// answer. None where a header is there and does not say: the one file of the page is not the number.
fn files_of_commit(link: Option<&str>, commit: &Value) -> Option<u32> {
    let len = u32::try_from(commit.get("files")?.as_array()?.len()).ok()?;
    match link {
        Some(l) if len > 0 => link_last_page(l).filter(|last| *last >= len),
        _ => Some(len),
    }
}

/// The GitHub backend: no state, everything it needs is in the [`Cx`].
pub struct Github;

/// The items per page of the comments (FRG-019: views take 30).
const COMMENTS_PER_PAGE: u32 = 30;

pub(crate) fn state_word(filter: ForgeStateFilter) -> &'static str {
    match filter {
        ForgeStateFilter::Closed => "closed",
        ForgeStateFilter::All => "all",
        ForgeStateFilter::Open | ForgeStateFilter::Unknown => "open",
    }
}

/// The JSON array of an answer.
pub(crate) fn array(reply: &Reply) -> Result<Vec<Value>, ForgeError> {
    match reply.json()? {
        Value::Array(a) => Ok(a),
        _ => Err(ForgeError::Parse("a list was expected".into())),
    }
}

/// The next page of an answer, by `Link` and the short page (FRG-019).
fn next_of(reply: &Reply, page: u32, per_page: u32, raw: usize) -> Option<u32> {
    next_page(page, per_page, raw, reply.header("link"), None)
}

/// The part of a query that names a further page; the first one is asked without it.
fn page_query(page: u32) -> String {
    if page > 1 {
        format!("&page={page}")
    } else {
        String::new()
    }
}

pub(crate) fn number_id(id: &str) -> Result<&str, ForgeError> {
    if !id.is_empty() && id.len() <= 12 && id.bytes().all(|b| b.is_ascii_digit()) {
        Ok(id)
    } else {
        Err(ForgeError::Setup("an issue or pull request is named by its number".into()))
    }
}

pub(crate) fn sha_id(id: &str) -> Result<&str, ForgeError> {
    if (4..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(id)
    } else {
        Err(ForgeError::Setup("a commit is named by its sha".into()))
    }
}

/// Whether a list is asked of the search (the account's own items, a free text, labels of pull requests, two or more labels of issues), which the list endpoints cannot
/// narrow: the issues endpoint documents `labels` as a list without saying how it joins, the search documents both joins (FRG-115).
fn wants_search(kind: ForgeItemKind, f: &ForgeListFilter) -> bool {
    f.mine || f.assigned || f.review_requested || !f.query.trim().is_empty() || (kind == ForgeItemKind::Pull && !f.labels.is_empty()) || f.labels.len() > 1
}

/// The search text of a narrowed list of issues or pull requests of `repo`.
fn search_text(repo: &str, kind: ForgeItemKind, f: &ForgeListFilter) -> String {
    let mut q = vec![format!("repo:{repo}"), if kind == ForgeItemKind::Pull { "is:pr".to_string() } else { "is:issue".to_string() }];
    match f.state {
        ForgeStateFilter::Closed => q.push("is:closed".into()),
        ForgeStateFilter::All => {}
        ForgeStateFilter::Open | ForgeStateFilter::Unknown => q.push("is:open".into()),
    }
    for (on, term) in [(f.mine, "author:@me"), (f.assigned, "assignee:@me"), (f.review_requested && kind == ForgeItemKind::Pull, "review-requested:@me")] {
        if on {
            q.push(term.to_string());
        }
    }
    let quoted: Vec<String> = f.labels.iter().map(|l| format!("\"{}\"", l.replace('"', ""))).collect();
    match f.label_join {
        // `label:"a","b"` is "a or b", repeated `label:` qualifiers are "a and b"
        ForgeLabelJoin::Or | ForgeLabelJoin::Unknown if !quoted.is_empty() => q.push(format!("label:{}", quoted.join(","))),
        _ => q.extend(quoted.iter().map(|l| format!("label:{l}"))),
    }
    let free: String = f.query.chars().filter(|c| !c.is_control()).collect();
    if !free.trim().is_empty() {
        q.push(free.trim().to_string());
    }
    q.join(" ")
}

/// Rows and details of the items of one page of issues, pull requests or a search; an item that cannot be read is a row of its own (FRG-015). `kind_of` says which kind an
/// element is, `None` leaves it out (a pull request among the issues).
pub(crate) fn rows(ctx: Ctx, page: u32, list: &[Value], kind_of: impl Fn(&Value) -> Option<ForgeItemKind>) -> (Vec<shale_source_protocol::ForgeItem>, Vec<ForgeItemDetail>) {
    let (mut items, mut details) = (Vec::new(), Vec::new());
    for (index, v) in list.iter().enumerate() {
        let Some(kind) = kind_of(v) else { continue };
        match map::item(ctx, v, kind) {
            Ok(item) => {
                items.push(item);
                details.extend(map::detail(ctx, v, kind).ok());
            }
            Err(_) => items.push(map::unreadable(ctx, kind, page, index)),
        }
    }
    (items, details)
}

pub(crate) fn fetched<T>(reply: &Reply, value: impl FnOnce() -> Result<T, ForgeError>) -> Result<Fetch<T>, ForgeError> {
    if reply.not_modified() {
        return Ok(Fetch::NotModified);
    }
    Ok(Fetch::Fresh { value: value()?, etag: reply.etag() })
}

/// A page of the search: the text, the page, and what the items belong to when the caller knows it (`repo`) or which kind only is wanted (`kind`).
struct Search<'a> {
    text: String,
    page: u32,
    per_page: u32,
    repo: Option<&'a str>,
    kind: Option<ForgeItemKind>,
}

impl Github {
    fn search_page(&self, cx: &Cx, q: &Search, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError> {
        let Search { page, per_page, repo, kind, .. } = *q;
        let reply = cx.get(&format!("/search/issues?q={}&per_page={per_page}&page={page}&sort=updated&order=desc", encode(&q.text)), etag)?;
        fetched(&reply, || {
            let v = reply.json()?;
            let list = v.get("items").and_then(Value::as_array).ok_or_else(|| ForgeError::Parse("a search answer has no items".into()))?;
            let mut items = Vec::new();
            let mut details = Vec::new();
            for (index, el) in list.iter().enumerate() {
                let item_kind = if el.get("pull_request").is_some() { ForgeItemKind::Pull } else { ForgeItemKind::Issue };
                let Some(item_repo) = repo.map(str::to_string).or_else(|| map::repo_of_url(el)) else { continue };
                if kind.is_some_and(|k| k != item_kind) {
                    continue;
                }
                let ctx = Ctx { account: &cx.account.id, repo: &item_repo };
                match map::item(ctx, el, item_kind) {
                    Ok(item) => {
                        items.push(item);
                        details.extend(map::detail(ctx, el, item_kind).ok());
                    }
                    Err(_) => items.push(map::unreadable(ctx, item_kind, page, index)),
                }
            }
            let total = v.get("total_count").and_then(Value::as_u64);
            let next_page = next_of(&reply, page, per_page, list.len());
            Ok(Listed { answer: ForgeListAnswer { items, next_page, total, stale: false, fetched_at: String::new(), approximate: false }, details })
        })
    }

    fn list_endpoint(&self, cx: &Cx, p: &ForgeListParams, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError> {
        let repo = cx.account.repo_path(&p.repo);
        let (state, n, page) = (state_word(p.filter.state), p.per_page, p.page);
        let ctx = Ctx { account: &cx.account.id, repo: &p.repo };
        let target = match p.kind {
            ForgeItemKind::Issue => {
                let labels = if p.filter.labels.is_empty() { String::new() } else { format!("&labels={}", p.filter.labels.iter().map(|l| encode(l)).collect::<Vec<_>>().join("%2C")) };
                format!("/repos/{repo}/issues?state={state}&per_page={n}&page={page}&sort=updated&direction=desc{labels}")
            }
            ForgeItemKind::Pull => format!("/repos/{repo}/pulls?state={state}&per_page={n}&page={page}&sort=updated&direction=desc"),
            _ => format!("/repos/{repo}/commits?per_page={n}&page={page}{}", p.filter.branch.as_deref().map(|name| format!("&sha={}", encode(name))).unwrap_or_default()),
        };
        let reply = cx.get(&target, etag)?;
        fetched(&reply, || {
            let list = array(&reply)?;
            let (items, details) = match p.kind {
                ForgeItemKind::Issue => rows(ctx, page, &list, |v| v.get("pull_request").is_none().then_some(ForgeItemKind::Issue)),
                ForgeItemKind::Pull => rows(ctx, page, &list, |_| Some(ForgeItemKind::Pull)),
                _ => (list.iter().enumerate().map(|(i, v)| map::commit_item(ctx, v).unwrap_or_else(|_| map::unreadable(ctx, ForgeItemKind::Commit, page, i))).collect(), vec![]),
            };
            let next_page = next_of(&reply, page, n, list.len());
            Ok(Listed { answer: ForgeListAnswer { items, next_page, total: None, stale: false, fetched_at: String::new(), approximate: false }, details })
        })
    }

    fn runs_as_list(&self, cx: &Cx, p: &ForgeListParams, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError> {
        let runs = ForgeRunsParams { account: p.account.clone(), repo: p.repo.clone(), branch: None, page: p.page };
        Ok(match self.runs(cx, &runs, etag)? {
            Fetch::NotModified => Fetch::NotModified,
            Fetch::Fresh { value, etag } => {
                let ctx = Ctx { account: &cx.account.id, repo: &p.repo };
                let items = value.runs.iter().map(|r| map::run_item(ctx, r)).collect();
                Fetch::Fresh { value: Listed { answer: ForgeListAnswer { items, next_page: value.next_page, total: None, stale: false, fetched_at: String::new(), approximate: false }, details: vec![] }, etag }
            }
        })
    }
}

impl Backend for Github {
    fn repos(&self, cx: &Cx, p: &ForgeReposParams, etag: Option<&str>) -> Result<Fetch<ForgeReposAnswer>, ForgeError> {
        if !p.names.is_empty() {
            return named_repos(&p.names, |name| {
                let reply = cx.get(&format!("/repos/{}", cx.account.repo_path(name)), None)?;
                map::repo(&p.account, &reply.json()?).map_err(ForgeError::Parse)
            });
        }
        // every repository the account can see, by full name so that a later page does not reorder an earlier one (FRG-291)
        let reply = cx.get(&format!("/user/repos?per_page=30&page={}&sort=full_name&direction=asc", p.page), etag)?;
        fetched(&reply, || {
            let list = array(&reply)?;
            let repos = list.iter().filter_map(|v| map::repo(&p.account, v).ok()).collect();
            Ok(ForgeReposAnswer { repos, next_page: next_of(&reply, p.page, 30, list.len()), missing: Vec::new() })
        })
    }

    /// The pull requests are the pages of a list of one a page (`rel="last"`); the repository's own `open_issues_count` holds them too, so the issues are what is left of it.
    /// Without the number of pull requests the issues are not known either, and a failed second request leaves only them unknown.
    fn counts(&self, cx: &Cx, repo: &str) -> Result<RepoCounts, ForgeError> {
        let path = cx.account.repo_path(repo);
        let reply = cx.get(&format!("/repos/{path}/pulls?state=open&per_page=1"), None)?;
        let pulls = count_of_one_per_page(reply.header("link"), array(&reply)?.len());
        let issues = pulls.and_then(|p| {
            let whole = cx.get(&format!("/repos/{path}"), None).ok()?.json().ok()?;
            crate::parse::count_opt(&whole, "open_issues_count").map(|n| n.saturating_sub(p))
        });
        Ok(RepoCounts { issues, pulls })
    }

    fn list(&self, cx: &Cx, p: &ForgeListParams, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError> {
        match p.kind {
            ForgeItemKind::Issue | ForgeItemKind::Pull if wants_search(p.kind, &p.filter) => {
                self.search_page(cx, &Search { text: search_text(&p.repo, p.kind, &p.filter), page: p.page, per_page: p.per_page, repo: Some(&p.repo), kind: Some(p.kind) }, etag)
            }
            ForgeItemKind::Issue | ForgeItemKind::Pull | ForgeItemKind::Commit => self.list_endpoint(cx, p, etag),
            ForgeItemKind::Run => self.runs_as_list(cx, p, etag),
            ForgeItemKind::Unknown => Err(ForgeError::Setup("a list of a kind this add-on does not know".into())),
        }
    }

    fn detail(&self, cx: &Cx, p: &ForgeItemParams, etag: Option<&str>) -> Result<Fetch<ForgeItemDetail>, ForgeError> {
        let repo = cx.account.repo_path(&p.repo);
        let ctx = Ctx { account: &cx.account.id, repo: &p.repo };
        let (target, kind) = match p.kind {
            ForgeItemKind::Issue => (format!("/repos/{repo}/issues/{}", number_id(&p.id)?), ForgeItemKind::Issue),
            ForgeItemKind::Pull => (format!("/repos/{repo}/pulls/{}", number_id(&p.id)?), ForgeItemKind::Pull),
            // one file is enough: the number of files is in `Link`, the sums are in `stats`, and the whole list of a big commit is megabytes (FRG-280)
            ForgeItemKind::Commit => (format!("/repos/{repo}/commits/{}?per_page=1", sha_id(&p.id)?), ForgeItemKind::Commit),
            ForgeItemKind::Run => return Err(ForgeError::NotBuilt("Opening a single CI run is asked with its own request, forge/run.".into())),
            ForgeItemKind::Unknown => return Err(ForgeError::Setup("an item of a kind this add-on does not know".into())),
        };
        let reply = cx.get(&target, etag)?;
        fetched(&reply, || {
            let v = reply.json()?;
            let detail = if kind == ForgeItemKind::Commit { map::commit_detail(ctx, &v, files_of_commit(reply.header("link"), &v)) } else { map::detail(ctx, &v, kind) };
            detail.map_err(ForgeError::Parse)
        })
    }

    fn comments(&self, cx: &Cx, p: &ForgeCommentsParams, etag: Option<&str>) -> Result<Fetch<ForgeCommentsAnswer>, ForgeError> {
        let repo = cx.account.repo_path(&p.repo);
        let target = match p.kind {
            ForgeItemKind::Issue | ForgeItemKind::Pull => format!("/repos/{repo}/issues/{}/comments?per_page={COMMENTS_PER_PAGE}&page={}", number_id(&p.id)?, p.page),
            ForgeItemKind::Commit => format!("/repos/{repo}/commits/{}/comments?per_page={COMMENTS_PER_PAGE}&page={}", sha_id(&p.id)?, p.page),
            ForgeItemKind::Run | ForgeItemKind::Unknown => return Ok(Fetch::Fresh { value: ForgeCommentsAnswer::default(), etag: None }),
        };
        let reply = cx.get(&target, etag)?;
        fetched(&reply, || {
            let list = array(&reply)?;
            let comments = list.iter().filter_map(|v| map::comment(v).ok()).collect();
            Ok(ForgeCommentsAnswer { comments, next_page: next_of(&reply, p.page, COMMENTS_PER_PAGE, list.len()), stale: false, fetched_at: String::new() })
        })
    }

    fn runs(&self, cx: &Cx, p: &ForgeRunsParams, etag: Option<&str>) -> Result<Fetch<ForgeRunsAnswer>, ForgeError> {
        let repo = cx.account.repo_path(&p.repo);
        let branch = p.branch.as_deref().filter(|b| !b.is_empty()).map(|b| format!("&branch={}", encode(b))).unwrap_or_default();
        let reply = match cx.get(&format!("/repos/{repo}/actions/runs?per_page=30&page={}{branch}", p.page), etag) {
            Ok(reply) => reply,
            // a repository without Actions (or a token that cannot see them) has no runs, not an error (FRG-021)
            Err(ForgeError::NotFound(_)) => return Ok(Fetch::Fresh { value: ForgeRunsAnswer::default(), etag: None }),
            Err(e) => return Err(e),
        };
        fetched(&reply, || {
            let v = reply.json()?;
            let list = v.get("workflow_runs").and_then(Value::as_array).ok_or_else(|| ForgeError::Parse("a runs answer has no workflow_runs".into()))?;
            let runs = list.iter().filter_map(|r| map::run(r).ok()).collect();
            Ok(ForgeRunsAnswer { runs, next_page: next_of(&reply, p.page, 30, list.len()), stale: false, fetched_at: String::new() })
        })
    }

    /// One workflow run, then its jobs (`/actions/runs/{id}/jobs`): a token that may not read the jobs, or a forge without them, gives the run without jobs. The run is asked
    /// without its `ETag`: the state of its jobs moves while the run itself still says it is in progress.
    fn run(&self, cx: &Cx, p: &ForgeRunParams, _etag: Option<&str>) -> Result<Fetch<ForgeRunAnswer>, ForgeError> {
        let repo = cx.account.repo_path(&p.repo);
        let id = number_id(&p.id)?;
        let mut run = map::run(&cx.get(&format!("/repos/{repo}/actions/runs/{id}"), None)?.json()?).map_err(ForgeError::Parse)?;
        let page = p.page.max(1);
        let mut next_page = None;
        match cx.get(&format!("/repos/{repo}/actions/runs/{id}/jobs?per_page=100{}", page_query(page)), None) {
            Ok(reply) => {
                let v = reply.json()?;
                let list = v.get("jobs").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
                next_page = next_of(&reply, page, 100, list.len());
                run.jobs = map::jobs(list);
            }
            Err(ForgeError::NotFound(_) | ForgeError::Forbidden(_)) => {}
            Err(e) => return Err(e),
        }
        Ok(Fetch::Fresh { value: ForgeRunAnswer { run, next_page, stale: false, fetched_at: String::new() }, etag: None })
    }

    fn statuses(&self, cx: &Cx, p: &ForgeStatusesParams, _etag: Option<&str>) -> Result<Fetch<ForgeStatusesAnswer>, ForgeError> {
        let repo = cx.account.repo_path(&p.repo);
        let sha = sha_id(&p.sha)?;
        let mut statuses = Vec::new();
        // half a page of each of the two sources, so that both together are one page of the answer (FRG-237)
        let page = p.page.max(1);
        let reply = cx.get(&format!("/repos/{repo}/commits/{sha}/status?per_page=50{}", page_query(page)), None)?;
        let combined = reply.json()?;
        let listed = combined.get("statuses").and_then(Value::as_array).map_or(0, Vec::len);
        let mut next_page = next_of(&reply, page, 50, listed);
        for s in combined.get("statuses").and_then(Value::as_array).into_iter().flatten() {
            statuses.extend(map::status(crate::parse::text(s, "context"), map::ci_of_status(crate::parse::text(s, "state")), crate::parse::text(s, "description"), crate::parse::text(s, "target_url")));
        }
        // a token that cannot read check runs has the statuses alone
        match cx.get(&format!("/repos/{repo}/commits/{sha}/check-runs?per_page=50{}", page_query(page)), None) {
            Ok(reply) => {
                let v = reply.json()?;
                let listed = v.get("check_runs").and_then(Value::as_array).map_or(0, Vec::len);
                next_page = next_page.or_else(|| next_of(&reply, page, 50, listed));
                for c in v.get("check_runs").and_then(Value::as_array).into_iter().flatten() {
                    let ci = map::ci_of_run(crate::parse::text(c, "status"), crate::parse::text(c, "conclusion"));
                    statuses.extend(map::status(crate::parse::text(c, "name"), ci, "", crate::parse::text(c, "html_url")));
                }
            }
            Err(ForgeError::NotFound(_) | ForgeError::Forbidden(_)) => {}
            Err(e) => return Err(e),
        }
        statuses.truncate(shale_source_protocol::MAX_FORGE_PAGE);
        let state = map::combined(&statuses);
        Ok(Fetch::Fresh { value: ForgeStatusesAnswer { state, statuses, next_page, stale: false, fetched_at: String::new() }, etag: None })
    }

    fn search(&self, cx: &Cx, p: &ForgeSearchParams, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError> {
        let kind_term = match p.kind {
            Some(ForgeItemKind::Issue) => " is:issue",
            Some(ForgeItemKind::Pull) => " is:pr",
            _ => "",
        };
        let q: String = p.query.chars().filter(|c| !c.is_control()).collect();
        let kind = p.kind.filter(|k| matches!(k, ForgeItemKind::Issue | ForgeItemKind::Pull));
        self.search_page(cx, &Search { text: format!("{}{kind_term}", q.trim()), page: p.page, per_page: 30, repo: None, kind }, etag)
    }

    fn act(&self, cx: &Cx, action: &ForgeAction) -> ForgeActResult {
        write::act(cx, write::Dialect::Github, action)
    }

    fn act_lookup(&self, cx: &Cx, action: &ForgeAction, since_ms: u64) -> Result<Option<ForgeActResult>, ForgeError> {
        lookup::lookup(cx, write::Dialect::Github, action, since_ms)
    }

    fn job_log(&self, cx: &Cx, p: &ForgeJobLogParams) -> Result<ForgeJobLogAnswer, ForgeError> {
        let job = crate::job_log::job_number(&p.job)?;
        crate::job_log::fetch(cx, &format!("/repos/{}/actions/jobs/{job}/logs", cx.account.repo_path(&p.repo)))
    }

    fn check(&self, cx: &Cx) -> Result<Checked, ForgeError> {
        let v = cx.get("/user", None)?.json()?;
        let login = crate::sanitize::line(crate::parse::text(&v, "login"), 256);
        let name = crate::sanitize::line(crate::parse::text(&v, "name"), 256);
        if login.is_empty() {
            return Err(ForgeError::Parse("no user in the answer of /user".into()));
        }
        let who = if name.is_empty() { login.clone() } else { format!("{name} ({login})") };
        let mut lines = vec![format!("Signed in to GitHub as {who}."), format!("Shale talks to the GitHub REST API, version {}.", crate::client::GITHUB_API_VERSION)];
        lines.push(if cx.account.write { "Shale may write with this account when you confirm it; the token needs write scopes for that.".into() } else { "Shale only reads with this account.".into() });
        Ok(Checked { login, name, lines })
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
