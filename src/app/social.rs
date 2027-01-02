//! The feed view in the app: showing it, the accounts dialog, and saved posts going to the
//! Import dialog.

use super::{Modal, ShaleApp, View};
use crate::social::accounts_ui::DialogAction;
use crate::social::feed_ui::{self, Ask, TabCtx};
use crate::social::post_index::PostHit;
use crate::social::state::FeedsState;
use crate::social::FeedRef;
use eframe::egui::{Context, Ui};
use std::time::{Duration, Instant};

impl ShaleApp {
    /// The Feeds tab on screen: `feed` is what its view says.
    pub fn social_view(&mut self, ui: &mut Ui, feed: Option<FeedRef>) {
        let accounts = self.cfg.social_accounts.clone();
        let tab = TabCtx {
            id: self.tabbar.tabs.get(self.tabbar.active).map(|t| t.id).unwrap_or(0),
            feed,
            last: self.cfg.social_last.clone(),
            keys: self.modal.is_none() && self.pane_has_keys(),
            vault: self.vault.as_ref().map(|v| v.root.clone()),
            media: self.media.clone(),
        };
        let font = self.fonts.area(crate::fonts::Area::Social);
        for a in crate::fonts::with_area(ui, &font, |ui| feed_ui::show(ui, &mut self.social, &accounts, &tab)) {
            match a {
                Ask::Accounts => self.open_social_accounts(),
                Ask::Pick { feed, new_tab } => self.open_feed(feed, new_tab),
                Ask::Resolve(feed) => self.set_tab_feed(feed),
                Ask::Thread { feed, post, new_tab } => self.open_thread(feed, &post, new_tab),
                Ask::Back => self.go_back(),
            }
        }
    }

    /// Show a feed the user chose: in this tab (a step in its history) or in a new tab.
    pub fn open_feed(&mut self, feed: FeedRef, new_tab: bool) {
        self.note_feed(&feed);
        self.show_view(View::social(Some(feed)), new_tab);
        self.remember_open_files();
    }

    /// Show the conversation of a post: in this tab (a step in its history, so Back returns to
    /// the feed where it was) or in a new Feeds tab (SOC-045). The server is asked again.
    pub fn open_thread(&mut self, feed: FeedRef, post: &crate::social::Post, new_tab: bool) {
        self.social.threads.open(&feed.account, post);
        self.open_feed(FeedRef { thread: Some(post.id.clone()), ..feed }, new_tab);
    }

    /// Show the conversation of a post of the sidebar's Feeds pane in a Feeds tab (LAY-034): the
    /// active tab when it is a Feeds tab, else one of this pane's tabs that shows the same feed,
    /// else any Feeds tab; with none a new tab is opened. In a tab that is open the conversation
    /// is a step of its history, so Back returns to what it showed.
    pub fn open_feed_post(&mut self, feed: FeedRef, post: &crate::social::Post) {
        let is_feeds = |t: &super::Tab| t.view.is_social();
        let bar = &self.tabbar;
        let same_feed = |t: &super::Tab| t.view.feed().is_some_and(|f| f.account == feed.account && f.feed == feed.feed);
        let at = if bar.tabs.get(bar.active).is_some_and(is_feeds) { Some(bar.active) } else { bar.tabs.iter().position(same_feed).or_else(|| bar.tabs.iter().position(is_feeds)) };
        match at {
            Some(i) => {
                self.tabbar.active = i;
                self.open_thread(feed, post, false);
            }
            None => self.open_thread(feed, post, true),
        }
    }

    /// Open a post the search found in its feed, in a new Feeds tab scrolled to the post (SOC-035).
    /// A feed that is gone shows the account's other feed (the post goes into its list from the index).
    pub fn open_post_hit(&mut self, hit: &PostHit) {
        if !self.cfg.social_accounts.iter().any(|e| e.account.id == hit.account) {
            self.toast("The account of this post is no longer here");
            return;
        }
        self.open_feed(FeedRef::new(hit.account.clone(), hit.feed.clone()), true);
        let tab = self.tabbar.tabs[self.tabbar.active].id;
        // a post that neither the index nor the list holds any more is fetched first (SOC-039)
        let (key, feed) = (crate::social::state::post_key(&hit.post), (hit.account.clone(), hit.feed.clone()));
        let in_list = self.social.timelines.get(&feed).is_some_and(|t| t.posts.iter().chain(&t.waiting).any(|p| crate::social::state::post_key(p) == key));
        if in_list || self.social.index.contains(&hit.account, &key) {
            self.social.show_hit(tab, hit);
        } else {
            self.social.fetch_wanted.push((tab, hit.account.clone(), hit.feed.clone(), hit.post.id.clone()));
        }
    }

    /// The "Post search index" section of Settings → General (SOC-040): how many posts are
    /// indexed, Rebuild, and Clear with a question first.
    pub fn post_index_settings(&mut self, ui: &mut Ui) {
        ui.label(eframe::egui::RichText::new("Post search index").color(crate::theme::palette().muted));
        let n = self.social.index.count(None);
        crate::theme::hint(ui, format!("{n} posts from your feeds can be found by the search. It is a cache and fills again as feeds load."));
        if self.social.confirm_clear {
            ui.label("Clear the post search index?");
            ui.horizontal(|ui| {
                let clear = ui.button("Clear");
                self.social.rects.push(("index-clear-yes".to_string(), clear.rect));
                let cancel = ui.button("Cancel");
                self.social.rects.push(("index-clear-no".to_string(), cancel.rect));
                if clear.clicked() {
                    self.social.clear_index();
                    self.toast("The post search index is empty");
                } else if cancel.clicked() {
                    self.social.confirm_clear = false;
                }
            });
            return;
        }
        ui.horizontal(|ui| {
            let rebuild = ui.button("Rebuild").on_hover_text("Clear it and index again the posts your open feeds hold now");
            self.social.rects.push(("index-rebuild".to_string(), rebuild.rect));
            let clear = ui.button("Clear…");
            self.social.rects.push(("index-clear".to_string(), clear.rect));
            if rebuild.clicked() {
                let n = self.social.rebuild_index();
                self.toast(format!("Post search index rebuilt: {n} posts"));
            } else if clear.clicked() {
                self.social.confirm_clear = true;
            }
        });
    }

    /// The tab named no feed (or one that is gone): this is the one it shows. No history step.
    fn set_tab_feed(&mut self, feed: FeedRef) {
        self.note_feed(&feed);
        if let Some(t) = self.tabbar.tabs.get_mut(self.tabbar.active).filter(|t| t.view.is_social()) {
            t.view = View::social(Some(feed));
        }
        self.remember_open_files();
    }

    /// Remember the feed shown last (the next tab without a feed starts with it).
    fn note_feed(&mut self, feed: &FeedRef) {
        let now = Some((feed.account.clone(), feed.feed.clone()));
        if !feed.feed.is_empty() && now != self.cfg.social_last {
            self.cfg.social_last = now;
            self.save_config();
        }
    }

    /// The title of a Feeds tab: "Mastodon · Home" (with the handle when two accounts share a
    /// network), "Feeds" while nothing is known yet.
    pub fn social_title(&self, feed: Option<&FeedRef>) -> String {
        let accounts = &self.cfg.social_accounts;
        let Some(f) = feed.filter(|f| !f.feed.is_empty()) else { return "Feeds".into() };
        let thread = f.thread.is_some();
        let Some(e) = accounts.iter().find(|e| e.account.id == f.account) else { return "Feeds".into() };
        let title = match self.social.feeds.get(&f.account) {
            Some(FeedsState::Ready(list)) => list.iter().find(|x| x.id == f.feed).map(|x| x.title.clone()),
            _ => None,
        };
        let Some(title) = title else { return "Feeds".into() };
        let shared = accounts.iter().filter(|x| x.account.network == e.account.network).count() > 1;
        let who = if shared { format!("@{}", e.account.handle) } else { e.account.network.label().to_string() };
        match self.social.waiting_count(&f.account, &f.feed) {
            _ if thread => format!("{who} · Conversation"),
            0 => format!("{who} · {title}"),
            n => format!("{who} · {title} ({n})"),
        }
    }

    /// The notice of a post that an earlier run kept (SOC-085): nothing opens by itself; "Continue writing" puts it into a box in a Feeds tab of its
    /// account (this tab when it is one), "Discard" removes it.
    pub(crate) fn paint_kept_post_notice(&mut self, ctx: &Context) {
        let accounts = self.cfg.social_accounts.clone();
        match crate::social::draft_keep_ui::notice(ctx, &mut self.social, &accounts) {
            Some(crate::social::draft_keep_ui::Act::Continue) => self.continue_kept_post(ctx),
            Some(crate::social::draft_keep_ui::Act::Discard) => self.social.discard_kept(),
            None => {}
        }
    }

    /// Put the kept post into a box in a Feeds tab of its account: the active tab when it shows that account, else a new tab.
    fn continue_kept_post(&mut self, ctx: &Context) {
        let Some((account, feed)) = self.social.kept.as_ref().map(|k| (k.saved.account.clone(), k.saved.feed.clone())) else { return };
        let Some(entry) = self.cfg.social_accounts.iter().find(|e| e.account.id == account).cloned() else { return };
        let here = self.tabbar.tabs.get(self.tabbar.active).and_then(|t| t.view.feed()).is_some_and(|f| f.account == account);
        if !here {
            self.open_feed(FeedRef::new(account, feed), true);
        }
        // only a tab that really shows a feed of the account takes the box; else the post stays, with its notice
        let shown = self.tabbar.tabs.get(self.tabbar.active).filter(|t| t.view.feed().is_some_and(|f| f.account == entry.account.id)).map(|t| t.id);
        match shown {
            Some(tab) => self.social.continue_kept(ctx, &entry, tab),
            None => self.toast("The post could not be put into a Feeds tab. It is still kept: try again"),
        }
    }

    /// The feeds of the open Feeds tabs, in tab order (for the state file).
    pub fn open_feed_refs(&self) -> Vec<FeedRef> {
        self.all_tabs().filter_map(|t| t.view.feed().map(|f| f.feed_only())).filter(|f| !f.feed.is_empty()).collect()
    }

    pub fn open_social_accounts(&mut self) {
        self.open_modal(Modal::social(crate::social::accounts_ui::SocialDialog::new().with_busy(&self.busy)));
    }

    /// Every frame: collect finished jobs, show their messages, and open the Import dialog for
    /// posts that were fetched for saving (when no other dialog is in the way).
    pub fn social_tick(&mut self, ctx: &Context) {
        if self.social.poll() {
            ctx.request_repaint();
        }
        // a box whose account or tab is gone is parked as a kept post, before it is written (SOC-085, #1511, #1525)
        let tabs: Vec<u64> = self.all_tabs().map(|t| t.id).collect();
        self.social.park_lost(&self.cfg.social_accounts, &tabs, crate::scheduler::now());
        // the post that is being written is kept on disk (SOC-085); a failure is told once
        self.social.keep_tick(&self.cfg.social_accounts, crate::scheduler::now());
        for m in std::mem::take(&mut self.social.messages) {
            self.toast(m);
        }
        // an account whose token cannot write is signed in again (SOC-056): the dialog opens on its Edit form
        for id in std::mem::take(&mut self.social.writes.needs_write) {
            let Some(e) = self.cfg.social_accounts.iter_mut().find(|e| e.account.id == id) else { continue };
            // a refusal means the token has no write permission, whatever the sign-in said
            if e.account.may_write() != Some(false) {
                e.account.scopes = Some("read".into());
                self.save_config();
            }
            let account = self.cfg.social_accounts.iter().find(|e| e.account.id == id).map(|e| e.account.clone());
            if let (Some(a), true) = (account, self.modal.is_none() || self.modal.as_ref().is_some_and(Modal::is_social)) {
                match self.modal.as_mut().and_then(Modal::as_social_mut) {
                    Some(d) => d.start_edit(&a),
                    None => {
                        let mut d = crate::social::accounts_ui::SocialDialog::new().with_busy(&self.busy);
                        d.start_edit(&a);
                        self.open_modal(Modal::social(d));
                    }
                }
            }
        }
        // the language of the posts that went out is kept with their account (SOC-065)
        let languages = std::mem::take(&mut self.social.writes.language_to_save);
        let mut save = false;
        for (id, language) in languages {
            if let Some(e) = self.cfg.social_accounts.iter_mut().find(|e| e.account.id == id).filter(|e| e.account.post_language.as_deref() != Some(language.as_str())) {
                e.account.post_language = Some(language);
                save = true;
            }
        }
        if save {
            self.save_config();
        }
        // the feeds open in tabs look for new posts every few minutes
        self.social.check_every = Duration::from_secs(u64::from(self.cfg.social_check_minutes) * 60);
        self.social.week_monday = self.cfg.calendar.week_starts_monday;
        // a code that is no code (a hand-edited settings file) is the system's language
        self.social.post_language = if crate::social::language::is_code(&self.cfg.social_post_language) { self.cfg.social_post_language.clone() } else { crate::social::language::system() };
        // the Notifications feeds are checked too while the Feeds source of the notifications is on (NOTIF-103)
        let mut open = self.open_feed_refs();
        open.extend(self.feeds_notify_refs(ctx));
        let accounts = self.cfg.social_accounts.clone();
        self.social.vault = self.vault.as_ref().map(|v| v.root.clone());
        self.social.tick(ctx, &accounts, &open, Instant::now());
        self.social.start_fetches(ctx, &accounts);
        let free = matches!(self.modal, None | Some(Modal::Import(_)));
        if self.social.saved.is_empty() || !free {
            return;
        }
        let replies = self.cfg.social_replies;
        let items: Vec<_> = std::mem::take(&mut self.social.saved).into_iter().map(|(s, network)| crate::import::social_item(s, network, replies)).collect();
        // a dialog that is open keeps its folder; otherwise the folder used for posts last time
        let zone = if matches!(self.modal, Some(Modal::Import(_))) { None } else { Some((self.last_addon_folder(crate::source_folders::Source::SocialImport), None)) };
        self.open_import(items, vec![], zone);
    }

    /// What the accounts dialog asked for. True when it should close.
    pub fn social_dialog_action(&mut self, a: DialogAction) -> bool {
        match a {
            DialogAction::Close => true,
            DialogAction::Added(e) => {
                let id = e.account.id.clone();
                let name = e.account.handle.clone();
                // the same account again: new secret, new login
                self.cfg.social_accounts.retain(|x| x.account.id != id);
                self.cfg.social_accounts.push(e);
                self.social.forget(&id);
                // the tab that is open shows the new account
                if self.tabbar.tabs.get(self.tabbar.active).is_some_and(|t| t.view.is_social()) {
                    self.open_feed(FeedRef::new(id, String::new()), false);
                }
                self.save_config();
                self.toast(format!("Added @{name}"));
                false
            }
            DialogAction::Updated(e) => {
                // SOC-043: only the secret changes; id, name, feeds, posts and tabs stay
                match self.cfg.social_accounts.iter_mut().find(|x| x.account.id == e.account.id) {
                    Some(x) => {
                        x.secret = e.secret;
                        x.account.scopes = e.account.scopes;
                        self.social.forget_client(&x.account.id);
                        let name = x.account.handle.clone();
                        self.save_config();
                        self.toast(format!("Signed in again as @{name}"));
                    }
                    // removed meanwhile: the secret the sign-in stored goes again, when the settings file holds the list without the account (CFG-096, #1547): the save makes
                    // it so (the file holds the list already, so the deletion is done by it)
                    None => {
                        self.leaving.note_social(&e.account.server, &e.account.handle);
                        self.save_config();
                    }
                }
                false
            }
            DialogAction::CheckMinutes(m) => {
                self.cfg.social_check_minutes = m;
                self.save_config();
                false
            }
            DialogAction::Remove(id) => {
                if let Some(e) = self.cfg.social_accounts.iter().find(|x| x.account.id == id) {
                    // its secret goes when the settings file holds the list without the account, not before: a save that fails or a file that brings the account back keeps it (CFG-096, #1547)
                    self.leaving.note_social(&e.account.server, &e.account.handle);
                }
                self.cfg.social_accounts.retain(|x| x.account.id != id);
                self.social.forget(&id);
                self.social.index.remove_account(&id);
                self.save_config();
                false
            }
        }
    }
}
