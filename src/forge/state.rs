//! [`ForgeState`], the one sub-state of the window for the forges (FRG-130, FRG-132 to FRG-136): the accounts, the lists and details that the source delivered,
//! what was asked of it and what is still on its way, what the tabs show, and the keys on screen that the source is told (`forge/view`).
//!
//! Nothing here waits: a command is handed to the source and its answer comes by [`ForgeState::tick`] in a later frame; a request that is in flight is not made
//! twice; what arrived stays and is shown while a refresh is on its way (stale while revalidate, FRG-134). Every one-line field of what comes in is cleaned at the
//! door ([`text::line`]), so no view has to remember to.

use super::ci::{CiBook, DetailRow, Due, Paged, Polls, Row, ShaKey, MAX_CHECKS};
use super::composer::{Applied, Composer};
use super::text;
use super::*;
use crate::link_pages::Rest;
use eframe::egui;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The most lists and details the window keeps (a source cannot fill the memory).
const MAX_KEPT: usize = 300;
/// The most comments the window keeps of one item.
const MAX_COMMENTS: usize = 2000;
/// The most comments of one item that the window posted and keeps apart until they arrive in a page.
const MAX_POSTED: usize = 20;
/// The most repositories of an account the window keeps.
const MAX_REPOS: usize = 2000;
/// What a favourite that was asked by name is (FRG-292).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Favourite {
    Found(Repo),
    /// Gone, renamed or not readable: the words why.
    Missing(String),
}

/// What the window holds of one account.
#[derive(Clone, Debug)]
pub struct AccountRt {
    pub entry: AccountEntry,
    /// The repositories of the pages read so far, in the forge's order (FRG-291).
    pub repos: Vec<Repo>,
    /// The pages of `repos` that arrived; 0: the account's list was not read.
    pub pages: u32,
    pub next_page: Option<u32>,
    /// What was answered of the favourites, by the name in small letters (FRG-292).
    pub answered: HashMap<String, Favourite>,
}

impl AccountRt {
    pub fn new(entry: AccountEntry) -> AccountRt {
        AccountRt { entry, repos: Vec::new(), pages: 0, next_page: None, answered: HashMap::new() }
    }

    /// The favourites of the account (FRG-290), in the settings' order.
    pub fn followed(&self) -> Vec<String> {
        self.entry.repos.clone()
    }

    pub fn is_favourite(&self, name: &str) -> bool {
        self.entry.repos.iter().any(|r| r.eq_ignore_ascii_case(name))
    }

    /// What was answered of the favourite `name`.
    pub fn favourite(&self, name: &str) -> Option<&Favourite> {
        self.answered.get(&name.to_ascii_lowercase())
    }

    /// The repository `name`, from the favourites' answers or from the pages read.
    pub fn repo(&self, name: &str) -> Option<&Repo> {
        match self.favourite(name) {
            Some(Favourite::Found(r)) => Some(r),
            _ => self.repos.iter().find(|r| r.full_name == name),
        }
    }
}

/// A page of a list as it arrived.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListData {
    pub items: Vec<Item>,
    pub next_page: Option<u32>,
    pub total: Option<u64>,
    /// The list was narrowed by the add-on, not by the forge: a page may be short and the count is not exact.
    pub approximate: bool,
    /// The data was older than its time to live when it was served, and a refresh is on its way.
    pub stale: bool,
    /// Seconds since 1970 when the helper got it from the forge; 0: not known.
    pub fetched: i64,
}

/// Branches discovered so far for a repository.
pub struct BranchData {
    pub names: Vec<String>,
    pub next_page: Option<u32>,
}

/// An item as it arrived, with the comments loaded so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetailData {
    pub detail: Detail,
    pub comments: Vec<Comment>,
    pub next_page: Option<u32>,
    pub stale: bool,
    pub fetched: i64,
    /// A page of comments was asked for and has not come.
    pub more_asked: bool,
    /// The jobs of a run, page by page (FRG-237).
    pub jobs: Paged,
}

/// What one tab remembers: the chips and the page of its list, the text of the filter box, the row the keys are on and the scroll.
#[derive(Clone, Debug, Default)]
pub struct ListUi {
    pub filter: Filter,
    pub page: u32,
    /// The text of the filter box: it filters the rows of the page at once; Enter asks the server (the filter's `query`).
    pub text: String,
    /// The index of the row `j` and `k` are on, in the rows that the filter box leaves.
    pub cursor: usize,
    /// The id of the item the detail pane shows.
    pub sel: Option<String>,
    /// The scroll offset to set in the next frame (a key moved the cursor out of the view).
    pub scroll_to: Option<f32>,
    /// The scroll offset and the height of the viewport in the last frame.
    pub offset: f32,
    pub viewport: f32,
    /// Enter was pressed: the row of the cursor opens in the detail pane.
    pub open_cursor: bool,
    /// The id of the item that was counted as viewed in this tab (FRG-204): a tab counts a view when the item it shows changes, not each time the window asks for it.
    pub viewed: Option<String>,
}

impl ListUi {
    pub fn page(&self) -> u32 {
        self.page.max(1)
    }

    pub fn select_branch(&mut self, branch: Option<String>) {
        if self.filter.branch == branch {
            return;
        }
        self.filter.branch = branch;
        self.page = 1;
        self.cursor = 0;
        self.sel = None;
        self.scroll_to = Some(0.0);
        self.open_cursor = false;
        self.viewed = None;
    }

    /// Whether showing item `id` in this tab is a new view (FRG-204): the first one, or another item than the one counted last. The window asks for the detail it shows in every
    /// frame, and two tabs side by side ask alternately, so only a change counts.
    pub fn counts_view(&mut self, id: &str) -> bool {
        if self.viewed.as_deref() == Some(id) {
            return false;
        }
        self.viewed = Some(id.to_string());
        true
    }
}

/// The state of the forges in the window.
pub struct ForgeState {
    source: Option<Box<dyn ForgeSource>>,
    pub accounts: Vec<AccountRt>,
    pub lists: HashMap<ListKey, ListData>,
    pub branches: HashMap<ForgeRef, BranchData>,
    pub details: HashMap<ItemKey, DetailData>,
    /// The state of the latest run of a repository, by account and repository (the red marker of the tree).
    pub ci: HashMap<(String, String), Ci>,
    /// What is known of the CI of commits: the checks of the pull requests and commits shown, the states the runs give them (FRG-230, FRG-235).
    pub book: CiBook,
    /// The clocks of the requests that are polled while they are going on (FRG-232), and the requests the views drew in this frame that are going on: they are sent again when due.
    polls: Polls,
    /// The person's scrolling towards the end of the jobs or checks shown (FRG-237).
    pub more: crate::link_pages::Gesture,
    targets: Vec<ForgeCommand>,
    /// The rows of pull requests and commits drawn in this frame.
    drawn_rows: Vec<Row>,
    /// How long until the next poll is due, as the last tick found it: the window wakes then and not before.
    pub wake_in: Option<Duration>,
    /// The requests in flight, by their text (a request is not made twice).
    asked: HashSet<String>,
    /// Why a request failed, by its text; a new answer or a refresh clears it.
    pub failed: HashMap<String, String>,
    /// The requests of `failed` whose answer was too big to show (FRG-280).
    too_big: HashSet<String>,
    pub ui: HashMap<ForgeRef, ListUi>,
    /// The controls drawn in the last frame, by name (the UI tests find them here).
    pub rects: Vec<(String, eframe::egui::Rect)>,
    /// The pane of the view that is being drawn (FRG-315).
    pub place: super::view::Place,
    /// Seconds since 1970, set by the window every frame (a test sets it: nothing here reads the clock).
    pub now: i64,
    /// The helper runs; false: the views say "not running" and show what they have.
    pub running: bool,
    /// The note under the views when the forge add-on cannot be used.
    pub addon_note: Option<AddonNote>,
    /// Words for the window's toasts.
    pub messages: Vec<String>,
    /// The keys drawn in this frame; the next [`ForgeState::tick`] tells the source when they differ from the ones it knows.
    visible: Vec<String>,
    last_view: Vec<String>,
    /// The requests of repositories that the source said changed while they were in flight: that answer may be older than the change, so they are asked
    /// once more when it comes (or fails), not once for every notice.
    repos_dirty: HashSet<String>,
    /// Counts the changes of what the tree is made of (FRG-295).
    pub(super) tree_revision: u64,
    pub(super) tree: super::tree::Cache,
    /// What the view keeps of its tree between frames (FRG-296).
    pub nav: super::nav::Nav,
    /// The repositories the palette command that is running offered, as `(account id, repository, the words of the line)`: the answer is an index into this, so a list that
    /// changes while the box is open cannot make it name another repository.
    pub offered: Vec<(String, String, String)>,
    /// The made-up accounts and source (`--view forge`): the settings' accounts are not read.
    pub demo: bool,
    /// The person was told that the prefix of `[[` that the add-on declares is another add-on's (EXT-024): once for as long as it is so.
    pub link_clash_told: bool,
    /// The text the person was told cannot be a prefix of `[[` (FRG-204): told once for as long as the setting holds it.
    pub link_invalid_told: Option<String>,
    /// The boxes of the writes and the file of unsent texts (FRG-180 to FRG-187).
    pub composer: Composer,
    /// Follow (FRG-203): the requests of the note of an item, and the notes of the vault.
    pub follow: super::follow::FollowState,
    /// The end of the log of one failed job, which the window holds in memory only while it is shown (FRG-234).
    pub job_log: super::job_log::JobLogState,
    /// The comments the window posted (or found on the forge after a write that was not known), by item: they are drawn after the comments that arrived until a page that arrives has
    /// their id, so a refresh of the item (which brings the first page only) does not make a new comment vanish, and nobody posts it twice (FRG-185).
    posted: HashMap<ItemKey, Vec<Comment>>,
    /// The account whose removal was refused once because it has unsent texts: the person was told, the next removal goes through (FRG-010).
    removal_told: Option<String>,
    ctx: Arc<Mutex<Option<egui::Context>>>,
}

/// The text of a request, which is its identity while it is in flight.
fn req_id(cmd: &ForgeCommand) -> String {
    format!("{cmd:?}")
}

/// Whether the keys the source says changed (`changed`, EXT-304) cover `own`: the key itself, a list prefix that ends in a slash, or (for a list) one of its items.
fn affects(changed: &str, own: &str, own_is_list: bool) -> bool {
    own == changed || (changed.ends_with('/') && own.starts_with(changed)) || (own_is_list && changed.starts_with(own))
}

fn clean_item(item: &mut Item) {
    item.id = text::line(&item.id).chars().take(128).collect();
    item.title = text::line(&item.title);
    item.author = text::line(&item.author);
    item.head = text::line(&item.head);
    item.sha = text::line(&item.sha).chars().take(64).collect();
    item.assignees = item.assignees.iter().map(|a| text::line(a)).collect();
    for l in &mut item.labels {
        l.name = text::line(&l.name);
    }
}

fn clean_comment(c: &mut Comment) {
    c.author = text::line(&c.author);
    c.id = text::line(&c.id);
}

impl Default for ForgeState {
    fn default() -> ForgeState {
        ForgeState::new()
    }
}

impl ForgeState {
    pub fn new() -> ForgeState {
        ForgeState {
            source: None,
            accounts: Vec::new(),
            lists: HashMap::new(),
            branches: HashMap::new(),
            details: HashMap::new(),
            ci: HashMap::new(),
            book: CiBook::default(),
            polls: Polls::default(),
            more: Default::default(),
            targets: Vec::new(),
            drawn_rows: Vec::new(),
            wake_in: None,
            asked: HashSet::new(),
            failed: HashMap::new(),
            too_big: HashSet::new(),
            ui: HashMap::new(),
            rects: Vec::new(),
            place: super::view::Place::ONLY,
            now: 0,
            running: true,
            addon_note: None,
            messages: Vec::new(),
            visible: Vec::new(),
            last_view: Vec::new(),
            repos_dirty: HashSet::new(),
            tree_revision: 0,
            tree: Default::default(),
            nav: Default::default(),
            offered: Vec::new(),
            demo: false,
            link_clash_told: false,
            link_invalid_told: None,
            composer: Composer::default(),
            follow: super::follow::FollowState::default(),
            job_log: super::job_log::JobLogState::default(),
            posted: HashMap::new(),
            removal_told: None,
            ctx: Arc::default(),
        }
    }

    /// Gives the window its source: the made-up one, or the add-on's (`extension::forge`). A new source forgets what was asked of the old one.
    pub fn set_source(&mut self, source: Box<dyn ForgeSource>) {
        if self.source.is_some() {
            // (what was on its way to the old source is not answered any more: the writes are not known, the looks did not work)
            self.composer.source_lost(&crate::i18n::tr("forge-source-replaced"));
        }
        self.source = Some(source);
        // (the request of a log that was on its way to the old source is not answered any more)
        self.job_log.hide();
        self.asked.clear();
        self.last_view.clear();
        // (what was on its way to the old source is not answered any more: nothing waits for it, and what is polled is asked of the new one)
        self.book = CiBook::default();
        self.ci.clear();
        self.polls = Polls::default();
        self.targets.clear();
        self.drawn_rows.clear();
    }

    /// The window's context: the waker of the sources repaints it.
    pub fn set_ctx(&self, ctx: &egui::Context) {
        *self.ctx.lock().unwrap_or_else(|e| e.into_inner()) = Some(ctx.clone());
    }

    /// What a source calls when it has an update ready: the window draws a frame.
    pub fn waker(&self) -> Waker {
        let cell = self.ctx.clone();
        Arc::new(move || {
            if let Some(c) = cell.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                c.request_repaint();
            }
        })
    }

    /// Whether a forge view is on screen (the keys the last frame showed were told to the source): the index asks for a run when the last one is old (FRG-201).
    pub fn showing(&self) -> bool {
        !self.last_view.is_empty()
    }

    /// Whether a request is on its way: the window looks again soon, whether or not the source wakes it.
    pub fn waiting(&self) -> bool {
        !self.asked.is_empty() || self.follow.waiting() || self.composer.waiting()
    }

    /// Hands a command of the composer (a write or a look) to the source. Without a source it is answered at once: a write was certainly not sent, a look did not work.
    pub fn send_cmd(&mut self, cmd: ForgeCommand) {
        if self.source.is_some() {
            self.send(cmd);
            return;
        }
        let why = crate::i18n::tr("forge-no-source");
        match cmd {
            ForgeCommand::Act { send, .. } => {
                self.composer.on_acted(send, ActOutcome::Refused(why));
            }
            ForgeCommand::ActLookup { send, .. } => {
                self.composer.on_looked(send, Lookup::Failed(why));
            }
            // the log cannot be asked for: the box says why
            ForgeCommand::JobLog { key, job } => self.job_log.failed(&key, &job, why),
            // nothing was written to the vault or to the forge: the button is free again and says why
            ForgeCommand::Follow { key, update, .. } => {
                if let Some(words) = self.follow.finished(&key, update, &Err(why)) {
                    self.messages.push(words);
                }
            }
            _ => {}
        }
    }

    /// The file of unsent texts, for the words that say what went wrong with it.
    fn drafts_file(&self) -> String {
        self.composer.store.path().map(|p| p.display().to_string()).unwrap_or_default()
    }

    /// The person removes an account: when it has unsent texts, they are told and the removal waits for the next press (FRG-010). The words to tell, when it waits. When the
    /// texts cannot be counted, that is told too (with the file), and the next press removes the account anyway.
    pub fn warn_removal(&mut self, account: &str) -> Option<String> {
        if self.removal_told.as_deref() == Some(account) {
            return None;
        }
        let words = match self.composer.drafts_of(account) {
            Ok(0) => return None,
            Ok(n) => crate::i18n::tr_count("forge-remove-drafts", n),
            Err(why) => crate::i18n::tr_args("forge-drafts-not-counted", &[("file", self.drafts_file().as_str()), ("why", why.as_str())]),
        };
        self.removal_told = Some(account.to_string());
        Some(words)
    }

    /// The person removed the account from the settings in memory. Its unsent texts are only noted: they go in [`ForgeState::settings_saved`], when the settings file holds the
    /// settings without the account (FRG-010, CFG-096, #1551).
    pub fn account_removed(&mut self, account: &str) {
        self.composer.note_removal(account, self.now);
        self.posted.retain(|k, _| k.r.account != account);
        self.removal_told = None;
    }

    /// The settings file holds the settings now (`SaveOutcome::in_file`): the unsent texts of the removed accounts that the settings do not have (`has`) go. When they cannot be
    /// removed the person is told (naming the file); they stay and the removal is tried again.
    pub fn settings_saved(&mut self, has: impl Fn(&str) -> bool) {
        for why in self.composer.settle_removals(has) {
            let words = crate::i18n::tr_args("forge-drafts-not-removed", &[("file", self.drafts_file().as_str()), ("why", why.as_str())]);
            self.messages.push(words);
        }
    }

    /// Writes the drafts that wait (the window ends, FRG-187).
    pub fn flush_drafts(&mut self) {
        self.composer.flush_all(self.now);
    }

    pub fn has_source(&self) -> bool {
        self.source.is_some()
    }

    pub fn account(&self, id: &str) -> Option<&AccountRt> {
        self.accounts.iter().find(|a| a.entry.id == id)
    }

    /// Makes the accounts match the settings: a new entry is added, a removed one is dropped with everything held of it (FRG-010), and the order is the settings'.
    pub fn sync_accounts(&mut self, entries: &[AccountEntry]) {
        if !self.accounts.iter().map(|a| &a.entry).eq(entries.iter()) {
            self.tree_changed();
        }
        let gone: Vec<String> = self.accounts.iter().filter(|a| !entries.iter().any(|e| e.id == a.entry.id)).map(|a| a.entry.id.clone()).collect();
        for id in &gone {
            self.lists.retain(|k, _| k.r.account != *id);
            self.branches.retain(|r, _| r.account != *id);
            self.details.retain(|k, _| k.r.account != *id);
            self.ci.retain(|k, _| k.0 != *id);
            self.book.forget_account(id);
            self.ui.retain(|r, _| r.account != *id);
            self.posted.retain(|k, _| k.r.account != *id);
            self.job_log.drop_account(id);
        }
        self.accounts.retain(|a| !gone.contains(&a.entry.id));
        for e in entries {
            match self.accounts.iter_mut().find(|a| a.entry.id == e.id) {
                Some(a) => {
                    a.entry = e.clone();
                    a.answered.retain(|name, _| e.repos.iter().any(|r| r.eq_ignore_ascii_case(name)));
                }
                None => self.accounts.push(AccountRt::new(e.clone())),
            }
        }
        self.accounts.sort_by_key(|a| entries.iter().position(|e| e.id == a.entry.id));
    }

    /// What the tree is made of changed.
    fn tree_changed(&mut self) {
        self.tree_revision += 1;
    }

    fn send(&mut self, cmd: ForgeCommand) {
        if matches!(cmd, ForgeCommand::Repos { .. } | ForgeCommand::Favourites { .. }) {
            self.tree_changed();
        }
        if let Some(s) = self.source.as_mut() {
            s.command(cmd);
        }
    }

    /// Asks the source unless the same request is in flight or failed (a failed one is asked again by the person: Try again, Refresh).
    pub(super) fn ask(&mut self, cmd: ForgeCommand) {
        let id = req_id(&cmd);
        if !self.failed.contains_key(&id) && self.asked.insert(id) {
            self.send(cmd);
        }
    }

    /// The favourites of an account that were not answered yet, asked by name: no page of the list is needed (FRG-292).
    pub fn want_favourites(&mut self, account: &str) {
        for cmd in self.account(account).map(|a| favourite_requests(a, false)).unwrap_or_default() {
            self.ask(cmd);
        }
    }

    pub fn want_list(&mut self, key: &ListKey) {
        if !self.lists.contains_key(key) {
            self.ask(ForgeCommand::List(key.clone()));
        }
    }

    pub fn want_detail(&mut self, key: &ItemKey) {
        // (what the window shows, `[[g ` lists before the others, FRG-204; two tabs side by side ask in every frame, so a view is counted when the item of a tab changes)
        if self.ui_of(&key.r).counts_view(&key.id) {
            super::index::viewed(&key.r, &key.id);
        }
        if !self.details.contains_key(key) {
            self.ask(ForgeCommand::Item(key.clone()));
        }
    }

    /// The state of the latest run of a repository, once (the tree's marker).
    pub fn want_runs(&mut self, account: &str, repo: &str) {
        if !self.ci.contains_key(&(account.to_string(), repo.to_string())) {
            self.ask(ForgeCommand::Runs { account: account.into(), repo: repo.into() });
        }
    }

    /// The state of the newest commit of a followed repository, once, for the tree's marker: asked for the runs only when the index does not have that commit (FRG-233).
    pub fn want_head_ci(&mut self, account: &str, repo: &str) {
        self.want_head_ci_in(super::index::current().as_deref(), account, repo);
    }

    /// [`ForgeState::want_head_ci`] with the snapshot of the index given.
    pub fn want_head_ci_in(&mut self, snapshot: Option<&super::index::Snapshot>, account: &str, repo: &str) {
        if snapshot.and_then(|s| s.head_ci(account, repo)).is_none() {
            self.want_runs(account, repo);
        }
    }

    /// The person pressed Refresh on a list of pull requests or commits: the CI of its rows is asked for again, from the page of runs first (FRG-235).
    pub fn refresh_rows(&mut self, r: &ForgeRef) {
        if !matches!(r.kind, ItemKind::Pull | ItemKind::Commit) {
            return;
        }
        self.book.refresh(&r.account, &r.repo, r.kind);
        let cmd = ForgeCommand::Runs { account: r.account.clone(), repo: r.repo.clone() };
        self.failed.remove(&req_id(&cmd));
        self.asked.remove(&req_id(&cmd));
        self.ask(cmd);
    }

    /// A row of a list of pull requests or commits is drawn: its state, from the checks or the page of runs or the list's own answer, and none when it is not known. Rows whose
    /// state is not known are asked for one at a time ([`ForgeState::tick`]); a row that is going on is polled (FRG-232, FRG-235).
    pub fn row_ci(&mut self, r: &ForgeRef, item: &Item) -> Option<Ci> {
        let Some(sha) = super::ci::row_sha(r.kind, item) else { return (item.ci != Ci::None).then_some(item.ci) };
        let key = ShaKey::new(&r.account, &r.repo, sha);
        let listed = (item.ci != Ci::None).then_some(item.ci);
        self.drawn_rows.push(Row { key: key.clone(), kind: r.kind, listed: listed.is_some_and(|ci| !super::ci::is_live(ci)) });
        // (what is drawn is on screen for the source: the commit's checks and the repository's runs are kept fresh while the row is)
        for k in [key.item_key(), ForgeRef::new(&r.account, &r.repo, ItemKind::Run).list_key()] {
            if !self.visible.contains(&k) {
                self.visible.push(k);
            }
        }
        let state = self.book.state(&key).or(listed);
        if state.is_some_and(super::ci::is_live) {
            let cmd = if self.book.is_from_runs(&key) { ForgeCommand::Runs { account: r.account.clone(), repo: r.repo.clone() } } else { key.command() };
            self.targets.push(cmd);
        }
        state
    }

    /// The detail of a pull request or a commit is drawn: its checks are asked for once (FRG-236). What the checks area shows is [`ForgeState::checks_row`].
    pub fn want_checks(&mut self, key: &ShaKey) {
        if self.book.wants(key) {
            self.book.started(key.clone(), None);
            let cmd = key.command();
            self.asked.insert(req_id(&cmd));
            self.send(cmd);
        }
    }

    /// The checks area of a detail, and (when the checks are going on) the request that asks for them again when it is due.
    pub fn checks_row(&mut self, key: &ShaKey) -> DetailRow {
        self.note_visible(key.item_key());
        if self.book.known(key).is_some_and(|k| super::ci::is_live(k.state)) {
            self.targets.push(key.command());
        }
        self.book.detail_row(key)
    }

    /// Try again after the checks of a commit could not be read.
    pub fn retry_checks(&mut self, key: &ShaKey) {
        let id = req_id(&key.command());
        self.book.retry(key);
        self.polls.retry(&id);
        self.failed.remove(&id);
        self.asked.remove(&id);
    }

    /// A view drew something that is going on (a run, a list of runs): `cmd` asks for it again, and it is sent when it is due (FRG-232).
    pub fn note_poll(&mut self, cmd: ForgeCommand) {
        self.targets.push(cmd);
    }

    /// Asks again for a list (the refresh button); what is held stays on screen until the answer comes.
    pub fn refresh_list(&mut self, key: &ListKey) {
        self.retry(ForgeCommand::List(key.clone()));
    }

    /// The person asks again for an item and its first comments: the log of one of its jobs goes (FRG-234).
    pub fn refresh_item(&mut self, key: &ItemKey) {
        self.job_log.drop_item(key);
        self.reask_item(key);
    }

    /// Asks again for an item and its first comments, as the source's notice that it changed asks (the log that is shown stays: only the person's refresh drops it).
    fn reask_item(&mut self, key: &ItemKey) {
        self.retry(ForgeCommand::Item(key.clone()));
    }

    /// Asks again for an account that failed: the page of its list that did not come, and its favourites (FRG-299).
    pub fn retry_repos(&mut self, account: &str) {
        let Some(a) = self.account(account) else { return };
        let page = if a.pages == 0 { Some(1) } else { a.next_page };
        let mut cmds = favourite_requests(a, false);
        cmds.extend(page.map(|page| ForgeCommand::Repos { account: account.into(), page }));
        for cmd in cmds {
            self.retry(cmd);
        }
    }

    pub(super) fn retry(&mut self, cmd: ForgeCommand) {
        let id = req_id(&cmd);
        self.failed.remove(&id);
        self.asked.remove(&id);
        self.ask(cmd);
    }

    pub(super) fn pending(&self, cmd: &ForgeCommand) -> bool {
        self.asked.contains(&req_id(cmd))
    }

    /// Asks for the next page of the comments of an item (FRG-136).
    pub fn more_comments(&mut self, key: &ItemKey) {
        let Some(d) = self.details.get_mut(key) else { return };
        let Some(page) = d.next_page.filter(|_| !d.more_asked) else { return };
        d.more_asked = true;
        self.send(ForgeCommand::Comments { key: key.clone(), page });
    }

    /// Asks for the next page of the jobs of a run (FRG-237).
    pub fn more_jobs(&mut self, key: &ItemKey) {
        if let Some(page) = self.details.get_mut(key).and_then(|d| d.jobs.ask()) {
            self.send(ForgeCommand::Jobs { key: key.clone(), page });
        }
    }

    /// Asks for the next page of the checks of a commit (FRG-237).
    pub fn more_checks(&mut self, key: &ShaKey) {
        if let Some(page) = self.book.ask_page(key) {
            self.send(ForgeCommand::MoreChecks { account: key.account.clone(), repo: key.repo.clone(), sha: key.sha.clone(), page });
        }
    }

    /// What there is after the checks of a commit.
    pub fn checks_rest(&self, key: &ShaKey) -> Rest {
        self.book.known(key).map_or(Rest::Unknown, |k| k.paged.rest())
    }

    /// Why a request failed, in words, when it did and nothing newer came.
    pub fn failure(&self, cmd: &ForgeCommand) -> Option<&str> {
        self.failed.get(&req_id(cmd)).map(String::as_str)
    }

    /// Whether the request failed because the forge's answer was too big to show.
    pub fn answered_too_big(&self, cmd: &ForgeCommand) -> bool {
        let id = req_id(cmd);
        self.failed.contains_key(&id) && self.too_big.contains(&id)
    }

    /// The line a view shows for a failed request: the forge did not answer, or it did and the answer is too big (FRG-280).
    pub fn failure_line(&self, cmd: &ForgeCommand) -> Option<String> {
        let why = self.failure(cmd)?;
        Some(if self.answered_too_big(cmd) { crate::i18n::tr("forge-too-big") } else { crate::i18n::tr_args("forge-failed", &[("why", why)]) })
    }

    /// The address of an item that a list on screen or in memory holds, for an item whose detail did not come.
    pub fn listed_url(&self, key: &ItemKey) -> Option<String> {
        self.lists.iter().filter(|(list, _)| list.r == key.r).flat_map(|(_, data)| &data.items).find(|item| item.id == key.id).map(|item| item.url.clone())
    }

    /// The tab of `r`: its memory, made when it is first drawn (the number of tabs is capped).
    pub fn ui_of(&mut self, r: &ForgeRef) -> &mut ListUi {
        if !self.ui.contains_key(r) && self.ui.len() >= MAX_KEPT {
            self.ui.clear();
        }
        self.ui.entry(r.clone()).or_default()
    }

    /// A key that is on screen in this frame (EXT-304).
    pub fn note_visible(&mut self, key: String) {
        self.visible.push(key);
    }

    /// The CI state of the newest commit of a repository: that of `snapshot` (the index), else the latest run's once the tree asked for it (FRG-233).
    pub fn ci_in(&self, snapshot: Option<&super::index::Snapshot>, account: &str, repo: &str) -> Ci {
        snapshot.and_then(|s| s.head_ci(account, repo)).unwrap_or_else(|| self.ci.get(&(account.to_string(), repo.to_string())).copied().unwrap_or_default())
    }

    /// Every frame, before the views are drawn: takes what the source delivered, and tells it the keys on screen when they changed since it last heard (FRG-130,
    /// EXT-304). Nothing waits. Returns whether anything arrived, so that the window draws another frame.
    pub fn tick(&mut self) -> bool {
        let updates = self.source.as_mut().map(|s| s.poll()).unwrap_or_default();
        let any = !updates.is_empty();
        for u in updates {
            self.apply(u);
        }
        self.composer.tick(crate::scheduler::now(), self.now);
        // the log of a job goes when its detail was not drawn since the last tick, or no tab has its run selected any more (FRG-234)
        let ui = &self.ui;
        self.job_log.settle(|k| ui.get(&k.r).is_some_and(|u| u.sel.as_deref() == Some(k.id.as_str())));
        self.ask_rows();
        self.wake_in = self.poll_due(crate::scheduler::now());
        let problems = self.composer.store.take_problems();
        self.messages.extend(problems);
        let visible = std::mem::take(&mut self.visible);
        if visible != self.last_view {
            self.last_view = visible.clone();
            self.send(ForgeCommand::View { visible });
        }
        any
    }

    /// The rows drawn since the last tick that have no state are asked for their checks, one request at a time (FRG-235).
    fn ask_rows(&mut self) {
        let rows = std::mem::take(&mut self.drawn_rows);
        if let Some(key) = self.book.pick(&rows) {
            let cmd = key.command();
            self.asked.insert(req_id(&cmd));
            self.send(cmd);
        }
    }

    /// The requests the views drew in the last frame that are going on, and are due again: sent now, one in flight for each, never after three failures in a row. What is not drawn
    /// was not noted, so nothing is sent for it. Returns how long until the next one is due, so that the window wakes then and not every frame (FRG-232).
    fn poll_due(&mut self, now: std::time::Instant) -> Option<Duration> {
        let mut wake: Option<Duration> = None;
        let mut seen = HashSet::new();
        for cmd in std::mem::take(&mut self.targets) {
            let id = req_id(&cmd);
            if !seen.insert(id.clone()) {
                continue;
            }
            match self.polls.due(&id, now) {
                Due::Never => {}
                Due::In(left) => wake = Some(wake.map_or(left, |w| w.min(left))),
                Due::Now if self.asked.contains(&id) => {}
                Due::Now => {
                    // (a failure that is being asked again by itself is not shown while it is)
                    self.failed.remove(&id);
                    self.polls.sent(&id);
                    self.asked.insert(id);
                    if let ForgeCommand::Checks { account, repo, sha } = &cmd {
                        self.book.started(ShaKey::new(account, repo, sha), None);
                    }
                    self.send(cmd);
                }
            }
        }
        wake
    }

    /// Keeps the detail of an item. Of a run, the jobs of the pages that were here stay, and the next of them is asked again.
    fn keep_detail(&mut self, key: ItemKey, mut data: DetailData) {
        let mut again = None;
        if key.r.kind == ItemKind::Run {
            data.jobs = self.details.get(&key).map(|d| d.jobs.clone()).unwrap_or_default();
            again = data.jobs.set(1, std::mem::take(&mut data.detail.checks), data.next_page.take());
            data.detail.checks = data.jobs.rows(true);
        }
        let again = again.map(|page| ForgeCommand::Jobs { key: key.clone(), page });
        put_capped(&mut self.details, key, data, MAX_KEPT);
        if let Some(cmd) = again {
            self.send(cmd);
        }
    }

    /// A further page of the jobs of a run arrived.
    fn jobs_arrived(&mut self, key: ItemKey, page: u32, mut checks: Vec<Check>, next_page: Option<u32>) {
        checks.iter_mut().for_each(|c| c.name = text::line(&c.name));
        let again = self.details.get_mut(&key).and_then(|d| {
            let again = d.jobs.set(page, checks, next_page);
            d.detail.checks = d.jobs.rows(true);
            again
        });
        if let Some(page) = again {
            self.send(ForgeCommand::Jobs { key, page });
        }
    }

    fn apply(&mut self, update: ForgeUpdate) {
        let now = crate::scheduler::now();
        match update {
            ForgeUpdate::Running(on) => self.running = on,
            ForgeUpdate::Repos { account, page, repos, next_page } => self.repos_arrived(account, page, repos, next_page),
            ForgeUpdate::Favourites { account, names, repos, missing } => self.favourites_arrived(account, names, repos, missing),
            ForgeUpdate::Branches { account, repo, page, branches, next_page } => self.branches_arrived(account, repo, page, branches, next_page),
            ForgeUpdate::List { key, mut items, next_page, total, approximate, stale, fetched } => {
                let id = req_id(&ForgeCommand::List(key.clone()));
                self.asked.remove(&id);
                self.failed.remove(&id);
                self.polls.answered(&id, now);
                items.iter_mut().for_each(clean_item);
                put_capped(&mut self.lists, key, ListData { items, next_page, total, approximate, stale, fetched }, MAX_KEPT);
            }
            ForgeUpdate::Item { key, mut detail, mut comments, next_page, stale, fetched } => {
                self.arrived(&key, &comments);
                let id = req_id(&ForgeCommand::Item(key.clone()));
                self.asked.remove(&id);
                self.failed.remove(&id);
                self.polls.answered(&id, now);
                clean_item(&mut detail.item);
                detail.milestone = text::line(&detail.milestone);
                detail.checks.iter_mut().for_each(|c| c.name = text::line(&c.name));
                comments.iter_mut().for_each(clean_comment);
                comments.truncate(MAX_COMMENTS);
                self.keep_detail(key, DetailData { detail: *detail, comments, next_page, stale, fetched, more_asked: false, jobs: Paged::default() });
            }
            ForgeUpdate::Jobs { key, page, checks, next_page } => self.jobs_arrived(key, page, checks, next_page),
            ForgeUpdate::MoreChecks { account, repo, sha, page, mut checks, next_page } => {
                checks.iter_mut().for_each(|c| c.name = text::line(&c.name));
                let key = ShaKey::new(&account, &repo, &sha);
                if let Some(page) = self.book.page_arrived(&key, page, checks, next_page) {
                    self.send(ForgeCommand::MoreChecks { account, repo, sha, page });
                }
            }
            ForgeUpdate::Comments { key, comments, next_page } => {
                self.arrived(&key, &comments);
                if let Some(d) = self.details.get_mut(&key) {
                    for mut c in comments {
                        clean_comment(&mut c);
                        if d.comments.len() < MAX_COMMENTS && !d.comments.iter().any(|o| o.id == c.id) {
                            d.comments.push(c);
                        }
                    }
                    d.next_page = next_page;
                    d.more_asked = false;
                }
            }
            ForgeUpdate::Runs { account, repo, mut items } => {
                let id = req_id(&ForgeCommand::Runs { account: account.clone(), repo: repo.clone() });
                self.asked.remove(&id);
                self.failed.remove(&id);
                self.polls.answered(&id, now);
                items.iter_mut().for_each(clean_item);
                self.book.set_runs(&account, &repo, &items);
                let state = items.first().map_or(Ci::None, |i| i.ci);
                self.ci.insert((account, repo), state);
            }
            ForgeUpdate::Checks { account, repo, sha, state, mut checks, next_page } => {
                let key = ShaKey::new(&account, &repo, &sha);
                let id = req_id(&key.command());
                self.asked.remove(&id);
                self.failed.remove(&id);
                self.polls.answered(&id, now);
                checks.truncate(MAX_CHECKS);
                for c in &mut checks {
                    c.name = text::line(&c.name);
                }
                if let Some(page) = self.book.arrived_paged(&key, state, checks, next_page) {
                    self.send(ForgeCommand::MoreChecks { account, repo, sha, page });
                }
            }
            ForgeUpdate::Changed { account, keys } => self.changed(&account, &keys),
            ForgeUpdate::Failed { what, why } => self.fail(what, text::line(&why), false),
            ForgeUpdate::TooBig(what) => self.fail(what, crate::i18n::tr("forge-too-big"), true),
            ForgeUpdate::Acted { send, outcome } => {
                if let Some(a) = self.composer.on_acted(send, outcome) {
                    self.applied(a);
                }
            }
            ForgeUpdate::JobLog { key, job, log } => self.job_log.arrived(&key, &job, log),
            ForgeUpdate::Followed { key, update, result } => {
                if let Some(words) = self.follow.finished(&key, update, &result) {
                    self.messages.push(words);
                }
            }
            ForgeUpdate::Looked { send, found } => {
                if let Some(a) = self.composer.on_looked(send, found) {
                    self.applied(a);
                }
            }
        }
    }

    /// A page of a repository's branches arrived: page one replaces what is kept, a later page adds to it only when it is the page that was asked next.
    fn branches_arrived(&mut self, account: String, repo: String, page: u32, mut branches: Vec<String>, next_page: Option<u32>) {
        let id = req_id(&ForgeCommand::Branches { account: account.clone(), repo: repo.clone(), page });
        self.asked.remove(&id);
        self.failed.remove(&id);
        if self.account(&account).is_none() {
            return;
        }
        let r = ForgeRef { account, repo, kind: ItemKind::Commit };
        let next_page = next_page.filter(|next| *next > page);
        if page == 1 {
            branches.sort_unstable();
            branches.dedup();
            put_capped(&mut self.branches, r, BranchData { names: branches, next_page }, MAX_KEPT);
        } else if let Some(data) = self.branches.get_mut(&r).filter(|data| data.next_page == Some(page)) {
            data.names.append(&mut branches);
            data.names.sort_unstable();
            data.names.dedup();
            data.next_page = next_page;
        }
    }

    /// A comment the window posted or found: it is kept for the item until a page that arrives has it. False when it was kept already (or no room is left).
    fn post(&mut self, key: &ItemKey, mut c: Comment) -> bool {
        clean_comment(&mut c);
        let list = self.posted.entry(key.clone()).or_default();
        if list.len() < MAX_POSTED && !list.iter().any(|o| o.id == c.id) {
            list.push(c);
            return true;
        }
        false
    }

    /// A page of comments arrived: what it holds is no longer kept apart.
    fn arrived(&mut self, key: &ItemKey, comments: &[Comment]) {
        if let Some(list) = self.posted.get_mut(key) {
            list.retain(|p| !comments.iter().any(|c| c.id == p.id));
            if list.is_empty() {
                self.posted.remove(key);
            }
        }
    }

    /// The comments posted by this window that no page has brought yet and that are not among `shown`, in the order they were posted (drawn after the others, once each).
    pub fn posted_of(&self, key: &ItemKey, shown: &[Comment]) -> Vec<Comment> {
        self.posted.get(key).map(|l| l.iter().filter(|p| !shown.iter().any(|c| c.id == p.id)).cloned().collect()).unwrap_or_default()
    }

    /// A write is done (or was found on the forge): the views show what the forge returned, and what they show of the item and its list is asked for again (FRG-185).
    fn applied(&mut self, a: Applied) {
        let Applied { account, act, done } = a;
        // (the person removed the account: its draft is settled, and nothing of it is shown or asked for)
        if self.composer.is_leaving(&account) {
            return;
        }
        let kind = match &act {
            Act::CreateIssue { .. } => ItemKind::Issue,
            Act::CreatePull { .. } => ItemKind::Pull,
            other => other.item().map_or(ItemKind::Issue, |(k, _)| k),
        };
        let r = ForgeRef::new(&account, act.repo(), kind);
        if let Some((_, number)) = act.item() {
            let key = ItemKey { r: r.clone(), id: number.to_string() };
            if let Done::Comment(c) = &done {
                if self.post(&key, c.clone()) {
                    if let Some(d) = self.details.get_mut(&key) {
                        d.detail.item.comments += 1;
                    }
                }
            }
            // (a reaction on a comment that is still kept apart)
            if let (Act::React { comment: Some(id), .. }, Done::Reactions(reactions)) = (&act, &done) {
                if let Some(c) = self.posted.get_mut(&key).and_then(|l| l.iter_mut().find(|c| c.id == *id)) {
                    c.reactions = reactions.clone();
                }
            }
            if let Some(d) = self.details.get_mut(&key) {
                put_done(d, &act, done);
            }
        }
        self.changed(&account, &[r.list_key()]);
    }
    /// The source refreshed what it holds under `keys`: what a tab shows of it is asked for again; what no tab shows is dropped, so that it is asked for when shown. The
    /// key `<account>//repos` is the account's list of repositories, whose counts the source asks the forge for after it answered (#1417): the tree asks for it again.
    fn changed(&mut self, account: &str, keys: &[String]) {
        if keys.contains(&format!("{account}//repos")) {
            // the favourites and, when the list was read, its first page; what is on its way is asked once more when it arrives
            let mut cmds = self.account(account).map(|a| favourite_requests(a, true)).unwrap_or_default();
            let first = ForgeCommand::Repos { account: account.into(), page: 1 };
            if self.account(account).is_some_and(|a| a.pages > 0) || self.asked.contains(&req_id(&first)) {
                cmds.push(first);
            }
            for cmd in cmds {
                let id = req_id(&cmd);
                if self.asked.contains(&id) {
                    self.repos_dirty.insert(id);
                } else {
                    self.failed.remove(&id);
                    self.ask(cmd);
                }
            }
        }
        let covered = |own: &str, is_list: bool| keys.iter().any(|k| affects(k, own, is_list));
        // the checks of commits are asked for again by the views that show them; the page of runs of a repository that was changed is asked for again here (FRG-232)
        self.book.changed(account, |own| covered(own, false));
        let repos: Vec<String> = self.ci.keys().filter(|k| k.0 == account && covered(&ForgeRef::new(account, &k.1, ItemKind::Run).list_key(), true)).map(|k| k.1.clone()).collect();
        for repo in repos {
            let cmd = ForgeCommand::Runs { account: account.into(), repo };
            self.failed.remove(&req_id(&cmd));
            self.asked.remove(&req_id(&cmd));
            self.ask(cmd);
        }
        let lists: Vec<ListKey> = self.lists.keys().filter(|k| k.r.account == account && covered(&k.r.list_key(), true)).cloned().collect();
        for k in lists {
            if self.ui.get(&k.r).is_some_and(|u| u.filter == k.filter && u.page() == k.page) {
                self.refresh_list(&k);
            } else {
                self.lists.remove(&k);
            }
        }
        let details: Vec<ItemKey> = self.details.keys().filter(|k| k.r.account == account && covered(&k.r.item_key(&k.id), false)).cloned().collect();
        for k in details {
            if self.ui.get(&k.r).is_some_and(|u| u.sel.as_deref() == Some(k.id.as_str())) {
                self.reask_item(&k);
            } else {
                self.details.remove(&k);
            }
        }
    }

    fn fail(&mut self, what: Failed, why: String, too_big: bool) {
        if matches!(what, Failed::Repos { .. } | Failed::Favourites { .. }) {
            self.tree_changed();
        }
        let cmd = match what {
            Failed::Repos { account, page } => ForgeCommand::Repos { account, page },
            Failed::Favourites { account, names } => ForgeCommand::Favourites { account, names },
            Failed::Branches { account, repo, page } => ForgeCommand::Branches { account, repo, page },
            Failed::List(key) => ForgeCommand::List(key),
            Failed::Item(key) => ForgeCommand::Item(key),
            Failed::Runs { account, repo } => {
                // (a repository whose runs cannot be read has no marker: it is not asked again and again)
                self.ci.entry((account.clone(), repo.clone())).or_default();
                self.book.runs_failed(&account, &repo);
                ForgeCommand::Runs { account, repo }
            }
            Failed::Checks { account, repo, sha } => {
                let key = ShaKey::new(&account, &repo, &sha);
                self.book.failed(&key);
                key.command()
            }
            Failed::Jobs(key) => {
                if let Some(d) = self.details.get_mut(&key) {
                    d.jobs.fail();
                }
                return;
            }
            Failed::MoreChecks { account, repo, sha } => {
                self.book.page_failed(&ShaKey::new(&account, &repo, &sha));
                return;
            }
            Failed::Comments(key) => {
                if let Some(d) = self.details.get_mut(&key) {
                    d.more_asked = false;
                }
                self.messages.push(why);
                return;
            }
            // (the box of the log says why; it is no request the window keeps track of)
            Failed::JobLog { key, job } => {
                self.job_log.failed(&key, &job, why);
                return;
            }
        };
        let id = req_id(&cmd);
        self.asked.remove(&id);
        self.polls.failed(&id, crate::scheduler::now());
        self.failed.insert(id.clone(), why);
        if too_big {
            self.too_big.insert(id.clone());
        } else {
            self.too_big.remove(&id);
        }
        if matches!(cmd, ForgeCommand::Repos { .. } | ForgeCommand::Favourites { .. }) && self.repos_dirty.contains(&id) {
            self.failed.remove(&id);
            self.ask_again_if_changed(cmd);
        }
    }

    /// The answer (or failure) of a request of repositories came after the source had said they changed: asks exactly once more.
    fn ask_again_if_changed(&mut self, cmd: ForgeCommand) {
        if self.repos_dirty.remove(&req_id(&cmd)) {
            self.asked.remove(&req_id(&cmd));
            self.ask(cmd);
        }
    }

    /// A page of the account's list arrived (FRG-291). A first page that is the start of what is held brings the newer counts and keeps the later pages.
    fn repos_arrived(&mut self, account: String, page: u32, mut repos: Vec<Repo>, next_page: Option<u32>) {
        let cmd = ForgeCommand::Repos { account: account.clone(), page };
        self.asked.remove(&req_id(&cmd));
        self.tree_changed();
        repos.iter_mut().for_each(clean_repo);
        if let Some(a) = self.accounts.iter_mut().find(|a| a.entry.id == account) {
            let next_page = next_page.filter(|n| *n > page);
            if page <= 1 {
                if a.pages > 1 && a.repos.len() >= repos.len() && repos.iter().zip(&a.repos).all(|(new, old)| new.full_name == old.full_name) {
                    a.repos.iter_mut().zip(repos).for_each(|(old, new)| *old = new);
                } else {
                    a.repos = repos;
                    a.pages = 1;
                    a.next_page = next_page;
                }
            } else if a.next_page == Some(page) {
                let held: HashSet<String> = a.repos.iter().map(|r| r.full_name.clone()).collect();
                a.repos.extend(repos.into_iter().filter(|r| !held.contains(&r.full_name)));
                a.pages = page;
                a.next_page = next_page;
            }
            a.repos.truncate(MAX_REPOS);
            if a.repos.len() >= MAX_REPOS {
                a.next_page = None;
            }
        }
        self.ask_again_if_changed(cmd);
    }

    /// Favourites that were asked by name arrived (FRG-292): a name that is neither there nor said to be missing is one an older add-on did not answer.
    fn favourites_arrived(&mut self, account: String, names: Vec<String>, repos: Vec<Repo>, missing: Vec<(String, String)>) {
        let cmd = ForgeCommand::Favourites { account: account.clone(), names: names.clone() };
        self.asked.remove(&req_id(&cmd));
        self.tree_changed();
        if let Some(a) = self.accounts.iter_mut().find(|a| a.entry.id == account) {
            for name in names {
                let found = repos.iter().find(|r| r.full_name.eq_ignore_ascii_case(&name)).cloned();
                let answer = match found {
                    Some(mut r) => {
                        clean_repo(&mut r);
                        Favourite::Found(r)
                    }
                    None => Favourite::Missing(match missing.iter().find(|(n, _)| n.eq_ignore_ascii_case(&name)) {
                        Some((_, why)) => text::line(why),
                        None => crate::i18n::tr("forge-favourite-not-listed"),
                    }),
                };
                if a.is_favourite(&name) {
                    a.answered.insert(name.to_ascii_lowercase(), answer);
                }
            }
        }
        self.ask_again_if_changed(cmd);
    }
}

fn clean_repo(r: &mut Repo) {
    r.full_name = text::line(&r.full_name);
    r.description = text::line(&r.description);
}

/// The requests for the favourites of `a` by name, a whole chunk for each: `all` of them, or those that were not answered.
fn favourite_requests(a: &AccountRt, all: bool) -> Vec<ForgeCommand> {
    let names: Vec<String> = a.entry.repos.iter().filter(|n| shale_source_protocol::check_forge_repo("name", n).is_ok() && (all || a.favourite(n).is_none())).cloned().collect();
    names.chunks(shale_source_protocol::MAX_FORGE_NAMED).map(|c| ForgeCommand::Favourites { account: a.entry.id.clone(), names: c.to_vec() }).collect()
}

/// Puts what the forge returned for a write into the detail it is about: the new comment at the end of the timeline, the item as it is now, the reactions.
fn put_done(d: &mut DetailData, act: &Act, done: Done) {
    match done {
        // (a new comment is kept apart, `ForgeState::post`, and drawn after the loaded ones: a refresh brings the first page only)
        Done::Comment(_) => {}
        Done::Item(mut item) => {
            clean_item(&mut item);
            d.detail.item = item;
        }
        Done::Reactions(reactions) => match act {
            Act::React { comment: Some(id), .. } => {
                if let Some(c) = d.comments.iter_mut().find(|c| c.id == *id) {
                    c.reactions = reactions;
                }
            }
            _ => d.detail.reactions = reactions,
        },
    }
}
