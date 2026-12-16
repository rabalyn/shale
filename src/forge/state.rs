//! [`ForgeState`], the one sub-state of the window for the forges (FRG-130, FRG-132 to FRG-136): the accounts, the lists and details that the source delivered,
//! what was asked of it and what is still on its way, what the tabs show, and the keys on screen that the source is told (`forge/view`).
//!
//! Nothing here waits: a command is handed to the source and its answer comes by [`ForgeState::tick`] in a later frame; a request that is in flight is not made
//! twice; what arrived stays and is shown while a refresh is on its way (stale while revalidate, FRG-134). Every one-line field of what comes in is cleaned at the
//! door ([`text::line`]), so no view has to remember to.

use super::composer::{Applied, Composer};
use super::text;
use super::*;
use eframe::egui;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

/// The most lists and details the window keeps (a source cannot fill the memory).
const MAX_KEPT: usize = 300;
/// The most comments the window keeps of one item.
const MAX_COMMENTS: usize = 2000;
/// The most comments of one item that the window posted and keeps apart until they arrive in a page.
const MAX_POSTED: usize = 20;
/// The most repositories of an account the window keeps.
const MAX_REPOS: usize = 2000;
/// The most followed repositories of an account that the sidebar shows when the settings name none.
const FOLLOWED_FALLBACK: usize = 6;

/// What the window holds of one account.
#[derive(Clone, Debug)]
pub struct AccountRt {
    pub entry: AccountEntry,
    pub repos: Vec<Repo>,
}

impl AccountRt {
    /// The repositories the sidebar shows under the account: the ones the settings follow, or the first ones the account has.
    pub fn followed(&self) -> Vec<String> {
        if self.entry.repos.is_empty() {
            self.repos.iter().take(FOLLOWED_FALLBACK).map(|r| r.full_name.clone()).collect()
        } else {
            self.entry.repos.clone()
        }
    }

    pub fn repo(&self, name: &str) -> Option<&Repo> {
        self.repos.iter().find(|r| r.full_name == name)
    }
}

/// A page of a list as it arrived.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListData {
    pub items: Vec<Item>,
    pub next_page: Option<u32>,
    pub total: Option<u64>,
    /// The data was older than its time to live when it was served, and a refresh is on its way.
    pub stale: bool,
    /// Seconds since 1970 when the helper got it from the forge; 0: not known.
    pub fetched: i64,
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
    pub details: HashMap<ItemKey, DetailData>,
    /// The state of the latest run of a repository, by account and repository (the red marker of the sidebar).
    pub ci: HashMap<(String, String), Ci>,
    /// The requests in flight, by their text (a request is not made twice).
    asked: HashSet<String>,
    /// Why a request failed, by its text; a new answer or a refresh clears it.
    pub failed: HashMap<String, String>,
    pub ui: HashMap<ForgeRef, ListUi>,
    /// The controls drawn in the last frame, by name (the UI tests find them here).
    pub rects: Vec<(String, eframe::egui::Rect)>,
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
    /// The accounts whose repositories the source said changed while a request for them was in flight: that answer may be older than the change, so they are asked
    /// once more when it comes (or fails), not once for every notice.
    repos_dirty: HashSet<String>,
    /// The repositories the palette command that is running offered, as `(account id, repository, the words of the line)`: the answer is an index into this, so a list that
    /// changes while the box is open cannot make it name another repository.
    pub offered: Vec<(String, String, String)>,
    /// The made-up accounts and source (`--view forge`): the settings' accounts are not read.
    pub demo: bool,
    /// An account was seen once: the icon of the Forges section came to the ribbon then, and a person who took it off does not get it back.
    pub accounts_seen: bool,
    /// The person was told that the prefix of `[[` that the add-on declares is another add-on's (EXT-024): once for as long as it is so.
    pub link_clash_told: bool,
    /// The text the person was told cannot be a prefix of `[[` (FRG-204): told once for as long as the setting holds it.
    pub link_invalid_told: Option<String>,
    /// The boxes of the writes and the file of unsent texts (FRG-180 to FRG-187).
    pub composer: Composer,
    /// Follow (FRG-203): the requests of the note of an item, and the notes of the vault.
    pub follow: super::follow::FollowState,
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
            details: HashMap::new(),
            ci: HashMap::new(),
            asked: HashSet::new(),
            failed: HashMap::new(),
            ui: HashMap::new(),
            rects: Vec::new(),
            now: 0,
            running: true,
            addon_note: None,
            messages: Vec::new(),
            visible: Vec::new(),
            last_view: Vec::new(),
            repos_dirty: HashSet::new(),
            offered: Vec::new(),
            demo: false,
            accounts_seen: false,
            link_clash_told: false,
            link_invalid_told: None,
            composer: Composer::default(),
            follow: super::follow::FollowState::default(),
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
        self.asked.clear();
        self.last_view.clear();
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
        !self.asked.is_empty() || self.composer.waiting()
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
            // nothing was written to the vault or to the forge: the button is free again and says why
            ForgeCommand::Follow { key, update, .. } => {
                if let Some(words) = self.follow.finished(&key, update, &Err(why)) {
                    self.messages.push(words);
                }
            }
            _ => {}
        }
    }

    /// The words that name the file of unsent texts and what went wrong with it.
    fn drafts_trouble(&self, key: &str, why: &str) -> String {
        let file = self.composer.store.path().map(|p| p.display().to_string()).unwrap_or_default();
        crate::i18n::tr_args(key, &[("file", file.as_str()), ("why", why)])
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
            Err(why) => self.drafts_trouble("forge-drafts-not-counted", &why),
        };
        self.removal_told = Some(account.to_string());
        Some(words)
    }

    /// The account is removed: its unsent texts go with it. When they cannot be removed the person is told (naming the file); they stay and the removal is tried again.
    pub fn account_removed(&mut self, account: &str) {
        if let Err(why) = self.composer.drop_account(account) {
            let words = self.drafts_trouble("forge-drafts-not-removed", &why);
            self.messages.push(words);
        }
        self.posted.retain(|k, _| k.r.account != account);
        self.removal_told = None;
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
        let gone: Vec<String> = self.accounts.iter().filter(|a| !entries.iter().any(|e| e.id == a.entry.id)).map(|a| a.entry.id.clone()).collect();
        for id in &gone {
            self.lists.retain(|k, _| k.r.account != *id);
            self.details.retain(|k, _| k.r.account != *id);
            self.ci.retain(|k, _| k.0 != *id);
            self.ui.retain(|r, _| r.account != *id);
            self.posted.retain(|k, _| k.r.account != *id);
        }
        self.accounts.retain(|a| !gone.contains(&a.entry.id));
        for e in entries {
            match self.accounts.iter_mut().find(|a| a.entry.id == e.id) {
                Some(a) => a.entry = e.clone(),
                None => self.accounts.push(AccountRt { entry: e.clone(), repos: Vec::new() }),
            }
        }
        self.accounts.sort_by_key(|a| entries.iter().position(|e| e.id == a.entry.id));
    }

    fn send(&mut self, cmd: ForgeCommand) {
        if let Some(s) = self.source.as_mut() {
            s.command(cmd);
        }
    }

    /// Asks the source unless the same request is in flight or failed (a failed one is asked again by the person: Try again, Refresh).
    fn ask(&mut self, cmd: ForgeCommand) {
        let id = req_id(&cmd);
        if !self.failed.contains_key(&id) && self.asked.insert(id) {
            self.send(cmd);
        }
    }

    /// The repositories of an account, once (the sidebar shows them).
    pub fn want_repos(&mut self, account: &str) {
        if self.account(account).is_some_and(|a| a.repos.is_empty()) {
            self.ask(ForgeCommand::Repos { account: account.into(), page: 1 });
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

    /// The state of the latest run of a repository, once (the sidebar's marker).
    pub fn want_runs(&mut self, account: &str, repo: &str) {
        if !self.ci.contains_key(&(account.to_string(), repo.to_string())) {
            self.ask(ForgeCommand::Runs { account: account.into(), repo: repo.into() });
        }
    }

    /// Asks again for a list (the refresh button); what is held stays on screen until the answer comes.
    pub fn refresh_list(&mut self, key: &ListKey) {
        let cmd = ForgeCommand::List(key.clone());
        self.failed.remove(&req_id(&cmd));
        self.asked.remove(&req_id(&cmd));
        self.ask(cmd);
    }

    /// Asks again for an item and its first comments.
    pub fn refresh_item(&mut self, key: &ItemKey) {
        let cmd = ForgeCommand::Item(key.clone());
        self.failed.remove(&req_id(&cmd));
        self.asked.remove(&req_id(&cmd));
        self.ask(cmd);
    }

    /// Asks for the next page of the comments of an item (FRG-136).
    pub fn more_comments(&mut self, key: &ItemKey) {
        let Some(d) = self.details.get_mut(key) else { return };
        let Some(page) = d.next_page.filter(|_| !d.more_asked) else { return };
        d.more_asked = true;
        self.send(ForgeCommand::Comments { key: key.clone(), page });
    }

    /// Why a request failed, in words, when it did and nothing newer came.
    pub fn failure(&self, cmd: &ForgeCommand) -> Option<&str> {
        self.failed.get(&req_id(cmd)).map(String::as_str)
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

    /// The latest CI state of a repository, once the sidebar asked for it.
    pub fn ci_of(&self, account: &str, repo: &str) -> Ci {
        self.ci.get(&(account.to_string(), repo.to_string())).copied().unwrap_or_default()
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
        let problems = self.composer.store.take_problems();
        self.messages.extend(problems);
        let visible = std::mem::take(&mut self.visible);
        if visible != self.last_view {
            self.last_view = visible.clone();
            self.send(ForgeCommand::View { visible });
        }
        any
    }

    fn apply(&mut self, update: ForgeUpdate) {
        match update {
            ForgeUpdate::Running(on) => self.running = on,
            ForgeUpdate::Repos { account, mut repos } => {
                self.asked.remove(&req_id(&ForgeCommand::Repos { account: account.clone(), page: 1 }));
                self.ask_again_if_changed(&account);
                for r in &mut repos {
                    r.full_name = text::line(&r.full_name);
                    r.description = text::line(&r.description);
                }
                if let Some(a) = self.accounts.iter_mut().find(|a| a.entry.id == account) {
                    repos.truncate(MAX_REPOS);
                    a.repos = repos;
                }
            }
            ForgeUpdate::List { key, mut items, next_page, total, stale, fetched } => {
                let id = req_id(&ForgeCommand::List(key.clone()));
                self.asked.remove(&id);
                self.failed.remove(&id);
                items.iter_mut().for_each(clean_item);
                put_capped(&mut self.lists, key, ListData { items, next_page, total, stale, fetched }, MAX_KEPT);
            }
            ForgeUpdate::Item { key, mut detail, mut comments, next_page, stale, fetched } => {
                self.arrived(&key, &comments);
                let id = req_id(&ForgeCommand::Item(key.clone()));
                self.asked.remove(&id);
                self.failed.remove(&id);
                clean_item(&mut detail.item);
                detail.milestone = text::line(&detail.milestone);
                detail.checks.iter_mut().for_each(|c| c.name = text::line(&c.name));
                comments.iter_mut().for_each(clean_comment);
                comments.truncate(MAX_COMMENTS);
                put_capped(&mut self.details, key, DetailData { detail: *detail, comments, next_page, stale, fetched, more_asked: false }, MAX_KEPT);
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
            ForgeUpdate::Runs { account, repo, items } => {
                self.asked.remove(&req_id(&ForgeCommand::Runs { account: account.clone(), repo: repo.clone() }));
                let state = items.first().map_or(Ci::None, |i| i.ci);
                self.ci.insert((account, repo), state);
            }
            ForgeUpdate::Changed { account, keys } => self.changed(&account, &keys),
            ForgeUpdate::Failed { what, why } => self.fail(what, text::line(&why)),
            ForgeUpdate::Acted { send, outcome } => {
                if let Some(a) = self.composer.on_acted(send, outcome) {
                    self.applied(a);
                }
            }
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
    /// key `<account>//repos` is the account's list of repositories, whose counts the source asks the forge for after it answered (#1417): the sidebar asks for it again.
    fn changed(&mut self, account: &str, keys: &[String]) {
        if keys.contains(&format!("{account}//repos")) {
            let cmd = ForgeCommand::Repos { account: account.into(), page: 1 };
            if self.asked.contains(&req_id(&cmd)) {
                self.repos_dirty.insert(account.to_string());
            } else {
                self.failed.remove(&req_id(&cmd));
                self.ask(cmd);
            }
        }
        let covered = |own: &str, is_list: bool| keys.iter().any(|k| affects(k, own, is_list));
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
                self.refresh_item(&k);
            } else {
                self.details.remove(&k);
            }
        }
    }

    fn fail(&mut self, what: Failed, why: String) {
        let cmd = match what {
            Failed::Repos(account) => ForgeCommand::Repos { account, page: 1 },
            Failed::List(key) => ForgeCommand::List(key),
            Failed::Item(key) => ForgeCommand::Item(key),
            Failed::Runs { account, repo } => {
                // (a repository whose runs cannot be read has no marker: it is not asked again and again)
                self.ci.entry((account.clone(), repo.clone())).or_default();
                ForgeCommand::Runs { account, repo }
            }
            Failed::Comments(key) => {
                if let Some(d) = self.details.get_mut(&key) {
                    d.more_asked = false;
                }
                self.messages.push(why);
                return;
            }
        };
        let id = req_id(&cmd);
        self.asked.remove(&id);
        self.failed.insert(id.clone(), why);
        if let ForgeCommand::Repos { account, .. } = &cmd {
            if self.repos_dirty.contains(account) {
                self.failed.remove(&id);
                self.ask_again_if_changed(account);
            }
        }
    }

    /// The answer (or failure) of the repositories of `account` came after the source had said they changed: asks exactly once more.
    fn ask_again_if_changed(&mut self, account: &str) {
        if self.repos_dirty.remove(account) {
            self.ask(ForgeCommand::Repos { account: account.into(), page: 1 });
        }
    }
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
