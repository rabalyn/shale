//! The engine of the helper (FRG-100 to FRG-107, FRG-111): every read of the protocol goes through [`Engine::serve`], which answers from the cache at once when it can (a
//! fresh entry as it is, a stale one marked `stale` while a background refresh runs and says `forge/changed` when it changed something), asks the backend when it cannot,
//! and after a list page is served queues the prefetch (`prefetch`) on the executor (`exec`). The engine reads the time from its clock only, and the helper's requests go
//! through the [`Net`] of the call, so the tests count requests and move the clock by hand (DEV-130).

use crate::account::{AccountConfig, Checked};
use crate::backend::{backend_for, Cx, Fetch};
use crate::cache::{Cache, Entry, Limits, Payload, RepoCounts};
use crate::client::Client;
use crate::clock::{rfc3339, Clock};
use crate::error::ForgeError;
use crate::exec::Exec;
use crate::net::Net;
use crate::prefetch;
use crate::req::{is_counts_key, CountsParams, Req, DETAIL_TTL_MS};
use crate::write::{refused, result_of};
use serde_json::json;
use shale_source_protocol::{
    forge_key, ForgeActLookupAnswer, ForgeActResult, ForgeAction, ForgeChanged, ForgeCommentsAnswer, ForgeCommentsParams, ForgeItemAnswer, ForgeItemDetail, ForgeItemKind, ForgeItemParams, ForgeJobLogAnswer, ForgeJobLogParams, ForgeKind,
    ForgeListAnswer, ForgeListParams, ForgeReposAnswer, ForgeReposParams, ForgeRunAnswer, ForgeRunParams, ForgeRunsAnswer, ForgeRunsParams, ForgeSearchParams, ForgeStatusesAnswer, ForgeStatusesParams, ForgeTarget, FORGE_CHANGED,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// After a refresh failed the entry is asked for again in this long (a forge that is down is not asked at every request).
const RETRY_AFTER_ERROR_MS: u64 = 15_000;

/// When the account follows no repository by name, the host's sidebar shows the first this many of the first page of the account's list (the same number as the window's
/// `FOLLOWED_FALLBACK`), and these are the ones that are counted (#1417).
const COUNTED_WITHOUT_SETTINGS: usize = 6;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What an engine is made of.
pub struct Config {
    pub clock: Arc<dyn Clock>,
    pub exec: Exec,
    pub limits: Limits,
}

/// What [`Engine::serve`] found: the data, whether it is older than its time to live, and when it came from the forge.
pub struct Served {
    pub payload: Payload,
    pub stale: bool,
    pub fetched_ms: u64,
}

/// A fetched answer and the details of the items its page held.
struct Got {
    payload: Payload,
    etag: Option<String>,
    seeds: Vec<ForgeItemDetail>,
}

fn got<T>(fetch: Fetch<T>, wrap: impl FnOnce(T) -> (Payload, Vec<ForgeItemDetail>)) -> Option<Got> {
    match fetch {
        Fetch::NotModified => None,
        Fetch::Fresh { value, etag } => {
            let (payload, seeds) = wrap(value);
            Some(Got { payload, etag, seeds })
        }
    }
}

/// The counts an entry of the cache holds; none are known for an entry of another kind.
fn counts_of(entry: &Entry) -> RepoCounts {
    if let Payload::Counts(c) = &entry.payload {
        *c
    } else {
        RepoCounts::default()
    }
}

/// Whether the sidebar shows the repository `name` (the `index`-th of the page `page` of the list), so its counts are worth asking for: the repositories the settings follow,
/// else the first ones of the account (#1417, not every repository of the picker).
fn is_counted(config: &AccountConfig, page: u32, index: usize, name: &str) -> bool {
    if config.repos.is_empty() {
        page == 1 && index < COUNTED_WITHOUT_SETTINGS
    } else {
        config.repos.iter().any(|r| r.eq_ignore_ascii_case(name))
    }
}

fn mismatch() -> ForgeError {
    ForgeError::Parse("the cache holds another kind of answer than the request asked for".into())
}

pub struct Engine {
    clock: Arc<dyn Clock>,
    client: Client,
    cache: Mutex<Cache>,
    exec: Exec,
    accounts: Mutex<HashMap<String, Arc<AccountConfig>>>,
    /// The keys the host shows (`forge/view`), and those of the requests served since; `None` until either happened.
    view: Mutex<Option<Vec<String>>>,
    /// How many requests of the person (a list, an item, a search) are being served now: the index sync waits behind them (FRG-201).
    views: AtomicUsize,
}

/// Counts a request of the person while it is served (see [`Engine::views_busy`]).
struct Serving<'a>(&'a AtomicUsize);

impl<'a> Serving<'a> {
    fn begin(count: &'a AtomicUsize) -> Serving<'a> {
        count.fetch_add(1, Ordering::SeqCst);
        Serving(count)
    }
}

impl Drop for Serving<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The most bytes of all the texts of one answer to the host (FRG-280): as JSON they are at most about twice that (quotes and line breaks), so the answer stays within one
/// protocol line (EXT-062).
pub const MAX_ANSWER_BODIES: usize = 384 * 1024;

/// Cuts the longest texts, all to the same length, until together they are at most [`MAX_ANSWER_BODIES`]; a text that was cut has its flag set.
fn fit_bodies(mut bodies: Vec<(&mut String, Option<&mut bool>)>) {
    bodies.sort_by_key(|(text, _)| text.len());
    let (mut left, count) = (MAX_ANSWER_BODIES, bodies.len());
    for (i, (text, cut)) in bodies.into_iter().enumerate() {
        // (the share of each text that is left; a shorter one leaves what it does not need to the longer ones after it)
        let share = left / (count - i);
        if text.len() > share {
            let mut end = share;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            if let Some(cut) = cut {
                *cut = true;
            }
        }
        left -= text.len();
    }
}

impl Engine {
    pub fn new(config: Config) -> Arc<Engine> {
        Arc::new(Engine {
            client: Client::new(Arc::clone(&config.clock)),
            clock: config.clock,
            cache: Mutex::new(Cache::new(config.limits)),
            exec: config.exec,
            accounts: Mutex::new(HashMap::new()),
            view: Mutex::new(None),
            views: AtomicUsize::new(0),
        })
    }

    /// The client of the add-on (its quota and its retries), for the index sync.
    pub(crate) fn client(&self) -> &Client {
        &self.client
    }

    /// The time of the engine's clock, in milliseconds since 1970.
    pub(crate) fn now_ms(&self) -> u64 {
        self.clock.now_ms()
    }

    /// How many requests of the person are being served now (a view waits for no sync, a sync waits for the views).
    pub(crate) fn views_busy(&self) -> usize {
        self.views.load(Ordering::SeqCst)
    }

    /// Marks a request of the person as being served until the mark is dropped; the index sync waits while there is one. Used by the tests to hold a request.
    #[cfg(test)]
    pub(crate) fn hold_view(&self) -> impl Drop + '_ {
        Serving::begin(&self.views)
    }

    /// The executor, for the tests that run its jobs and for the server that stops it.
    pub fn exec(&self) -> &Exec {
        &self.exec
    }

    /// How many entries and bytes the cache holds.
    pub fn cache_size(&self) -> (usize, usize) {
        let cache = lock(&self.cache);
        (cache.len(), cache.bytes())
    }

    /// Whether the cache holds `key` (the engine's own key of a request, see [`Req::key`]).
    pub fn cached(&self, key: &str) -> bool {
        lock(&self.cache).contains(key)
    }

    /// The account the host sent the settings of; its cache goes when what it asks the forge changed (FRG-111: no account's entries are another's).
    pub fn set_account(&self, config: AccountConfig) {
        let id = config.id.clone();
        let old = lock(&self.accounts).insert(id.clone(), Arc::new(config.clone()));
        if old.is_some_and(|o| *o != config) {
            lock(&self.cache).drop_account(&id);
        }
    }

    /// The account was removed (FRG-010): its settings, its cache and its queued jobs go.
    pub fn forget_account(&self, id: &str) {
        lock(&self.accounts).remove(id);
        lock(&self.cache).drop_account(id);
        let prefix = format!("{id}/");
        self.exec.cancel_where(|k| !k.starts_with(&prefix));
    }

    pub fn account(&self, id: &str) -> Result<Arc<AccountConfig>, ForgeError> {
        lock(&self.accounts).get(id).cloned().ok_or_else(|| ForgeError::Setup(format!("the host has not sent the settings of the account {:?}: it sends `invoke` with the action `account` first", crate::sanitize::line(id, 64))))
    }

    /// The host says what is on screen (`forge/view`, FRG-106): queued jobs for anything else are dropped, and the jobs that start later check the keys again.
    pub fn set_view(&self, keys: Vec<String>) -> usize {
        let dropped = self.exec.cancel_where(|k| is_counts_key(k) || prefetch::visible(&keys, k));
        *lock(&self.view) = Some(keys);
        dropped
    }

    /// Whether the engine's key is something on screen. Before the host said anything, everything is.
    fn is_visible(&self, key: &str) -> bool {
        lock(&self.view).as_ref().is_none_or(|v| prefetch::visible(v, key))
    }

    /// A request that is served is on screen, whatever order the host's `forge/view` and the request arrive in.
    fn note_shown(&self, public_key: &str) {
        if let Some(v) = lock(&self.view).as_mut() {
            if !prefetch::visible(v, public_key) {
                v.push(public_key.to_string());
            }
        }
    }

    fn fetch(&self, net: &dyn Net, req: &Req, etag: Option<&str>) -> Result<Option<Got>, ForgeError> {
        let account = self.account(req.account())?;
        let backend = backend_for(account.kind)?;
        let cx = Cx { net, client: &self.client, account: &account };
        Ok(match req {
            Req::Repos(p) => got(backend.repos(&cx, p, etag)?, |v| (Payload::Repos(v), vec![])),
            Req::List(p) => got(backend.list(&cx, p, etag)?, |l| (Payload::List(l.answer), l.details)),
            Req::Detail(p) => got(backend.detail(&cx, p, etag)?, |d| (Payload::Detail(Box::new(d)), vec![])),
            Req::Comments(p) => got(backend.comments(&cx, p, etag)?, |c| (Payload::Comments(c), vec![])),
            Req::Runs(p) => got(backend.runs(&cx, p, etag)?, |r| (Payload::Runs(r), vec![])),
            Req::Run(p) => got(backend.run(&cx, p, etag)?, |r| (Payload::Run(r), vec![])),
            Req::Statuses(p) => got(backend.statuses(&cx, p, etag)?, |s| (Payload::Statuses(s), vec![])),
            Req::Search(p) => got(backend.search(&cx, p, etag)?, |l| (Payload::Search(l.answer), l.details)),
            Req::Counts(p) => Some(Got { payload: Payload::Counts(backend.counts(&cx, &p.repo)?), etag: None, seeds: vec![] }),
        })
    }

    /// What `drop`s of the account's entries there were so far: a fetch notes it before its request leaves (see [`Cache::generation`]).
    fn seen(&self, req: &Req) -> u64 {
        lock(&self.cache).generation(&req.key())
    }

    /// Keeps a fetched answer, and the details its page held (they are as fresh as the page), **unless entries of the account were dropped since `seen`** (a write, a changed
    /// account, FRG-104): the answer was asked before and shows the state from before; it goes to its caller and nowhere else. The check and every put are under one lock.
    /// The flag says whether it was still current (no drop since `seen`); an answer that is too big for the cache is current too, so the view is not told to ask again for it
    /// over and over.
    fn store(&self, req: &Req, got: Got, now: u64, seen: u64) -> (Served, bool) {
        let mut cache = lock(&self.cache);
        let current = cache.generation(&req.key()) == seen;
        for detail in got.seeds {
            let key = detail.item.key();
            let entry = Entry::new(Payload::Detail(Box::new(detail)), None, now, DETAIL_TTL_MS, key.clone());
            cache.put_since(&key, entry, seen);
        }
        let payload = got.payload.clone();
        let ttl = req.ttl_for(&got.payload);
        cache.put_since(&req.key(), Entry::new(got.payload, got.etag, now, ttl, req.public_key()), seen);
        (Served { payload, stale: false, fetched_ms: now }, current)
    }

    /// The answer to a read: from the cache when it is there (a stale one at once, with a refresh queued), else from the forge.
    pub fn serve(self: &Arc<Self>, net: &Arc<dyn Net>, req: &Req) -> Result<Served, ForgeError> {
        let _serving = Serving::begin(&self.views);
        let now = self.clock.now_ms();
        self.note_shown(&req.public_key());
        let cached = lock(&self.cache).get(&req.key());
        if let Some(entry) = cached {
            let fresh = entry.fresh(now);
            if !fresh {
                self.queue(net, req.clone());
            }
            return Ok(Served { payload: entry.payload.clone(), stale: !fresh, fetched_ms: entry.fetched_ms });
        }
        let seen = self.seen(req);
        let got = self.fetch(&**net, req, None)?.ok_or_else(|| ForgeError::Parse("the forge answered 304 to a request without an ETag".into()))?;
        Ok(self.store(req, got, now, seen).0)
    }

    /// Queues the refresh or prefetch of `req`; nothing when it is queued already.
    fn queue(self: &Arc<Self>, net: &Arc<dyn Net>, req: Req) {
        let (engine, net) = (Arc::clone(self), Arc::clone(net));
        self.exec.submit(req.key(), move || engine.warm(&net, &req));
    }

    /// The job of the executor: brings the entry of `req` up to date (FRG-102, FRG-105). It does nothing for a key that is not on screen any more or is fresh by now; a 304
    /// only renews the age; a changed answer is stored and the host is told, for that key alone (FRG-102).
    fn warm(&self, net: &Arc<dyn Net>, req: &Req) {
        let key = req.key();
        if !self.is_visible(&key) {
            return;
        }
        let now = self.clock.now_ms();
        let old = lock(&self.cache).peek(&key);
        if old.as_ref().is_some_and(|e| e.fresh(now)) {
            return;
        }
        let etag = old.as_ref().and_then(|e| e.etag.clone());
        let seen = self.seen(req);
        let told = ForgeChanged { account: req.account().to_string(), keys: vec![req.public_key()] };
        let tell = || net.notify(FORGE_CHANGED, serde_json::to_value(&told).unwrap_or_else(|_| json!({})));
        match self.fetch(&**net, req, etag.as_deref()) {
            Ok(None) => {
                // a 304: the entry is as old as now again, unless a drop came meanwhile; then the view asks again (the forge's state is what the entry would not show)
                if !lock(&self.cache).renew_since(&key, self.clock.now_ms(), seen) {
                    tell();
                }
            }
            Ok(Some(fetched)) => {
                let changed = old.as_ref().is_some_and(|o| o.payload != fetched.payload);
                let (_, current) = self.store(req, fetched, self.clock.now_ms(), seen);
                // an answer that was not kept was asked before a write or a change of the account: the view that is told asks again and gets the forge's state
                if changed || !current {
                    tell();
                }
            }
            Err(_) => lock(&self.cache).defer_since(&key, self.clock.now_ms(), RETRY_AFTER_ERROR_MS, seen),
        }
    }

    /// After a list page was served: the next page and the comments of its items are fetched ahead (FRG-105), the ones that are not cached fresh already.
    fn prefetch(self: &Arc<Self>, net: &Arc<dyn Net>, params: &ForgeListParams, answer: &ForgeListAnswer) {
        let now = self.clock.now_ms();
        for req in prefetch::plan(params, answer) {
            let fresh = lock(&self.cache).peek(&req.key()).is_some_and(|e| e.fresh(now));
            if !fresh && self.is_visible(&req.key()) {
                self.queue(net, req);
            }
        }
    }

    fn stamped<T>(served: Served, pick: impl FnOnce(Payload) -> Option<T>, stamp: impl FnOnce(&mut T, bool, String)) -> Result<T, ForgeError> {
        let mut answer = pick(served.payload).ok_or_else(mismatch)?;
        stamp(&mut answer, served.stale, rfc3339(served.fetched_ms));
        Ok(answer)
    }

    pub fn branches(&self, net: &Arc<dyn Net>, p: shale_source_protocol::ForgeBranchesParams) -> Result<shale_source_protocol::ForgeBranchesAnswer, ForgeError> {
        use shale_source_protocol::ForgeKind;
        let account = self.account(&p.account)?;
        let target = match account.kind {
            ForgeKind::Gitlab => format!("/projects/{}/repository/branches?per_page=30&page={}", crate::client::encode(&p.repo), p.page),
            ForgeKind::Github => format!("/repos/{}/branches?per_page=30&page={}", account.repo_path(&p.repo), p.page),
            ForgeKind::Gitea | ForgeKind::Forgejo => format!("/repos/{}/branches?limit=30&page={}", account.repo_path(&p.repo), p.page),
            ForgeKind::Unknown => return Err(ForgeError::Setup("Unknown forge".into())),
        };
        let reply = self.client.get(net.as_ref(), &account, &target, None)?;
        let rows = crate::github::array(&reply)?;
        let next_page = crate::page::next_page(p.page, 30, rows.len(), reply.header("link"), reply.header("x-next-page"));
        let branches = rows.iter().filter_map(|row| row.get("name")?.as_str().map(String::from)).collect();
        Ok(shale_source_protocol::ForgeBranchesAnswer { branches, next_page })
    }

    /// The repositories of an account, answered at once. The counts of open pull requests that GitHub and GitLab do not give in the list are asked of the forge in the
    /// background, one job for each repository the sidebar shows, and told to the host with `forge/changed` when they are there (#1417); until then (and when the forge
    /// refuses) the count of such a repository is not known.
    pub fn repos(self: &Arc<Self>, net: &Arc<dyn Net>, p: ForgeReposParams) -> Result<ForgeReposAnswer, ForgeError> {
        let (account, page) = (p.account.clone(), p.page);
        let served = self.serve(net, &Req::Repos(p))?;
        let answer = Engine::stamped(served, |p| if let Payload::Repos(a) = p { Some(a) } else { None }, |_, _, _| {})?;
        Ok(self.with_counts(net, &account, page, answer))
    }

    /// Puts the counts the helper has into the repositories whose counts the list did not give, and queues the request of those that are not there or are stale.
    fn with_counts(self: &Arc<Self>, net: &Arc<dyn Net>, account: &str, page: u32, mut answer: ForgeReposAnswer) -> ForgeReposAnswer {
        let Ok(config) = self.account(account) else { return answer };
        if !matches!(config.kind, ForgeKind::Github | ForgeKind::Gitlab) {
            return answer;
        }
        let now = self.clock.now_ms();
        for (index, repo) in answer.repos.iter_mut().enumerate() {
            if repo.open_pulls.is_some() || !is_counted(&config, page, index, &repo.full_name) {
                continue;
            }
            let req = Req::Counts(CountsParams { account: account.to_string(), repo: repo.full_name.clone() });
            let entry = lock(&self.cache).peek(&req.key());
            if let Some(known) = entry.as_deref().map(counts_of) {
                repo.open_pulls = known.pulls;
                repo.open_issues = known.issues.or(repo.open_issues);
            }
            if entry.is_none_or(|e| !e.fresh(now)) {
                let (engine, net) = (Arc::clone(self), Arc::clone(net));
                self.exec.submit(req.key(), move || engine.count(&net, &req));
            }
        }
        answer
    }

    /// The job that asks the forge for the counts of one repository (#1417), keeps them, and tells the host when they are not what it was served. A request that fails
    /// leaves the counts as they were (not known when there were none) and is tried again after a while, and is never an error of the list of repositories.
    fn count(&self, net: &Arc<dyn Net>, req: &Req) {
        let key = req.key();
        let old = lock(&self.cache).peek(&key);
        if old.as_ref().is_some_and(|e| e.fresh(self.clock.now_ms())) {
            return;
        }
        let before = old.as_deref().map(counts_of).unwrap_or_default();
        let seen = self.seen(req);
        match self.fetch(&**net, req, None) {
            Ok(Some(fetched)) => {
                let after = if let Payload::Counts(c) = &fetched.payload { *c } else { RepoCounts::default() };
                self.store(req, fetched, self.clock.now_ms(), seen);
                if after != before {
                    let told = ForgeChanged { account: req.account().to_string(), keys: vec![req.public_key()] };
                    net.notify(FORGE_CHANGED, serde_json::to_value(&told).unwrap_or_else(|_| json!({})));
                }
            }
            Ok(None) => {}
            Err(_) => {
                let kept = Entry::new(Payload::Counts(before), None, self.clock.now_ms(), RETRY_AFTER_ERROR_MS, req.public_key());
                lock(&self.cache).put_since(&key, kept, seen);
            }
        }
    }

    pub fn list(self: &Arc<Self>, net: &Arc<dyn Net>, p: ForgeListParams) -> Result<ForgeListAnswer, ForgeError> {
        let served = self.serve(net, &Req::List(p.clone()))?;
        let answer = Engine::stamped(served, |p| if let Payload::List(a) = p { Some(a) } else { None }, |a, stale, at| (a.stale, a.fetched_at) = (stale, at))?;
        self.prefetch(net, &p, &answer);
        Ok(answer)
    }

    pub fn search(self: &Arc<Self>, net: &Arc<dyn Net>, p: ForgeSearchParams) -> Result<ForgeListAnswer, ForgeError> {
        let served = self.serve(net, &Req::Search(p))?;
        Engine::stamped(served, |p| if let Payload::Search(a) = p { Some(a) } else { None }, |a, stale, at| (a.stale, a.fetched_at) = (stale, at))
    }

    pub fn comments(self: &Arc<Self>, net: &Arc<dyn Net>, p: ForgeCommentsParams) -> Result<ForgeCommentsAnswer, ForgeError> {
        let served = self.serve(net, &Req::Comments(p))?;
        let mut answer: ForgeCommentsAnswer = Engine::stamped(served, |p| if let Payload::Comments(a) = p { Some(a) } else { None }, |a, stale, at| (a.stale, a.fetched_at) = (stale, at))?;
        fit_bodies(answer.comments.iter_mut().map(|c| (&mut c.body_markdown, Some(&mut c.body_truncated))).collect());
        Ok(answer)
    }

    pub fn runs(self: &Arc<Self>, net: &Arc<dyn Net>, p: ForgeRunsParams) -> Result<ForgeRunsAnswer, ForgeError> {
        let served = self.serve(net, &Req::Runs(p))?;
        Engine::stamped(served, |p| if let Payload::Runs(a) = p { Some(a) } else { None }, |a, stale, at| (a.stale, a.fetched_at) = (stale, at))
    }

    /// One run with its jobs (#1337): its time to live is the run's own ([`Req::ttl_for`]), so a run that is going on is asked again after 8 s.
    pub fn run(self: &Arc<Self>, net: &Arc<dyn Net>, p: ForgeRunParams) -> Result<ForgeRunAnswer, ForgeError> {
        let served = self.serve(net, &Req::Run(p))?;
        Engine::stamped(served, |p| if let Payload::Run(a) = p { Some(a) } else { None }, |a, stale, at| (a.stale, a.fetched_at) = (stale, at))
    }

    pub fn statuses(self: &Arc<Self>, net: &Arc<dyn Net>, p: ForgeStatusesParams) -> Result<ForgeStatusesAnswer, ForgeError> {
        let served = self.serve(net, &Req::Statuses(p))?;
        Engine::stamped(served, |p| if let Payload::Statuses(a) = p { Some(a) } else { None }, |a, stale, at| (a.stale, a.fetched_at) = (stale, at))
    }

    /// An item with its first page of comments. The details of an item that came with a list page are in the cache, so this is the comments' one request (prefetched,
    /// usually). An issue or a commit the list says has no comments has none to ask for.
    pub fn item(self: &Arc<Self>, net: &Arc<dyn Net>, p: ForgeItemParams) -> Result<ForgeItemAnswer, ForgeError> {
        let served = self.serve(net, &Req::Detail(p.clone()))?;
        let (mut stale, mut fetched) = (served.stale, served.fetched_ms);
        let mut detail = Engine::stamped(served, |p| if let Payload::Detail(d) = p { Some(*d) } else { None }, |_, _, _| {})?;
        let counted = matches!(p.kind, ForgeItemKind::Issue | ForgeItemKind::Commit);
        let (mut comments, mut next) = (vec![], None);
        if !(counted && detail.item.comment_count == 0) && !matches!(p.kind, ForgeItemKind::Run) {
            let asked = ForgeCommentsParams { account: p.account.clone(), repo: p.repo.clone(), kind: p.kind, id: p.id.clone(), page: 1 };
            let served = self.serve(net, &Req::Comments(asked))?;
            stale |= served.stale;
            fetched = fetched.min(served.fetched_ms);
            let page = Engine::stamped(served, |p| if let Payload::Comments(c) = p { Some(c) } else { None }, |_, _, _| {})?;
            (comments, next) = (page.comments, page.next_page);
        }
        let mut bodies: Vec<(&mut String, Option<&mut bool>)> = comments.iter_mut().map(|c| (&mut c.body_markdown, Some(&mut c.body_truncated))).collect();
        bodies.push((&mut detail.body_markdown, Some(&mut detail.body_truncated)));
        bodies.extend(detail.commit.iter_mut().map(|c| (&mut c.message, None)));
        fit_bodies(bodies);
        Ok(ForgeItemAnswer { detail, comments, comments_next_page: next, stale, fetched_at: rfc3339(fetched) })
    }

    /// A write (FRG-007, FRG-188): the typed outcome. An account the host did not describe and a kind of forge without a backend are refusals like the write gate: nothing was
    /// sent. The entries the write touched leave the cache when it was done **and when it is not sure** (FRG-104), so the next view is the forge's, not the old one.
    pub fn act(self: &Arc<Self>, net: &Arc<dyn Net>, account: &str, action: &ForgeAction) -> ForgeActResult {
        let prepared = self.account(account).and_then(|config| Ok((backend_for(config.kind)?, config)));
        let (backend, config) = match prepared {
            Ok(both) => both,
            Err(e) => return result_of(Err(refused(format!("{e} Nothing was written.")))),
        };
        let cx = Cx { net: &**net, client: &self.client, account: &config };
        let result = crate::act::act(&*backend, &cx, action);
        if !matches!(result, ForgeActResult::Refused { .. }) {
            self.after_write(account, action);
        }
        result
    }

    /// `forge/act_lookup` (FRG-189): whether the write is on the forge now, past the cache. It sends `GET` requests only and needs no write permission.
    pub fn act_lookup(self: &Arc<Self>, net: &Arc<dyn Net>, account: &str, action: &ForgeAction, since: &str) -> Result<ForgeActLookupAnswer, ForgeError> {
        let since_ms = crate::clock::parse_rfc3339(since).ok_or_else(|| ForgeError::Setup("`since` is not an RFC 3339 time".into()))?;
        let config = self.account(account)?;
        let backend = backend_for(config.kind)?;
        let cx = Cx { net: &**net, client: &self.client, account: &config };
        let found = crate::act::lookup(&*backend, &cx, action, since_ms)?;
        Ok(ForgeActLookupAnswer { found, checked_at: rfc3339(self.clock.now_ms()) })
    }

    /// `forge/job_log` (EXT-416, FRG-234): the end of the log of one job, from the forge now. **Not the cache's:** nothing of a log is kept, none is asked ahead, and the request is
    /// made once, whatever came of it. A log can hold a secret.
    pub fn job_log(self: &Arc<Self>, net: &Arc<dyn Net>, p: &ForgeJobLogParams) -> Result<ForgeJobLogAnswer, ForgeError> {
        let config = self.account(&p.account)?;
        let backend = backend_for(config.kind)?;
        backend.job_log(&Cx { net: &**net, client: &self.client, account: &config }, p)
    }

    /// Drops what a confirmed write touched: the item and everything of it, and the pages of the list of its kind, whose rows show its state and its comment count (FRG-104).
    pub fn after_write(&self, account: &str, action: &ForgeAction) {
        let (repo, kind, number): (&str, ForgeItemKind, Option<u64>) = match action {
            ForgeAction::Comment { repo, kind, number, .. } | ForgeAction::SetState { repo, kind, number, .. } | ForgeAction::SetLabels { repo, kind, number, .. } => (repo.as_str(), *kind, Some(*number)),
            ForgeAction::React { repo, target: ForgeTarget::Item { kind, number } | ForgeTarget::Comment { kind, number, .. }, .. } => (repo.as_str(), *kind, Some(*number)),
            ForgeAction::CreateIssue { repo, .. } => (repo.as_str(), ForgeItemKind::Issue, None),
            ForgeAction::CreatePull { repo, .. } => (repo.as_str(), ForgeItemKind::Pull, None),
            ForgeAction::React { .. } | ForgeAction::Unknown => return,
        };
        let mut cache = lock(&self.cache);
        if let Some(n) = number {
            cache.drop_item(&forge_key(account, repo, kind, &n.to_string()));
        }
        if !matches!(action, ForgeAction::React { .. }) {
            cache.drop_prefix(&format!("{}?", forge_key(account, repo, kind, "")));
        }
    }

    /// "Check the account" (FRG-006).
    pub fn check(&self, net: &dyn Net, account: &str) -> Result<Checked, ForgeError> {
        let config = self.account(account)?;
        let backend = backend_for(config.kind)?;
        backend.check(&Cx { net, client: &self.client, account: &config })
    }
}

#[cfg(test)]
#[path = "stale_tests.rs"]
mod stale_tests;
#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
