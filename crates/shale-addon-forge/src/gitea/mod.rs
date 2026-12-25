//! The Gitea backend (FRG-160): one client for Gitea, Forgejo and Codeberg, which share the REST API `/api/v1`. It reads the same plain types as the GitHub backend; the
//! differences are in here. A page holds at most 50 items (`limit`, the server's cap; views ask 30), the next page comes from `Link` or, without it, `X-Total-Count`
//! (FRG-161). The forge sends no `ETag`, so a refresh of the first page of an issue list asks what changed since the newest item with `since` (FRG-162). Issues are asked
//! with `type=issues`, pull requests from `/pulls` (FRG-163). The CI state of a commit is its combined status, the runs come from `/actions/runs` (FRG-164), and
//! "Check the account" tells Gitea and Forgejo apart by `/version` (FRG-165). Issues, pull requests, comments, commits and repositories are mapped by `github::map`.

pub(crate) mod map;
pub(crate) mod words;

use crate::account::Checked;
use crate::backend::{named_repos, Backend, Cx, Fetch, Listed};
use crate::client::{encode, Reply};
use crate::error::ForgeError;
use crate::github::map::{self as shared, Ctx};
use crate::github::{array, fetched, lookup, number_id, rows, sha_id, state_word, write};
use crate::page::{next_page, INDEX_PAGE_GITEA, VIEW_PAGE};
use serde_json::Value;
use shale_source_protocol::{
    ForgeActResult, ForgeAction, ForgeCommentsAnswer, ForgeCommentsParams, ForgeItem, ForgeItemDetail, ForgeItemKind, ForgeItemParams, ForgeJob, ForgeJobLogAnswer, ForgeJobLogParams, ForgeKind, ForgeLabelJoin, ForgeListAnswer,
    ForgeListFilter, ForgeListParams, ForgeReposAnswer, ForgeReposParams, ForgeRunAnswer, ForgeRunParams, ForgeRunsAnswer, ForgeRunsParams, ForgeSearchParams, ForgeStatusesAnswer, ForgeStatusesParams,
};
use words::Asked;

/// The Gitea backend: no state, everything it needs is in the [`Cx`].
pub struct Gitea;

/// A page size the server honours: 1 to its cap of 50.
fn limit(per_page: u32) -> u32 {
    per_page.clamp(1, INDEX_PAGE_GITEA)
}

/// The number the server counted for the whole query (`X-Total-Count`).
fn total_of(reply: &Reply) -> Option<u64> {
    reply.header("x-total-count").and_then(|t| t.trim().parse().ok())
}

/// The next page of an answer: by `Link`; without it by the total, which Gitea and Forgejo send on every list; without either by the short page (FRG-161).
fn next_of(reply: &Reply, page: u32, per_page: u32, raw: usize) -> Option<u32> {
    match (reply.header("link"), total_of(reply)) {
        (None, Some(total)) => (u64::from(page) * u64::from(per_page) < total).then(|| page.saturating_add(1)),
        (link, _) => next_page(page, per_page, raw, link, None),
    }
}

/// The validator of the first page of an issue list, in place of an `ETag` (FRG-162): the newest change on the page and how many items changed at that second.
const SINCE: &str = "since:";

/// The validator of a page of issues, or none when it cannot tell (the page is empty, an item has no time, or the page is all one second).
fn validator(list: &[Value], per_page: u32) -> Option<String> {
    let times: Vec<&str> = list.iter().map(|v| crate::parse::text(v, "updated_at")).collect();
    let newest = times.iter().copied().max().filter(|t| !crate::sanitize::time(t).is_empty())?;
    let ties = times.iter().filter(|t| **t == newest).count();
    (ties < per_page as usize).then(|| format!("{SINCE}{newest}:{ties}"))
}

/// The newest time and the number of items at it that a validator holds.
fn parse_validator(v: &str) -> Option<(&str, u64)> {
    let (time, ties) = v.strip_prefix(SINCE)?.rsplit_once(':')?;
    if crate::sanitize::time(time).is_empty() {
        return None;
    }
    Some((time, ties.parse().ok()?))
}

/// The query (without paging) of a list of issues, or of pull requests read through the issues endpoint. `mine` and `assigned` need the account's login, one request.
fn issue_query(cx: &Cx, p: &ForgeListParams, kind: &str, free: &str) -> Result<String, ForgeError> {
    let f = &p.filter;
    let mut q = format!("state={}&type={kind}&sort=recentupdate", state_word(f.state));
    if !f.labels.is_empty() {
        q.push_str(&format!("&labels={}", f.labels.iter().map(|l| encode(l)).collect::<Vec<_>>().join("%2C")));
    }
    if !free.is_empty() {
        q.push_str(&format!("&q={}", encode(free)));
    }
    if f.mine || f.assigned {
        let login = login(cx)?;
        if f.mine {
            q.push_str(&format!("&created_by={}", encode(&login)));
        }
        if f.assigned {
            q.push_str(&format!("&assigned_by={}", encode(&login)));
        }
    }
    Ok(q)
}

/// Whether a request has any hit; no answer: none that can be told.
fn any_hit(cx: &Cx, target: &str) -> Option<bool> {
    array(&cx.get(target, None).ok()?).ok().map(|list| !list.is_empty())
}

/// Whether the forge cannot filter this list itself: Gitea and Forgejo's `labels` is "any of", so AND of two or more labels is the add-on's (FRG-141).
fn all_labels_locally(f: &ForgeListFilter) -> bool {
    f.labels.len() > 1 && f.label_join == ForgeLabelJoin::And
}

/// Keeps the items that carry every checked label (names compared without regard to case, as Gitea matches them) and their details.
fn keep_with_all(items: &mut Vec<ForgeItem>, details: &mut Vec<ForgeItemDetail>, wanted: &[String]) {
    items.retain(|i| wanted.iter().all(|w| i.labels.iter().any(|l| l.name.eq_ignore_ascii_case(w))));
    details.retain(|d| items.iter().any(|i| i.id == d.item.id && i.kind == d.item.kind));
}

/// The login of the account's user.
fn login(cx: &Cx) -> Result<String, ForgeError> {
    let user = cx.get("/user", None)?.json()?;
    let login = crate::sanitize::line(crate::parse::text(&user, "login"), 256);
    if login.is_empty() {
        return Err(ForgeError::Parse("no user in the answer of /user".into()));
    }
    Ok(login)
}

/// Whether a list narrows beyond the state, which the pulls endpoint cannot.
fn narrowed(p: &ForgeListParams) -> bool {
    let f = &p.filter;
    f.mine || f.assigned || !f.labels.is_empty() || !f.query.trim().is_empty()
}

/// A page of the search over the issues of every repository the token can see: the text, the page, the kind wanted, the repository the items must be of when the caller
/// is a list of one repository, and an extra query (`review_requested=true`).
struct Search<'a> {
    text: &'a str,
    page: u32,
    repo: Option<&'a str>,
    kind: Option<ForgeItemKind>,
    extra: &'a str,
}

impl Gitea {
    fn search_page(&self, cx: &Cx, s: &Search, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError> {
        let kind = match s.kind {
            Some(ForgeItemKind::Issue) => "&type=issues",
            Some(ForgeItemKind::Pull) => "&type=pulls",
            _ => "",
        };
        let extra = if s.extra.is_empty() { String::new() } else { format!("&{}", s.extra) };
        let asked = Asked::new(cx.account.kind, s.text);
        let target = |q: &str, page: u32| format!("/repos/issues/search?q={}&state=all&limit={VIEW_PAGE}&page={page}{kind}{extra}", encode(q));
        let reply = cx.get(&target(&asked.q, s.page), etag)?;
        fetched(&reply, || {
            let mut list = array(&reply)?;
            let drops = asked.drops(cx, &list, s.repo, |q| any_hit(cx, &target(q, 1))) == Some(true);
            let (mut items, mut details) = (Vec::new(), Vec::new());
            for (index, el) in list.iter_mut().enumerate() {
                let item_kind = if map::is_plain_issue(el) { ForgeItemKind::Issue } else { ForgeItemKind::Pull };
                let Some(item_repo) = map::repo_of(el) else { continue };
                if s.kind.is_some_and(|k| k != item_kind) || s.repo.is_some_and(|r| r != item_repo) || (drops && !asked.holds(el, &item_repo)) {
                    continue;
                }
                map::hoist_pull_request(el);
                let ctx = Ctx { account: &cx.account.id, repo: &item_repo };
                match shared::item(ctx, el, item_kind) {
                    Ok(item) => {
                        items.push(item);
                        details.extend(shared::detail(ctx, el, item_kind).ok());
                    }
                    Err(_) => items.push(shared::unreadable(ctx, item_kind, s.page, index)),
                }
            }
            let next_page = next_of(&reply, s.page, VIEW_PAGE, list.len());
            let total = if drops { None } else { total_of(&reply) };
            Ok(Listed { answer: ForgeListAnswer { items, next_page, total, stale: false, fetched_at: String::new(), approximate: drops }, details })
        })
    }

    /// Whether nothing of the first page's query changed since the validator: one request for the count of what changed at or after its time (FRG-162).
    fn unchanged(&self, cx: &Cx, repo: &str, query: &str, validator: &str) -> Result<bool, ForgeError> {
        let Some((since, ties)) = parse_validator(validator) else { return Ok(false) };
        let reply = cx.get(&format!("/repos/{repo}/issues?{query}&limit=1&page=1&since={}", encode(since)), None)?;
        Ok(total_of(&reply) == Some(ties))
    }

    fn issues(&self, cx: &Cx, p: &ForgeListParams, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError> {
        let repo = cx.account.repo_path(&p.repo);
        let n = limit(p.per_page);
        let asked = Asked::new(cx.account.kind, &p.filter.query);
        let query = issue_query(cx, p, "issues", &asked.q)?;
        if let (Some(v), 1) = (etag, p.page) {
            if self.unchanged(cx, &repo, &query, v)? {
                return Ok(Fetch::NotModified);
            }
        }
        let reply = cx.get(&format!("/repos/{repo}/issues?{query}&limit={n}&page={}", p.page), None)?;
        let ctx = Ctx { account: &cx.account.id, repo: &p.repo };
        let list = array(&reply)?;
        let told = asked.drops(cx, &list, Some(&p.repo), |q| any_hit(cx, &format!("/repos/{repo}/issues?{}&limit={n}&page=1", issue_query(cx, p, "issues", q).ok()?)));
        let drops = told == Some(true);
        let (mut items, mut details) = rows(ctx, p.page, &list, |v| (map::is_plain_issue(v) && (!drops || asked.holds(v, &p.repo))).then_some(ForgeItemKind::Issue));
        let local = all_labels_locally(&p.filter);
        if local {
            keep_with_all(&mut items, &mut details, &p.filter.labels);
        }
        let approximate = local || drops;
        let answer = ForgeListAnswer { items, next_page: next_of(&reply, p.page, n, list.len()), total: if approximate { None } else { total_of(&reply) }, stale: false, fetched_at: String::new(), approximate };
        // a list whose words could not be checked (FRG-311) has no validator: a refresh asks for it whole and probes again
        let etag = validator(&list, n).filter(|_| p.page == 1 && told.is_some());
        Ok(Fetch::Fresh { value: Listed { answer, details }, etag })
    }

    fn pulls(&self, cx: &Cx, p: &ForgeListParams, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError> {
        let repo = cx.account.repo_path(&p.repo);
        let n = limit(p.per_page);
        // the pulls endpoint takes the state alone; a narrower list is the issues endpoint's, which names the pull requests of it with `type=pulls` and has no branches
        let asked = Asked::new(cx.account.kind, &p.filter.query);
        let target = if narrowed(p) {
            format!("/repos/{repo}/issues?{}&limit={n}&page={}", issue_query(cx, p, "pulls", &asked.q)?, p.page)
        } else {
            format!("/repos/{repo}/pulls?state={}&limit={n}&page={}&sort=recentupdate", state_word(p.filter.state), p.page)
        };
        let reply = cx.get(&target, etag)?;
        let ctx = Ctx { account: &cx.account.id, repo: &p.repo };
        fetched(&reply, || {
            let mut list = array(&reply)?;
            list.iter_mut().for_each(map::hoist_pull_request);
            let drops = asked.drops(cx, &list, Some(&p.repo), |q| any_hit(cx, &format!("/repos/{repo}/issues?{}&limit={n}&page=1", issue_query(cx, p, "pulls", q).ok()?))) == Some(true);
            let (mut items, mut details) = rows(ctx, p.page, &list, |v| (!drops || asked.holds(v, &p.repo)).then_some(ForgeItemKind::Pull));
            let local = all_labels_locally(&p.filter);
            if local {
                keep_with_all(&mut items, &mut details, &p.filter.labels);
            }
            let approximate = local || drops;
            Ok(Listed { answer: ForgeListAnswer { items, next_page: next_of(&reply, p.page, n, list.len()), total: if approximate { None } else { total_of(&reply) }, stale: false, fetched_at: String::new(), approximate }, details })
        })
    }

    fn commits(&self, cx: &Cx, p: &ForgeListParams, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError> {
        let repo = cx.account.repo_path(&p.repo);
        let n = limit(p.per_page);
        let reply = cx.get(&format!("/repos/{repo}/commits?limit={n}&page={}&stat=false&verification=false&files=false{}", p.page, p.filter.branch.as_deref().map(|name| format!("&sha={}", encode(name))).unwrap_or_default()), etag)?;
        let ctx = Ctx { account: &cx.account.id, repo: &p.repo };
        fetched(&reply, || {
            let list = array(&reply)?;
            let items: Vec<ForgeItem> = list.iter().enumerate().map(|(i, v)| shared::commit_item(ctx, v).unwrap_or_else(|_| shared::unreadable(ctx, ForgeItemKind::Commit, p.page, i))).collect();
            let answer = ForgeListAnswer { items, next_page: next_of(&reply, p.page, n, list.len()), total: total_of(&reply), stale: false, fetched_at: String::new(), approximate: false };
            Ok(Listed { answer, details: vec![] })
        })
    }

    fn runs_as_list(&self, cx: &Cx, p: &ForgeListParams, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError> {
        let runs = ForgeRunsParams { account: p.account.clone(), repo: p.repo.clone(), branch: None, page: p.page };
        Ok(match self.runs(cx, &runs, etag)? {
            Fetch::NotModified => Fetch::NotModified,
            Fetch::Fresh { value, etag } => {
                let ctx = Ctx { account: &cx.account.id, repo: &p.repo };
                let items = value.runs.iter().map(|r| shared::run_item(ctx, r)).collect();
                Fetch::Fresh { value: Listed { answer: ForgeListAnswer { items, next_page: value.next_page, total: None, stale: false, fetched_at: String::new(), approximate: false }, details: vec![] }, etag }
            }
        })
    }
}

impl Backend for Gitea {
    fn repos(&self, cx: &Cx, p: &ForgeReposParams, etag: Option<&str>) -> Result<Fetch<ForgeReposAnswer>, ForgeError> {
        if !p.names.is_empty() {
            return named_repos(&p.names, |name| {
                let reply = cx.get(&format!("/repos/{}", cx.account.repo_path(name)), None)?;
                map::repo(&p.account, &reply.json()?).map_err(ForgeError::Parse)
            });
        }
        // Forgejo sorts by owner and name (FRG-291); one that is too old to know the word refuses it, and is asked by name alone. Gitea takes no order and sorts by name.
        let list = |order: &str, etag| cx.get(&format!("/user/repos?limit={VIEW_PAGE}&page={}{order}", p.page), etag);
        let reply = match cx.account.kind {
            ForgeKind::Forgejo => match list("&order_by=alphabetically", etag) {
                Err(ForgeError::Status { code: 422, .. }) => list("&order_by=name", etag),
                other => other,
            },
            _ => list("", etag),
        }?;
        fetched(&reply, || {
            let list = array(&reply)?;
            let repos = list.iter().filter_map(|v| map::repo(&p.account, v).ok()).collect();
            Ok(ForgeReposAnswer { repos, next_page: next_of(&reply, p.page, VIEW_PAGE, list.len()), missing: Vec::new() })
        })
    }

    fn list(&self, cx: &Cx, p: &ForgeListParams, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError> {
        match p.kind {
            ForgeItemKind::Issue => self.issues(cx, p, etag),
            ForgeItemKind::Pull if p.filter.review_requested => self.search_page(cx, &Search { text: &p.filter.query, page: p.page, repo: Some(&p.repo), kind: Some(ForgeItemKind::Pull), extra: "review_requested=true" }, etag),
            ForgeItemKind::Pull => self.pulls(cx, p, etag),
            ForgeItemKind::Commit => self.commits(cx, p, etag),
            ForgeItemKind::Run => self.runs_as_list(cx, p, etag),
            ForgeItemKind::Unknown => Err(ForgeError::Setup("a list of a kind this add-on does not know".into())),
        }
    }

    fn detail(&self, cx: &Cx, p: &ForgeItemParams, etag: Option<&str>) -> Result<Fetch<ForgeItemDetail>, ForgeError> {
        let repo = cx.account.repo_path(&p.repo);
        let ctx = Ctx { account: &cx.account.id, repo: &p.repo };
        let target = match p.kind {
            ForgeItemKind::Issue => format!("/repos/{repo}/issues/{}", number_id(&p.id)?),
            ForgeItemKind::Pull => format!("/repos/{repo}/pulls/{}", number_id(&p.id)?),
            ForgeItemKind::Commit => format!("/repos/{repo}/git/commits/{}?stat=true&files=true&verification=false", sha_id(&p.id)?),
            ForgeItemKind::Run => return Err(ForgeError::NotBuilt("Opening a single CI run is asked with its own request, forge/run.".into())),
            ForgeItemKind::Unknown => return Err(ForgeError::Setup("an item of a kind this add-on does not know".into())),
        };
        let reply = cx.get(&target, etag)?;
        fetched(&reply, || {
            let mut v = reply.json()?;
            map::hoist_pull_request(&mut v);
            let detail = if p.kind == ForgeItemKind::Commit { shared::commit_detail(ctx, &v, v.get("files").and_then(Value::as_array).and_then(|files| u32::try_from(files.len()).ok())) } else { shared::detail(ctx, &v, p.kind) };
            detail.map_err(ForgeError::Parse)
        })
    }

    fn comments(&self, cx: &Cx, p: &ForgeCommentsParams, etag: Option<&str>) -> Result<Fetch<ForgeCommentsAnswer>, ForgeError> {
        let repo = cx.account.repo_path(&p.repo);
        let target = match p.kind {
            ForgeItemKind::Issue | ForgeItemKind::Pull => format!("/repos/{repo}/issues/{}/comments?limit={INDEX_PAGE_GITEA}&page={}", number_id(&p.id)?, p.page),
            // Gitea and Forgejo have no comments on a commit, and no comments on a run
            ForgeItemKind::Commit | ForgeItemKind::Run | ForgeItemKind::Unknown => return Ok(Fetch::Fresh { value: ForgeCommentsAnswer::default(), etag: None }),
        };
        let reply = cx.get(&target, etag)?;
        fetched(&reply, || {
            let list = array(&reply)?;
            let comments = list.iter().filter_map(|v| shared::comment(v).ok()).collect();
            // the answer is not paged on the versions measured (all comments come with any `page`): only a `Link` names a next page, never the length
            Ok(ForgeCommentsAnswer { comments, next_page: next_page(p.page, INDEX_PAGE_GITEA, 0, reply.header("link"), None), stale: false, fetched_at: String::new() })
        })
    }

    fn runs(&self, cx: &Cx, p: &ForgeRunsParams, etag: Option<&str>) -> Result<Fetch<ForgeRunsAnswer>, ForgeError> {
        let repo = cx.account.repo_path(&p.repo);
        let branch = p.branch.as_deref().filter(|b| !b.is_empty()).map(|b| format!("&branch={}", encode(b))).unwrap_or_default();
        let reply = match cx.get(&format!("/repos/{repo}/actions/runs?limit={VIEW_PAGE}&page={}{branch}", p.page), etag) {
            Ok(reply) => reply,
            // an instance or a repository without Actions has no runs: the view is empty, not an error (FRG-021)
            Err(ForgeError::NotFound(_)) => return Ok(Fetch::Fresh { value: ForgeRunsAnswer::default(), etag: None }),
            Err(e) => return Err(e),
        };
        fetched(&reply, || {
            let v = reply.json()?;
            let list = v.get("workflow_runs").and_then(Value::as_array).ok_or_else(|| ForgeError::Parse("a runs answer has no workflow_runs".into()))?;
            let runs = list.iter().filter_map(|r| map::run(r).ok()).collect();
            Ok(ForgeRunsAnswer { runs, next_page: next_of(&reply, p.page, VIEW_PAGE, list.len()), stale: false, fetched_at: String::new() })
        })
    }

    /// One run, then its jobs: Gitea 1.27 and Forgejo 17 answer `/actions/runs/{id}/jobs`; Forgejo 15 has no such address (a 404), and its jobs are then the statuses of the run's commit.
    /// A token that may not read them gives the run without jobs; the jobs are never an error of the view.
    fn run(&self, cx: &Cx, p: &ForgeRunParams, _etag: Option<&str>) -> Result<Fetch<ForgeRunAnswer>, ForgeError> {
        let repo = cx.account.repo_path(&p.repo);
        let id = number_id(&p.id)?;
        let mut run = map::run(&cx.get(&format!("/repos/{repo}/actions/runs/{id}"), None)?.json()?).map_err(ForgeError::Parse)?;
        let page = p.page.max(1);
        let mut next_page = None;
        let more = if page > 1 { format!("&page={page}") } else { String::new() };
        match cx.get(&format!("/repos/{repo}/actions/runs/{id}/jobs?limit={INDEX_PAGE_GITEA}{more}"), None) {
            Ok(reply) => {
                let answer = reply.json()?;
                let listed = answer.as_array().or_else(|| answer.get("jobs").and_then(Value::as_array)).map_or(0, Vec::len);
                next_page = next_of(&reply, page, INDEX_PAGE_GITEA, listed);
                run.jobs = map::jobs(&cx.account.url, &answer);
            }
            Err(ForgeError::NotFound(_)) if !run.sha.is_empty() => {
                let asked = ForgeStatusesParams { account: p.account.clone(), repo: p.repo.clone(), sha: run.sha.clone(), page: p.page };
                if let Ok(Fetch::Fresh { value, .. }) = self.statuses(cx, &asked, None) {
                    next_page = value.next_page;
                    run.jobs = value.statuses.into_iter().take(shale_source_protocol::MAX_FORGE_JOBS).map(|s| ForgeJob { id: String::new(), name: s.context, ci: s.ci, url: s.url }).collect();
                }
            }
            Err(ForgeError::NotFound(_) | ForgeError::Forbidden(_)) => {}
            Err(e) => return Err(e),
        }
        Ok(Fetch::Fresh { value: ForgeRunAnswer { run, next_page, stale: false, fetched_at: String::new() }, etag: None })
    }

    fn statuses(&self, cx: &Cx, p: &ForgeStatusesParams, _etag: Option<&str>) -> Result<Fetch<ForgeStatusesAnswer>, ForgeError> {
        let repo = cx.account.repo_path(&p.repo);
        let sha = sha_id(&p.sha)?;
        let page = p.page.max(1);
        let more = if page > 1 { format!("&page={page}") } else { String::new() };
        let reply = cx.get(&format!("/repos/{repo}/commits/{sha}/status?limit={INDEX_PAGE_GITEA}{more}"), None)?;
        let combined = reply.json()?;
        let listed = combined.get("statuses").and_then(Value::as_array).map_or(0, Vec::len);
        let next_page = next_of(&reply, page, INDEX_PAGE_GITEA, listed);
        let mut statuses: Vec<_> = combined
            .get("statuses")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|s| {
                let state = ["status", "state"].iter().map(|k| crate::parse::text(s, k)).find(|t| !t.is_empty()).unwrap_or("");
                let url = map::status_url(&cx.account.url, crate::parse::text(s, "target_url"));
                shared::status(crate::parse::text(s, "context"), map::ci_of_status(state, ""), crate::parse::text(s, "description"), &url)
            })
            .collect();
        statuses.truncate(shale_source_protocol::MAX_FORGE_PAGE);
        let state = shared::combined(&statuses);
        Ok(Fetch::Fresh { value: ForgeStatusesAnswer { state, statuses, next_page, stale: false, fetched_at: String::new() }, etag: None })
    }

    fn search(&self, cx: &Cx, p: &ForgeSearchParams, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError> {
        let q: String = p.query.chars().filter(|c| !c.is_control()).collect();
        let kind = p.kind.filter(|k| matches!(k, ForgeItemKind::Issue | ForgeItemKind::Pull));
        self.search_page(cx, &Search { text: q.trim(), page: p.page, repo: None, kind, extra: "" }, etag)
    }

    fn act(&self, cx: &Cx, action: &ForgeAction) -> ForgeActResult {
        write::act(cx, write::Dialect::Gitea, action)
    }

    fn act_lookup(&self, cx: &Cx, action: &ForgeAction, since_ms: u64) -> Result<Option<ForgeActResult>, ForgeError> {
        lookup::lookup(cx, write::Dialect::Gitea, action, since_ms)
    }

    fn job_log(&self, cx: &Cx, p: &ForgeJobLogParams) -> Result<ForgeJobLogAnswer, ForgeError> {
        let job = crate::job_log::job_number(&p.job)?;
        crate::job_log::fetch(cx, &format!("/repos/{}/actions/jobs/{job}/logs", cx.account.repo_path(&p.repo)))
    }

    fn check(&self, cx: &Cx) -> Result<Checked, ForgeError> {
        let answer = match cx.get("/version", None) {
            Err(ForgeError::NotFound(_)) => return Err(ForgeError::Parse("there is no /api/v1/version at this address".into())),
            other => other?.json()?,
        };
        let version = map::parse_version(crate::parse::text(&answer, "version")).ok_or_else(|| ForgeError::Parse("/api/v1/version holds no version of Gitea or Forgejo".into()))?;
        let user = cx.get("/user", None)?.json()?;
        let login = crate::sanitize::line(crate::parse::text(&user, "login"), 256);
        let name = crate::sanitize::line(crate::parse::text(&user, "full_name"), 256);
        if login.is_empty() {
            return Err(ForgeError::Parse("no user in the answer of /user".into()));
        }
        let who = if name.is_empty() { login.clone() } else { format!("{name} ({login})") };
        let mut lines = vec![format!("Signed in to {} {} as {who}.", version.family(), version.number)];
        if cx.account.kind != ForgeKind::Unknown && cx.account.kind != version.kind {
            lines.push(format!("The server answers as {}; the account says otherwise. Shale keeps your choice and reads both the same way.", version.family()));
        }
        lines.push(version.warning().unwrap_or_else(|| format!("Shale is tested with {} {}.", version.family(), version.number)));
        lines.push(if cx.account.write { "Shale may write with this account when you confirm it; the token needs write scopes for that.".into() } else { "Shale only reads with this account.".into() });
        Ok(Checked { login, name, lines })
    }
}

#[cfg(test)]
#[path = "fixture_tests.rs"]
mod fixture_tests;
#[cfg(test)]
#[path = "tests.rs"]
mod tests;
