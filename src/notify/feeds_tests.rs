//! The source "feeds" (NOTIF-101 to NOTIF-104) and what it needs of the bus and of the social
//! checks: the window runs headless with the pretend server of the Feeds tests.

use super::feeds::{baseline, items};
use super::*;
use crate::app::{Action, View};
use crate::social::notifications::{Kind, Notice, NOTIFICATIONS};
use crate::social::tests::post;
use crate::social::ui_tests::{home, W};
use crate::social::{demo, FeedRef, Fresh, Page, Post};
use std::collections::HashSet;
use std::time::Instant;

fn account_id() -> String {
    demo::account().account.id
}

fn notifications_key() -> (String, String) {
    (account_id(), NOTIFICATIONS.to_string())
}

/// An entry of the Notifications feed about the post `post_id`, done by `who`.
fn notice(id: &str, kind: Kind, who: &str, post_id: &str, unread: bool) -> Post {
    let mut p = post(post_id, who, 1, None);
    p.notice = Some(Box::new(Notice { id: id.into(), kind, who: vec![p.author.clone()], at: 1, unread, mark: id.into(), rank: id.parse().unwrap_or(0), ids: vec![id.into()] }));
    p
}

fn fresh(posts: Vec<Post>) -> Fresh {
    Fresh { posts, ..Default::default() }
}

/// The titles of the delivered notifications, oldest first.
fn titles(w: &W) -> Vec<String> {
    let mut v: Vec<String> = w.app.notify.entries().map(|e| e.headline()).collect();
    v.reverse();
    v
}

/// A window with the source on (the Feeds tests start with it off) whose Feeds tab is in the
/// background (a Tasks tab is in front), every item at once, the Notifications feed loaded.
fn window(tag: &str) -> W {
    let mut w = W::new(tag);
    w.app.cfg.notifications.feeds = SourcePolicy::on(0);
    w.wait_for("the notifications feed loads", |w| w.app.social.timelines.get(&notifications_key()).is_some_and(|t| t.loaded));
    w.app.show_view(View::Tasks, true);
    w.frames(2);
    w
}

/// Makes the Notifications feed of the account load again, with `backlog` as its first page, and
/// waits until it is loaded and looked at.
fn load_backlog(w: &mut W, backlog: Vec<Post>) {
    *w.script.first_page.lock().unwrap() = Some(Page { posts: backlog, ..Default::default() });
    w.app.social.timelines.remove(&notifications_key());
    w.app.notify.feeds_seen = Default::default();
    w.wait_for("the notifications feed loads", |w| w.app.social.timelines.get(&notifications_key()).is_some_and(|t| t.loaded));
    w.frames(3);
}

/// The next check of the Notifications feed finds `found`, and runs at once.
fn check_finds(w: &mut W, found: Vec<Post>) {
    w.script.newer.lock().unwrap().push((NOTIFICATIONS.into(), fresh(found)));
    w.app.social.timelines.get_mut(&notifications_key()).unwrap().next_check = Some(Instant::now());
    w.wait_for("the check ran", |w| w.script.newer.lock().unwrap().is_empty());
    w.frames(3);
}

// spec: NOTIF-101, NOTIF-104
#[test]
fn notif_101_each_new_unread_notification_is_one_item_with_its_kind_and_author_and_no_post_text() {
    let e = demo::account();
    let list =
        [notice("9", Kind::Mention, "ann", "p1", true), notice("8", Kind::Reply, "bo", "p2", true), notice("7", Kind::Boost, "cy", "p3", true), notice("6", Kind::Follow, "di", "notif:6", true), notice("5", Kind::Like, "ed", "p4", false)];
    let mut known = HashSet::new();
    let found = items(&e, NOTIFICATIONS, "Notifications", &list, &mut known);
    let shape: Vec<(String, String, bool)> = found.iter().map(|i| (i.who.clone().unwrap(), i.title.clone().unwrap(), i.target.clone().eq(&Target::Feed { account: e.account.id.clone(), feed: NOTIFICATIONS.into() }))).collect();
    // the read one posts nothing; the follow has no post to open
    assert_eq!(shape, [("ANN".into(), "mentioned you".into(), false), ("BO".into(), "replied to you".into(), false), ("CY".into(), "boosted your post".into(), false), ("DI".into(), "followed you".into(), true)]);
    assert_eq!(found[0].place, Place { account: Some(e.account.handle.clone()), name: "Notifications".into() });
    assert_eq!(found[0].target, Target::FeedPost { account: e.account.id.clone(), feed: NOTIFICATIONS.into(), post: "p1".into() });
    // never the text of a post, in any field
    let text = format!("{found:?}");
    assert!(!text.contains("text of"), "{text}");
    // what was looked at is not posted again
    assert!(items(&e, NOTIFICATIONS, "Notifications", &list, &mut known).is_empty());
    // NOTIF-104: the key holds the account and the notification's id
    assert_eq!(found[0].keys, [format!("feed:{}:9", e.account.id)]);
    // a backlog posts nothing: what is in the feed at the first look is known
    let backlog = baseline(NOTIFICATIONS, &list, &[]);
    assert!(items(&e, NOTIFICATIONS, "Notifications", &list, &mut backlog.clone()).is_empty());
}

// spec: NOTIF-101, NOTIF-104
#[test]
fn notif_101_a_check_posts_the_new_entries_but_not_the_backlog_and_a_post_pings_once() {
    let mut w = window("101");
    load_backlog(&mut w, vec![notice("3", Kind::Mention, "old", "o1", true), notice("2", Kind::Like, "older", "o2", true)]);
    assert_eq!(titles(&w), Vec::<String>::new(), "the backlog of the first load is not announced");
    check_finds(&mut w, vec![notice("12", Kind::Reply, "bo", "n2", true), notice("11", Kind::Mention, "ann", "n1", true)]);
    assert_eq!(titles(&w), ["BO: replied to you", "ANN: mentioned you"]);
    let e = w.app.notify.entries().last().unwrap().clone();
    assert_eq!((e.source, e.place.label()), (Source::FEEDS, format!("Notifications ({})", demo::account().account.handle)));
    // the same notification found again (a reload of the feed) does not ping again
    load_backlog(&mut w, vec![]);
    w.app.notify.feeds_seen = Default::default();
    check_finds(&mut w, vec![notice("11", Kind::Mention, "ann", "n1", true)]);
    assert_eq!(w.app.notify.entries().count(), 2, "{:?}", titles(&w));
}

// spec: NOTIF-103
#[test]
fn notif_103_the_notifications_feed_is_loaded_and_checked_without_a_tab_only_while_the_source_is_on() {
    let mut w = window("103");
    w.app.social.timelines.remove(&notifications_key());
    w.script.page_calls.lock().unwrap().clear();
    w.app.cfg.notifications.feeds.enabled = false;
    w.frames(5);
    std::thread::sleep(std::time::Duration::from_millis(50));
    w.frames(3);
    assert!(w.script.page_calls.lock().unwrap().is_empty(), "nothing is fetched with the source off");
    assert!(!w.app.social.timelines.contains_key(&notifications_key()));
    // on: the feed is loaded, with no tab for it
    w.app.cfg.notifications.feeds.enabled = true;
    w.wait_for("loaded", |w| w.app.social.timelines.get(&notifications_key()).is_some_and(|t| t.loaded));
    assert_eq!(*w.script.page_calls.lock().unwrap(), [NOTIFICATIONS]);
    assert!(w.app.open_feed_refs().iter().all(|f| f.feed != NOTIFICATIONS), "no tab shows it");
    // and checked on its timer
    w.frames(2);
    let planned = w.app.social.timelines[&notifications_key()].next_check;
    assert!(planned.is_some(), "the timer plans the first check");
    check_finds(&mut w, vec![notice("20", Kind::Mention, "ann", "n1", true)]);
    assert_eq!(titles(&w), ["ANN: mentioned you"]);
    // off again: a check is not asked for any more and nothing is posted
    w.app.cfg.notifications.feeds.enabled = false;
    w.script.newer.lock().unwrap().push((NOTIFICATIONS.into(), fresh(vec![notice("21", Kind::Mention, "bo", "n2", true)])));
    w.app.social.timelines.get_mut(&notifications_key()).unwrap().next_check = Some(Instant::now());
    w.frames(5);
    std::thread::sleep(std::time::Duration::from_millis(50));
    w.frames(3);
    assert_eq!(w.script.newer.lock().unwrap().len(), 1, "the check was not made");
    assert_eq!(w.app.notify.entries().count(), 1);
}

// spec: NOTIF-102
#[test]
fn notif_102_new_posts_waiting_in_a_feed_open_in_a_tab_are_one_bundle_unless_that_tab_is_in_front() {
    let mut w = window("102");
    let home_key = (home().account, home().feed);
    let check = |w: &mut W, ids: &[&str]| {
        let before = w.app.social.timelines[&home_key].waiting.len();
        w.script.newer.lock().unwrap().push(("home".into(), fresh(ids.iter().map(|i| post(i, "bob", 1, None)).collect())));
        w.app.social.timelines.get_mut(&home_key).unwrap().next_check = Some(Instant::now());
        w.wait_for("waiting", |w| w.app.social.timelines[&home_key].waiting.len() == before + ids.len());
        w.frames(3);
    };
    // the Home tab is in the background: three new posts are one bundle of the feed
    check(&mut w, &["n3", "n2", "n1"]);
    let e = w.app.notify.entries().next().expect("one bundle").clone();
    assert_eq!((w.app.notify.entries().count(), e.count, e.title.as_deref(), e.who.clone()), (1, 3, Some("3 new posts"), None));
    assert_eq!(e.place.name, "Home");
    assert_eq!(e.target, Target::Feed { account: account_id(), feed: "home".into() });
    assert!(e.title.as_ref().unwrap().len() < 20 && !format!("{e:?}").contains("text of"));
    // the Home tab is in front and the window has the focus: nothing is posted for what it shows
    w.app.tabbar.active = w.app.tabbar.tabs.iter().position(|t| matches!(t.view, View::Social(_))).unwrap();
    w.frames(2);
    check(&mut w, &["n5", "n4"]);
    assert_eq!(w.app.notify.entries().count(), 1);
    // a feed that no tab shows posts nothing (the list "list:1" is loaded but not open)
    w.app.show_view(View::Tasks, true);
    w.script.newer.lock().unwrap().push(("list:1".into(), fresh(vec![post("x1", "bob", 1, None)])));
    w.frames(5);
    assert_eq!(w.app.notify.entries().count(), 1);
}

// spec: NOTIF-044
#[test]
fn notif_044_a_feed_notification_opens_its_post_and_a_bundle_opens_the_feed_in_its_tab() {
    let mut w = window("044");
    let key = notifications_key();
    let account = account_id();
    w.app.social.timelines.get_mut(&key).unwrap().waiting = vec![notice("30", Kind::Mention, "ann", "p30", true)];
    let one = Target::FeedPost { account: account.clone(), feed: NOTIFICATIONS.into(), post: "p30".into() };
    // the post is looked up in the feed when the notification is opened
    let opens = w.app.notify_open_actions(&one);
    assert!(matches!(opens.as_slice(), [Action::OpenFeedPost { feed, post }] if *feed == FeedRef::new(account.clone(), NOTIFICATIONS) && post.id == "p30"), "{}", opens.len());
    // a post that the feed does not hold any more opens the feed
    let gone = Target::FeedPost { account: account.clone(), feed: NOTIFICATIONS.into(), post: "gone".into() };
    assert!(matches!(w.app.notify_open_actions(&gone).as_slice(), [Action::OpenFeed(f)] if f.feed == NOTIFICATIONS));
    // a bundle of the Home feed shows the tab that has the feed; no second tab opens
    let tabs = w.app.tabbar.tabs.len();
    let home_at = w.app.tabbar.tabs.iter().position(|t| matches!(&t.view, View::Social(Some(f)) if f.feed == "home")).expect("the Home tab");
    assert_ne!(w.app.tabbar.active, home_at);
    let bundle =
        Incoming { source: Source::FEEDS, place: Place { account: None, name: "Home".into() }, who: None, title: Some("2 new posts".into()), count: 2, target: Target::Feed { account: account.clone(), feed: "home".into() }, keys: vec![] };
    w.app.notify.post(bundle, false);
    let id = w.app.notify.entries().next().unwrap().id;
    w.app.notify_open(id);
    w.frames(3);
    assert_eq!((w.app.tabbar.tabs.len(), w.app.tabbar.active), (tabs, home_at));
    // a feed that has no tab opens in a new one
    w.app.notify_open_actions(&Target::Feed { account, feed: "list:1".into() }).into_iter().for_each(|a| w.app.actions.push(a));
    w.frames(3);
    assert_eq!(w.app.tabbar.tabs.len(), tabs + 1);
    assert!(matches!(&w.app.tabbar.tabs[w.app.tabbar.active].view, View::Social(Some(f)) if f.feed == "list:1"));
}

// spec: NOTIF-044
#[test]
fn notif_044_the_feeds_tab_of_that_feed_in_the_active_tab_counts_as_showing_it() {
    let mut w = window("044-showing");
    let home_at = w.app.tabbar.tabs.iter().position(|t| matches!(t.view, View::Social(_))).unwrap();
    let bundle = |feed: &str| Incoming { source: Source::FEEDS, place: Place { account: None, name: "x".into() }, who: None, title: None, count: 1, target: Target::Feed { account: account_id(), feed: feed.into() }, keys: vec![] };
    // the Tasks tab is in front: not showing
    w.app.notify_post(bundle("home"));
    assert_eq!(w.app.notify.entries().count(), 1);
    w.app.tabbar.active = home_at;
    w.app.notify_post(bundle("home"));
    assert_eq!(w.app.notify.entries().count(), 1, "the feed is in front: dropped");
    w.app.notify_post(bundle("list:1"));
    assert_eq!(w.app.notify.entries().count(), 2, "another feed is not showing");
}
