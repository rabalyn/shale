//! The sync of the host's index (FRG-200, FRG-201): `sync` of the collection `*` reads the repositories the account follows (its `repos` list; without one nothing is indexed) and
//! sends their items as `changes` (see [`crate::index`] for their shape). The token the host sends is the cursors of the repositories; the add-on keeps nothing on disk.
//!
//! * **What**: for each repository all open issues and pull requests, everything updated in the last 12 months, the repository, the last 100 commits of its default branch and
//!   the CI state of the newest of them (one request). At most [`MAX_PER_REPO`] items per repository and [`MAX_PER_RUN`] per run: the newest stay, and the run says so in words.
//! * **Nothing is lost on the way**: a repository's first run is a full one, fetched whole before the first `changes` of it leaves; then the first batch carries `reset` and
//!   the upserts, the next ones only upserts. A failure or a cancel half way sends nothing for that repository and keeps its cursor, and the run goes on with the next one (a refusal
//!   of the account, a used-up or nearly used-up quota ends it). A repository that answers 404 keeps its items and the run says so. A repository that is taken out of the list is
//!   dropped (`reset`, no upserts). The cursor is the newest `updated` **the forge gave** minus two minutes, never this computer's clock; the lists are sorted by `updated`, newest
//!   first, so an item that moves while the pages are read is seen twice and not never (an upsert twice is harmless). A full run again after seven days takes the deletes of the
//!   forge and the 12 months back into account.
//! * **After the person**: the run waits while a request of the person is being served, and asks one request at a time.

use crate::account::AccountConfig;
use crate::backend::{backend_for, Backend, Cx, Fetch, Listed};
use crate::clock::parse_rfc3339;
use crate::engine::Engine;
use crate::error::ForgeError;
use crate::index::{item_of, repo_item, Cursors, RepoCursor, ALL};
use crate::net::Net;
use crate::page::{INDEX_PAGE, INDEX_PAGE_GITEA};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{methods, Changes, ForgeItem, ForgeItemKind, ForgeKind, ForgeListFilter, ForgeListParams, ForgeRepo, ForgeStateFilter, ForgeStatusesParams, Item, SyncCounts, SyncParams, SyncResult};
use std::collections::HashSet;
use std::time::Duration;

/// The most items of one repository in the index; when it holds more the newest stay.
pub const MAX_PER_REPO: usize = 5000;
/// The most items one run takes in for an account.
pub const MAX_PER_RUN: usize = 20_000;
/// The commits of the default branch that are indexed.
pub const COMMITS: usize = 100;
/// How far an incremental run looks back before the newest `updated` it saw, in milliseconds (clocks of a forge's servers differ).
const OVERLAP_MS: u64 = 2 * 60 * 1000;
/// How far back a full run reads closed items, in milliseconds: 12 months.
const WINDOW_MS: u64 = 365 * 24 * 3600 * 1000;
/// After this long a repository is read in full again (the forge's deletes and the 12 months), in milliseconds.
const FULL_AGAIN_MS: u64 = 7 * 24 * 3600 * 1000;
/// How often the commits and the CI state of HEAD are fetched again by an incremental run, in milliseconds: they cost requests whatever changed.
const COMMITS_EVERY_MS: u64 = 30 * 60 * 1000;
/// The most items and bytes of one `changes` batch (a message is at most 1 MiB).
const BATCH_ITEMS: usize = 200;
const BATCH_BYTES: usize = 512 * 1024;
/// A list is never followed further than this many pages (a forge that always says there is another one).
const MAX_PAGES: u32 = 120;
/// How often the run looks again whether the person's requests are done, and how long it waits between two looks.
pub const YIELD_TRIES: usize = 20;
const YIELD_WAIT: Duration = Duration::from_millis(500);

/// What the pages of one repository gave.
#[derive(Default)]
struct Fetched {
    /// The issues and pull requests, newest first, each once.
    rows: Vec<ForgeItem>,
    seen: HashSet<(&'static str, String)>,
    commits: Vec<ForgeItem>,
    /// The newest `updated` of an issue or a pull request, in milliseconds.
    newest_ms: Option<u64>,
    /// More items were there than the repository may hold in the index.
    cut: bool,
    /// The commits could not be read: said in the result, the repository is indexed without them.
    commits_failed: bool,
}

impl Fetched {
    /// Takes an item in; false when the repository holds all it may (the newest come first, so the newest stay). An item seen twice is one item.
    fn add(&mut self, item: ForgeItem) -> bool {
        if let Some(ms) = parse_rfc3339(&item.updated) {
            self.newest_ms = Some(self.newest_ms.map_or(ms, |n| n.max(ms)));
        }
        if !self.seen.insert((item.kind.as_str(), item.id.clone())) {
            return true;
        }
        if self.rows.len() >= MAX_PER_REPO {
            self.cut = true;
            return false;
        }
        self.rows.push(item);
        true
    }
}

struct Run<'a> {
    engine: &'a Engine,
    net: &'a dyn Net,
    cancelled: &'a dyn Fn() -> bool,
    config: &'a AccountConfig,
    backend: &'a dyn Backend,
    now: u64,
    cursors: Cursors,
    counts: SyncCounts,
    /// The items taken in so far by this run.
    total: usize,
}

fn is_ending(e: &ForgeError) -> bool {
    matches!(e, ForgeError::Unauthorized(_) | ForgeError::Forbidden(_) | ForgeError::RateLimited { .. })
}

fn page_size(kind: ForgeKind) -> u32 {
    if matches!(kind, ForgeKind::Gitea | ForgeKind::Forgejo) {
        INDEX_PAGE_GITEA
    } else {
        INDEX_PAGE
    }
}

/// The `changes` notification for the host: sent only when it passes the protocol's own check, so a forge's odd data is a failure counted here and not a refused message there.
fn emit(net: &dyn Net, changes: &Changes) -> bool {
    match (changes.validate(), serde_json::to_value(changes)) {
        (Ok(()), Ok(value)) => {
            net.notify(methods::CHANGES, value);
            true
        }
        _ => false,
    }
}

impl Run<'_> {
    /// Before a request of the run: it ends when it is cancelled or the quota is nearly used up, and it waits while the person's requests are served.
    fn pace(&self) -> Result<(), ForgeError> {
        if (self.cancelled)() {
            return Err(ForgeError::Setup("The sync was cancelled.".into()));
        }
        if self.engine.client().quota_low(&self.config.id) {
            return Err(ForgeError::Network("The index sync stops: only a few requests of this account's quota are left. The views keep them; the next run asks again.".into()));
        }
        for _ in 0..YIELD_TRIES {
            if self.engine.views_busy() == 0 {
                break;
            }
            self.net.wait(YIELD_WAIT);
        }
        Ok(())
    }

    fn list(&self, repo: &str, kind: ForgeItemKind, state: ForgeStateFilter, page: u32) -> Result<Listed, ForgeError> {
        self.pace()?;
        let cx = Cx { net: self.net, client: self.engine.client(), account: self.config };
        let params = ForgeListParams { account: self.config.id.clone(), repo: repo.to_string(), kind, filter: ForgeListFilter { state, ..ForgeListFilter::default() }, page, per_page: page_size(self.config.kind) };
        match self.backend.list(&cx, &params, None)? {
            Fetch::Fresh { value, .. } => Ok(value),
            Fetch::NotModified => Err(ForgeError::Parse("the forge answered 304 to a request without an ETag".into())),
        }
    }

    /// The pages of one kind of item, newest first, down to the first item older than `since_ms` (0: all of them). Whether an older item was met.
    fn pages(&self, repo: &str, kind: ForgeItemKind, state: ForgeStateFilter, since_ms: u64, out: &mut Fetched) -> Result<bool, ForgeError> {
        let mut page = 1;
        for _ in 0..MAX_PAGES {
            let listed = self.list(repo, kind, state, page)?;
            let mut older = false;
            for item in listed.answer.items {
                if parse_rfc3339(&item.updated).is_some_and(|ms| ms < since_ms) {
                    older = true;
                } else if !out.add(item) {
                    return Ok(older);
                }
            }
            match listed.answer.next_page {
                Some(next) if !older && next > page => page = next,
                _ => return Ok(older),
            }
        }
        Ok(false)
    }

    /// The issues and the pull requests: a full run reads everything of the last 12 months and, when there is something older, the open ones of any age.
    fn items(&self, repo: &str, since_ms: u64, full: bool, out: &mut Fetched) -> Result<(), ForgeError> {
        for kind in [ForgeItemKind::Issue, ForgeItemKind::Pull] {
            let older = self.pages(repo, kind, ForgeStateFilter::All, since_ms, out)?;
            if full && older {
                self.pages(repo, kind, ForgeStateFilter::Open, 0, out)?;
            }
        }
        Ok(())
    }

    /// The last [`COMMITS`] commits of the default branch and the CI state of the newest (one request).
    fn commits(&self, repo: &str) -> Result<Vec<ForgeItem>, ForgeError> {
        let mut commits: Vec<ForgeItem> = Vec::new();
        let mut page = 1;
        for _ in 0..MAX_PAGES {
            let listed = self.list(repo, ForgeItemKind::Commit, ForgeStateFilter::All, page)?;
            commits.extend(listed.answer.items);
            match listed.answer.next_page {
                Some(next) if commits.len() < COMMITS && next > page => page = next,
                _ => break,
            }
        }
        commits.truncate(COMMITS);
        if let Some(head) = commits.first().map(|c| c.id.clone()) {
            self.pace()?;
            let cx = Cx { net: self.net, client: self.engine.client(), account: self.config };
            let params = ForgeStatusesParams { account: self.config.id.clone(), repo: repo.to_string(), sha: head };
            // the CI of HEAD is a nicety: a token that cannot read it, or a forge that has none, leaves the commit without
            match self.backend.statuses(&cx, &params, None) {
                Ok(Fetch::Fresh { value, .. }) => commits[0].ci = value.state,
                Err(e) if is_ending(&e) => return Err(e),
                Ok(Fetch::NotModified) | Err(_) => {}
            }
        }
        Ok(commits)
    }

    /// Sends the items of a repository in batches within the protocol's limits: the first one carries `reset` for a full run.
    fn send(&mut self, repo: &str, reset: bool, items: Vec<Item>) {
        let mut batch: Vec<Item> = Vec::new();
        let mut bytes = 0;
        let mut first = true;
        let flush = |run: &mut Run, batch: &mut Vec<Item>, bytes: &mut usize, first: &mut bool, last: bool| {
            if batch.is_empty() && !(*first && reset && last) {
                return;
            }
            let changes = Changes { account: run.config.id.clone(), collection: repo.to_string(), upserts: std::mem::take(batch), reset: reset && *first, ..Changes::default() };
            if !emit(run.net, &changes) {
                run.counts.failed += 1;
            }
            *first = false;
            *bytes = 0;
        };
        for item in items {
            bytes += serde_json::to_string(&item).map_or(0, |t| t.len());
            batch.push(item);
            if batch.len() >= BATCH_ITEMS || bytes >= BATCH_BYTES {
                flush(self, &mut batch, &mut bytes, &mut first, false);
            }
        }
        flush(self, &mut batch, &mut bytes, &mut first, true);
    }

    /// One repository: fetched whole, then sent, then its cursor moves.
    fn repo(&mut self, repo: &str) -> Result<(), ForgeError> {
        let cursor = self.cursors.get(repo);
        let full = cursor.is_none_or(|c| self.now.saturating_sub(c.full_ms) >= FULL_AGAIN_MS);
        let window = self.now.saturating_sub(WINDOW_MS);
        let since = if full { window } else { cursor.map_or(window, |c| c.since_ms) };
        let want_commits = full || cursor.is_none_or(|c| self.now.saturating_sub(c.commits_ms) >= COMMITS_EVERY_MS);
        let mut fetched = Fetched::default();
        self.items(repo, since, full, &mut fetched)?;
        if want_commits {
            match self.commits(repo) {
                Ok(commits) => fetched.commits = commits,
                Err(e) if is_ending(&e) || (self.cancelled)() => return Err(e),
                Err(_) => fetched.commits_failed = true,
            }
        }
        let kind = self.config.kind;
        let mut items: Vec<Item> = Vec::new();
        for row in fetched.rows.iter().chain(&fetched.commits) {
            // a row that stands for an item the helper could not read (FRG-015) is no item of the index
            if row.id.starts_with("unreadable-") {
                self.counts.failed += 1;
                continue;
            }
            match item_of(kind, row) {
                Ok(item) => items.push(item),
                Err(_) => self.counts.failed += 1,
            }
        }
        if full {
            let web = ForgeRepo { account: self.config.id.clone(), full_name: repo.to_string(), url: format!("{}/{repo}", self.config.url), updated: String::new(), ..ForgeRepo::default() };
            match repo_item(&web, fetched.newest_ms) {
                Ok(item) => items.insert(0, item),
                Err(_) => self.counts.failed += 1,
            }
        }
        if fetched.cut {
            self.counts.notes.push(format!("{repo} has more than {MAX_PER_REPO} items: the newest are in the index."));
        }
        if fetched.commits_failed {
            self.counts.notes.push(format!("The commits of {repo} could not be read: they are left out."));
        }
        self.total += items.len();
        if full {
            self.counts.new += u32::try_from(items.len()).unwrap_or(u32::MAX);
        } else {
            self.counts.changed += u32::try_from(items.len()).unwrap_or(u32::MAX);
        }
        if full || !items.is_empty() {
            self.send(repo, full, items);
        }
        let seen = fetched.newest_ms.map(|n| n.saturating_sub(OVERLAP_MS));
        let since_ms = match (full, seen, cursor) {
            (true, seen, _) => seen.unwrap_or(window),
            (false, Some(seen), Some(c)) => seen.max(c.since_ms),
            (false, _, Some(c)) => c.since_ms,
            (false, _, None) => window,
        };
        let full_ms = if full { self.now } else { cursor.map_or(self.now, |c| c.full_ms) };
        let commits_ms = if want_commits && !fetched.commits_failed { self.now } else { cursor.map_or(0, |c| c.commits_ms) };
        self.cursors.set(repo, RepoCursor { since_ms, full_ms, commits_ms });
        Ok(())
    }

    /// The repositories the token knows and the list does not: their items go from the index (`reset`, no upserts).
    fn drop_removed(&mut self) {
        for name in self.cursors.names() {
            if self.config.repos.contains(&name) {
                continue;
            }
            self.cursors.remove(&name);
            let changes = Changes { account: self.config.id.clone(), collection: name, reset: true, ..Changes::default() };
            if !emit(self.net, &changes) {
                self.counts.failed += 1;
            }
        }
    }

    /// Tells the host the cursors so far: the token of `*`, which holds no item.
    fn send_token(&mut self) {
        match self.cursors.token() {
            Some(token) => {
                let changes = Changes { account: self.config.id.clone(), collection: ALL.to_string(), new_token: Some(token), ..Changes::default() };
                if !emit(self.net, &changes) {
                    self.counts.failed += 1;
                }
            }
            None => self.counts.notes.push("The cursors of the repositories are too many for one token: the next run reads them in full again.".into()),
        }
    }

    /// Every repository of the list, one after the other; what ends the run is the error that is returned.
    fn all(&mut self) -> Result<(), ForgeError> {
        let repos = self.config.repos.clone();
        for repo in &repos {
            if self.total >= MAX_PER_RUN {
                self.counts.notes.push(format!("The run took in {MAX_PER_RUN} items and stops: the other repositories follow at the next run."));
                break;
            }
            match self.repo(repo) {
                Ok(()) => {}
                Err(e) if is_ending(&e) || (self.cancelled)() || self.engine.client().quota_low(&self.config.id) => return Err(e),
                Err(ForgeError::NotFound(_)) => self.counts.notes.push(format!("{repo} was not found on the forge, or the token cannot see it: its items stay as they are.")),
                Err(e) => {
                    self.counts.failed += 1;
                    self.counts.notes.push(format!("{repo} could not be read ({}): its items stay as they are.", crate::sanitize::line(&e.to_string(), 160)));
                }
            }
        }
        Ok(())
    }
}

/// `sync` of the collection `*` for an account (FRG-201): the run described at the top of this file. `cancelled` is asked before every request.
pub fn run(engine: &Engine, net: &dyn Net, params: &SyncParams, cancelled: &dyn Fn() -> bool) -> Result<SyncResult, ForgeError> {
    if let Some(record) = &params.record {
        engine.set_account(AccountConfig::from_record(&params.account, record)?);
    }
    let config = engine.account(&params.account)?;
    let backend = backend_for(config.kind)?;
    let mut run = Run { engine, net, cancelled, config: config.as_ref(), backend: backend.as_ref(), now: engine.now_ms(), cursors: Cursors::read(params.token.as_deref()), counts: SyncCounts::default(), total: 0 };
    run.drop_removed();
    let ended = run.all();
    run.send_token();
    ended?;
    Ok(SyncResult { more: false, needs_confirm: None, counts: Some(run.counts) })
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
