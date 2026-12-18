//! The sync of the host's index (FRG-200, FRG-201): `sync` of the collection `*` reads the repositories the account follows (its `repos` list; without one nothing is indexed) and
//! sends their items as `changes` (see [`crate::index`] for their shape). The token the host sends is the cursors of the repositories; the add-on keeps nothing on disk.
//!
//! * **What**: for each repository all open issues and pull requests, everything updated in the last 12 months, the repository, the last 100 commits of its default branch and
//!   the CI state of the newest of them (one request). At most [`MAX_PER_REPO`] items per repository and [`MAX_PER_RUN`] per run: the newest stay, and the run says so in words.
//! * **Nothing is lost on the way**: a repository's first run is a full one, fetched whole before the first `changes` of it leaves; then the first batch carries `reset` and
//!   the upserts, the next ones only upserts. A failure or a cancel half way sends nothing for that repository and keeps its cursor, and the run goes on with the next one (a
//!   refusal of the account (401), a used-up or nearly used-up quota ends it; a 403 for one repository is that repository's: it is said in the notes, its items and its cursor stay and
//!   the next one is asked). A batch the host's protocol refuses leaves the cursor as it was (for a full run: no cursor, so the next run is a full one again); an item that the
//!   protocol refuses on its own is left out and counted. A repository that answers 404 keeps its items and the run says so. A repository that is taken out of the list is
//!   dropped (`reset`, no upserts). The cursor is the newest `updated` **the forge gave** minus two minutes, never this computer's clock; the lists are sorted by `updated`, newest
//!   first, so an item that moves while the pages are read is seen twice and not never (an upsert twice is harmless). A full run again after seven days takes the deletes of the
//!   forge and the 12 months back into account.
//! * **The limits**: at most [`MAX_PER_REPO`] items of issues and pull requests together (the newest of both stay; open items that are older than those are left out too, and the
//!   run says so) and [`MAX_PER_RUN`] items in one run, including commits and repository items. A repository that would exceed the remaining budget waits whole for the next run.
//!   The next run starts there and wraps around. Without a resume marker, the oldest full read goes first (repositories without a cursor before those with one).
//! * **The token** (the cursors) is sent after every repository that was done, still after its last batch, so a helper that ends in the middle of a run loses only the repository
//!   it was on.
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
use std::collections::{HashMap, HashSet};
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
    /// The issues and pull requests, each once: newest first within a kind, and over both kinds after [`Fetched::finish`].
    rows: Vec<ForgeItem>,
    seen: HashSet<(&'static str, String)>,
    /// How many of each kind are in `rows` (a kind alone never holds more than [`MAX_PER_REPO`]: its newest ones are all the newest of both that can stay).
    of_kind: HashMap<&'static str, usize>,
    commits: Vec<ForgeItem>,
    /// The newest `updated` of an issue or a pull request, in milliseconds.
    newest_ms: Option<u64>,
    /// More items were there than the repository may hold in the index.
    cut: bool,
    /// The commits could not be read: said in the result, the repository is indexed without them.
    commits_failed: bool,
}

impl Fetched {
    /// Takes an item in; false when its kind holds all it may (the newest come first, so the newest stay). An item seen twice is one item.
    fn add(&mut self, item: ForgeItem) -> bool {
        if let Some(ms) = parse_rfc3339(&item.updated) {
            self.newest_ms = Some(self.newest_ms.map_or(ms, |n| n.max(ms)));
        }
        if !self.seen.insert((item.kind.as_str(), item.id.clone())) {
            return true;
        }
        let held = self.of_kind.entry(item.kind.as_str()).or_default();
        if *held >= MAX_PER_REPO {
            self.cut = true;
            return false;
        }
        *held += 1;
        self.rows.push(item);
        true
    }

    /// Puts the issues and the pull requests in one order, newest first, and keeps the newest [`MAX_PER_REPO`] of both together: the issues read first do not crowd the pull
    /// requests out. Whatever is left out, an open item included, is said by `cut`.
    fn finish(&mut self) {
        let ms = |i: &ForgeItem| parse_rfc3339(&i.updated).unwrap_or(0);
        self.rows.sort_by(|a, b| ms(b).cmp(&ms(a)).then_with(|| a.kind.as_str().cmp(b.kind.as_str())).then_with(|| a.id.cmp(&b.id)));
        if self.rows.len() > MAX_PER_REPO {
            self.rows.truncate(MAX_PER_REPO);
            self.cut = true;
        }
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
    /// The token the last `changes` for `*` of this run carried: it is sent again only when the cursors changed since.
    told: Option<String>,
}

enum RepoProgress {
    Handled,
    Deferred,
}

/// What ends the whole run: the account is refused (401) or its quota is used up. A 403 that is no quota is one repository the token may not read (FRG-201): the next is asked.
fn is_ending(e: &ForgeError) -> bool {
    matches!(e, ForgeError::Unauthorized(_) | ForgeError::RateLimited { .. })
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

    /// One batch of a repository. The protocol's own check runs first; when it refuses the batch, the items it refuses on their own are left out (counted and said) and the rest
    /// goes. False when the batch could not go at all.
    fn flush(&mut self, repo: &str, reset: bool, first: &mut bool, upserts: Vec<Item>) -> bool {
        let mut changes = Changes { account: self.config.id.clone(), collection: repo.to_string(), upserts, reset: reset && *first, ..Changes::default() };
        *first = false;
        if changes.validate().is_err() {
            let (good, bad): (Vec<Item>, Vec<Item>) = std::mem::take(&mut changes.upserts).into_iter().partition(|item| Changes { upserts: vec![item.clone()], ..changes.clone() }.validate().is_ok());
            if !bad.is_empty() {
                self.counts.failed += u32::try_from(bad.len()).unwrap_or(u32::MAX);
                self.counts.notes.push(format!("{} items of {repo} are not taken by the protocol and are left out.", bad.len()));
            }
            changes.upserts = good;
        }
        if emit(self.net, &changes) {
            self.total += changes.upserts.len();
            true
        } else {
            self.counts.failed += 1;
            false
        }
    }

    /// Sends the items of a repository in batches within the protocol's limits: the first one carries `reset` for a full run. False when a batch could not be sent: nothing more is
    /// sent for the repository and the caller leaves its cursor where it was.
    fn send(&mut self, repo: &str, reset: bool, items: Vec<Item>) -> bool {
        // Check the batch envelope even when all rows were filtered out before an incremental send.
        let envelope = Changes { account: self.config.id.clone(), collection: repo.to_owned(), ..Changes::default() };
        if envelope.validate().is_err() {
            self.counts.failed += 1;
            return false;
        }
        let mut batch: Vec<Item> = Vec::new();
        let mut bytes = 0;
        let mut first = true;
        for item in items {
            bytes += serde_json::to_string(&item).map_or(0, |t| t.len());
            batch.push(item);
            if batch.len() >= BATCH_ITEMS || bytes >= BATCH_BYTES {
                bytes = 0;
                if !self.flush(repo, reset, &mut first, std::mem::take(&mut batch)) {
                    return false;
                }
            }
        }
        // (an incremental run with nothing sends nothing; a full one with nothing is the reset alone)
        (batch.is_empty() && !(first && reset)) || self.flush(repo, reset, &mut first, batch)
    }

    /// One repository: fetched whole, then sent if it fits, then its cursor moves.
    fn repo(&mut self, repo: &str) -> Result<RepoProgress, ForgeError> {
        let cursor = self.cursors.get(repo);
        let full = cursor.is_none_or(|c| self.now.saturating_sub(c.full_ms) >= FULL_AGAIN_MS);
        let window = self.now.saturating_sub(WINDOW_MS);
        let since = if full { window } else { cursor.map_or(window, |c| c.since_ms) };
        let want_commits = full || cursor.is_none_or(|c| self.now.saturating_sub(c.commits_ms) >= COMMITS_EVERY_MS);
        let mut fetched = Fetched::default();
        self.items(repo, since, full, &mut fetched)?;
        fetched.finish();
        if want_commits {
            match self.commits(repo) {
                Ok(commits) => fetched.commits = commits,
                Err(e) if is_ending(&e) || (self.cancelled)() => return Err(e),
                Err(_) => fetched.commits_failed = true,
            }
        }
        let kind = self.config.kind;
        let mut items: Vec<Item> = Vec::new();
        let mut failed = 0;
        for row in fetched.rows.iter().chain(&fetched.commits) {
            // a row that stands for an item the helper could not read (FRG-015) is no item of the index
            if row.id.starts_with("unreadable-") {
                failed += 1;
                continue;
            }
            match item_of(kind, row) {
                Ok(item) => items.push(item),
                Err(_) => failed += 1,
            }
        }
        if full {
            let web_base = match kind {
                ForgeKind::Gitlab => crate::gitlab::web_base(self.config),
                _ => self.config.url.as_str(),
            };
            let web = ForgeRepo { account: self.config.id.clone(), full_name: repo.to_string(), url: format!("{web_base}/{repo}"), ..ForgeRepo::default() };
            match repo_item(&web, fetched.newest_ms) {
                Ok(item) => items.insert(0, item),
                Err(_) => failed += 1,
            }
        }
        if items.len() > MAX_PER_RUN.saturating_sub(self.total) {
            return Ok(RepoProgress::Deferred);
        }
        self.counts.failed += failed;
        if fetched.cut {
            self.counts.notes.push(format!("{repo} has more than {MAX_PER_REPO} issues and pull requests: the newest are in the index, older ones (open ones too) are left out."));
        }
        if fetched.commits_failed {
            self.counts.notes.push(format!("The commits of {repo} could not be read: they are left out."));
        }
        let before = self.total;
        if !self.send(repo, full, items) {
            // the cursor stays: a refused incremental batch is asked for again; after a full run that was sent in part the index holds a part, so the next run is a full one again
            if full {
                self.cursors.remove(repo);
            }
            self.counts.notes.push(format!("The host did not take the items of {repo}: the next run asks for them again."));
            return Ok(RepoProgress::Handled);
        }
        let n = self.total - before;
        if full {
            self.counts.new += u32::try_from(n).unwrap_or(u32::MAX);
        } else {
            self.counts.changed += u32::try_from(n).unwrap_or(u32::MAX);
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
        Ok(RepoProgress::Handled)
    }

    /// The repositories the token knows and the list does not: their items go from the index (`reset`, no upserts).
    fn drop_removed(&mut self) {
        if self.cursors.resume_at().is_some_and(|repo| !self.config.repos.iter().any(|name| name == repo)) {
            self.cursors.set_resume_at(None);
        }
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

    /// Tells the host the cursors so far: the token of `*`, which holds no item. Not again when it is the one the last call sent.
    fn send_token(&mut self) {
        let Some(token) = self.cursors.token() else {
            let note = "The cursors of the repositories are too many for one token: the next run reads them in full again.";
            if !self.counts.notes.iter().any(|n| n == note) {
                self.counts.notes.push(note.into());
            }
            return;
        };
        if self.told.as_deref() == Some(token.as_str()) {
            return;
        }
        let changes = Changes { account: self.config.id.clone(), collection: ALL.to_string(), new_token: Some(token.clone()), ..Changes::default() };
        if emit(self.net, &changes) {
            self.told = Some(token);
        } else {
            self.counts.failed += 1;
        }
    }

    /// The oldest full read first (no cursor before the others); ties keep the list order. Resume at the deferred repository and wrap around after reaching the end.
    fn in_order(&self) -> Vec<String> {
        let mut repos = self.config.repos.clone();
        repos.sort_by_key(|r| self.cursors.get(r).map_or(0, |c| c.full_ms));
        if let Some(resume_at) = self.cursors.resume_at().and_then(|pending| repos.iter().position(|repo| repo == pending)) {
            repos.rotate_left(resume_at);
        }
        repos
    }

    /// Every repository of the list, until the budget is reached or the account cannot continue.
    fn all(&mut self) -> Result<(), ForgeError> {
        for repo in &self.in_order() {
            let progress = if self.total >= MAX_PER_RUN { Ok(RepoProgress::Deferred) } else { self.repo(repo) };
            let send_token = match progress {
                Ok(RepoProgress::Handled) => true,
                Ok(RepoProgress::Deferred) => {
                    self.cursors.set_resume_at(Some(repo));
                    self.counts.notes.push(format!("The run stops to stay within its {MAX_PER_RUN}-item limit. The next run starts with {repo}."));
                    self.send_token();
                    break;
                }
                Err(e) if is_ending(&e) || (self.cancelled)() || self.engine.client().quota_low(&self.config.id) => return Err(e),
                Err(ForgeError::Forbidden(_)) => {
                    self.counts.failed += 1;
                    self.counts.notes.push(format!("The token may not read {repo}: its items stay as they are, and the next repository is asked."));
                    false
                }
                Err(ForgeError::NotFound(_)) => {
                    self.counts.notes.push(format!("{repo} was not found on the forge, or the token cannot see it: its items stay as they are."));
                    false
                }
                Err(e) => {
                    self.counts.failed += 1;
                    self.counts.notes.push(format!("{repo} could not be read ({}): its items stay as they are.", crate::sanitize::line(&e.to_string(), 160)));
                    false
                }
            };
            self.cursors.set_resume_at(None);
            if send_token {
                self.send_token();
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
    let mut run = Run { engine, net, cancelled, config: config.as_ref(), backend: backend.as_ref(), now: engine.now_ms(), cursors: Cursors::read(params.token.as_deref()), counts: SyncCounts::default(), total: 0, told: None };
    run.drop_removed();
    let ended = run.all();
    run.send_token();
    ended?;
    Ok(SyncResult { more: false, needs_confirm: None, counts: Some(run.counts) })
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
