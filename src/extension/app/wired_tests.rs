//! Tests of what a running add-on reports reaching the app's registries (EXT-014, EXT-015, EXT-016, EXT-021, EXT-058, EXT-091). An
//! in-process source stands in for the helper (`testkit::Script`): it sends what the test queued when it is invoked, answers
//! `usage`, and writes down `usage/clear` and `tasks/cancel`. Each test uses an add-on of its own: the registries are one set
//! per process (the tests run as one process each, under nextest).

use super::testkit::{linux, plain, strings, wait_for, waker, Fixture};
use super::wired::Post;
use crate::busy::Busy;
use crate::data_usage::{self, CacheId, Places};
use crate::extension::launch::host_dir;
use crate::extension::services::index::Index;
use crate::notify::sources::Source;
use crate::notify::{Notifier, Target};
use crate::registry::Key;
use crate::search_all::{search_in, Query, Snapshot};
use crate::search_sources::{Kind, Selection};
use crate::vault::Vault;
use serde_json::json;
use shale_source_protocol::framing::Message;
use shale_source_protocol::{methods, Changes, Envelope, Family, Item, Notify, Person, TaskProgress, Urgency};
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use test_dir::TestDir;

fn ship(f: &Fixture, id: &str) {
    std::fs::write(f.dir.join("shipped").join(linux().helper_name(id)), b"#!/bin/sh\n").unwrap();
}

fn item(id: &str, title: &str) -> Item {
    Item {
        id: id.into(),
        collection: "queue".into(),
        family: Family::Ticket,
        envelope: Envelope { title: title.into(), authors: vec![Person { name: Some("Ann".into()), address: None }], ..Envelope::default() },
        body: None,
        attachments: vec![],
        payload: None,
    }
}

fn batch(items: Vec<Item>) -> Message {
    Message::notification(methods::CHANGES, Changes { account: "a".into(), collection: "queue".into(), upserts: items, new_token: Some("t1".into()), ..Changes::default() })
}

fn notify(item: &str, urgency: Urgency, group: Option<&str>) -> Message {
    Message::notification(methods::NOTIFY, Notify { account: "a".into(), item: item.into(), urgency, group: group.map(str::to_string) })
}

fn progress(key: &str, label: &str, step: &str, cancellable: bool) -> Message {
    Message::notification(methods::PROGRESS, TaskProgress { key: key.into(), label: label.into(), step: Some(step.into()), cancellable })
}

/// Ships add-on `id`, queues what it sends when invoked, starts it and wires it.
fn started(f: &mut Fixture, id: &str, sends: Vec<Message>) -> Vec<String> {
    ship(f, id);
    *f.script.on_invoke.lock().unwrap() = sends;
    let enabled = strings(&[id]);
    f.app.start(id, &enabled, &waker()).unwrap();
    f.app.hosts[id].host.allow_account("a");
    f.app.pump(&enabled);
    enabled
}

/// The add-on sends what it was given, and the app takes it in.
fn invoke(f: &mut Fixture, id: &str, enabled: &[String]) -> Vec<Post> {
    f.app.hosts[id].host.request(methods::INVOKE, json!({})).wait(Duration::from_secs(60)).expect("an answer in time").expect("an answer that is not an error");
    f.app.pump(enabled)
}

fn found_in(vault_dir: &TestDir, text: &str, group: &str) -> Vec<String> {
    let found = search_in(&Snapshot::of(&Vault::open(vault_dir).unwrap()), None, None, None, &Query::picker(text), &AtomicBool::new(false)).expect("nothing cancels it");
    found.hits.into_iter().filter(|h| h.group == group).map(|h| h.title).collect()
}

// spec: EXT-021, EXT-091
#[test]
fn ext_021_the_changes_of_a_running_add_on_are_found_by_the_search_over_everything_and_saved_to_its_folder() {
    let mut f = plain("wire-index");
    let enabled = started(&mut f, "wirea", vec![batch(vec![item("t1", "Printer broken"), item("t2", "Lunch order")])]);
    let key = Key::new("wirea", "items").unwrap();
    let kind = Kind::of_key(&key).expect("the add-on is a source of the search once it is wired");
    assert_eq!((kind.group(), kind.source().prefix), ("Wirea", ' '), "its name is the group; the manifest of a shipped helper names no letter");
    let vault = TestDir::new("wire-vault");
    std::fs::write(vault.join("Other.md"), "cherry\n").unwrap();
    assert!(found_in(&vault, "printer", "Wirea").is_empty(), "nothing before the add-on has sent anything");
    assert!(invoke(&mut f, "wirea", &enabled).is_empty(), "a batch alone is no notification");
    assert_eq!(found_in(&vault, "printer", "Wirea"), ["Printer broken"]);
    assert_eq!(found_in(&vault, "ann", "Wirea").len(), 2, "the people count");
    assert!(Selection::all().contains(kind));
    // the index is written to the add-on's data folder, on a thread of its own
    let file = host_dir(&f.data, "wirea").join("index.json");
    wait_for("the index file", || file.exists());
    assert_eq!(Index::load(&file).unwrap().len(), 2);
    // the helper stops: the items are still found (the index is the host's)
    f.app.stop("wirea");
    f.app.pump(&enabled);
    assert_eq!(found_in(&vault, "printer", "Wirea"), ["Printer broken"], "found while the helper is stopped");
    f.app.pump(&[]);
}

// spec: EXT-021, EXT-091
#[test]
fn ext_021_the_saved_index_is_searched_before_the_helper_ever_starts() {
    let mut f = plain("wire-offline");
    ship(&f, "wireb");
    let mut index = Index::new();
    index.apply(&Changes { account: "a".into(), collection: "queue".into(), upserts: vec![item("t1", "Printer broken")], ..Changes::default() });
    let dir = host_dir(&f.data, "wireb");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.json"), index.to_bytes().unwrap()).unwrap();
    let vault = TestDir::new("wire-vault-offline");
    std::fs::write(vault.join("Other.md"), "cherry\n").unwrap();
    assert!(found_in(&vault, "printer", "Wireb").is_empty(), "an add-on that is not switched on is not searched");
    f.app.pump(&strings(&["wireb"]));
    assert!(f.app.status("wireb").is_none(), "nothing was started");
    assert_eq!(found_in(&vault, "printer", "Wireb"), ["Printer broken"]);
    f.app.pump(&[]);
}

// spec: EXT-021, EXT-282
#[test]
fn ext_282_the_search_source_of_a_layout_add_on_searches_the_notes_of_its_family_folders_and_still_its_index() {
    use crate::addon_ui::family_notes::{search_scope, Scope};
    use crate::addons::layout_note::{contact_layout, zammad_layout, Families};
    use crate::extension::accounts::model::Account;
    use crate::extension::services::folders::AccountFolders;

    let mut f = plain("wire-scope");
    let enabled = started(&mut f, "wiref", vec![batch(vec![item("t1", "Printer broken")])]);
    invoke(&mut f, "wiref", &enabled);
    let vault = TestDir::new("wire-scope-vault");
    let write = |rel: &str, title: &str, front: &str| {
        let path = vault.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("---\n{front}---\n# {title}\n")).unwrap();
    };
    let ticket = "zammad-account: Work\nzammad-id: 7\n";
    write("addons/Zammad/2026/10/in.md", "Printer inside", ticket);
    write("addons/Zammad/2026/10/plain.md", "Printer without a ticket", "");
    write("Other/out.md", "Printer outside", ticket);
    assert_eq!(found_in(&vault, "printer", "Wiref"), ["Printer broken"], "no scope yet: the index alone, as before");
    // the window hands the add-on's search the folders of its families
    let families = Families::new(vec![zammad_layout(), contact_layout()]).unwrap();
    let folders = AccountFolders::new("Zammad");
    let accounts = [Account { id: "Work".into(), name: "Support".into(), url: String::new(), folder: String::new(), sync_on_start: true, sync_hours: 1, values: serde_json::Map::new() }];
    let scope = search_scope(&vault, &Scope { addon: "wiref", families: &families, folders: &folders, accounts: &accounts, addons_folder: "addons" });
    f.app.index("wiref").expect("the add-on is wired").set_scope("scope".into(), || Some(scope));
    let mut found = found_in(&vault, "printer", "Wiref");
    found.sort_unstable();
    assert_eq!(found, ["# Printer inside", "Printer broken"], "the note of the family folder and the index entry, not the note outside nor the one without the identity keys");
    assert!(found_in(&vault, "printer", "Notes").len() >= 3, "the normal search of notes still finds every note");
    f.app.pump(&[]);
}

// spec: EXT-014, EXT-051, EXT-063, EXT-091
#[test]
fn ext_014_a_notification_of_a_running_add_on_goes_to_the_bus_with_its_source_target_and_policy() {
    let mut f = plain("wire-notify");
    let sends = vec![batch(vec![item("t1", "Printer broken")]), notify("t1", Urgency::High, Some("Open Tickets")), notify("zz", Urgency::Normal, None)];
    let enabled = started(&mut f, "wirec", sends);
    let posts = invoke(&mut f, "wirec", &enabled);
    assert_eq!(posts.len(), 1, "an item the index does not hold is no notification");
    let post = &posts[0];
    let key = Key::new("wirec", "open-tickets").unwrap();
    assert!(post.immediate, "an urgent notification asks the bus not to hold it");
    assert_eq!((post.incoming.title.as_deref(), post.incoming.who.as_deref()), (Some("Printer broken"), Some("Ann")));
    assert_eq!(post.incoming.target, Target::Extension { source: key.clone(), data: json!({"account": "a", "collection": "queue", "item": "t1"}) });
    let source = Source::of_key(&key).expect("its source is registered with the first notification");
    assert_eq!((post.incoming.source, source.label()), (source, "Wirec: open tickets"));
    // the bus applies the source's policy: its entry of `notifications.extensions`
    let (mut bus, _) = Notifier::new_silent(None);
    bus.post_with(post.incoming.clone(), false, post.immediate);
    assert_eq!(bus.entries().count(), 1);
    assert_eq!(bus.entries().next().map(|e| e.target.clone()), Some(post.incoming.target.clone()), "a click opens the target of EXT-051");
    bus.policy.extensions.insert(key.to_string(), json!({"enabled": false}));
    let mut again = post.incoming.clone();
    again.keys = vec!["another".into()];
    bus.post_with(again, false, post.immediate);
    assert_eq!(bus.entries().count(), 1, "switched off in the settings: nothing is delivered");
    f.app.pump(&[]);
    assert!(Source::of_key(&key).is_none(), "the source goes with the add-on");
}

// spec: EXT-015, EXT-058, EXT-091
#[test]
fn ext_015_progress_of_a_running_add_on_is_in_the_busy_list_and_cancel_sends_tasks_cancel() {
    let mut f = plain("wire-tasks");
    let busy = Busy::default();
    f.app.set_busy(busy.clone());
    let enabled = started(&mut f, "wired", vec![progress("sync-1", "Syncing tickets", "1 of 2", true), progress("other", "Indexing", "3 of 10", false)]);
    invoke(&mut f, "wired", &enabled);
    let listed = busy.list();
    let labels: Vec<&str> = listed.iter().map(|t| t.label.as_str()).collect();
    assert!(labels.contains(&"Syncing tickets (1 of 2)…") && labels.contains(&"Indexing (3 of 10)…"), "{labels:?}");
    let syncing = listed.iter().find(|t| t.label.starts_with("Syncing")).unwrap();
    let other = listed.iter().find(|t| t.label.starts_with("Indexing")).unwrap();
    assert!(syncing.cancellable && !other.cancellable);
    assert!(busy.cancel(syncing.id) && !busy.cancel(other.id));
    f.app.pump(&enabled);
    wait_for("the cancel request", || !f.script.seen(methods::TASKS_CANCEL).is_empty());
    assert_eq!(f.script.seen(methods::TASKS_CANCEL), vec![json!({"key": "sync-1"})]);
    f.app.pump(&enabled);
    assert_eq!(f.script.seen(methods::TASKS_CANCEL).len(), 1, "once");
    // the add-on stops: none of its tasks runs any more
    f.app.stop("wired");
    f.app.pump(&enabled);
    assert!(busy.list().is_empty());
    f.app.pump(&[]);
}

fn places(f: &Fixture) -> Places {
    Places::in_folder(&f.dir.join("places"))
}

// spec: EXT-016, EXT-045, EXT-058, EXT-091
#[test]
fn ext_016_the_caches_a_running_add_on_reports_are_in_the_data_usage_and_clear_asks_the_add_on() {
    let mut f = plain("wire-usage");
    *f.script.usage.lock().unwrap() = json!([{"id": "thumbs", "label": "Thumbnails", "bytes": 1234}, {"id": "bad id", "label": "x", "bytes": 1}]);
    let enabled = started(&mut f, "wiree", vec![]);
    let key = Key::new("wiree", "thumbs").unwrap();
    for _ in 0..40 {
        f.app.pump(&enabled);
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(CacheId::of_key(&key).is_none(), "a list with a bad entry is refused as a whole");
    *f.script.usage.lock().unwrap() = json!([{"id": "thumbs", "label": "Thumbnails", "bytes": 1234}, {"id": "state", "label": "Ticket state", "bytes": 7}]);
    f.app.refresh_usage();
    wait_for("the caches of the add-on", || {
        f.app.pump(&enabled);
        CacheId::of_key(&key).is_some()
    });
    let thumbs = CacheId::of_key(&key).unwrap();
    let state = CacheId::of_key(&Key::new("wiree", "state").unwrap()).unwrap();
    assert_eq!(CacheId::all().last().copied(), Some(state), "listed after the built-in ones, in the order the add-on gave");
    assert_eq!((thumbs.name(), thumbs.kept_current()), ("Wiree: Thumbnails", true));
    let places = places(&f);
    assert_eq!((data_usage::stats(thumbs, &places).unwrap().bytes, data_usage::stats(state, &places).unwrap().bytes), (1234, 7));
    // Clear asks the add-on, with the id it reported
    *f.script.usage.lock().unwrap() = json!([{"id": "state", "label": "Ticket state", "bytes": 7}]);
    let freed = data_usage::clear(thumbs, &places, None).unwrap();
    assert_eq!(freed.bytes, 1234);
    assert_eq!(f.script.seen(methods::USAGE_CLEAR), vec![json!({"id": "thumbs"})]);
    // the add-on is asked for its caches again after a clear: the one that is gone is not listed any more
    wait_for("the caches asked for again", || {
        f.app.pump(&enabled);
        CacheId::of_key(&key).is_none()
    });
    assert!(CacheId::of_key(&Key::new("wiree", "state").unwrap()).is_some());
    assert!(data_usage::clear(thumbs, &places, None).is_err() && f.script.seen(methods::USAGE_CLEAR).len() == 1, "a cache the add-on no longer reports is not cleared");
    f.app.pump(&[]);
    assert!(CacheId::of_key(&Key::new("wiree", "state").unwrap()).is_none());
    assert_eq!(data_usage::stats(state, &places), Err("the add-on is not switched on".to_string()), "a handle made earlier says why");
}

// spec: EXT-091, EXT-050
#[test]
fn ext_091_an_add_on_that_is_switched_off_takes_back_everything_it_registered_and_switched_on_again_has_its_places() {
    let mut f = plain("wire-off");
    *f.script.usage.lock().unwrap() = json!([{"id": "thumbs", "label": "Thumbnails", "bytes": 5}]);
    let sends = vec![batch(vec![item("t1", "Printer broken")]), notify("t1", Urgency::Normal, None)];
    let enabled = started(&mut f, "wiref", sends);
    let posts = invoke(&mut f, "wiref", &enabled);
    assert_eq!(posts.len(), 1);
    let (search, notify_key, cache) = (Key::new("wiref", "items").unwrap(), Key::new("wiref", "notify").unwrap(), Key::new("wiref", "thumbs").unwrap());
    wait_for("the caches", || {
        f.app.pump(&enabled);
        CacheId::of_key(&cache).is_some()
    });
    let (kind, source, id) = (Kind::of_key(&search).unwrap(), Source::of_key(&notify_key).unwrap(), CacheId::of_key(&cache).unwrap());
    let (kinds, sources, caches) = (Kind::all().count(), Source::all().count(), CacheId::all().len());
    // switched off: the window's tick stops the helper and takes the registrations back
    assert!(f.app.tick(&[]).is_empty());
    assert!(f.app.pump(&[]).is_empty());
    assert!(f.app.status("wiref").is_none());
    assert_eq!((Kind::of_key(&search), Source::of_key(&notify_key), CacheId::of_key(&cache)), (None, None, None));
    assert_eq!((Kind::all().count(), Source::all().count(), CacheId::all().len()), (kinds - 1, sources - 1, caches - 1));
    assert_eq!(kind.group(), "Wiref", "the handles made earlier still give their entries");
    assert_eq!((source.label(), id.name()), ("Wiref", "Wiref: Thumbnails"));
    let vault = TestDir::new("wire-vault-off");
    std::fs::write(vault.join("Other.md"), "cherry\n").unwrap();
    assert!(found_in(&vault, "printer", "Wiref").is_empty(), "an add-on that is off is not searched");
    // switched on again: the index it had is there, and the places are the ones they were
    f.app.pump(&enabled);
    assert_eq!(Kind::of_key(&search), Some(kind));
    assert_eq!(found_in(&vault, "printer", "Wiref"), ["Printer broken"]);
    f.app.pump(&[]);
}

// spec: EXT-091
#[test]
fn ext_091_an_add_on_that_is_not_installed_is_not_wired_and_an_id_too_long_for_a_key_has_no_search_source() {
    let mut f = plain("wire-ghost");
    assert!(f.app.pump(&strings(&["ghost", "../zammad"])).is_empty());
    assert!(Kind::of_key(&Key::new("ghost", "items").unwrap()).is_none());
    // a shipped helper whose id is too long for a key part is wired without a source of the search
    let long = "x".repeat(60);
    ship(&f, &long);
    let kinds = Kind::all().count();
    assert!(f.app.pump(&strings(&[&long])).is_empty());
    assert_eq!(Kind::all().count(), kinds);
    f.app.pump(&[]);
}

// spec: EXT-170, EXT-177
#[test]
fn ext_170_what_a_chat_add_on_sends_for_the_chat_goes_to_its_inbox_and_only_the_rooms_without_a_message_go_to_the_index() {
    use crate::extension::chat::inbox::{inbox_for, Inbound};
    use crate::extension::chat::map::wire_event;
    use crate::extension::chat::testkit::text_event;
    use shale_source_protocol::{ChatNotice, ChatNotification, ChatRoom, ChatRoomSummary, ChatRooms, ChatTimeline, TimelineBuilder, CHAT_ROOMS, CHAT_UPDATE};
    let mut f = plain("wire-chat");
    let mut b = TimelineBuilder::new("a", &ChatTimeline::room("!r:x"));
    b.reset(&[wire_event(&text_event("$1", 1_700_000_000, "the secret plan"))]);
    let rooms = ChatRooms { account: "a".into(), reset: true, rooms: vec![ChatRoom::new("a", "!r:x", "Garden club", None, 1, ChatRoomSummary { last_message: "the secret plan".into(), ..ChatRoomSummary::default() })], part: None };
    let note = ChatNotification { account: "a".into(), notice: ChatNotice::Queued { room: "!r:x".into() }, connection: None, send_id: None };
    let sends = vec![Message::notification(methods::CHANGES, b.finish()), Message::notification(CHAT_ROOMS, &rooms), Message::notification(CHAT_UPDATE, &note)];
    let enabled = started(&mut f, "wirechat", sends);
    invoke(&mut f, "wirechat", &enabled);
    let waiting = inbox_for("wirechat").take("a");
    assert!(matches!(&waiting.items[..], [Inbound::Timeline(_), Inbound::Rooms(_), Inbound::Notice(_)]), "in the order they came: {:?}", waiting.items);
    let vault = TestDir::new("wire-chat-vault");
    std::fs::write(vault.join("Other.md"), "cherry\n").unwrap();
    assert_eq!(found_in(&vault, "garden", "Wirechat"), ["Garden club"], "the room is found while the helper is stopped");
    assert!(found_in(&vault, "secret", "Wirechat").is_empty(), "no message is in the index, neither the timeline's nor the room's last one");
}

/// Serves the link until `done` says so (the window does it every frame).
fn serve_until(f: &mut Fixture, link: &crate::extension::chat::link::AddonLink, enabled: &[String], what: &str, mut done: impl FnMut(&crate::extension::chat::link::AddonLink) -> bool) {
    wait_for(what, || {
        f.app.serve_chat(link, enabled, &waker());
        done(link)
    });
}

// spec: EXT-170, EXT-180
#[test]
fn ext_180_a_request_that_waits_for_the_helper_starts_it_and_goes_out_when_it_is_there_and_the_link_says_what_the_window_sees() {
    use crate::extension::chat::link::AddonLink;
    use crate::extension::chat::ChatLink;
    use crate::extension::host::Status;
    let mut f = plain("chat-link-start");
    ship(&f, "linkstart");
    let enabled = strings(&["linkstart"]);
    let link = AddonLink::new("linkstart");
    assert_eq!((link.status(), link.generation()), (Status::Stopped, 0), "nothing is started by making the link");
    let pending = link.request(methods::PING, json!({}));
    serve_until(&mut f, &link, &enabled, "the helper to run", |l| l.status() == Status::Running);
    assert!(pending.wait(Duration::from_secs(60)).expect("an answer in time").is_ok(), "the request that waited was answered by the helper");
    assert_eq!(link.generation(), 1, "one start");
    // a request after that goes straight to the helper
    assert!(link.request(methods::PING, json!({})).wait(Duration::from_secs(60)).expect("an answer in time").is_ok());
    f.app.pump(&[]);
}

// spec: EXT-172, EXT-180
#[test]
fn ext_172_a_restart_stops_the_helper_and_starts_it_again_with_the_requests_after_it_waiting_for_the_new_one_and_the_generation_counts_both_starts() {
    use crate::extension::chat::link::AddonLink;
    use crate::extension::chat::ChatLink;
    use crate::extension::host::Status;
    let mut f = plain("chat-link-restart");
    ship(&f, "linkrestart");
    let enabled = strings(&["linkrestart"]);
    let link = AddonLink::new("linkrestart");
    link.allow_account("a1");
    link.start();
    serve_until(&mut f, &link, &enabled, "the first start", |l| l.status() == Status::Running);
    assert_eq!(link.generation(), 1);
    assert!(f.app.requester("linkrestart").is_some());
    link.restart();
    let after = link.request(methods::PING, json!({}));
    serve_until(&mut f, &link, &enabled, "the second start", |l| l.generation() >= 2 && l.status() == Status::Running);
    assert_eq!(link.generation(), 2, "a start of a new host is one more, however quick it was");
    assert!(after.wait(Duration::from_secs(60)).expect("an answer in time").is_ok(), "the request that was made after the restart went to the new helper");
    f.app.pump(&[]);
}

// spec: EXT-172, EXT-180
#[test]
fn ext_172_a_helper_that_the_window_stopped_at_a_safe_point_is_started_again_while_there_are_accounts_to_serve() {
    use crate::extension::chat::link::AddonLink;
    use crate::extension::chat::ChatLink;
    use crate::extension::host::Status;
    let mut f = plain("chat-link-again");
    ship(&f, "linkagain");
    let enabled = strings(&["linkagain"]);
    let link = AddonLink::new("linkagain");
    link.allow_account("a1");
    link.start();
    serve_until(&mut f, &link, &enabled, "the first start", |l| l.status() == Status::Running);
    // (what `AddonsApp::tick` does for a new grant when no flow is open)
    f.app.stop("linkagain");
    serve_until(&mut f, &link, &enabled, "the helper to run again", |l| l.generation() >= 2 && l.status() == Status::Running);
    assert_eq!(link.generation(), 2);
    f.app.pump(&[]);
}

// spec: EXT-283
#[test]
fn ext_283_a_stop_by_the_person_sticks_while_there_are_accounts_and_the_start_lifts_it() {
    use crate::extension::chat::link::AddonLink;
    use crate::extension::chat::ChatLink;
    use crate::extension::host::Status;
    let mut f = plain("chat-link-stop");
    ship(&f, "linkstop");
    let enabled = strings(&["linkstop"]);
    let link = AddonLink::new("linkstop");
    link.allow_account("a1");
    link.start();
    serve_until(&mut f, &link, &enabled, "the first start", |l| l.status() == Status::Running);
    assert_eq!(link.generation(), 1);
    f.app.stop_by_person("linkstop");
    // (frames are counted, not waited for: with an account the helper would start in the first one)
    for _ in 0..50 {
        f.app.serve_chat(&link, &enabled, &waker());
    }
    assert_eq!((f.app.status("linkstop"), link.status()), (None, Status::Stopped), "no helper after the stop");
    assert_eq!(link.generation(), 1, "no start was made in 50 frames");
    // a request of the chat does not start it either: it is answered with why
    let answer = link.request(methods::PING, json!({}));
    for _ in 0..50 {
        f.app.serve_chat(&link, &enabled, &waker());
    }
    assert!(f.app.status("linkstop").is_none() && answer.wait(Duration::ZERO).is_some_and(|a| a.is_err()), "the request is refused, nothing runs");
    assert_eq!(link.generation(), 1);
    // the Start button lifts it
    f.app.allow_start("linkstop");
    serve_until(&mut f, &link, &enabled, "the helper to run again", |l| l.generation() >= 2 && l.status() == Status::Running);
    assert_eq!(link.generation(), 2);
    f.app.pump(&[]);
}

// spec: EXT-180, EXT-186
#[test]
fn ext_180_a_helper_that_is_switched_off_is_not_started_and_what_waits_is_answered_with_the_reason() {
    use crate::extension::chat::link::AddonLink;
    use crate::extension::chat::ChatLink;
    use crate::extension::host::Status;
    let mut f = plain("chat-link-off");
    ship(&f, "linkoff");
    let link = AddonLink::new("linkoff");
    let pending = link.request(methods::PING, json!({}));
    f.app.serve_chat(&link, &[], &waker());
    let why = pending.wait(Duration::from_secs(60)).expect("an answer in time").unwrap_err().message;
    assert!(why.contains("switched off"), "{why}");
    assert_eq!(link.status(), Status::Stopped);
    assert!(f.app.status("linkoff").is_none(), "nothing runs that the person switched off");
    // the person switches it on: it is tried again
    link.allow_account("a1");
    let enabled = strings(&["linkoff"]);
    serve_until(&mut f, &link, &enabled, "the helper to run once it is switched on", |l| l.status() == Status::Running);
    f.app.pump(&[]);
}

// spec: FRG-203, EXT-105
#[test]
fn frg_203_the_index_for_the_followed_notes_is_given_only_on_the_computer_that_syncs_the_vault_and_while_the_add_on_is_on() {
    let mut f = plain("wire-follow-gate");
    let enabled = started(&mut f, "wirefollow", vec![]);
    let vault = TestDir::new("wire-follow-gate-vault");
    let root = vault.to_path_buf();
    let ask = |f: &mut Fixture, enabled: &[String], vault: Option<&std::path::Path>, me: &str| f.app.index_for_updates(enabled, vault, me, "wirefollow").is_some();
    assert!(!ask(&mut f, &enabled, Some(&root), "laptop"), "no computer is named for this vault: none");
    f.app.claim(&root, "wirefollow", "desktop").unwrap();
    assert!(!ask(&mut f, &enabled, Some(&root), "laptop"), "another computer syncs it: none, the notes stay as they are");
    f.app.claim(&root, "wirefollow", "laptop").unwrap();
    assert!(ask(&mut f, &enabled, Some(&root), "laptop"), "this computer, add-on on and wired");
    assert!(!ask(&mut f, &[], Some(&root), "laptop"), "switched off");
    assert!(!ask(&mut f, &enabled, None, "laptop"), "no vault");
    f.app.pump(&[]);
}

// spec: FRG-010, EXT-021
#[test]
fn frg_010_removing_an_account_of_a_wired_add_on_takes_its_rows_and_its_token_out_of_the_live_index_and_a_batch_that_comes_late_is_ignored() {
    use crate::extension::accounts::model::{self, Account};
    let mut f = plain("wire-remove");
    let enabled = started(&mut f, "wirerm", vec![batch(vec![item("t1", "Printer broken")])]);
    invoke(&mut f, "wirerm", &enabled);
    let handle = f.app.index("wirerm").expect("the add-on is wired");
    assert_eq!(handle.with(|i| (i.len(), i.token("a", "queue").map(str::to_string))), (1, Some("t1".to_string())));
    let mut addons = serde_json::Map::new();
    let account = Account { id: "a".into(), name: "A".into(), url: "https://x.example".into(), folder: String::new(), sync_on_start: true, sync_hours: 1, values: serde_json::Map::new() };
    model::upsert(&mut addons, "wirerm", account);
    assert!(f.app.remove_account(&mut addons, "wirerm", "a", &enabled, &waker()));
    assert_eq!(handle.with(|i| (i.len(), i.token("a", "queue").is_none())), (0, true), "the rows and the token are gone from the index the views read");
    // the file is saved without the helper's help: nothing of the account is on disk either
    let file = host_dir(&f.data, "wirerm").join("index.json");
    wait_for("the index file without the account", || Index::load(&file).is_ok_and(|i| i.len() == 0));
    // a batch of the account that was on its way is ignored
    *f.script.on_invoke.lock().unwrap() = vec![batch(vec![item("t9", "Late item")])];
    invoke(&mut f, "wirerm", &enabled);
    assert_eq!(handle.with(Index::len), 0, "a late batch of a removed account is not taken");
    f.app.pump(&[]);
}

// spec: FRG-010, EXT-021
#[test]
fn frg_010_an_account_removed_while_detached_stays_removed_when_the_index_is_reattached() {
    use crate::extension::accounts::model::{self, Account};
    let mut f = plain("wire-removed-while-detached");
    let id = "wiredetached";
    ship(&f, id);
    let enabled = strings(&[id]);
    let file = host_dir(&f.data, id).join("index.json");
    let mut index = Index::new();
    for account in ["a", "b"] {
        index.apply(&Changes { account: account.into(), collection: "queue".into(), upserts: vec![item("t1", "Printer broken")], new_token: Some(account.into()), ..Changes::default() });
    }
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    index.save(&file).unwrap();
    // the add-on is wired once (its index is held in memory), then switched off, and the account is removed while it is not wired
    f.app.pump(&enabled);
    assert_eq!(f.app.index(id).unwrap().with(Index::len), 2);
    f.app.pump(&[]);
    let mut addons = serde_json::Map::new();
    model::upsert(&mut addons, id, Account { id: "a".into(), name: "A".into(), url: "https://x.example".into(), folder: String::new(), sync_on_start: true, sync_hours: 1, values: serde_json::Map::new() });
    assert!(f.app.remove_account(&mut addons, id, "a", &[], &waker()));
    let check = |index: &Index| {
        assert!(index.get("a", "queue", "t1").is_none());
        assert_eq!(index.token("a", "queue"), None);
        assert!(index.get("b", "queue", "t1").is_some());
        assert_eq!(index.token("b", "queue"), Some("b"));
    };
    check(&Index::load(&file).unwrap());
    // the next wiring takes up the index in memory: the account is not in it either
    f.app.pump(&enabled);
    f.app.index(id).unwrap().with(check);
    f.app.pump(&[]);
}

// spec: EXT-317, FRG-213, EXT-017, EXT-090, FRG-202
#[test]
fn ext_090_an_add_on_with_a_window_of_its_own_gets_no_generic_view_for_the_families_of_its_index_and_searches_its_own_snapshot() {
    use crate::view_sources::ViewSource;
    let _g = crate::forge::index_tests::global();
    crate::forge::index::install(None);
    let mut f = plain("wire-window");
    // an add-on without a window: the family of its index has a view
    let other = started(&mut f, "wirewin", vec![batch(vec![item("t1", "Printer broken")])]);
    invoke(&mut f, "wirewin", &other);
    assert!(ViewSource::of_key(&Key::new("wirewin", "ticket").unwrap()).is_some(), "the generic view of a family");
    // the forge add-on has the forge window: no generic view of the family of its index, and its search is its own
    let enabled = started(&mut f, "forge", vec![batch(vec![item("t1", "Printer broken")])]);
    invoke(&mut f, "forge", &enabled);
    assert!(ViewSource::of_key(&Key::new("forge", "ticket").unwrap()).is_none(), "the forge window shows its items, not a generic list");
    let key = Key::new("forge", "items").unwrap();
    let group = Kind::of_key(&key).expect("it is a source of the search").group();
    let vault = TestDir::new("wire-window-vault");
    std::fs::write(vault.join("Other.md"), "cherry\n").unwrap();
    assert!(found_in(&vault, "printer", group).is_empty(), "the generic index would find the item and open the generic view: its own search reads the snapshot, and there is none");
    f.app.pump(&[]);
}
