//! The Chat source of the notification center (CHAT-176 to CHAT-178, NOTIF-011, #805): a new message of an open room
//! that `should_notify` lets through is posted with the room and the sender, never its text.

use super::tests::window;
use super::*;
use crate::chat::notify::NotifyMode;
use crate::chat::rooms::room;
use crate::chat::state::testing::{entry, Script};
use crate::chat::timeline::text_event;
use crate::chat::{ChatRef, ChatUpdate, RoomDiff, RoomKind, RoomSummary, TimelineDiff, TimelineId};
use std::sync::atomic::Ordering;

const ROOM: &str = "!r:x";

/// A window with the account "ada" whose source is a script, its room `!r:x` ("R", the given mode) with its timeline open and loaded.
fn chatting(tag: &str, mode: NotifyMode) -> (ShaleApp, crate::ui_test_support::Headless, Script, String, test_dir::TestDir, std::sync::Arc<std::sync::atomic::AtomicI64>) {
    let (mut app, hl, d, clock) = window(tag, &[]);
    let e = entry("ada");
    let id = e.id.clone();
    app.cfg.chat_accounts = vec![e.clone()];
    let script = Script::default();
    app.chat.attach(e, Ok(Box::new(script.clone())));
    script.push(ChatUpdate::Rooms(vec![RoomDiff::Reset(vec![RoomSummary { notify: mode, ..room(ROOM, "R", RoomKind::Room, 5) }])]));
    app.chat.open_room(&id, ROOM);
    script.push(ChatUpdate::Timeline { id: TimelineId::room(ROOM), diffs: vec![TimelineDiff::Reset(vec![text_event("$1", 1, "old")])] });
    app.chat.window_focused = false;
    app.chat.poll();
    (app, hl, script, id, d, clock)
}

fn arrives(app: &mut ShaleApp, script: &Script, event: &str, body: &str) {
    script.push(ChatUpdate::Timeline { id: TimelineId::room(ROOM), diffs: vec![TimelineDiff::Append(vec![text_event(event, 9, body)])] });
    app.chat.window_focused = false;
    app.chat.poll();
    app.chat_notify_tick();
}

// spec: CHAT-176, CHAT-178, NOTIF-011, NOTIF-171
#[test]
fn chat_176_a_new_message_posts_room_and_sender_once_never_its_text_and_a_click_opens_it_scrolled() {
    let (mut app, _hl, script, id, _d, _c) = chatting("chat-post", NotifyMode::All);
    assert_eq!(app.notify.entries().count(), 0, "the first items of a timeline are not news");
    arrives(&mut app, &script, "$n", "SECRET lunch?");
    let got: Vec<Notification> = app.notify.entries().cloned().collect();
    assert_eq!(got.len(), 1, "{got:?}");
    let n = &got[0];
    assert_eq!(n.source, Source::Chat);
    assert_eq!((n.place.account.as_deref(), n.place.name.as_str(), n.who.as_deref(), n.title.as_deref()), (Some("ADA"), "R", Some("Ben"), None));
    assert_eq!(n.target, Target::Chat { account: id.clone(), room: ROOM.into(), event: Some("$n".into()), thread: None });
    assert!(!format!("{n:?}").contains("SECRET"), "NOTIF-011: never the text");
    // the same message never pings twice
    arrives(&mut app, &script, "$n", "SECRET lunch?");
    assert_eq!(app.notify.entries().count(), 1);
    // a click opens the room scrolled to the message (CHAT-419)
    app.notify_open(n.id);
    let chat = ChatRef { account: id, room: ROOM.into() };
    assert!(app.actions.iter().any(|a| matches!(a, crate::app::Action::OpenChatMessage { chat: c, event, thread: None } if *c == chat && event == "$n")));
}

// spec: CHAT-172, CHAT-176
#[test]
fn chat_177_a_muted_room_posts_nothing_and_a_mentions_only_room_only_a_mention() {
    let (mut app, _hl, script, _id, _d, _c) = chatting("chat-modes", NotifyMode::Mute);
    arrives(&mut app, &script, "$m", "ADA, are you there?");
    assert_eq!(app.notify.entries().count(), 0, "muted: not even a mention");
    script.push(ChatUpdate::Rooms(vec![RoomDiff::Upsert(RoomSummary { notify: NotifyMode::Mentions, ..room(ROOM, "R", RoomKind::Room, 5) })]));
    arrives(&mut app, &script, "$p", "just talking");
    assert_eq!(app.notify.entries().count(), 0);
    arrives(&mut app, &script, "$q", "ADA, lunch?");
    assert_eq!(app.notify.entries().count(), 1);
}

// spec: CHAT-177, NOTIF-004, NOTIF-008
#[test]
fn chat_177_the_room_in_the_focused_chat_tab_is_not_announced_and_the_source_can_be_switched_off() {
    let (mut app, _hl, script, id, _d, _c) = chatting("chat-showing", NotifyMode::All);
    app.show_view(crate::app::View::Chat(Some(ChatRef { account: id, room: ROOM.into() })), true);
    app.notify.window_focused = true;
    arrives(&mut app, &script, "$s", "seen already");
    assert_eq!(app.notify.entries().count(), 0, "NOTIF-008: the room is showing");
    app.notify.window_focused = false;
    app.notify.policy.chat.enabled = false;
    arrives(&mut app, &script, "$t", "switched off");
    assert_eq!(app.notify.entries().count(), 0, "NOTIF-004");
}

// spec: CHAT-178, NOTIF-005, NOTIF-006, NOTIF-172
#[test]
fn chat_178_messages_in_the_quiet_time_become_one_bundle_of_the_room_that_opens_the_room() {
    let (mut app, mut hl, script, id, _d, clock) = chatting("chat-bundle", NotifyMode::All);
    assert_eq!(app.cfg.notifications.chat, SourcePolicy::on(5));
    app.notify.policy.chat = SourcePolicy::on(5);
    for (e, b) in [("$a", "one"), ("$b", "two"), ("$c", "three")] {
        arrives(&mut app, &script, e, b);
    }
    assert_eq!(app.notify.entries().count(), 1, "the first at once, the others are held");
    clock.fetch_add(5 * 60 + 1, Ordering::SeqCst);
    hl.frames(&mut app, 2);
    let newest = app.notify.entries().next().unwrap().clone();
    assert_eq!(newest.title.as_deref(), Some("2 new messages in R (ADA)"));
    assert_eq!(newest.target, Target::Chat { account: id.clone(), room: ROOM.into(), event: None, thread: None });
    app.notify_open(newest.id);
    assert!(app.actions.iter().any(|a| matches!(a, crate::app::Action::OpenChat { chat, .. } if chat.room == ROOM)));
}
