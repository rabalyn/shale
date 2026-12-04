//! The source "feeds" (NOTIF-101 to NOTIF-104): the new entries of each account's Notifications
//! feed, one item each, and the new posts waiting in a feed that is open in a tab, one bundle of
//! that feed.
//!
//! The source reads what the social checks found (`Timeline::waiting`); it fetches only the
//! Notifications feed of each account, in the background, when the source is on (NOTIF-103). What
//! is in a feed when the source first sees it is the backlog: it posts nothing for it, only for
//! what arrives later (NOTIF-101). A notification never carries the text of a post (NOTIF-011).

use super::{Incoming, Place, Source, Target};
use crate::app::ShaleApp;
use crate::social::notifications::NOTIFICATIONS;
use crate::social::state::{post_key, FeedsState};
use crate::social::{FeedRef, Post, SocialAccountEntry};
use std::collections::{HashMap, HashSet};

/// The ids of the entries the source has seen, per (account, feed): what it posted for and what
/// was there when it first looked.
#[derive(Default)]
pub struct FeedsSeen {
    known: HashMap<(String, String), HashSet<String>>,
}

/// The dedup key of a post or notification (NOTIF-104): the account and the id; no text.
fn key(account: &str, id: &str) -> String {
    format!("feed:{account}:{id}")
}

/// What a click on a bundle of feed items opens: the feed of the first item.
pub fn bundle_target(first: &Target) -> Target {
    match first {
        Target::Feed { account, feed } | Target::FeedPost { account, feed, .. } => Target::Feed { account: account.clone(), feed: feed.clone() },
        other => other.clone(),
    }
}

/// The id an entry of a feed is known by: a notification's own id, else the post's key.
fn entry_id(feed: &str, p: &Post) -> String {
    match (&p.notice, feed == NOTIFICATIONS) {
        (Some(n), true) => n.id.clone(),
        _ => post_key(p),
    }
}

/// The first look at a feed: everything in it is the backlog and posts nothing (NOTIF-101).
pub fn baseline(feed: &str, posts: &[Post], waiting: &[Post]) -> HashSet<String> {
    posts.iter().chain(waiting).map(|p| entry_id(feed, p)).collect()
}

/// What the waiting posts of `feed` (of `account`, `title` is its name) post: for the
/// Notifications feed one item for each new unread notification (NOTIF-101), for another feed one
/// bundle of the new posts (NOTIF-102). `known` is told what was looked at.
pub fn items(account: &SocialAccountEntry, feed: &str, title: &str, waiting: &[Post], known: &mut HashSet<String>) -> Vec<Incoming> {
    let a = &account.account;
    let fresh: Vec<&Post> = waiting.iter().filter(|p| known.insert(entry_id(feed, p))).collect();
    if feed != NOTIFICATIONS {
        if fresh.is_empty() {
            return Vec::new();
        }
        let n = fresh.len();
        let title_text = if n == 1 { "1 new post".to_string() } else { format!("{n} new posts") };
        let target = Target::Feed { account: a.id.clone(), feed: feed.to_string() };
        let keys = fresh.iter().map(|p| key(&a.id, &post_key(p))).collect();
        return vec![Incoming { source: Source::FEEDS, place: Place { account: Some(a.handle.clone()), name: title.to_string() }, who: None, title: Some(title_text), count: n, target, keys }];
    }
    fresh
        .into_iter()
        .filter_map(|p| {
            let notice = p.notice.as_ref().filter(|n| n.unread)?;
            let who = notice.who_text();
            // a follow has no post to show: its click opens the feed
            let target = if notice.kind.is_person() { Target::Feed { account: a.id.clone(), feed: feed.to_string() } } else { Target::FeedPost { account: a.id.clone(), feed: feed.to_string(), post: p.id.clone() } };
            let verb = notice.kind.verb(a.network);
            let verb = if verb.starts_with('\'') { "a poll has ended" } else { verb };
            Some(Incoming {
                source: Source::FEEDS,
                place: Place { account: Some(a.handle.clone()), name: "Notifications".into() },
                who: Some(who).filter(|w| !w.is_empty()),
                title: Some(verb.to_string()),
                count: 1,
                target,
                keys: vec![key(&a.id, &notice.id)],
            })
        })
        .collect()
}

impl ShaleApp {
    /// With the source on, the Notifications feed of every account is loaded and checked in the
    /// background like a feed open in a tab (NOTIF-103); returns the feeds to check. With it off
    /// nothing is asked for.
    pub(crate) fn feeds_notify_refs(&mut self, ctx: &eframe::egui::Context) -> Vec<FeedRef> {
        if !Source::FEEDS.policy(&self.cfg.notifications).enabled {
            return Vec::new();
        }
        let mut refs = Vec::new();
        for e in &self.cfg.social_accounts {
            self.social.ensure_feeds(ctx, e);
            let Some(FeedsState::Ready(list)) = self.social.feeds.get(&e.account.id) else { continue };
            let Some(feed) = list.iter().find(|f| f.id == NOTIFICATIONS).cloned() else { continue };
            self.social.ensure_timeline(ctx, e, &feed);
            refs.push(FeedRef::new(e.account.id.clone(), NOTIFICATIONS));
        }
        refs
    }

    /// Once per frame: posts what the checks found in the Notifications feeds and in the feeds
    /// open in tabs (NOTIF-101, NOTIF-102).
    pub(crate) fn feeds_notify_tick(&mut self) {
        if !Source::FEEDS.policy(&self.notify.policy).enabled {
            // switched on again later: what is there then is the backlog
            self.notify.feeds_seen.known.clear();
            return;
        }
        let open: HashSet<(String, String)> = self.open_feed_refs().into_iter().map(|f| (f.account, f.feed)).collect();
        let mut watched = HashSet::new();
        let mut found = Vec::new();
        for e in &self.cfg.social_accounts {
            let Some(FeedsState::Ready(list)) = self.social.feeds.get(&e.account.id) else { continue };
            for feed in list {
                let k = (e.account.id.clone(), feed.id.clone());
                if feed.id != NOTIFICATIONS && !open.contains(&k) {
                    continue;
                }
                let Some(t) = self.social.timelines.get(&k).filter(|t| t.loaded) else { continue };
                watched.insert(k.clone());
                match self.notify.feeds_seen.known.get_mut(&k) {
                    None => {
                        self.notify.feeds_seen.known.insert(k, baseline(&feed.id, &t.posts, &t.waiting));
                    }
                    Some(known) => found.extend(items(e, &feed.id, &feed.title, &t.waiting, known)),
                }
            }
        }
        // a feed that is not watched any more is looked at as new when it is watched again
        self.notify.feeds_seen.known.retain(|k, _| watched.contains(k));
        for inc in found {
            self.notify_post(inc);
        }
    }

    /// The actions that open a feed target (NOTIF-044): the post when the feed still holds it,
    /// else the feed; the feed's open tab is reused.
    pub(crate) fn feeds_open_actions(&self, target: &Target) -> Vec<crate::app::Action> {
        use crate::app::Action;
        match target {
            Target::FeedPost { account, feed, post } => {
                let found = self.social.timelines.get(&(account.clone(), feed.clone())).and_then(|t| t.posts.iter().chain(&t.waiting).find(|p| p.id == *post));
                match found {
                    Some(p) => vec![Action::OpenFeedPost { feed: FeedRef::new(account.clone(), feed.clone()), post: Box::new(p.clone()) }],
                    None => vec![Action::OpenFeed(FeedRef::new(account.clone(), feed.clone()))],
                }
            }
            Target::Feed { account, feed } => vec![Action::OpenFeed(FeedRef::new(account.clone(), feed.clone()))],
            _ => Vec::new(),
        }
    }

    /// Show a feed: in the tab that shows it already, else in a new tab (NOTIF-044).
    pub(crate) fn open_feed_reusing_tab(&mut self, feed: FeedRef) {
        let at = self.tabbar.tabs.iter().position(|t| matches!(&t.view, crate::app::View::Social(Some(f)) if f.account == feed.account && f.feed == feed.feed));
        match at {
            Some(i) => self.tabbar.active = i,
            None => self.open_feed(feed, true),
        }
    }
}
