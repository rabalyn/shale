//! The GitLab backend (FRG-170): GitLab's REST API (`/api/v4`, CE 19.6) as the plain types of the protocol. A project is addressed by its whole `group/subgroup/project` path,
//! URL-encoded into one path part (FRG-171); an issue or a merge request by its `iid`; merge requests are the pulls. Lists send `per_page` and are paged by number from
//! `x-next-page`, `Link` or the short page, and `x-total` is the footer count (FRG-172); every read sends the `ETag` it has with `If-None-Match` and a 304 keeps the entry
//! (FRG-173). CI is the pipelines (runs, with their jobs on the detail) and the statuses of a commit (FRG-174); notes GitLab wrote itself are no comments (FRG-175). The
//! address of the account may carry a path prefix (a relative URL root, FRG-176). Writes (`write`) and the lookup of a write that was not answered (`lookup`) are FRG-180 to FRG-189.

mod lookup;
mod map;
mod write;

use crate::account::Checked;
use crate::backend::{named_repos, Backend, Cx, Fetch, Listed};
use crate::cache::RepoCounts;
use crate::client::{encode, Reply};
use crate::error::ForgeError;
use crate::page::{count_of_one_per_page, next_page};
use map::Ctx;
use serde_json::Value;
use shale_source_protocol::{
    ForgeActResult, ForgeAction, ForgeCommentsAnswer, ForgeCommentsParams, ForgeItem, ForgeItemDetail, ForgeItemKind, ForgeItemParams, ForgeJobLogAnswer, ForgeJobLogParams, ForgeLabelJoin, ForgeListAnswer, ForgeListFilter, ForgeListParams,
    ForgeReposAnswer, ForgeReposParams, ForgeRunAnswer, ForgeRunParams, ForgeRunsAnswer, ForgeRunsParams, ForgeSearchParams, ForgeStateFilter, ForgeStatusesAnswer, ForgeStatusesParams,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};

/// The GitLab backend: no state, everything it needs is in the [`Cx`].
pub struct Gitlab;

/// The items per page of the comments (FRG-019: views take 30).
const COMMENTS_PER_PAGE: u32 = 30;
/// The newest GitLab the add-on was tried with, as `major.minor` (FRG-020).
const TRIED_MAJOR: u64 = 19;

/// The project in a path of the API: the whole path as one part, `group%2Fsub%2Fproject` (FRG-171).
fn project(repo: &str) -> String {
    encode(repo)
}

/// The address of the web pages of the instance: the API's address without `/api/v4`.
fn web_base(cx: &Cx) -> String {
    cx.account.api.strip_suffix("/api/v4").unwrap_or(&cx.account.api).to_string()
}

fn array(reply: &Reply) -> Result<Vec<Value>, ForgeError> {
    match reply.json()? {
        Value::Array(a) => Ok(a),
        _ => Err(ForgeError::Parse("a list was expected".into())),
    }
}

/// The next page of an answer: `x-next-page` (empty on the last page), else `Link`, else the short page (FRG-019, FRG-172).
/// The part of a query that names a further page; the first one is asked without it.
fn page_query(page: u32) -> String {
    if page > 1 {
        format!("&page={page}")
    } else {
        String::new()
    }
}

fn next_of(reply: &Reply, page: u32, per_page: u32, raw: usize) -> Option<u32> {
    next_page(page, per_page, raw, reply.header("link"), reply.header("x-next-page"))
}

/// The whole count of the query, when GitLab says it (`x-total`; it leaves it out of a very long list).
fn total_of(reply: &Reply) -> Option<u64> {
    reply.header("x-total").and_then(|t| t.trim().parse().ok())
}

fn number_id(id: &str) -> Result<&str, ForgeError> {
    if !id.is_empty() && id.len() <= 12 && id.bytes().all(|b| b.is_ascii_digit()) {
        Ok(id)
    } else {
        Err(ForgeError::Setup("an issue, a merge request or a pipeline is named by its number".into()))
    }
}

fn sha_id(id: &str) -> Result<&str, ForgeError> {
    if (4..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(id)
    } else {
        Err(ForgeError::Setup("a commit is named by its sha".into()))
    }
}

fn state_word(filter: ForgeStateFilter) -> &'static str {
    match filter {
        ForgeStateFilter::Closed => "closed",
        ForgeStateFilter::All => "all",
        ForgeStateFilter::Open | ForgeStateFilter::Unknown => "opened",
    }
}

/// What narrows a list besides its state: labels, the free text, and the person's own items (`scope`; GitLab has one scope, so the own items win over the assigned).
/// GitLab's `labels` keeps the items that have all of them (AND); the REST API documents no "any of" join, so OR is one request for each label (FRG-142).
fn narrowing(f: &ForgeListFilter) -> String {
    let mut out = String::new();
    if !f.labels.is_empty() {
        out.push_str(&format!("&labels={}", f.labels.iter().map(|l| encode(l)).collect::<Vec<_>>().join("%2C")));
    }
    let free: String = f.query.chars().filter(|c| !c.is_control()).collect();
    if !free.trim().is_empty() {
        out.push_str(&format!("&search={}", encode(free.trim())));
    }
    if f.mine {
        out.push_str("&scope=created_by_me");
    } else if f.assigned {
        out.push_str("&scope=assigned_to_me");
    }
    out
}

/// Rows and details of the items of one page of issues, merge requests or a search; an item that cannot be read is a row of its own (FRG-015).
fn rows(ctx: Ctx, page: u32, list: &[Value], kind: ForgeItemKind) -> (Vec<ForgeItem>, Vec<ForgeItemDetail>) {
    let (mut items, mut details) = (Vec::new(), Vec::new());
    for (index, v) in list.iter().enumerate() {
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

fn fetched<T>(reply: &Reply, value: impl FnOnce() -> Result<T, ForgeError>) -> Result<Fetch<T>, ForgeError> {
    if reply.not_modified() {
        return Ok(Fetch::NotModified);
    }
    Ok(Fetch::Fresh { value: value()?, etag: reply.etag() })
}

/// The part of the path of a kind of item: issues and merge requests have notes and award emoji below it.
fn segment(kind: ForgeItemKind) -> Option<&'static str> {
    match kind {
        ForgeItemKind::Issue => Some("issues"),
        ForgeItemKind::Pull => Some("merge_requests"),
        _ => None,
    }
}

/// How a label query identifies an item while detecting repeated pages. Unreadable items can still move a query forward.
#[derive(PartialEq, Eq, Hash)]
enum LabelRowId {
    Number(u64),
    Unreadable(u64),
}

impl LabelRowId {
    fn of(row: &Value) -> Self {
        if let Some(id) = row.get("iid").and_then(Value::as_u64) {
            return Self::Number(id);
        }
        let mut hash = DefaultHasher::new();
        row.to_string().hash(&mut hash);
        Self::Unreadable(hash.finish())
    }
}

/// The unread rows and next server page of one checked label.
struct LabelPages {
    narrowing: String,
    next_page: Option<u32>,
    items: VecDeque<Value>,
    seen: HashSet<LabelRowId>,
}

impl Gitlab {
    /// The award emoji of an issue or a merge request, none when this GitLab or token has no such list.
    fn awards(&self, cx: &Cx, repo: &str, seg: &str, id: &str) -> Result<Option<Vec<Value>>, ForgeError> {
        match cx.get(&format!("/projects/{}/{seg}/{id}/award_emoji?per_page=100", project(repo)), None) {
            Ok(reply) => Ok(Some(array(&reply)?)),
            Err(ForgeError::NotFound(_) | ForgeError::Forbidden(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn items_page(&self, cx: &Cx, p: &ForgeListParams, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError> {
        let seg = segment(p.kind).unwrap_or("issues");
        let ctx = Ctx { account: &cx.account.id, repo: &p.repo };
        let target = |narrowing: &str, page| format!("/projects/{}/{seg}?state={}&per_page={}&page={page}&order_by=updated_at&sort=desc&with_labels_details=true{narrowing}", project(&p.repo), state_word(p.filter.state), p.per_page);
        if p.filter.labels.len() > 1 && p.filter.label_join == ForgeLabelJoin::Or {
            return self.any_label(cx, p, ctx, &target);
        }
        let reply = cx.get(&target(&narrowing(&p.filter), p.page), etag)?;
        fetched(&reply, || {
            let list = array(&reply)?;
            let (items, details) = rows(ctx, p.page, &list, p.kind);
            Ok(Listed { answer: ForgeListAnswer { items, next_page: next_of(&reply, p.page, p.per_page, list.len()), total: total_of(&reply), stale: false, fetched_at: String::new(), approximate: false }, details })
        })
    }

    /// Merges GitLab's one-label queries from their first page to the requested union page. The queries are sorted by change time. Consuming the merged prefix keeps
    /// overflow rows and lets us count a repeated issue number once even when its label queries return it on different pages (FRG-142).
    fn any_label(&self, cx: &Cx, p: &ForgeListParams, ctx: Ctx, target: &impl Fn(&str, u32) -> String) -> Result<Fetch<Listed>, ForgeError> {
        let mut labels = HashSet::new();
        let mut streams: Vec<LabelPages> = p
            .filter
            .labels
            .iter()
            .filter(|label| labels.insert(*label))
            .map(|label| {
                let one = ForgeListFilter { labels: vec![label.clone()], ..p.filter.clone() };
                LabelPages { narrowing: narrowing(&one), next_page: Some(1), items: VecDeque::new(), seen: HashSet::new() }
            })
            .collect();
        let mut remaining = u64::from(p.page.saturating_sub(1)) * u64::from(p.per_page);
        let mut seen = HashSet::new();
        let mut merged = Vec::new();
        let next_page = loop {
            for stream in &mut streams {
                if !stream.items.is_empty() {
                    continue;
                }
                let Some(page) = stream.next_page.take() else { continue };
                let reply = cx.get(&target(&stream.narrowing, page), None)?;
                let list = array(&reply)?;
                let seen_before = stream.seen.len();
                stream.seen.extend(list.iter().map(LabelRowId::of));
                // A server can repeat a full page or send an empty page with a next-page header.
                if stream.seen.len() > seen_before {
                    stream.next_page = next_of(&reply, page, p.per_page, list.len());
                    stream.items = list.into();
                }
            }
            let Some((index, _)) = streams.iter().enumerate().filter_map(|(i, stream)| stream.items.front().map(|row| (i, row))).max_by_key(|(_, row)| {
                let at = crate::parse::text(row, "updated_at");
                (crate::clock::parse_rfc3339(at), at)
            }) else {
                break None;
            };
            let row = streams[index].items.pop_front().expect("the selected stream has a row");
            if row.get("iid").and_then(Value::as_u64).is_some_and(|id| !seen.insert(id)) {
                continue;
            }
            if remaining > 0 {
                remaining -= 1;
            } else if merged.len() == p.per_page as usize {
                break p.page.checked_add(1);
            } else {
                merged.push(row);
            }
        };
        let (items, details) = rows(ctx, p.page, &merged, p.kind);
        Ok(Fetch::Fresh { value: Listed { answer: ForgeListAnswer { items, next_page, total: None, stale: false, fetched_at: String::new(), approximate: true }, details }, etag: None })
    }

    fn commits_page(&self, cx: &Cx, p: &ForgeListParams, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError> {
        let ctx = Ctx { account: &cx.account.id, repo: &p.repo };
        let reply = cx.get(&format!("/projects/{}/repository/commits?per_page={}&page={}{}", project(&p.repo), p.per_page, p.page, p.filter.branch.as_deref().map(|name| format!("&ref_name={}", encode(name))).unwrap_or_default()), etag)?;
        fetched(&reply, || {
            let list = array(&reply)?;
            let items = list.iter().enumerate().map(|(i, v)| map::commit_item(ctx, v).unwrap_or_else(|_| map::unreadable(ctx, ForgeItemKind::Commit, p.page, i))).collect();
            Ok(Listed { answer: ForgeListAnswer { items, next_page: next_of(&reply, p.page, p.per_page, list.len()), total: total_of(&reply), stale: false, fetched_at: String::new(), approximate: false }, details: vec![] })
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

    /// The project of a search result, by its id (one request for each project of a page).
    fn project_path(&self, cx: &Cx, id: u64, known: &mut HashMap<u64, Option<String>>) -> Result<Option<String>, ForgeError> {
        if let Some(path) = known.get(&id) {
            return Ok(path.clone());
        }
        let path = match cx.get(&format!("/projects/{id}"), None) {
            Ok(reply) => map::repo(&cx.account.id, &reply.json()?).ok().map(|r| r.full_name),
            Err(ForgeError::NotFound(_) | ForgeError::Forbidden(_)) => None,
            Err(e) => return Err(e),
        };
        known.insert(id, path.clone());
        Ok(path)
    }

    /// One page of the global search in one scope (`issues` or `merge_requests`): the items, the next page and the `ETag`.
    fn search_scope(&self, cx: &Cx, q: &str, kind: ForgeItemKind, page: u32, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError> {
        let scope = segment(kind).unwrap_or("issues");
        let reply = cx.get(&format!("/search?scope={scope}&search={}&per_page=30&page={page}", encode(q)), etag)?;
        fetched(&reply, || {
            let list = array(&reply)?;
            let (mut items, mut details, mut known) = (Vec::new(), Vec::new(), HashMap::new());
            for (index, el) in list.iter().enumerate() {
                let path = match el.get("project_id").and_then(Value::as_u64) {
                    Some(id) => self.project_path(cx, id, &mut known)?,
                    None => None,
                };
                let Some(path) = path else { continue };
                let ctx = Ctx { account: &cx.account.id, repo: &path };
                match map::item(ctx, el, kind) {
                    Ok(item) => {
                        items.push(item);
                        details.extend(map::detail(ctx, el, kind).ok());
                    }
                    Err(_) => items.push(map::unreadable(ctx, kind, page, index)),
                }
            }
            Ok(Listed { answer: ForgeListAnswer { items, next_page: next_of(&reply, page, 30, list.len()), total: total_of(&reply), stale: false, fetched_at: String::new(), approximate: false }, details })
        })
    }
}

impl Backend for Gitlab {
    fn repos(&self, cx: &Cx, p: &ForgeReposParams, etag: Option<&str>) -> Result<Fetch<ForgeReposAnswer>, ForgeError> {
        if !p.names.is_empty() {
            return named_repos(&p.names, |name| {
                let reply = cx.get(&format!("/projects/{}", project(name)), None)?;
                map::repo(&p.account, &reply.json()?).map_err(ForgeError::Parse)
            });
        }
        // GitLab sorts by no full path: by id, so that a page never moves what an earlier one held (FRG-291)
        let reply = cx.get(&format!("/projects?membership=true&per_page=30&page={}&order_by=id&sort=asc", p.page), etag)?;
        fetched(&reply, || {
            let list = array(&reply)?;
            let repos = list.iter().filter_map(|v| map::repo(&p.account, v).ok()).collect();
            Ok(ForgeReposAnswer { repos, next_page: next_of(&reply, p.page, 30, list.len()), missing: Vec::new() })
        })
    }

    /// The project's `open_issues_count` counts issues only; the open merge requests are the pages of a list of one a page (`rel="last"`, which GitLab leaves out of a very
    /// long list: then the number is not known).
    fn counts(&self, cx: &Cx, repo: &str) -> Result<RepoCounts, ForgeError> {
        let reply = cx.get(&format!("/projects/{}/merge_requests?state=opened&per_page=1", project(repo)), None)?;
        Ok(RepoCounts { issues: None, pulls: count_of_one_per_page(reply.header("link"), array(&reply)?.len()) })
    }

    fn list(&self, cx: &Cx, p: &ForgeListParams, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError> {
        match p.kind {
            ForgeItemKind::Issue | ForgeItemKind::Pull => self.items_page(cx, p, etag),
            ForgeItemKind::Commit => self.commits_page(cx, p, etag),
            ForgeItemKind::Run => self.runs_as_list(cx, p, etag),
            ForgeItemKind::Unknown => Err(ForgeError::Setup("a list of a kind this add-on does not know".into())),
        }
    }

    fn detail(&self, cx: &Cx, p: &ForgeItemParams, etag: Option<&str>) -> Result<Fetch<ForgeItemDetail>, ForgeError> {
        let repo = project(&p.repo);
        let ctx = Ctx { account: &cx.account.id, repo: &p.repo };
        let (target, seg) = match p.kind {
            ForgeItemKind::Issue | ForgeItemKind::Pull => {
                let seg = segment(p.kind).unwrap_or("issues");
                (format!("/projects/{repo}/{seg}/{}", number_id(&p.id)?), Some(seg))
            }
            ForgeItemKind::Commit => (format!("/projects/{repo}/repository/commits/{}?stats=true", sha_id(&p.id)?), None),
            ForgeItemKind::Run => return Err(ForgeError::NotBuilt("Opening a single CI run is asked with its own request, forge/run.".into())),
            ForgeItemKind::Unknown => return Err(ForgeError::Setup("an item of a kind this add-on does not know".into())),
        };
        let reply = cx.get(&target, etag)?;
        if reply.not_modified() {
            return Ok(Fetch::NotModified);
        }
        let v = reply.json()?;
        let mut detail = match seg {
            Some(_) => map::detail(ctx, &v, p.kind),
            None => map::commit_detail(ctx, &v),
        }
        .map_err(ForgeError::Parse)?;
        if let Some(seg) = seg {
            if let Some(awards) = self.awards(cx, &p.repo, seg, number_id(&p.id)?)? {
                detail.reactions = map::reactions_of_awards(&awards);
            }
        }
        Ok(Fetch::Fresh { value: detail, etag: reply.etag() })
    }

    fn comments(&self, cx: &Cx, p: &ForgeCommentsParams, etag: Option<&str>) -> Result<Fetch<ForgeCommentsAnswer>, ForgeError> {
        let repo = project(&p.repo);
        let (target, web) = match p.kind {
            ForgeItemKind::Issue | ForgeItemKind::Pull => {
                let (seg, id) = (segment(p.kind).unwrap_or("issues"), number_id(&p.id)?);
                let page_of_web = if p.kind == ForgeItemKind::Pull { "merge_requests" } else { "issues" };
                (format!("/projects/{repo}/{seg}/{id}/notes?per_page={COMMENTS_PER_PAGE}&page={}&sort=asc&order_by=created_at", p.page), Some(format!("{}/{}/-/{page_of_web}/{id}", web_base(cx), p.repo)))
            }
            ForgeItemKind::Commit => (format!("/projects/{repo}/repository/commits/{}/comments?per_page={COMMENTS_PER_PAGE}&page={}", sha_id(&p.id)?, p.page), None),
            ForgeItemKind::Run | ForgeItemKind::Unknown => return Ok(Fetch::Fresh { value: ForgeCommentsAnswer::default(), etag: None }),
        };
        let reply = cx.get(&target, etag)?;
        fetched(&reply, || {
            let list = array(&reply)?;
            let comments = match &web {
                Some(web) => list.iter().filter_map(|v| map::note(v, web)).filter_map(Result::ok).collect(),
                None => list.iter().enumerate().map(|(i, v)| map::commit_comment(v, p.page, i)).collect(),
            };
            Ok(ForgeCommentsAnswer { comments, next_page: next_of(&reply, p.page, COMMENTS_PER_PAGE, list.len()), stale: false, fetched_at: String::new() })
        })
    }

    fn runs(&self, cx: &Cx, p: &ForgeRunsParams, etag: Option<&str>) -> Result<Fetch<ForgeRunsAnswer>, ForgeError> {
        let branch = p.branch.as_deref().filter(|b| !b.is_empty()).map(|b| format!("&ref={}", encode(b))).unwrap_or_default();
        let reply = match cx.get(&format!("/projects/{}/pipelines?per_page=30&page={}&order_by=updated_at&sort=desc{branch}", project(&p.repo), p.page), etag) {
            Ok(reply) => reply,
            // a project without CI (or a token that cannot see it) has no runs, not an error (FRG-021)
            Err(ForgeError::NotFound(_) | ForgeError::Forbidden(_)) => return Ok(Fetch::Fresh { value: ForgeRunsAnswer::default(), etag: None }),
            Err(e) => return Err(e),
        };
        fetched(&reply, || {
            let list = array(&reply)?;
            let runs = list.iter().filter_map(|r| map::run(r).ok()).collect();
            Ok(ForgeRunsAnswer { runs, next_page: next_of(&reply, p.page, 30, list.len()), stale: false, fetched_at: String::new() })
        })
    }

    /// One pipeline, then its jobs (`/pipelines/{id}/jobs`; GitLab leaves the retried attempts of a job out, so these are the latest). A token that may not read the jobs gives the
    /// pipeline without them. It is asked without an `ETag`: its jobs move while the pipeline itself still says it is running.
    fn run(&self, cx: &Cx, p: &ForgeRunParams, _etag: Option<&str>) -> Result<Fetch<ForgeRunAnswer>, ForgeError> {
        let repo = project(&p.repo);
        let id = number_id(&p.id)?;
        let mut run = map::run(&cx.get(&format!("/projects/{repo}/pipelines/{id}"), None)?.json()?).map_err(ForgeError::Parse)?;
        let page = p.page.max(1);
        let mut next_page = None;
        match cx.get(&format!("/projects/{repo}/pipelines/{id}/jobs?per_page=100{}", page_query(page)), None) {
            Ok(reply) => {
                let list = array(&reply)?;
                next_page = next_of(&reply, page, 100, list.len());
                run.jobs = list.iter().filter_map(map::job).take(shale_source_protocol::MAX_FORGE_JOBS).collect();
            }
            Err(ForgeError::NotFound(_) | ForgeError::Forbidden(_)) => {}
            Err(e) => return Err(e),
        }
        Ok(Fetch::Fresh { value: ForgeRunAnswer { run, next_page, stale: false, fetched_at: String::new() }, etag: None })
    }

    fn statuses(&self, cx: &Cx, p: &ForgeStatusesParams, etag: Option<&str>) -> Result<Fetch<ForgeStatusesAnswer>, ForgeError> {
        let page = p.page.max(1);
        let reply = cx.get(&format!("/projects/{}/repository/commits/{}/statuses?per_page=100{}", project(&p.repo), sha_id(&p.sha)?, page_query(page)), etag)?;
        fetched(&reply, || {
            let list = array(&reply)?;
            let next_page = next_of(&reply, page, 100, list.len());
            let mut statuses: Vec<_> = list.iter().filter_map(map::status).collect();
            statuses.truncate(shale_source_protocol::MAX_FORGE_PAGE);
            let state = map::combined(&statuses);
            Ok(ForgeStatusesAnswer { state, statuses, next_page, stale: false, fetched_at: String::new() })
        })
    }

    fn search(&self, cx: &Cx, p: &ForgeSearchParams, etag: Option<&str>) -> Result<Fetch<Listed>, ForgeError> {
        let q: String = p.query.chars().filter(|c| !c.is_control()).collect();
        let q = q.trim();
        match p.kind {
            Some(kind @ (ForgeItemKind::Issue | ForgeItemKind::Pull)) => self.search_scope(cx, q, kind, p.page, etag),
            Some(_) => Err(ForgeError::Setup("only issues and merge requests are searched".into())),
            None => {
                // both kinds: two requests, so no single `ETag` stands for the answer
                let mut both = Listed { answer: ForgeListAnswer::default(), details: vec![] };
                for kind in [ForgeItemKind::Issue, ForgeItemKind::Pull] {
                    if let Fetch::Fresh { value, .. } = self.search_scope(cx, q, kind, p.page, None)? {
                        both.answer.items.extend(value.answer.items);
                        both.answer.next_page = both.answer.next_page.or(value.answer.next_page);
                        both.answer.total = Some(both.answer.total.unwrap_or(0) + value.answer.total.unwrap_or(0));
                        both.details.extend(value.details);
                    }
                }
                both.answer.items.truncate(shale_source_protocol::MAX_FORGE_PAGE);
                Ok(Fetch::Fresh { value: both, etag: None })
            }
        }
    }

    fn act(&self, cx: &Cx, action: &ForgeAction) -> ForgeActResult {
        write::act(cx, action)
    }

    fn act_lookup(&self, cx: &Cx, action: &ForgeAction, since_ms: u64) -> Result<Option<ForgeActResult>, ForgeError> {
        lookup::lookup(cx, action, since_ms)
    }

    fn job_log(&self, cx: &Cx, p: &ForgeJobLogParams) -> Result<ForgeJobLogAnswer, ForgeError> {
        let job = crate::job_log::job_number(&p.job)?;
        crate::job_log::fetch(cx, &format!("/projects/{}/jobs/{job}/trace", project(&p.repo)))
    }

    fn check(&self, cx: &Cx) -> Result<Checked, ForgeError> {
        let v = cx.get("/user", None)?.json()?;
        let login = crate::sanitize::line(crate::parse::text(&v, "username"), 256);
        let name = crate::sanitize::line(crate::parse::text(&v, "name"), 256);
        if login.is_empty() {
            return Err(ForgeError::Parse("no user in the answer of /user".into()));
        }
        let who = if name.is_empty() { login.clone() } else { format!("{name} ({login})") };
        let mut lines = vec![format!("Signed in to GitLab as {who}.")];
        // the version is a courtesy: a GitLab that does not tell it (or a token that may not ask) still works
        if let Ok(reply) = cx.get("/version", None) {
            let version = crate::sanitize::line(crate::parse::text(&reply.json()?, "version"), 40);
            let major = version.split('.').next().and_then(|m| m.parse::<u64>().ok());
            lines.push(match major {
                Some(m) if m == TRIED_MAJOR => format!("GitLab {version}: Shale talks to its REST API, version 4."),
                _ => format!("GitLab {version}: Shale was tried with GitLab {TRIED_MAJOR}; this one may differ, and what it cannot read is left out."),
            });
        }
        lines.push(if cx.account.write { "Shale may write with this account when you confirm it; the token needs the api scope for that.".into() } else { "Shale only reads with this account (the read_api scope is enough).".into() });
        Ok(Checked { login, name, lines })
    }
}

#[cfg(test)]
pub(crate) mod fake_server;
#[cfg(test)]
mod fixture_tests;
#[cfg(test)]
mod tests;
