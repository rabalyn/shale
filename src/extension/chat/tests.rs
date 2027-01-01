//! Tests of the host side of a chat add-on over the in-process transport with a fake chat add-on (EXT-184, EXT-170 to EXT-172, EXT-177): a real [`Host`]
//! between the fake and a [`ProtocolChatSource`], every command and every notice of the mapping, the timelines with a local echo that changes its id, the
//! trust steps, media and files by blob handle, the archive in pages, a helper that stops and comes back, and the backend's sign-in, restore, sign-out and forget.
//! They wait for what must happen (polling, with a hang guard) and count; none asserts a time.

use super::backend::{target_server, AccountBook, BackendEnv, ProtocolChatBackend, ACTION_FORGET, ACTION_SIGN_OUT};
use super::inbox::{Inbound, MAX_WAITING};
use super::session;
use super::testkit::{collect, first_events, wait_for, FakeChat, Rig};
use crate::chat::backend::{AccountCmd, AccountCommand, AccountEvent, AccountRow, RealBackend, SignInStep};
use crate::chat::signin_ui::{Change, SignInState};
use crate::chat::timeline::TimelineState;
use crate::chat::trust::{Emoji, Recover, Secret, TrustCmd, TrustUpdate, Verify};
use crate::chat::{ChatCommand, ChatSource, ChatUpdate, MediaKey, Outgoing, Pagination, ReceiptMode, RoomDiff, SendPolicy, StoredAnswer, SyncState, TimelineId, TimelineItem};
use serde_json::{json, Value};
use shale_source_protocol::{
    feature, methods, AccountOpen, AccountSession, ChatCmd, ChatNotice, ChatNotification, ChatReceiptMode, ChatSecret, SessionSecret, ACCOUNT_CLOSE, ACCOUNT_OPEN, CHAT_ARCHIVE_CATCH_UP, CHAT_ARCHIVE_REFRESH, CHAT_CLOSE, CHAT_COMMAND,
    CHAT_OPEN, CHAT_PAGINATE, CHAT_UPDATE, MAX_ARCHIVE_EVENTS, MAX_CATCH_UP_LIMIT,
};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};

fn ids_of(state: &TimelineState) -> Vec<String> {
    state
        .items
        .iter()
        .map(|i| match i {
            TimelineItem::Event(e) => e.event_id.clone(),
            TimelineItem::DayDivider(_) => "|".to_string(),
        })
        .collect()
}

fn apply(state: &mut TimelineState, updates: &[ChatUpdate], id: &TimelineId) {
    for u in updates {
        if let ChatUpdate::Timeline { id: got, diffs } = u {
            if got == id {
                state.apply(diffs.clone());
            }
        }
    }
}

fn diff_mentions(diff: &crate::chat::TimelineDiff, id: &str) -> bool {
    use crate::chat::TimelineDiff::{Append, Insert, Prepend, Remove, Reset, Set};
    let has = |items: &[TimelineItem]| items.iter().any(|i| matches!(i, TimelineItem::Event(e) if e.event_id == id));
    match diff {
        Reset(items) | Append(items) | Prepend(items) => has(items),
        Insert { item, .. } | Set { item, .. } => has(std::slice::from_ref(item)),
        Remove { .. } => false,
    }
}

fn room() -> TimelineId {
    TimelineId::room("!r:x")
}

/// A source whose account is open at the fake and whose room `!r:x` is open too; the state of that timeline.
fn open_room(rig: &Rig, account: &str) -> (crate::extension::chat::source::ProtocolChatSource, TimelineState) {
    let mut source = rig.source(account);
    source.command(ChatCommand::OpenRoom { room: "!r:x".into() });
    let updates = collect(rig, &mut source, "the first batch of the timeline", |u| u.iter().any(|u| matches!(u, ChatUpdate::Timeline { .. })) && u.iter().any(|u| matches!(u, ChatUpdate::Pagination { .. })));
    let mut state = TimelineState::default();
    apply(&mut state, &updates, &room());
    (source, state)
}

fn outgoing(text: &str) -> Outgoing {
    Outgoing { body: text.into(), html: None }
}

// ---------------------------------------------------------------- the hello

// spec: EXT-162, EXT-170
#[test]
fn ext_170_a_chat_add_on_and_the_host_agree_on_protocol_1_2_and_its_features() {
    let rig = Rig::new("hello");
    rig.host.request(methods::PING, Value::Null).wait(test_dir::HANG_GUARD).expect("an answer").expect("no error");
    let n = rig.host.negotiated().expect("negotiated");
    assert_eq!(n.version, shale_source_protocol::ProtocolVersion::V1_2);
    for f in feature::V1_2 {
        assert!(n.has(f), "{f}");
    }
    assert!(shale_source_protocol::ChatSupport::of(&n).session_secret);
}

// spec: EXT-162, EXT-171
#[test]
fn ext_162_a_1_1_add_on_that_lists_the_chat_features_by_mistake_gets_none_of_them() {
    let rig = Rig::with("old", FakeChat::old_and_confused);
    rig.host.request(methods::PING, Value::Null).wait(test_dir::HANG_GUARD).expect("an answer").expect("no error");
    let n = rig.host.negotiated().expect("negotiated");
    assert_eq!((n.version.major, n.version.minor), (1, 1));
    assert!(feature::V1_2.iter().all(|f| !n.has(f)), "{:?}", n.features);
    assert!(!shale_source_protocol::ChatSupport::of(&n).any());
}

// ---------------------------------------------------------------- the account

fn kept_session(addon: &str, account: &str) {
    let session = AccountSession { account: account.into(), device_id: None, session: SessionSecret { access_token: ChatSecret::new("ACCESS-1"), refresh_token: None, store_key: ChatSecret::new("STORE-1") } };
    session::keep(addon, &session).unwrap();
}

// spec: EXT-170, EXT-171
#[test]
fn ext_171_the_account_is_opened_with_its_session_when_the_add_on_agreed_on_session_secret() {
    let rig = Rig::new("open");
    kept_session(&rig.addon, "m1-open");
    let mut source = rig.source("m1-open");
    wait_for("the account to be open", || {
        rig.pump();
        source.poll();
        source.is_open()
    });
    let opens = rig.fake.requests(ACCOUNT_OPEN);
    assert_eq!(opens.len(), 1);
    let open: AccountOpen = serde_json::from_value(opens[0].clone()).unwrap();
    assert_eq!((open.account.as_str(), open.user_id.as_str(), open.homeserver.as_str()), ("m1-open", "@ada:example.org", "https://example.org"));
    let session = open.session.expect("the session of the account");
    assert_eq!((session.access_token.expose(), session.store_key.expose()), ("ACCESS-1", "STORE-1"));
    session::clear(&rig.addon, "m1-open");
}

// spec: CHAT-231
#[test]
fn chat_231_an_account_whose_keyring_does_not_answer_is_not_opened_and_not_signed_out_and_is_opened_once_it_does() {
    let rig = Rig::new("silent");
    let account = "m1-silent";
    kept_session(&rig.addon, account);
    crate::secrets::FAULTS.set_silent(account, true);
    let mut source = rig.source(account);
    let mut heard = Vec::new();
    wait_for("the word about the keyring", || {
        rig.pump();
        heard.extend(source.poll());
        heard.iter().any(|u| matches!(u, ChatUpdate::Error(t) if t == &crate::i18n::tr("chat-keyring-silent")))
    });
    heard.extend(source.poll());
    assert!(rig.fake.requests(ACCOUNT_OPEN).is_empty() && !source.is_open(), "no account/open without a session: {heard:?}");
    assert_eq!(heard.iter().filter(|u| matches!(u, ChatUpdate::Error(_))).count(), 1, "said once: {heard:?}");
    crate::secrets::FAULTS.set_silent(account, false);
    wait_for("the account to be open", || {
        rig.pump();
        source.poll();
        source.is_open()
    });
    let open: AccountOpen = serde_json::from_value(rig.fake.requests(ACCOUNT_OPEN)[0].clone()).unwrap();
    assert_eq!(open.session.map(|s| s.access_token.expose().to_string()), Some("ACCESS-1".to_string()));
    session::clear(&rig.addon, account);
}

// spec: EXT-171
#[test]
fn ext_171_an_add_on_that_did_not_agree_on_session_secret_is_handed_no_session() {
    for (tag, change) in [("nosess", FakeChat::without_session as fn(FakeChat) -> FakeChat), ("oldsess", FakeChat::old_and_confused)] {
        let rig = Rig::with(tag, change);
        let account = format!("m1-{tag}");
        kept_session(&rig.addon, &account);
        let mut source = rig.source(&account);
        wait_for("the account to be open", || {
            rig.pump();
            source.poll();
            source.is_open()
        });
        let open: AccountOpen = serde_json::from_value(rig.fake.requests(ACCOUNT_OPEN)[0].clone()).unwrap();
        assert!(open.session.is_none(), "{tag}: the session stays in the keyring");
        session::clear(&rig.addon, &account);
    }
}

// spec: EXT-170, CHAT-156
#[test]
fn ext_170_dropping_the_source_closes_the_account_at_the_add_on() {
    let rig = Rig::new("close");
    let mut source = rig.source("m1");
    wait_for("the account to be open", || {
        rig.pump();
        source.poll();
        source.is_open()
    });
    drop(source);
    wait_for("account/close", || rig.fake.requests(ACCOUNT_CLOSE).len() == 1);
}

// ---------------------------------------------------------------- rooms and notices

// spec: EXT-163, EXT-170
#[test]
fn ext_163_the_room_list_comes_as_a_reset_and_then_as_upserts() {
    let rig = Rig::new("rooms");
    let mut source = rig.source("m1");
    wait_for("the account to be open", || {
        rig.pump();
        source.poll();
        source.is_open()
    });
    rig.emit_rooms("m1", true, &[("!a:x", "Garden"), ("!b:x", "Cooking")]);
    let got = collect(&rig, &mut source, "the rooms", |u| u.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))));
    let Some(ChatUpdate::Rooms(diffs)) = got.iter().find(|u| matches!(u, ChatUpdate::Rooms(_))) else { unreachable!("checked") };
    let [RoomDiff::Reset(list)] = &diffs[..] else { panic!("one reset: {diffs:?}") };
    assert_eq!(list.iter().map(|r| (r.id.as_str(), r.name.as_str(), r.unread)).collect::<Vec<_>>(), [("!a:x", "Garden", 3), ("!b:x", "Cooking", 3)]);
    rig.emit_rooms("m1", false, &[("!b:x", "Cooking club")]);
    let got = collect(&rig, &mut source, "the change", |u| u.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))));
    assert!(matches!(&got[..], [ChatUpdate::Rooms(d)] if matches!(&d[..], [RoomDiff::Upsert(r)] if r.name == "Cooking club")), "{got:?}");
}

// spec: EXT-309
#[test]
fn ext_309_a_room_list_in_parts_reaches_the_window_whole_at_its_last_part_and_never_with_a_room_missing() {
    // take out `self.rooms(rooms, &mut out)` for a part in `RoomsParts::feed` (or the `feed` call in `Rig::pump`): the parts reach the inbox one by one and the first poll shows a short list
    use shale_source_protocol::{ChatRoom, ChatRoomSummary, ChatRooms, ChatRoomsPart, CHAT_ROOMS};
    let rig = Rig::new("rooms-parts");
    let mut source = rig.source("m1");
    wait_for("the account to be open", || {
        rig.pump();
        source.poll();
        source.is_open()
    });
    rig.emit_rooms("m1", true, &[("!old1:x", "Old one"), ("!old2:x", "Old two")]);
    collect(&rig, &mut source, "the old list", |u| u.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))));
    let room = |id: &str| ChatRoom::new("m1", id, id, None, 3, ChatRoomSummary::default());
    let part = |index: u32, ids: &[&str]| (CHAT_ROOMS, serde_json::to_value(ChatRooms { account: "m1".into(), reset: index == 0, rooms: ids.iter().map(|i| room(i)).collect(), part: Some(ChatRoomsPart { index, of: 3 }) }).expect("part"));
    // the first two parts, and then a notice that is passed on at once: when it is there, the parts before it were drained
    rig.emit(vec![part(0, &["!a:x", "!b:x"]), part(1, &["!c:x"]), (shale_source_protocol::CHAT_UPDATE, json!({"account": "m1", "notice": serde_json::to_value(ChatNotice::Error { message: "between".into() }).unwrap()}))]);
    let got = collect(&rig, &mut source, "the notice between the parts", |u| u.iter().any(|u| matches!(u, ChatUpdate::Error(_))));
    assert!(!got.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))), "no list yet, so the old one stays whole in the window: {got:?}");
    rig.emit(vec![part(2, &["!d:x"])]);
    let got = collect(&rig, &mut source, "the whole list", |u| u.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))));
    let lists: Vec<&Vec<RoomDiff>> = got.iter().filter_map(|u| if let ChatUpdate::Rooms(d) = u { Some(d) } else { None }).collect();
    let [diffs] = &lists[..] else { panic!("one update: {lists:?}") };
    let [RoomDiff::Reset(list)] = &diffs[..] else { panic!("one reset: {diffs:?}") };
    assert_eq!(list.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["!a:x", "!b:x", "!c:x", "!d:x"], "in order, and the old rooms are gone");
}

/// A room that fails the checks of the host (its topic is too long), so that the whole message it is in is refused.
fn bad_room(id: &str) -> shale_source_protocol::ChatRoom {
    let summary = shale_source_protocol::ChatRoomSummary { topic: "x".repeat(5000), ..shale_source_protocol::ChatRoomSummary::default() };
    shale_source_protocol::ChatRoom::new("m1", id, id, None, 0, summary)
}

/// What the fake sends: a `chat/rooms` message of `m1`, with `part` or without.
fn rooms_message(reset: bool, part: Option<(u32, u32)>, rooms: Vec<shale_source_protocol::ChatRoom>) -> (&'static str, Value) {
    let part = part.map(|(index, of)| shale_source_protocol::ChatRoomsPart { index, of });
    (shale_source_protocol::CHAT_ROOMS, serde_json::to_value(shale_source_protocol::ChatRooms { account: "m1".into(), reset, rooms, part }).expect("rooms"))
}

fn marker(text: &str) -> (&'static str, Value) {
    (CHAT_UPDATE, json!({"account": "m1", "notice": serde_json::to_value(ChatNotice::Error { message: text.into() }).unwrap()}))
}

/// How many of the errors in `updates` are the words about a list that did not arrive whole.
fn told_not_whole(updates: &[ChatUpdate]) -> usize {
    updates.iter().filter(|u| matches!(u, ChatUpdate::Error(m) if m.contains("did not arrive whole"))).count()
}

/// The rig with an open account `m1` that shows the list `!old:x`.
fn rig_with_old_list(tag: &str) -> (Rig, super::source::ProtocolChatSource) {
    let rig = Rig::new(tag);
    let mut source = rig.source("m1");
    wait_for("the account to be open", || {
        rig.pump();
        source.poll();
        source.is_open()
    });
    rig.emit_rooms("m1", true, &[("!old:x", "Old")]);
    collect(&rig, &mut source, "the old list", |u| u.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))));
    (rig, source)
}

// spec: EXT-309
#[test]
fn ext_309_a_last_part_that_the_host_refuses_leaves_the_old_list_and_is_told_once_and_a_whole_list_ends_it() {
    // take out the `self.lose_rooms(rooms_of)` of the `Err` arm of `Host::on_message`: the last part is gone and nothing is said
    let (rig, mut source) = rig_with_old_list("rooms-refused-last");
    let good = |i: &str| shale_source_protocol::ChatRoom::new("m1", i, i, None, 0, shale_source_protocol::ChatRoomSummary::default());
    rig.emit(vec![rooms_message(true, Some((0, 2)), vec![good("!a:x")]), rooms_message(false, Some((1, 2)), vec![bad_room("!b:x")]), marker("one")]);
    let got = collect(&rig, &mut source, "the words", |u| told_not_whole(u) >= 1 && u.iter().any(|u| matches!(u, ChatUpdate::Error(m) if m == "one")));
    assert_eq!(told_not_whole(&got), 1);
    assert!(!got.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))), "the old list stays: {got:?}");
    // a second refused list is not told again
    rig.emit(vec![rooms_message(true, None, vec![bad_room("!c:x")]), marker("two")]);
    let got = collect(&rig, &mut source, "the second marker", |u| u.iter().any(|u| matches!(u, ChatUpdate::Error(m) if m == "two")));
    assert_eq!(told_not_whole(&got), 0, "told once");
    // a whole list arrives and ends it; a later refusal is told again
    rig.emit(vec![rooms_message(true, None, vec![good("!new:x")])]);
    collect(&rig, &mut source, "the new list", |u| u.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))));
    rig.emit(vec![rooms_message(true, None, vec![bad_room("!d:x")]), marker("three")]);
    let got = collect(&rig, &mut source, "the third marker", |u| u.iter().any(|u| matches!(u, ChatUpdate::Error(m) if m == "three")));
    assert_eq!(told_not_whole(&got), 1, "told again");
}

// spec: EXT-309
#[test]
fn ext_309_a_whole_list_in_one_message_with_one_bad_room_is_refused_the_old_list_stays_and_the_person_is_told() {
    // take out the `self.lose_rooms(rooms_of)` of the `Err` arm of `Host::on_message`
    let (rig, mut source) = rig_with_old_list("rooms-refused-whole");
    let good = shale_source_protocol::ChatRoom::new("m1", "!a:x", "A", None, 0, shale_source_protocol::ChatRoomSummary::default());
    rig.emit(vec![rooms_message(true, None, vec![good, bad_room("!b:x")]), marker("one")]);
    let got = collect(&rig, &mut source, "the words", |u| u.iter().any(|u| matches!(u, ChatUpdate::Error(m) if m == "one")) && told_not_whole(u) >= 1);
    assert_eq!(told_not_whole(&got), 1);
    assert!(!got.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))), "{got:?}");
}

// spec: EXT-309
#[test]
fn ext_309_a_room_message_that_finds_the_queue_full_is_told() {
    // take out the `self.lose_rooms(rooms_of)` after `queue.len() >= MAX_INCOMING` in `Host::on_message`
    let (rig, mut source) = rig_with_old_list("rooms-queue-full");
    // more notices than the host keeps waiting, with nobody draining: the room message after them finds the queue full
    // (in batches, so that no request of the test is longer than one line)
    for _ in 0..5 {
        rig.emit((0..2_000).map(|_| marker("f")).collect());
    }
    rig.emit(vec![marker("f"), rooms_message(true, None, vec![shale_source_protocol::ChatRoom::new("m1", "!a:x", "A", None, 0, shale_source_protocol::ChatRoomSummary::default())])]);
    let got = collect(&rig, &mut source, "the words", |u| told_not_whole(u) >= 1);
    assert_eq!(told_not_whole(&got), 1);
    assert!(!got.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))), "the list that was dropped is not shown");
}

// spec: EXT-309
#[test]
fn ext_309_a_dropped_room_message_of_an_unknown_account_is_not_remembered_and_a_dropped_message_that_is_no_room_list_tells_nothing() {
    // take out the `filter(|a| accounts.contains(*a))` in `rooms_account` for the first check, the `n.method != CHAT_ROOMS` test for the second
    let rig = Rig::new("rooms-dropped-unknown");
    rig.host.allow_account("m1");
    let stranger = (shale_source_protocol::CHAT_ROOMS, json!({"account": "stranger", "reset": true, "rooms": [], "part": {"index": 0, "of": 1}}));
    let no_account = (shale_source_protocol::CHAT_ROOMS, json!({"reset": true, "rooms": 5}));
    let not_rooms = (CHAT_UPDATE, json!({"account": "m1", "notice": {"notice": "error"}}));
    rig.emit(vec![stranger, no_account, not_rooms]);
    assert!(rig.host.take_dropped_rooms().is_empty());
    // a known account is remembered, once, and taken once
    rig.emit(vec![rooms_message(true, None, vec![bad_room("!b:x")])]);
    assert_eq!(rig.host.take_dropped_rooms(), ["m1".to_string()].into_iter().collect::<HashSet<_>>());
    assert!(rig.host.take_dropped_rooms().is_empty());
}

// spec: EXT-165
#[test]
fn ext_165_the_notices_of_the_add_on_reach_the_window_and_an_unknown_one_does_not_stop_the_rest() {
    let rig = Rig::new("notices");
    let mut source = rig.source("m1");
    let notice = |n: Value| (CHAT_UPDATE, json!({"account": "m1", "notice": n}));
    rig.emit(vec![
        notice(json!({"notice": "from_the_future", "x": 1})),
        notice(serde_json::to_value(ChatNotice::Queued { room: "!r:x".into() }).unwrap()),
        notice(serde_json::to_value(ChatNotice::Error { message: "boom".into() }).unwrap()),
        notice(json!({"notice": "account", "info": {"display_name": "Ada", "sync": {"state": "syncing"}, "trust": "verified", "backup": "on"}})),
        notice(serde_json::to_value(ChatNotice::Trust { update: shale_source_protocol::ChatTrustUpdate::Backup { backup: shale_source_protocol::ChatBackup::Busy } }).unwrap()),
    ]);
    let got = collect(&rig, &mut source, "the notices", |u| u.iter().any(|u| matches!(u, ChatUpdate::Error(_))) && u.iter().filter(|u| matches!(u, ChatUpdate::Account(_))).count() >= 2);
    assert!(got.contains(&ChatUpdate::Queued { room: "!r:x".into() }) && got.contains(&ChatUpdate::Error("boom".into())));
    let accounts: Vec<&crate::chat::AccountInfo> = got.iter().filter_map(|u| if let ChatUpdate::Account(a) = u { Some(a) } else { None }).collect();
    assert!(accounts.iter().any(|a| a.display_name == "Ada" && a.sync == SyncState::Syncing && a.backup == crate::chat::trust::BackupStatus::On));
    assert!(accounts.iter().any(|a| a.backup == crate::chat::trust::BackupStatus::Busy && a.display_name == "Ada"), "the key backup changes only that part of the state");
}

// spec: EXT-170
#[test]
fn ext_170_a_flood_that_overflowed_the_inbox_makes_the_source_ask_for_its_timelines_again() {
    let rig = Rig::new("overflow");
    let (mut source, _state) = open_room(&rig, "m1");
    assert_eq!(rig.fake.requests(CHAT_OPEN).len(), 1);
    for _ in 0..MAX_WAITING + 1 {
        rig.inbox.push(Inbound::Notice(ChatNotification { account: "m1".into(), notice: ChatNotice::Queued { room: "!r:x".into() }, connection: None, send_id: None }));
    }
    let got = collect(&rig, &mut source, "the flood", |u| u.iter().filter(|u| matches!(u, ChatUpdate::Queued { .. })).count() == MAX_WAITING);
    assert_eq!(got.len(), MAX_WAITING, "what fitted was told, once each");
    wait_for("the second chat/open", || {
        rig.pump();
        source.poll();
        rig.fake.requests(CHAT_OPEN).len() == 2
    });
}

// ---------------------------------------------------------------- timelines

// spec: EXT-164, EXT-161, EXT-170
#[test]
fn ext_164_a_room_opens_with_its_first_batch_and_a_page_of_the_history_is_a_prepend() {
    let rig = Rig::new("timeline");
    let (mut source, mut state) = open_room(&rig, "m1");
    assert_eq!(ids_of(&state), ["|", "$1", "$2"], "the host made the day divider");
    assert_eq!(source.timeline_ids(), [room()]);
    source.command(ChatCommand::Paginate(room()));
    let got = collect(&rig, &mut source, "the page", |u| u.iter().any(|u| matches!(u, ChatUpdate::Pagination { state: Pagination::Done, .. })) && u.iter().any(|u| matches!(u, ChatUpdate::Timeline { .. })));
    apply(&mut state, &got, &room());
    assert_eq!(ids_of(&state), ["|", "$o1", "$o2", "|", "$1", "$2"]);
    assert_eq!(state.prepends, 1, "the view keeps its scroll");
    assert_eq!(rig.fake.requests(CHAT_PAGINATE).len(), 1);
}

// spec: EXT-164, EXT-170
#[test]
fn ext_164_a_batch_for_a_timeline_that_was_closed_or_never_opened_is_dropped() {
    let rig = Rig::new("closed");
    let (mut source, _state) = open_room(&rig, "m1");
    source.command(ChatCommand::CloseTimeline(room()));
    wait_for("chat/close", || {
        rig.pump();
        source.poll();
        rig.fake.requests(CHAT_CLOSE).len() == 1
    });
    assert!(source.timeline_ids().is_empty());
    let mut other = shale_source_protocol::TimelineBuilder::new("m1", &shale_source_protocol::ChatTimeline::room("!zzz:x"));
    other.reset(&first_events());
    rig.emit(vec![(methods::CHANGES, serde_json::to_value(other.finish()).unwrap())]);
    rig.emit_rooms("m1", true, &[("!a:x", "After")]);
    let got = collect(&rig, &mut source, "the rooms after the batch", |u| u.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))));
    assert!(!got.iter().any(|u| matches!(u, ChatUpdate::Timeline { .. })), "{got:?}");
}

// spec: EXT-164, EXT-165, EXT-170
#[test]
fn ext_164_a_sent_message_is_a_local_echo_that_gets_its_event_id_in_place() {
    let rig = Rig::new("send");
    let (mut source, mut state) = open_room(&rig, "m1");
    source.command(ChatCommand::Send { room: "!r:x".into(), message: outgoing("hello there") });
    let mut all = Vec::new();
    wait_for("the message to get its event id", || {
        rig.pump();
        let got = source.poll();
        apply(&mut state, &got, &room());
        all.extend(got);
        state.event("$sent-1").is_some()
    });
    // both were put into the window's list, one after the other: the echo, then the event with its id in the echo's place
    let mentions = |id: &str| all.iter().any(|u| matches!(u, ChatUpdate::Timeline { diffs, .. } if diffs.iter().any(|d| diff_mentions(d, id))));
    assert!(mentions("txn-1") && mentions("$sent-1"));
    assert_eq!(ids_of(&state), ["|", "$1", "$2", "$sent-1"], "the event id is where the echo was, and the echo is gone");
    assert!(state.event("txn-1").is_none() && state.event("$sent-1").is_some_and(|e| e.send.is_none()));
    assert!(all.contains(&ChatUpdate::Queued { room: "!r:x".into() }), "the send queue took it");
    assert!(matches!(&rig.fake.commands()[..], [ChatCmd::Send { room, message }] if room == "!r:x" && message.body == "hello there"));
}

// spec: EXT-165
#[test]
fn ext_165_a_message_the_add_on_refuses_goes_back_to_its_box_with_the_reason() {
    let rig = Rig::new("refuse");
    let mut source = rig.source("m1");
    let text = Outgoing { body: "refuse".into(), html: Some("<b>refuse</b>".into()) };
    source.command(ChatCommand::Send { room: "!r:x".into(), message: text.clone() });
    let got = collect(&rig, &mut source, "the refusal", |u| u.iter().any(|u| matches!(u, ChatUpdate::NotSent { .. })));
    assert!(got.contains(&ChatUpdate::NotSent { room: "!r:x".into(), message: text, why: "the server said no".into() }), "{got:?}");
}

/// The failure of a message that the add-on did not answer for, with the wrappers it comes in: bare (the stop was not seen yet) or from a connection that is over.
fn unanswered_failure(u: &ChatUpdate) -> Option<&ChatUpdate> {
    let inner = match u {
        ChatUpdate::Earlier(e) => &**e,
        u => u,
    };
    match inner {
        ChatUpdate::Unanswered(e) => Some(&**e),
        _ => None,
    }
}

/// A request the link was given, with the sender of its answer.
type Asked = (String, std::sync::mpsc::Sender<Result<Value, shale_source_protocol::framing::RpcError>>);

/// A link the test drives: the requests it was given (each with its answer's sender), and the status and the start number it shows.
struct ScriptLink {
    asked: Mutex<Vec<Asked>>,
    status: Mutex<crate::extension::host::Status>,
    generation: std::sync::atomic::AtomicU64,
    /// the params of every request, in order
    params: Mutex<Vec<(String, Value)>>,
    /// the add-on agreed on `chat-stored` (EXT-414)
    stored: bool,
}

impl ScriptLink {
    fn new() -> Arc<ScriptLink> {
        Arc::new(ScriptLink { asked: Mutex::default(), status: Mutex::new(crate::extension::host::Status::Running), generation: std::sync::atomic::AtomicU64::new(1), params: Mutex::default(), stored: false })
    }

    /// The same for an add-on that agreed on `chat-stored`.
    fn with_stored() -> Arc<ScriptLink> {
        Arc::new(ScriptLink { asked: Mutex::default(), status: Mutex::new(crate::extension::host::Status::Running), generation: std::sync::atomic::AtomicU64::new(1), params: Mutex::default(), stored: true })
    }

    /// How many requests of this method were made.
    fn count(&self, method: &str) -> usize {
        self.asked.lock().unwrap().iter().filter(|(m, _)| m == method).count()
    }

    /// The params of the last request of this method.
    fn last_params(&self, method: &str) -> Value {
        self.params.lock().unwrap().iter().rev().find(|(m, _)| m == method).map(|(_, p)| p.clone()).expect("a request of that method")
    }

    /// Answers the request that waits at place `at` (counted from the last of method `method`).
    fn answer(&self, method: &str, result: Result<Value, shale_source_protocol::framing::RpcError>) {
        let asked = self.asked.lock().unwrap();
        let (_, reply) = asked.iter().rev().find(|(m, _)| m == method).expect("a request of that method");
        let _ = reply.send(result);
    }

    /// The add-on stops: the status and the number of starts change, as the host's do.
    fn stop(&self) {
        *self.status.lock().unwrap() = crate::extension::host::Status::Stopped;
        self.generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

impl super::source::ChatLink for ScriptLink {
    fn request(&self, method: &str, params: Value) -> crate::extension::host::Pending {
        let (reply, pending) = crate::extension::host::Pending::channel();
        self.params.lock().unwrap().push((method.to_string(), params));
        self.asked.lock().unwrap().push((method.to_string(), reply));
        pending
    }
    fn start(&self) {}
    fn status(&self) -> crate::extension::host::Status {
        self.status.lock().unwrap().clone()
    }
    fn restart(&self) {}
    fn generation(&self) -> u64 {
        self.generation.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn support(&self) -> shale_source_protocol::ChatSupport {
        shale_source_protocol::ChatSupport { stored: self.stored, ..Default::default() }
    }
    fn allow_account(&self, _id: &str) {}
}

/// A source over `link` whose account is open (answered).
fn open_source(rig: &Rig, link: &Arc<ScriptLink>) -> crate::extension::chat::source::ProtocolChatSource {
    let mut source = crate::extension::chat::source::ProtocolChatSource::new(super::source::SourceEnv { link: link.clone(), ..rig.env() }, Rig::entry("m1"), None);
    source.poll();
    link.answer(ACCOUNT_OPEN, Ok(json!({})));
    source.poll();
    assert!(source.is_open());
    source
}

const AN_ID: &str = "0123456789abcdef0123456789abcdef";

// spec: EXT-414
#[test]
fn ext_414_the_id_goes_only_to_an_add_on_with_chat_stored_and_comes_back_innermost_inside_unanswered() {
    // To fail: send the ID without checking `support().stored` in `send_command`, or wrap `Identified` outside `Unanswered` in `failed`.
    let rig = Rig::new("send-id");
    let lost = || shale_source_protocol::framing::RpcError::new(shale_source_protocol::framing::ANSWER_MISSING, "the add-on stopped before it answered");
    let link = ScriptLink::new();
    let mut source = open_source(&rig, &link);
    source.command_with_id(ChatCommand::Send { room: "!r:x".into(), message: outgoing("old add-on") }, AN_ID.into());
    assert!(link.last_params(CHAT_COMMAND).get("send_id").is_none(), "an add-on without the feature is never sent the ID");
    link.answer(CHAT_COMMAND, Err(lost()));
    assert!(source.poll().iter().any(|u| matches!(u, ChatUpdate::Unanswered(e) if matches!(&**e, ChatUpdate::NotSent { .. }))), "and what comes back is as after #1541");
    let link = ScriptLink::with_stored();
    let mut source = open_source(&rig, &link);
    source.command_with_id(ChatCommand::Send { room: "!r:x".into(), message: outgoing("new add-on") }, AN_ID.into());
    assert_eq!(link.last_params(CHAT_COMMAND)["send_id"], json!(AN_ID));
    link.answer(CHAT_COMMAND, Err(lost()));
    let got = source.poll();
    let opened = got.into_iter().find(|u| matches!(u, ChatUpdate::Unanswered(_))).expect("unanswered").open_outcome();
    assert_eq!((opened.unanswered, opened.send_id.as_deref(), matches!(opened.update, ChatUpdate::NotSent { .. })), (true, Some(AN_ID), true));
    // a notice that comes back with the ID is told with it, and one without none
    rig.inbox.push(Inbound::Notice(ChatNotification { account: "m1".into(), notice: ChatNotice::Queued { room: "!r:x".into() }, connection: Some(source.connection()), send_id: Some(AN_ID.into()) }));
    let got = source.poll();
    assert!(got.iter().any(|u| matches!(u, ChatUpdate::Identified { send_id, .. } if send_id == AN_ID)), "{got:?}");
}

// spec: EXT-414
#[test]
fn ext_414_a_question_is_not_now_before_the_account_is_open_never_when_open_without_the_feature_and_one_at_a_time_with_it() {
    // To fail: say `Never` before `opened`, or send a second `chat/stored` while one is out, or believe an ID that was not asked.
    let rig = Rig::new("stored-question");
    let ask = |ids: &[&str]| ChatCommand::StoredIds { ask: ids.iter().map(|s| s.to_string()).collect(), forget: vec![] };
    let answers = |got: Vec<ChatUpdate>| got.into_iter().filter_map(|u| if let ChatUpdate::StoredIds { answer, .. } = u { Some(answer) } else { None }).collect::<Vec<_>>();
    // not open yet: not now
    let link = ScriptLink::with_stored();
    let mut source = crate::extension::chat::source::ProtocolChatSource::new(super::source::SourceEnv { link: link.clone(), ..rig.env() }, Rig::entry("m1"), None);
    source.command(ask(&[AN_ID]));
    assert_eq!(answers(source.poll()), [StoredAnswer::NotNow]);
    // open, and the add-on has no `chat-stored`: never, and no request goes out
    let link = ScriptLink::new();
    let mut source = open_source(&rig, &link);
    source.command(ask(&[AN_ID]));
    assert_eq!((answers(source.poll()), link.count(shale_source_protocol::CHAT_STORED)), (vec![StoredAnswer::Never], 0));
    // open with the feature: one request at a time, only what was asked is believed, an error is not now
    let link = ScriptLink::with_stored();
    let mut source = open_source(&rig, &link);
    let other = "f".repeat(32);
    source.command(ask(&[AN_ID]));
    source.command(ask(&[other.as_str()]));
    source.poll();
    assert_eq!(link.count(shale_source_protocol::CHAT_STORED), 1, "the second waits for the first");
    link.answer(shale_source_protocol::CHAT_STORED, Ok(json!({"stored": [AN_ID, other]})));
    let got = answers(source.poll());
    assert_eq!(got, [StoredAnswer::Stored(vec![AN_ID.to_string()])], "an ID that was not asked is not believed");
    assert_eq!(link.count(shale_source_protocol::CHAT_STORED), 2, "now the second goes");
    link.answer(shale_source_protocol::CHAT_STORED, Err(shale_source_protocol::framing::RpcError::new(shale_source_protocol::framing::INTERNAL_ERROR, "the store cannot be read")));
    assert_eq!(answers(source.poll()), [StoredAnswer::NotNow]);
    // the add-on stopped: not open any more, so "not now" again and nothing is sent
    link.stop();
    source.poll();
    source.command(ask(&[AN_ID]));
    assert_eq!((answers(source.poll()), link.count(shale_source_protocol::CHAT_STORED)), (vec![StoredAnswer::NotNow], 2));
}

/// A source over `link` whose account is open (answered) and whose room has one message given to it, not answered yet.
fn source_with_a_message_in_flight(rig: &Rig, link: &Arc<ScriptLink>) -> crate::extension::chat::source::ProtocolChatSource {
    let mut source = crate::extension::chat::source::ProtocolChatSource::new(super::source::SourceEnv { link: link.clone(), ..rig.env() }, Rig::entry("m1"), None);
    source.poll();
    link.answer(ACCOUNT_OPEN, Ok(json!({})));
    source.poll();
    assert!(source.is_open());
    source.command(ChatCommand::Send { room: "!r:x".into(), message: outgoing("in flight") });
    source
}

// spec: EXT-325, #1541
#[test]
fn ext_325_a_command_with_no_answer_is_unanswered_whether_the_stop_is_seen_before_or_after_and_a_refusal_is_bare() {
    // To fail: take the `Fate::Unanswered` test out of `ProtocolChatSource::failed` (it wraps nothing), or compare the code with another one in `answer`.
    let rig = Rig::new("unanswered-order");
    let lost = || shale_source_protocol::framing::RpcError::new(shale_source_protocol::framing::ANSWER_MISSING, "the add-on stopped before it answered");
    let not_sent = |u: &ChatUpdate| matches!(u, ChatUpdate::NotSent { message, .. } if message.body == "in flight");
    // the stop is not seen yet when the failure is: the connection is live and the failure is its own
    let link = ScriptLink::new();
    let mut source = source_with_a_message_in_flight(&rig, &link);
    link.answer(CHAT_COMMAND, Err(lost()));
    let got = source.poll();
    assert!(got.iter().any(|u| matches!(u, ChatUpdate::Unanswered(e) if not_sent(e))), "bare Unanswered: {got:?}");
    assert!(!got.iter().any(|u| matches!(u, ChatUpdate::ConnectionOver { .. })));
    link.stop();
    let got = source.poll();
    assert!(got.iter().any(|u| matches!(u, ChatUpdate::ConnectionOver { held_messages: 0, held_files: 0 })), "{got:?}");
    // the stop is seen first (`watch` runs before the flights are settled): the failure belongs to a connection that is over
    let link = ScriptLink::new();
    let mut source = source_with_a_message_in_flight(&rig, &link);
    link.answer(CHAT_COMMAND, Err(lost()));
    link.stop();
    let got = source.poll();
    let over = got.iter().position(|u| matches!(u, ChatUpdate::ConnectionOver { .. }));
    let failed = got.iter().position(|u| matches!(u, ChatUpdate::Earlier(e) if matches!(&**e, ChatUpdate::Unanswered(i) if not_sent(i))));
    assert!(over.is_some() && failed.is_some() && over < failed, "ConnectionOver first, then Earlier(Unanswered(..)): {got:?}");
    assert!(got.iter().all(|u| unanswered_failure(u).is_none_or(not_sent)));
    // the add-on refused: certain, bare, nothing wrapped
    let link = ScriptLink::new();
    let mut source = source_with_a_message_in_flight(&rig, &link);
    // To fail: wrap every failure in `Unanswered`.
    link.answer(CHAT_COMMAND, Err(shale_source_protocol::framing::RpcError::new(-32000, "the server said no")));
    let got = source.poll();
    assert!(got.iter().any(not_sent) && !got.iter().any(|u| matches!(u, ChatUpdate::Unanswered(_) | ChatUpdate::Earlier(_))), "{got:?}");
}

/// A notice of the add-on that tells the outcome of a command of the connection `connection`, put into the inbox as the host's pump does.
fn push_outcome(rig: &Rig, account: &str, notice: ChatNotice, connection: Option<u64>) {
    rig.inbox.push(Inbound::Notice(ChatNotification { account: account.into(), notice, connection, send_id: None }));
}

fn earlier_queued() -> ChatUpdate {
    ChatUpdate::Earlier(Box::new(ChatUpdate::Queued { room: "!r:x".into() }))
}

fn queued() -> ChatUpdate {
    ChatUpdate::Queued { room: "!r:x".into() }
}

/// A source of `account` whose account is open at the add-on: it has taken its number.
fn opened(rig: &Rig, account: &str) -> crate::extension::chat::source::ProtocolChatSource {
    let mut source = rig.source(account);
    wait_for("the account to be open", || {
        rig.pump();
        source.poll();
        source.is_open()
    });
    source
}

// spec: EXT-308, CHAT-565, #1532
#[test]
fn ext_308_a_late_outcome_of_an_older_connection_is_earlier_before_between_and_after_the_confirmation_of_a_new_message() {
    // To fail: make `ProtocolChatSource::is_late` return false, or let `ChatInbox::is_late` compare with another number than the source's own.
    let rig = Rig::new("late-outcome");
    let old = opened(&rig, "m1");
    let old_number = old.connection();
    drop(old);
    let mut source = rig.source("m1");
    // (i) before the new connection is opened: it has no number yet
    push_outcome(&rig, "m1", ChatNotice::Queued { room: "!r:x".into() }, Some(old_number));
    let first = collect(&rig, &mut source, "the late notice before the open", |u| u.contains(&earlier_queued()));
    assert!(!first.contains(&queued()), "not the new connection's confirmation: {first:?}");
    wait_for("the account to be open", || {
        rig.pump();
        source.poll();
        source.is_open()
    });
    assert_ne!(source.connection(), old_number, "each connection has a number of its own");
    // (ii) between the open and the confirmation of the new message: the late notice is in the inbox before the message goes out
    push_outcome(&rig, "m1", ChatNotice::Queued { room: "!r:x".into() }, Some(old_number));
    source.command(ChatCommand::Send { room: "!r:x".into(), message: outgoing("new message") });
    let mut seen = Vec::new();
    wait_for("the own confirmation", || {
        rig.pump();
        seen.extend(source.poll());
        seen.contains(&queued())
    });
    let at = |u: &ChatUpdate| seen.iter().position(|x| x == u);
    assert!(at(&earlier_queued()).is_some_and(|e| e < at(&queued()).unwrap_or(0)), "the late one came first and is not the confirmation: {seen:?}");
    // (iii) after the new message was confirmed
    push_outcome(&rig, "m1", ChatNotice::Queued { room: "!r:x".into() }, Some(old_number));
    let after = collect(&rig, &mut source, "the late notice after the confirmation", |u| u.contains(&earlier_queued()));
    assert!(!after.contains(&queued()), "{after:?}");
    assert_eq!(rig.fake.connections(), [Some(source.connection())], "the message carried the number of its own connection");
    // a number that was never given out is in doubt too
    push_outcome(&rig, "m1", ChatNotice::Queued { room: "!r:x".into() }, Some(987_654));
    let unknown = collect(&rig, &mut source, "the notice of an unknown number", |u| u.contains(&earlier_queued()));
    assert!(!unknown.contains(&queued()), "{unknown:?}");
}

// spec: EXT-308, CHAT-565, #1532
#[test]
fn ext_308_an_add_on_that_returns_no_number_counts_for_one_connection_and_not_after_a_second_or_the_end_of_the_first() {
    // To fail: let `ChatInbox::is_late` answer `false` for `None` (the second connection's notice is taken for its own), or `true` (the one live connection's is not).
    let rig = Rig::with("no-number", |f| f.without_connection_number());
    let mut one = rig.source("m1");
    one.command(ChatCommand::Send { room: "!r:x".into(), message: outgoing("first") });
    let got = collect(&rig, &mut one, "the confirmation", |u| u.iter().any(|u| matches!(u, ChatUpdate::Queued { .. })));
    assert!(got.contains(&queued()), "one live connection, no number: its own, as before: {got:?}");
    drop(one);
    let mut two = rig.source("m1");
    two.command(ChatCommand::Send { room: "!r:x".into(), message: outgoing("second") });
    let got = collect(&rig, &mut two, "the notice", |u| u.iter().any(|u| matches!(u, ChatUpdate::Earlier(_))));
    assert!(!got.iter().any(|u| matches!(u, ChatUpdate::Queued { .. })), "after a swap a notice with no number confirms nothing: {got:?}");
    assert_eq!(rig.fake.connections().len(), 2, "both messages went out, each with a number the add-on ignored");
}

// spec: EXT-308, CHAT-565, #1532
#[test]
fn ext_308_a_restart_of_the_add_on_is_a_new_number_and_tells_once_that_the_connection_is_over() {
    // To fail: do not call `connection_over` in `went_down`, or take no new number in `open_account`.
    let rig = Rig::new("restart-number");
    let mut source = opened(&rig, "m1");
    let first = source.connection();
    *rig.fake.die_on.lock().unwrap() = Some(CHAT_COMMAND.to_string());
    source.command(ChatCommand::Send { room: "!r:x".into(), message: outgoing("lost?") });
    let mut all = Vec::new();
    wait_for("the helper to run again with the account open", || {
        rig.pump();
        all.extend(source.poll());
        rig.fake.runs.load(std::sync::atomic::Ordering::SeqCst) == 2 && source.is_open()
    });
    assert_ne!(source.connection(), first, "a number is used once");
    let over: Vec<&ChatUpdate> = all.iter().filter(|u| matches!(u, ChatUpdate::ConnectionOver { .. })).collect();
    assert_eq!(over, [&ChatUpdate::ConnectionOver { held_messages: 0, held_files: 0 }], "once, with nothing held: {all:?}");
    // the command that failed belongs to the old number: it is told as an earlier one, after the end of the connection
    let at = |f: &dyn Fn(&ChatUpdate) -> bool| all.iter().position(f);
    // (the stop may be seen before or after the failure of the command: `ChatUpdate::Unanswered` bare, or inside `Earlier`)
    let failed = at(&|u| matches!(unanswered_failure(u), Some(ChatUpdate::NotSent { message, .. }) if message.body == "lost?"));
    assert!(failed.is_some(), "the add-on died without an answer: in doubt, never plainly not sent: {all:?}");
    // a connection after it has its own number again
    let second = source.connection();
    source.command(ChatCommand::Send { room: "!r:x".into(), message: outgoing("again") });
    let got = collect(&rig, &mut source, "the confirmation of the new connection", |u| u.contains(&queued()));
    assert!(!got.iter().any(|u| matches!(u, ChatUpdate::ConnectionOver { .. })));
    assert_eq!(rig.fake.connections().last(), Some(&Some(second)));
}

// spec: EXT-308, CHAT-565, #1532
#[test]
fn ext_308_after_a_restart_of_an_add_on_that_returns_no_number_nothing_confirms() {
    // To fail: let `ChatInbox::is_late` ignore `live` for `None` (the first connection that is over keeps counting a notice without a number).
    let rig = Rig::with("no-number-restart", |f| f.without_connection_number());
    let mut source = opened(&rig, "m1");
    *rig.fake.die_on.lock().unwrap() = Some(CHAT_COMMAND.to_string());
    source.command(ChatCommand::Send { room: "!r:x".into(), message: outgoing("lost?") });
    wait_for("the helper to run again with the account open", || {
        rig.pump();
        source.poll();
        rig.fake.runs.load(std::sync::atomic::Ordering::SeqCst) == 2 && source.is_open()
    });
    source.command(ChatCommand::Send { room: "!r:x".into(), message: outgoing("after") });
    let got = collect(&rig, &mut source, "the notice", |u| u.iter().any(|u| matches!(u, ChatUpdate::Earlier(e) if matches!(&**e, ChatUpdate::Queued { .. }))));
    assert!(!got.contains(&queued()), "a notice with no number, from the second connection on, is in doubt: {got:?}");
}

// spec: EXT-308, EXT-170, #1532
#[test]
fn ext_308_only_the_outcome_of_a_message_an_edit_or_a_file_is_told_as_earlier_any_other_failure_is_bare() {
    // To fail: wrap every failure in `Earlier` in `ProtocolChatSource::refused` (drop the `!is_outcome(&failed)` test): the window ignores what is inside, and a deletion
    // stays "being deleted" for ever and a media read is never answered.
    let rig = Rig::new("bare-failures");
    let mut source = opened(&rig, "m1");
    *rig.fake.die_on.lock().unwrap() = Some(CHAT_COMMAND.to_string());
    source.command(ChatCommand::Delete { room: "!r:x".into(), item: "$1".into(), reason: None });
    let got = collect(&rig, &mut source, "the failure of the deletion", |u| u.iter().any(|u| matches!(u, ChatUpdate::DeleteFailed { .. } | ChatUpdate::Earlier(_))));
    assert!(got.iter().any(|u| matches!(u, ChatUpdate::DeleteFailed { item, .. } if item == "$1")) && !got.iter().any(|u| matches!(u, ChatUpdate::Earlier(_))), "{got:?}");
    wait_for("the helper to run again with the account open", || {
        rig.pump();
        source.poll();
        rig.fake.runs.load(std::sync::atomic::Ordering::SeqCst) == 2 && source.is_open()
    });
    *rig.fake.die_on.lock().unwrap() = Some(shale_source_protocol::CHAT_FETCH_MEDIA.to_string());
    source.command(ChatCommand::FetchMedia(MediaKey("mxc://x/a".into())));
    let got = collect(&rig, &mut source, "the failure of the read", |u| u.iter().any(|u| matches!(u, ChatUpdate::Media { .. } | ChatUpdate::Earlier(_))));
    assert!(got.iter().any(|u| matches!(u, ChatUpdate::Media { result: Err(_), .. })) && !got.iter().any(|u| matches!(u, ChatUpdate::Earlier(_))), "{got:?}");
}

// spec: EXT-308, EXT-167, #1532
#[test]
fn ext_308_an_upload_that_the_add_on_died_on_is_refused_as_an_earlier_one_and_its_blob_goes() {
    // To fail: take the `drop_upload` out of `ProtocolChatSource::refused` (the blob stays in the spool until the source is dropped).
    let rig = Rig::new("lost-upload");
    let mut source = opened(&rig, "m1");
    *rig.fake.die_on.lock().unwrap() = Some(CHAT_COMMAND.to_string());
    source.command(ChatCommand::SendFile { room: "!r:x".into(), file: crate::chat::FileOut { name: "a.png".into(), mime: "image/png".into(), bytes: Arc::new(vec![1, 2, 3]) } });
    let got = collect(&rig, &mut source, "the failure of the upload", |u| u.iter().any(|u| matches!(unanswered_failure(u), Some(ChatUpdate::FileNotSent { .. }))));
    assert!(!got.iter().any(|u| matches!(u, ChatUpdate::FileNotSent { .. })), "in doubt, never plainly not sent: {got:?}");
    wait_for("the blob to be dropped", || {
        rig.pump();
        source.poll();
        rig.spool.size() == 0 && source.uploads_waiting() == 0
    });
}

// spec: EXT-308, CHAT-565, #1532
#[test]
fn ext_308_a_notice_with_the_number_of_a_connection_that_is_over_is_earlier() {
    // To fail: drop the `live &&` of the `Some` arm of `ChatInbox::is_late`.
    let rig = Rig::new("over-number");
    let mut source = opened(&rig, "m1");
    rig.inbox.over("m1");
    push_outcome(&rig, "m1", ChatNotice::Queued { room: "!r:x".into() }, Some(source.connection()));
    let got = collect(&rig, &mut source, "the notice", |u| u.contains(&earlier_queued()));
    assert!(!got.contains(&queued()), "{got:?}");
}

// spec: EXT-308, CHAT-565, #1532
#[test]
fn ext_308_a_late_notice_with_no_number_is_not_the_own_of_a_new_source_that_is_not_open_yet() {
    // To fail: drop the `== Some(&current)` of the `None` rule in `ChatInbox::is_late`. (The first poll of the new source may already open it, which makes a second
    // connection; then the notice is late anyway, so this cannot fail by itself, it only misses the bug.)
    let rig = Rig::with("late-none-new", |f| f.without_connection_number());
    let old = opened(&rig, "m1");
    drop(old);
    push_outcome(&rig, "m1", ChatNotice::Queued { room: "!r:x".into() }, None);
    let mut source = rig.source("m1");
    source.command(ChatCommand::Send { room: "!r:x".into(), message: outgoing("held") });
    let mut all = source.poll();
    all.extend(collect(&rig, &mut source, "the late notice", |u| u.contains(&earlier_queued())));
    assert!(!all.contains(&queued()), "the held message is not confirmed by a notice of the old connection (the add-on returns no number): {all:?}");
}

// spec: EXT-308, EXT-170, #1532
#[test]
fn ext_308_a_command_that_was_held_for_the_open_is_sent_with_the_new_number_and_its_confirmation_is_its_own() {
    // To fail: let `ChatInbox::is_late` or `ProtocolChatSource::command` number a held command with the number of the connection that was over.
    let rig = Rig::new("held-number");
    let mut source = rig.source("m1");
    source.command(ChatCommand::Send { room: "!r:x".into(), message: outgoing("early") });
    let got = collect(&rig, &mut source, "its confirmation", |u| u.contains(&queued()));
    assert!(!got.iter().any(|u| matches!(u, ChatUpdate::Earlier(_) | ChatUpdate::ConnectionOver { .. })), "{got:?}");
    assert_eq!(rig.fake.connections(), [Some(source.connection())]);
}

// spec: EXT-308, EXT-167, #1532
#[test]
fn ext_308_a_late_file_notice_of_an_older_connection_does_not_touch_the_uploads_of_this_one() {
    // To fail: call `upload_done` for the updates of a late notice in `take_inbox` (the `is_late` branch).
    let rig = Rig::new("late-file");
    let old = opened(&rig, "m1");
    let old_number = old.connection();
    drop(old);
    let mut source = opened(&rig, "m1");
    let room = || "!r:x".to_string();
    push_outcome(&rig, "m1", ChatNotice::FileQueued { room: room(), name: "photo.png".into() }, Some(old_number));
    push_outcome(&rig, "m1", ChatNotice::FileNotSent { room: room(), name: "photo.png".into(), why: "too big".into() }, Some(old_number));
    let got = collect(&rig, &mut source, "the late file notices", |u| u.iter().filter(|u| matches!(u, ChatUpdate::Earlier(_))).count() == 2);
    assert!(!got.iter().any(|u| matches!(u, ChatUpdate::FileQueued { .. } | ChatUpdate::FileNotSent { .. })), "{got:?}");
    assert_eq!(source.early_waiting(), 0, "nothing waits to drop the blob of a coming upload of the same name");
    // the upload of the same name that comes now is kept until the add-on has it, and then dropped as always
    let bytes: Vec<u8> = (0..300u32).map(|i| (i % 251) as u8).collect();
    source.command(ChatCommand::SendFile { room: room(), file: crate::chat::FileOut { name: "photo.png".into(), mime: "image/png".into(), bytes: Arc::new(bytes.clone()) } });
    let got = collect(&rig, &mut source, "its own confirmation", |u| u.iter().any(|u| matches!(u, ChatUpdate::FileQueued { .. })));
    assert!(got.contains(&ChatUpdate::FileQueued { room: room(), name: "photo.png".into() }));
    assert_eq!(*rig.fake.uploads.lock().unwrap(), [("photo.png".to_string(), bytes)]);
}

// spec: EXT-165, EXT-170
#[test]
fn ext_165_a_command_that_does_not_pass_its_checks_is_not_sent_and_comes_back_as_a_failure() {
    let rig = Rig::new("toolong");
    let mut source = rig.source("m1");
    let long = "x".repeat(shale_source_protocol::MAX_CHAT_TEXT + 1);
    source.command(ChatCommand::Send { room: "!r:x".into(), message: outgoing(&long) });
    let got = collect(&rig, &mut source, "the failure", |u| u.iter().any(|u| matches!(u, ChatUpdate::NotSent { .. })));
    assert!(matches!(&got[..], [.., ChatUpdate::NotSent { why, .. }] if why.contains("chat.outgoing.body")), "{got:?}");
    assert!(rig.fake.commands().is_empty(), "nothing went to the add-on");
}

// spec: EXT-165, EXT-170
#[test]
fn ext_165_every_other_command_of_the_window_reaches_the_add_on_as_its_typed_command_and_in_order() {
    let rig = Rig::new("commands");
    let (mut source, _state) = open_room(&rig, "m1");
    let cmds = vec![
        ChatCommand::Edit { timeline: room(), item: "$1".into(), message: outgoing("edited") },
        ChatCommand::Reply { timeline: room(), to: "$2".into(), message: outgoing("reply") },
        ChatCommand::SendThread { room: "!r:x".into(), root: "$1".into(), message: outgoing("in thread") },
        ChatCommand::Delete { room: "!r:x".into(), item: "$1".into(), reason: Some("typo".into()) },
        ChatCommand::React { timeline: room(), item: "$2".into(), key: "👍".into() },
        ChatCommand::Cancel { room: "!r:x".into(), item: "txn-9".into() },
        ChatCommand::Retry { room: "!r:x".into(), item: "txn-9".into() },
        ChatCommand::RetryChange { timeline: room(), item: "$1".into(), kind: crate::chat::ChangeKind::Edit },
        ChatCommand::DiscardChange { timeline: room(), item: "$1".into(), kind: crate::chat::ChangeKind::Delete },
        ChatCommand::Typing { room: "!r:x".into(), on: true },
        ChatCommand::MarkRead { room: "!r:x".into(), public: true },
        ChatCommand::SetNotifyMode { room: "!r:x".into(), mode: crate::chat::notify::NotifyMode::Mentions },
        ChatCommand::SetFavourite { room: "!r:x".into(), on: true },
        ChatCommand::ResolveIdentity { user: "@x:y".into(), action: crate::chat::IdentityAction::Pin },
    ];
    let expected: Vec<ChatCmd> = cmds.iter().map(|c| super::map::chat_cmd(c).expect("a chat command")).collect();
    for c in cmds {
        source.command(c);
    }
    source.command(ChatCommand::UploadLimit);
    let got = collect(&rig, &mut source, "the upload limit", |u| u.iter().any(|u| matches!(u, ChatUpdate::UploadLimit(Some(_)))));
    assert!(got.contains(&ChatUpdate::UploadLimit(Some(50 << 20))));
    let mut all = expected;
    all.push(ChatCmd::UploadLimit);
    assert_eq!(rig.fake.commands(), all, "in the order the window gave them");
}

// ---------------------------------------------------------------- media, files and the archive by blob handle

// spec: EXT-167, EXT-170
#[test]
fn ext_167_a_picture_comes_from_the_spool_by_its_handle_and_is_dropped_from_it() {
    let rig = Rig::new("media");
    let mut source = rig.source("m1");
    source.command(ChatCommand::FetchMedia(MediaKey("mxc://x/a".into())));
    let got = collect(&rig, &mut source, "the picture", |u| u.iter().any(|u| matches!(u, ChatUpdate::Media { .. })));
    assert!(got.contains(&ChatUpdate::Media { key: MediaKey("mxc://x/a".into()), result: Ok(b"bytes of mxc://x/a".to_vec()) }));
    assert_eq!(rig.spool.size(), 0, "the blob was taken");
}

// spec: EXT-167
#[test]
fn ext_167_a_file_that_is_missing_or_claims_more_than_was_asked_for_is_a_failure_and_leaves_nothing_in_the_spool() {
    let rig = Rig::new("media-bad");
    let mut source = rig.source("m1");
    source.command(ChatCommand::FetchMedia(MediaKey("mxc://x/missing".into())));
    source.command(ChatCommand::FetchMedia(MediaKey("mxc://x/huge".into())));
    source.command(ChatCommand::ArchiveFile(MediaKey("mxc://x/long-name".into()), 3));
    let got = collect(&rig, &mut source, "the failures", |u| u.iter().filter(|u| matches!(u, ChatUpdate::Media { .. } | ChatUpdate::ArchiveFile { .. })).count() == 3);
    let why = |key: &str| -> String {
        got.iter()
            .find_map(|u| match u {
                ChatUpdate::Media { key: k, result: Err(e) } | ChatUpdate::ArchiveFile { key: k, result: Err(e) } if k.0 == key => Some(e.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no failure for {key}: {got:?}"))
    };
    assert!(why("mxc://x/missing").contains("not on the server"));
    assert!(why("mxc://x/huge").contains("over the most"), "the host checks the cap again: {}", why("mxc://x/huge"));
    assert!(why("mxc://x/long-name").contains("over the most"), "the cap of the archive's own request: {}", why("mxc://x/long-name"));
    assert_eq!(rig.spool.size(), 0, "a blob that was refused is dropped");
}

// spec: EXT-167, EXT-169
#[test]
fn ext_167_a_file_for_the_archive_is_asked_for_apart_from_the_media_cache() {
    let rig = Rig::new("archive-file");
    let mut source = rig.source("m1");
    source.command(ChatCommand::ArchiveFile(MediaKey("mxc://x/doc".into()), 1000));
    let got = collect(&rig, &mut source, "the file", |u| u.iter().any(|u| matches!(u, ChatUpdate::ArchiveFile { .. })));
    assert!(got.contains(&ChatUpdate::ArchiveFile { key: MediaKey("mxc://x/doc".into()), result: Ok(b"bytes of mxc://x/doc".to_vec()) }));
    assert_eq!(rig.fake.requests(shale_source_protocol::CHAT_ARCHIVE_FILE).len(), 1);
}

// spec: EXT-167, EXT-165, EXT-170
#[test]
fn ext_167_a_file_to_send_goes_through_the_spool_by_handle_and_is_dropped_when_the_add_on_has_it() {
    let rig = Rig::new("upload");
    let mut source = rig.source("m1");
    let bytes: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
    source.command(ChatCommand::SendFile { room: "!r:x".into(), file: crate::chat::FileOut { name: "photo.png".into(), mime: "image/png".into(), bytes: Arc::new(bytes.clone()) } });
    let got = collect(&rig, &mut source, "the file to be queued", |u| u.iter().any(|u| matches!(u, ChatUpdate::FileQueued { .. })));
    assert!(got.contains(&ChatUpdate::FileQueued { room: "!r:x".into(), name: "photo.png".into() }));
    assert_eq!(*rig.fake.uploads.lock().unwrap(), [("photo.png".to_string(), bytes)], "the add-on read the very bytes from the spool");
    // (the notice may come before the worker has handed the upload over: either way the blob is dropped once both are known)
    wait_for("the blob to be dropped", || {
        rig.pump();
        source.poll();
        rig.spool.size() == 0 && source.uploads_waiting() == 0
    });
    let sent = rig.fake.requests(CHAT_COMMAND);
    assert!(!sent[0].to_string().contains("\"bytes\""), "no bytes are in the message: {}", sent[0]);
}

// spec: EXT-169, EXT-170
#[test]
fn ext_169_the_archive_asks_in_pages_and_hears_what_the_server_has_now_and_what_could_not_be_had() {
    let rig = Rig::new("archive");
    let mut source = rig.source("m1");
    source.command(ChatCommand::ArchiveRefresh { room: "!r:x".into(), events: vec!["$a".into(), "$gone1".into(), "$b".into()] });
    let got = collect(&rig, &mut source, "the answer", |u| u.iter().any(|u| matches!(u, ChatUpdate::ArchiveEvents { .. })));
    let Some(ChatUpdate::ArchiveEvents { room, events, failed }) = got.iter().find(|u| matches!(u, ChatUpdate::ArchiveEvents { .. })) else { unreachable!("checked") };
    assert_eq!((room.as_str(), events.iter().map(|e| e.event_id.as_str()).collect::<Vec<_>>(), failed.clone()), ("!r:x", vec!["$a", "$b"], vec!["$gone1".to_string()]));
    // more events than a page: asked for in pages, and every page is heard
    let many: Vec<String> = (0..MAX_ARCHIVE_EVENTS * 2 + 200).map(|i| format!("$e{i}")).collect();
    source.command(ChatCommand::ArchiveRefresh { room: "!r:x".into(), events: many });
    let got = collect(&rig, &mut source, "the pages", |u| u.iter().filter(|u| matches!(u, ChatUpdate::ArchiveEvents { .. })).count() == 3);
    let sizes: Vec<usize> = rig.fake.requests(CHAT_ARCHIVE_REFRESH).iter().skip(1).map(|p| p["events"].as_array().map_or(0, Vec::len)).collect();
    assert_eq!(sizes, [MAX_ARCHIVE_EVENTS, MAX_ARCHIVE_EVENTS, 200]);
    assert_eq!(got.iter().map(|u| if let ChatUpdate::ArchiveEvents { events, .. } = u { events.len() } else { 0 }).sum::<usize>(), MAX_ARCHIVE_EVENTS * 2 + 200);
    // nothing to ask is answered at once
    source.command(ChatCommand::ArchiveRefresh { room: "!r:x".into(), events: vec![] });
    let got = collect(&rig, &mut source, "the empty answer", |u| !u.is_empty());
    assert_eq!(got, [ChatUpdate::ArchiveEvents { room: "!r:x".into(), events: vec![], failed: vec![] }]);
}

// spec: EXT-169, EXT-170
#[test]
fn ext_169_the_catch_up_after_a_closed_window_sends_its_anchors_in_order_and_its_limit_within_the_cap() {
    let rig = Rig::new("catch-up");
    let mut source = rig.source("m1");
    let anchors: HashSet<String> = ["$z", "$a", "$m"].iter().map(|s| s.to_string()).collect();
    source.command(ChatCommand::ArchiveCatchUp { room: "!r:x".into(), anchors: Arc::new(anchors), limit: 100_000 });
    let got = collect(&rig, &mut source, "the catch up", |u| u.iter().any(|u| matches!(u, ChatUpdate::ArchiveEvents { .. })));
    let Some(ChatUpdate::ArchiveEvents { events, failed, .. }) = got.iter().find(|u| matches!(u, ChatUpdate::ArchiveEvents { .. })) else { unreachable!("checked") };
    assert_eq!((events.iter().map(|e| e.event_id.as_str()).collect::<Vec<_>>(), failed.len()), (vec!["$a", "$m", "$z"], 0));
    let sent = &rig.fake.requests(CHAT_ARCHIVE_CATCH_UP)[0];
    assert_eq!((sent["limit"].as_u64(), sent["anchors"].clone()), (Some(u64::from(MAX_CATCH_UP_LIMIT)), json!(["$a", "$m", "$z"])));
}

// ---------------------------------------------------------------- trust

// spec: EXT-166, EXT-170
#[test]
fn ext_166_the_verification_runs_through_the_trust_requests_and_the_emoji_step() {
    let rig = Rig::new("trust");
    let mut source = rig.source("m1");
    source.command(ChatCommand::Trust(TrustCmd::Request { device: None }));
    let got = collect(&rig, &mut source, "the emoji", |u| u.iter().any(|u| matches!(u, ChatUpdate::Trust(TrustUpdate::Verify(Verify::Emoji { .. })))));
    assert!(got.contains(&ChatUpdate::Trust(TrustUpdate::Verify(Verify::Emoji { device: "D2".into(), emoji: vec![Emoji { symbol: "🐶".into(), name: "Dog".into() }, Emoji { symbol: "🔒".into(), name: "Lock".into() }] }))));
    source.command(ChatCommand::Trust(TrustCmd::Confirm));
    let got = collect(&rig, &mut source, "done", |u| u.iter().any(|u| matches!(u, ChatUpdate::Trust(TrustUpdate::Verify(Verify::Done)))));
    assert!(!got.is_empty());
}

// spec: EXT-166
#[test]
fn ext_166_the_recovery_key_reaches_the_add_on_once_and_is_never_echoed() {
    let rig = Rig::new("recover");
    let mut source = rig.source("m1");
    source.command(ChatCommand::Trust(TrustCmd::Recover(Secret::new("EsTd 1234 KEY"))));
    let got = collect(&rig, &mut source, "the recovery", |u| u.iter().any(|u| matches!(u, ChatUpdate::Trust(TrustUpdate::Recover(_)))));
    assert!(got.contains(&ChatUpdate::Trust(TrustUpdate::Recover(Recover::Done))));
    assert_eq!(*rig.fake.keys.lock().unwrap(), ["EsTd 1234 KEY"], "once");
    assert!(!format!("{got:?}").contains("1234"), "nothing the window hears holds the key");
    source.command(ChatCommand::Trust(TrustCmd::Recover(Secret::new("wrong"))));
    let got = collect(&rig, &mut source, "the failure", |u| u.iter().any(|u| matches!(u, ChatUpdate::Trust(TrustUpdate::Recover(Recover::Failed(_))))));
    assert!(matches!(&got[..], [ChatUpdate::Trust(TrustUpdate::Recover(Recover::Failed(m)))] if m.contains("not the recovery key")), "{got:?}");
}

// ---------------------------------------------------------------- a helper that stops

// spec: EXT-170
#[test]
fn ext_170_a_helper_that_dies_gives_the_message_back_shows_the_account_as_not_connected_and_the_account_and_room_are_opened_again_when_it_runs() {
    let rig = Rig::new("crash");
    let (mut source, _state) = open_room(&rig, "m1");
    *rig.fake.die_on.lock().unwrap() = Some(CHAT_COMMAND.to_string());
    source.command(ChatCommand::Send { room: "!r:x".into(), message: outgoing("lost?") });
    let mut all = Vec::new();
    wait_for("the helper to run again with the account and the room open", || {
        rig.pump();
        all.extend(source.poll());
        let reset_again = all.iter().any(|u| matches!(u, ChatUpdate::Timeline { diffs, .. } if matches!(diffs.first(), Some(crate::chat::TimelineDiff::Reset(_)))));
        rig.fake.runs.load(std::sync::atomic::Ordering::SeqCst) == 2 && rig.fake.requests(ACCOUNT_OPEN).len() == 2 && rig.fake.requests(CHAT_OPEN).len() == 2 && reset_again
    });
    assert!(all.iter().any(|u| matches!(unanswered_failure(u), Some(ChatUpdate::NotSent { message, .. }) if message.body == "lost?")), "the text is back in its box, told as unanswered (bare or from the connection that is over): {all:?}");
    assert!(!all.iter().any(|u| matches!(u, ChatUpdate::NotSent { .. } | ChatUpdate::Earlier(_) if unanswered_failure(u).is_none())), "never plainly not sent: {all:?}");
    assert!(all.iter().any(|u| matches!(u, ChatUpdate::Account(a) if matches!(&a.sync, SyncState::Error(m) if m.contains("not running")))), "the account says it has no connection");
}

// spec: EXT-170, CHAT-156
#[test]
fn ext_170_a_message_typed_before_the_account_is_open_waits_for_it_and_goes_first() {
    let rig = Rig::new("held");
    let mut source = rig.source("m1");
    source.command(ChatCommand::Send { room: "!r:x".into(), message: outgoing("early") });
    source.command(ChatCommand::Typing { room: "!r:x".into(), on: true });
    collect(&rig, &mut source, "the message", |_| rig.fake.requests(CHAT_COMMAND).len() == 1);
    assert_eq!(rig.fake.commands().len(), 1, "a typing notice of a moment ago is not sent later");
    let order: Vec<String> = rig.fake.log.lock().unwrap().iter().map(|(m, _)| m.clone()).filter(|m| m == ACCOUNT_OPEN || m == CHAT_COMMAND).collect();
    assert_eq!(order, [ACCOUNT_OPEN, CHAT_COMMAND], "the add-on has the account before it hears about its messages");
}

// ---------------------------------------------------------------- the check of what the add-on sends

// spec: EXT-164, EXT-165, EXT-171, EXT-172
#[test]
fn ext_164_the_host_admits_the_chat_notifications_and_requests_and_refuses_what_does_not_fit() {
    use crate::extension::check::{check, Checked, Incoming};
    use shale_source_protocol::framing::Message;
    let known: HashSet<String> = HashSet::from(["m1".to_string()]);
    let mut b = shale_source_protocol::TimelineBuilder::new("m1", &shale_source_protocol::ChatTimeline::room("!r:x"));
    b.reset(&first_events());
    let batch = b.finish();
    assert!(matches!(check(Message::notification(methods::CHANGES, &batch), &known), Ok(Checked::Incoming(Incoming::Timeline(c))) if c == batch));
    // an event whose id is not its item's is no timeline batch
    let mut bad = batch.clone();
    bad.upserts[0].id = "$other".into();
    assert!(check(Message::notification(methods::CHANGES, &bad), &known).is_err());
    // a batch of another family for a collection that is no timeline's is an ordinary one, whatever its id looks like
    let mut plain = batch.clone();
    plain.collection = "queue".into();
    for i in &mut plain.upserts {
        i.collection = "queue".into();
        i.family = shale_source_protocol::Family::Post;
        i.payload = None;
    }
    assert!(matches!(check(Message::notification(methods::CHANGES, &plain), &known), Ok(Checked::Incoming(Incoming::Changes(_)))));
    let rooms = shale_source_protocol::ChatRooms { account: "m1".into(), reset: true, rooms: vec![], part: None };
    assert!(matches!(check(Message::notification(shale_source_protocol::CHAT_ROOMS, &rooms), &known), Ok(Checked::Incoming(Incoming::ChatRooms(_)))));
    assert!(check(Message::notification(shale_source_protocol::CHAT_ROOMS, shale_source_protocol::ChatRooms { account: "other".into(), ..rooms }), &known).is_err(), "an account the host never saw");
    let note = ChatNotification { account: "m1".into(), notice: ChatNotice::Queued { room: "!r:x".into() }, connection: None, send_id: None };
    assert!(matches!(check(Message::notification(CHAT_UPDATE, &note), &known), Ok(Checked::Incoming(Incoming::Chat(_)))));
    for method in [shale_source_protocol::ACCOUNT_SESSION, shale_source_protocol::NET_ALLOW] {
        assert!(matches!(check(Message::request(7, method, json!({})), &known), Ok(Checked::ServiceRequest(_))), "{method}");
    }
}

// spec: EXT-171, EXT-172
#[test]
fn ext_172_the_session_and_net_allow_are_answered_with_no_vault_open_and_only_for_a_chat_add_on() {
    use crate::extension::app::services::Services;
    use crate::extension::net::NetService;
    use crate::extension::services::spool::Spool;
    use crate::extension::services::ServiceHandler;
    use shale_source_protocol::framing::{Id, Request, METHOD_NOT_FOUND};
    let dir = test_dir::TestDir::new("chat-services");
    let services = Services::new("chatfake-services", None, Arc::new(NetService::new()), Arc::new(Spool::new(&dir.join("spool")).unwrap()));
    let accounts: HashSet<String> = HashSet::from(["m1".to_string()]);
    let features = vec![feature::NET_ALLOW.to_string()];
    let ask = Request { id: Id::Number(1), method: shale_source_protocol::NET_ALLOW.into(), params: json!({"account": "m1", "host": "auth.example.org", "port": 443}) };
    assert_eq!(services.handle(&ask, &accounts, &features).unwrap_err().code, METHOD_NOT_FOUND, "an add-on that is no chat add-on gets neither");
    services.set_chat(super::services::ChatServices::new("chatfake-services"));
    assert_eq!(services.handle(&ask, &accounts, &features).unwrap(), json!({}), "and a chat add-on gets it, with no vault bound");
}

// ---------------------------------------------------------------- the backend

struct Book(Mutex<Vec<AccountRow>>);

impl AccountBook for Book {
    fn rows(&self) -> Vec<AccountRow> {
        self.0.lock().unwrap().clone()
    }

    fn save(&self, row: &AccountRow) {
        let mut rows = self.0.lock().unwrap();
        rows.retain(|r| r.id != row.id);
        rows.push(row.clone());
    }

    fn remove(&self, id: &str) {
        self.0.lock().unwrap().retain(|r| r.id != id);
    }
}

fn row(id: &str) -> AccountRow {
    AccountRow { id: id.into(), user_id: "@ada:example.org".into(), device_id: "DEV7".into(), homeserver: "https://example.org".into(), oauth: true }
}

/// What the person's browser does with the address of the sign-in: it answers at the host's listener with `code` and the state of the address.
fn browser_that_answers(code: &'static str) -> super::backend::OpenUrl {
    Arc::new(move |url: &str| {
        let port: u16 = url.split("127.0.0.1%3A").nth(1).and_then(|r| r.split("%2F").next()).and_then(|p| p.parse().ok()).ok_or("no redirect address in the sign-in address")?;
        let state = url.split("state=").nth(1).map(|s| s.split('&').next().unwrap_or(s).to_string()).ok_or("no state in the sign-in address")?;
        std::thread::spawn(move || {
            if let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) {
                let _ = s.write_all(format!("GET /?code={code}&state={state} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").as_bytes());
                let mut sink = String::new();
                let _ = s.read_to_string(&mut sink);
            }
        });
        Ok(())
    })
}

fn backend(rig: &Rig, rows: Vec<AccountRow>, open_url: super::backend::OpenUrl) -> (ProtocolChatBackend, Arc<Book>) {
    let book = Arc::new(Book(Mutex::new(rows)));
    let env = BackendEnv {
        addon: rig.addon.clone(),
        link: rig.link(),
        inbox: Arc::clone(&rig.inbox),
        spool: Arc::clone(&rig.spool),
        book: Arc::clone(&book) as Arc<dyn AccountBook>,
        open_url,
        wake: Arc::new(|| {}),
        browser_wait: std::time::Duration::from_secs(60),
        dir: rig._dir.join("addon"),
    };
    (ProtocolChatBackend::new(env), book)
}

fn events_until(b: &ProtocolChatBackend, what: &str, mut done: impl FnMut(&[AccountEvent]) -> bool) -> Vec<AccountEvent> {
    let mut all = Vec::new();
    wait_for(what, || {
        all.extend(b.poll_accounts());
        done(&all)
    });
    all
}

// spec: EXT-176, EXT-168, EXT-171, EXT-170
#[test]
fn ext_176_the_sign_in_is_the_flow_of_the_add_on_with_the_redirect_handed_over_once_and_the_session_kept_by_the_host() {
    let rig = Rig::new("signin");
    let (b, book) = backend(&rig, vec![], browser_that_answers("CODE-1"));
    b.account(AccountCmd::SignIn { target: "@ada:example.org".into(), legacy: false });
    let events = events_until(&b, "the sign-in", |e| e.iter().any(|e| matches!(e, AccountEvent::SignedIn { .. } | AccountEvent::Failed { .. })));
    let Some(AccountEvent::SignedIn { account, restored }) = events.iter().find(|e| matches!(e, AccountEvent::SignedIn { .. })) else { panic!("signed in: {events:?}") };
    assert!(!restored && account.id.starts_with("chatfake-"));
    assert_eq!((account.user_id.as_str(), account.device_id.as_str(), account.homeserver.as_str(), account.oauth), ("@ada:example.org", "DEV1", "https://example.org", true));
    assert!(matches!(&events[0], AccountEvent::Progress(SignInStep::Discovering)));
    assert!(events.iter().any(|e| matches!(e, AccountEvent::Progress(SignInStep::WaitingForBrowser { url }) if url.starts_with("https://idp.example/auth?"))));
    assert!(events.iter().any(|e| matches!(e, AccountEvent::Progress(SignInStep::Finishing))));
    assert_eq!(book.rows(), vec![account.clone()], "the account is in the list");
    // the add-on was handed the code once, with the state of the host's listener; nothing the window hears holds it
    let codes = rig.fake.codes.lock().unwrap().clone();
    assert_eq!(codes.len(), 1);
    assert_eq!(codes[0].0, "CODE-1");
    assert!(codes[0].1.as_deref().is_some_and(|s| s.len() == 32));
    assert!(!format!("{events:?}").contains("CODE-1"));
    // the add-on was told the host's redirect address in its first request, and the browser step waited on that very listener
    let told = rig.fake.redirects.lock().unwrap().clone();
    assert_eq!(told.len(), 1);
    assert!(told[0].starts_with("http://127.0.0.1:") && told[0].ends_with('/'), "{told:?}");
    assert!(events.iter().any(|e| matches!(e, AccountEvent::Progress(SignInStep::WaitingForBrowser { url }) if url.contains(&told[0].replace(':', "%3A").replace('/', "%2F")))));
    // the session the add-on reported is in the keyring of the host (its own thread writes it, and this fake does not wait for the answer as a real add-on does)
    wait_for("the session in the keyring", || session::read(&rig.addon, &account.id).unwrap().is_some());
    let kept = session::read(&rig.addon, &account.id).unwrap().expect("the session was kept");
    assert_eq!((kept.access_token.expose(), kept.refresh_token.as_ref().map(Secret::expose), kept.store_key.expose()), ("ACCESS-1", Some("REFRESH-1"), "STORE-1"));
    session::clear(&rig.addon, &account.id);
}

// spec: EXT-172, EXT-176
#[test]
fn ext_172_a_first_step_that_found_a_new_server_starts_the_helper_again_and_is_tried_again_whether_it_failed_or_not() {
    for (tag, fails) in [("late-failed", true), ("late-quiet", false)] {
        let rig = Rig::with(tag, |fake| fake.finds_a_server_while_it_signs_in("auth.late.example", fails));
        let (b, _book) = backend(&rig, vec![], browser_that_answers("CODE-LATE"));
        b.account(AccountCmd::SignIn { target: "@ada:example.org".into(), legacy: false });
        let events = events_until(&b, "the sign-in", |e| e.iter().any(|e| matches!(e, AccountEvent::SignedIn { .. } | AccountEvent::Failed { .. })));
        let Some(AccountEvent::SignedIn { account, .. }) = events.iter().find(|e| matches!(e, AccountEvent::SignedIn { .. })) else { panic!("{tag}: signed in: {events:?}") };
        assert_eq!(rig.restarts.load(std::sync::atomic::Ordering::SeqCst), 1, "{tag}: the helper started again once, with the server that the first step found");
        assert!(super::hosts::hosts_for(&rig.addon).union().iter().any(|(h, _)| h == "auth.late.example"), "{tag}: the server is on the list the broker is made from");
        session::clear(&rig.addon, &account.id);
    }
}

// spec: EXT-176
#[test]
fn ext_176_a_sign_in_the_add_on_refuses_or_the_person_cancels_is_a_failure_in_words() {
    let rig = Rig::new("signin-fail");
    let (b, book) = backend(&rig, vec![], browser_that_answers("X"));
    b.account(AccountCmd::SignIn { target: "@nobody:example.org".into(), legacy: false });
    let events = events_until(&b, "the failure", |e| e.iter().any(|e| matches!(e, AccountEvent::Failed { .. })));
    assert!(events.contains(&AccountEvent::Failed { command: AccountCommand::SignIn, message: "no such server".into() }), "{events:?}");
    assert!(book.rows().is_empty());
    // the person cancels while the browser waits
    let waiting: super::backend::OpenUrl = Arc::new(|_| Ok(()));
    let (b, book) = backend(&rig, vec![], waiting);
    b.account(AccountCmd::SignIn { target: "@ada:example.org".into(), legacy: true });
    events_until(&b, "the browser step", |e| e.iter().any(|e| matches!(e, AccountEvent::Progress(SignInStep::WaitingForBrowser { .. }))));
    b.account(AccountCmd::CancelSignIn);
    let events = events_until(&b, "the end", |e| e.iter().any(|e| matches!(e, AccountEvent::Failed { .. })));
    assert!(matches!(&events[..], [AccountEvent::Failed { command, .. }] if *command == AccountCommand::SignIn), "{events:?}");
    assert!(book.rows().is_empty() && rig.fake.codes.lock().unwrap().is_empty(), "no account, and no code reached the add-on");
}

// spec: EXT-176, EXT-171
#[test]
fn ext_176_restore_brings_the_accounts_back_from_the_list_and_the_keyring_and_says_which_lost_their_session() {
    let rig = Rig::new("restore");
    kept_session(&rig.addon, "r1");
    let (b, _book) = backend(&rig, vec![row("r1"), row("r2")], Arc::new(|_| Ok(())));
    b.account(AccountCmd::Restore);
    let events = events_until(&b, "the accounts", |e| e.iter().any(|e| matches!(e, AccountEvent::Accounts(_))));
    assert!(matches!(&events[0], AccountEvent::SignedIn { account, restored: true } if account.id == "r1"));
    assert!(matches!(&events[1], AccountEvent::RestoreFailed { account, message } if account.id == "r2" && message.contains("keyring")));
    assert!(matches!(&events[2], AccountEvent::Accounts(rows) if rows.len() == 2));
    session::clear(&rig.addon, "r1");
}

// spec: EXT-176, EXT-104, EXT-171
#[test]
fn ext_176_signing_out_ends_the_device_and_removes_the_account_and_forgetting_only_removes_it_here() {
    let rig = Rig::new("signout");
    kept_session(&rig.addon, "o1");
    kept_session(&rig.addon, "o2");
    let (b, book) = backend(&rig, vec![row("o1"), row("o2")], Arc::new(|_| Ok(())));
    rig.host.allow_account("o1");
    rig.host.allow_account("o2");
    b.account(AccountCmd::SignOut { account: "o1".into() });
    let events = events_until(&b, "the sign-out", |e| !e.is_empty());
    assert_eq!(events, [AccountEvent::SignedOut(row("o1"))]);
    let actions: Vec<String> = rig.fake.requests(methods::INVOKE).iter().map(|p| p["action"].as_str().unwrap_or_default().to_string()).collect();
    assert_eq!(actions, [ACTION_SIGN_OUT], "the device is ended on the server");
    assert!(session::read(&rig.addon, "o1").unwrap().is_none() && book.rows().len() == 1);
    b.account(AccountCmd::ForgetLocally { account: "o2".into() });
    let events = events_until(&b, "the forgetting", |e| !e.is_empty());
    assert_eq!(events, [AccountEvent::Forgotten(row("o2"))]);
    let actions: Vec<String> = rig.fake.requests(methods::INVOKE).iter().map(|p| p["action"].as_str().unwrap_or_default().to_string()).collect();
    assert_eq!(actions, [ACTION_SIGN_OUT, ACTION_FORGET], "forgetting leaves the server alone");
    assert!(session::read(&rig.addon, "o2").unwrap().is_none() && book.rows().is_empty());
    b.account(AccountCmd::SignOut { account: "nobody".into() });
    let events = events_until(&b, "the failure", |e| !e.is_empty());
    assert!(matches!(&events[..], [AccountEvent::Failed { command, .. }] if *command == AccountCommand::SignOut));
}

/// The accounts of a run that was ended in the middle of removing some.
struct Cut(Mutex<Vec<AccountRow>>);

impl AccountBook for Cut {
    fn rows(&self) -> Vec<AccountRow> {
        Vec::new()
    }

    fn removing(&self) -> Vec<AccountRow> {
        self.0.lock().unwrap().clone()
    }

    fn save(&self, _: &AccountRow) {}

    fn remove(&self, _: &str) {}
}

// spec: CHAT-585
#[test]
fn chat_585_a_removal_that_a_quit_cut_short_is_finished_at_the_next_start_and_what_stays_is_told() {
    let rig = Rig::new("cut");
    let rows = vec![row("cut1"), row("cut2-stuck")];
    for r in &rows {
        kept_session(&rig.addon, &r.id);
        rig.host.allow_account(&r.id);
    }
    let env = BackendEnv {
        addon: rig.addon.clone(),
        link: rig.link(),
        inbox: Arc::clone(&rig.inbox),
        spool: Arc::clone(&rig.spool),
        book: Arc::new(Cut(Mutex::new(rows.clone()))),
        open_url: Arc::new(|_| Ok(())),
        wake: Arc::new(|| {}),
        browser_wait: std::time::Duration::from_secs(60),
        dir: rig._dir.join("addon"),
    };
    let b = ProtocolChatBackend::new(env);
    b.account(AccountCmd::Restore);
    let events = events_until(&b, "both removals", |e| e.iter().any(|e| matches!(e, AccountEvent::Failed { .. })));
    assert_eq!(events[..3], [AccountEvent::Accounts(vec![]), AccountEvent::Forgotten(rows[0].clone()), AccountEvent::Forgotten(rows[1].clone())]);
    assert!(matches!(&events[3], AccountEvent::Failed { message, .. } if message.contains("still on this computer") && message.contains("in use")), "{events:?}");
    for r in &rows {
        assert!(session::read(&rig.addon, &r.id).unwrap().is_none(), "the keyring holds nothing of {}", r.id);
    }
    let asked: Vec<(String, String)> = rig.fake.requests(methods::INVOKE).iter().map(|p| (p["account"].as_str().unwrap_or_default().to_string(), p["action"].as_str().unwrap_or_default().to_string())).collect();
    assert_eq!(asked, [("cut1".to_string(), "forgotten".to_string()), ("cut2-stuck".to_string(), "forgotten".to_string())]);
}

// spec: CHAT-151, CRASH-012
#[test]
fn crash_012_a_failed_sign_out_or_forgetting_with_the_real_names_gives_the_buttons_of_the_settings_back() {
    let rig = Rig::new("chat-names");
    let (b, _book) = backend(&rig, vec![row("o1")], Arc::new(|_| Ok(())));
    let mut state = SignInState::default();
    for forget_only in [false, true] {
        // (an account the backend does not know: the command fails with the name the backend itself gives it)
        b.account(state.end("nobody", forget_only));
        assert!(state.busy("nobody"), "the buttons are off while the command runs");
        let events = events_until(&b, "the failure", |e| !e.is_empty());
        let want = if forget_only { AccountCommand::ForgetLocally } else { AccountCommand::SignOut };
        assert!(matches!(&events[..], [AccountEvent::Failed { command, .. }] if *command == want), "{events:?}");
        for event in events {
            state.handle(event);
        }
        assert!(!state.busy("nobody"), "forget_only {forget_only}: the buttons are back");
        assert!(state.error.is_some());
    }
}

// spec: CHAT-151, CRASH-012
#[test]
fn crash_012_a_command_that_panics_still_ends_with_an_answer_and_the_next_command_works() {
    let rig = Rig::new("chat-panics");
    let (b, _book) = backend(&rig, vec![row("o1")], Arc::new(|_| Ok(())));
    let said = crate::job_failure::Job::ChatAccounts.sentence();
    let mut state = SignInState::default();
    state.target = "@ada:example.org".into();
    for command in [AccountCommand::SignIn, AccountCommand::Restore, AccountCommand::SignOut, AccountCommand::ForgetLocally] {
        match command {
            AccountCommand::SignIn => assert!(state.start().is_some() && state.running()),
            AccountCommand::SignOut => {
                state.end("o1", false);
            }
            AccountCommand::ForgetLocally => {
                state.end("o1", true);
            }
            _ => {}
        }
        b.run_panicking(command.clone(), None);
        let events = events_until(&b, "the answer", |e| !e.is_empty());
        assert_eq!(events, [AccountEvent::Panicked { command: command.clone(), account: None }], "one answer for {command}");
        for event in events {
            assert!(state.handle(event).is_empty());
        }
        assert!(!state.running(), "{command}: the sign-in is not left running");
        assert!(!state.busy("o1"), "{command}: no account is left with its buttons off");
        assert_eq!(state.error.as_deref(), Some(said.as_str()), "{command}: the person is told in words");
    }
    // the clear of a media cache has an answer of its own, which names the account
    b.run_panicking(AccountCommand::ClearMedia, Some("m1".into()));
    let events = events_until(&b, "the answer of the clear", |e| !e.is_empty());
    assert_eq!(state.handle(events.into_iter().next().unwrap()), [Change::MediaCleared { account: "m1".into(), result: Err(said) }]);
    // the thread of the command is gone and the next command is a new one: the backend works
    b.account(AccountCmd::SignOut { account: "nobody".into() });
    let events = events_until(&b, "the failure", |e| !e.is_empty());
    assert!(matches!(&events[..], [AccountEvent::Failed { command, .. }] if *command == AccountCommand::SignOut));
}

// spec: EXT-175, EXT-176
#[test]
fn ext_175_the_media_cache_of_an_account_is_cleared_by_usage_clear_of_its_entry_and_answers_with_the_bytes_given_back() {
    let rig = Rig::new("clear-media");
    let (b, _book) = backend(&rig, vec![], Arc::new(|_| Ok(())));
    b.account(AccountCmd::ClearMediaCache { account: "m1".into() });
    let events = events_until(&b, "the clear", |e| !e.is_empty());
    assert_eq!(events, [AccountEvent::MediaCacheCleared { account: "m1".into(), result: Ok(1234) }]);
    assert_eq!(rig.fake.requests(methods::USAGE_CLEAR), [json!({"id": "m1"})]);
    b.account(AccountCmd::ClearMediaCache { account: "m9".into() });
    let events = events_until(&b, "the refusal", |e| !e.is_empty());
    assert!(matches!(&events[..], [AccountEvent::MediaCacheCleared { result: Err(m), .. }] if m.contains("no store")));
    assert_eq!(rig.fake.requests(methods::USAGE_CLEAR).len(), 1, "only an entry the add-on listed is cleared");
}

// spec: EXT-170, EXT-165
#[test]
fn ext_170_the_sending_settings_reach_every_open_account_and_every_account_opened_later() {
    let rig = Rig::new("policy");
    let (b, _book) = backend(&rig, vec![row("p1")], Arc::new(|_| Ok(())));
    let mut s1 = b.connect(&Rig::entry("p1"));
    let mut s2 = b.connect(&Rig::entry("p2"));
    let opened = |rig: &Rig| rig.fake.requests(ACCOUNT_OPEN).len();
    wait_for("both accounts to be open", || {
        rig.pump();
        s1.poll();
        s2.poll();
        opened(&rig) == 2
    });
    let policy = SendPolicy { exclude_insecure: true, receipts: ReceiptMode::Public };
    b.account(AccountCmd::Policy(policy));
    wait_for("the settings of both accounts", || rig.fake.commands().iter().filter(|c| matches!(c, ChatCmd::Policy { .. })).count() == 2);
    assert!(rig.fake.commands().iter().all(|c| matches!(c, ChatCmd::Policy { exclude_insecure: true, receipts: ChatReceiptMode::Public })));
    // an account opened later hears them when it is open
    let mut s3 = b.connect(&Rig::entry("p3"));
    wait_for("the third account's settings", || {
        rig.pump();
        s3.poll();
        rig.fake.commands().iter().filter(|c| matches!(c, ChatCmd::Policy { .. })).count() == 3
    });
    // the device the server gave is the account's record's
    let opens: Vec<AccountOpen> = rig.fake.requests(ACCOUNT_OPEN).into_iter().map(|p| serde_json::from_value(p).unwrap()).collect();
    let device = |account: &str| opens.iter().find(|o| o.account == account).and_then(|o| o.device_id.clone());
    assert_eq!((device("p1").as_deref(), device("p2")), (Some("DEV7"), None), "the device of an account is the one of its record");
}

// spec: EXT-170, EXT-165
#[test]
fn ext_170_the_end_of_the_session_that_the_add_on_tells_as_an_account_state_is_the_session_ended_event_of_the_settings() {
    let rig = Rig::new("ended");
    let (b, _book) = backend(&rig, vec![row("e1")], Arc::new(|_| Ok(())));
    let mut source = b.connect(&Rig::entry("e1"));
    let notice = |n: Value| (CHAT_UPDATE, json!({"account": "e1", "notice": n}));
    // an ordinary sync error has the account's name; the end of a session has nothing else of the account
    rig.emit(vec![
        notice(json!({"notice": "account", "info": {"display_name": "Ada", "sync": {"state": "error", "message": "no network"}, "trust": "verified", "backup": "on"}})),
        notice(json!({"notice": "account", "info": {"sync": {"state": "error", "message": "The server ended this session. Sign in again."}}})),
    ]);
    let (mut updates, mut events) = (Vec::new(), Vec::new());
    wait_for("both account states", || {
        rig.pump();
        updates.extend(source.poll());
        events.extend(b.poll_accounts());
        updates.iter().filter(|u| matches!(u, ChatUpdate::Account(_))).count() >= 2
    });
    assert_eq!(events, [AccountEvent::SessionEnded { account: "e1".into(), message: "The server ended this session. Sign in again.".into() }], "only the second state is the end of a session");
}

// spec: EXT-172
#[test]
fn ext_172_a_sign_in_is_never_cut_off_by_a_new_grant_and_one_that_needs_a_new_server_restarts_the_helper_before_its_flow() {
    let rig = Rig::new("flows");
    let hosts = super::hosts::hosts_for(&rig.addon);
    let addon = rig.addon.clone();
    rig.host.request(methods::PING, Value::Null).wait(test_dir::HANG_GUARD).expect("an answer").expect("no error");
    hosts.mark_started();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (noted, answer) = (Arc::clone(&seen), browser_that_answers("CODE-2"));
    let during: super::backend::OpenUrl = Arc::new(move |url: &str| {
        // while the browser step waits a host appears at run time: that is a new grant, and the flow is open
        let h = super::hosts::hosts_for(&addon);
        h.allow("flow-late", "late.example.org", 443).unwrap();
        noted.lock().unwrap().push((h.grant_changed(), h.restart_due()));
        answer(url)
    });
    let (b, _book) = backend(&rig, vec![], during);
    b.account(AccountCmd::SignIn { target: "@ada:new-server.example".into(), legacy: false });
    events_until(&b, "the sign-in", |e| e.iter().any(|e| matches!(e, AccountEvent::SignedIn { .. } | AccountEvent::Failed { .. })));
    assert_eq!(rig.restarts.load(std::sync::atomic::Ordering::SeqCst), 1, "the server the person typed was new: the helper started again before the flow");
    assert_eq!(*seen.lock().unwrap(), [(true, false)], "a new grant while the flow is open does not stop the helper");
    assert!(hosts.restart_due(), "at the next safe point after the sign-in it does");
    // a sign-in for a server that is on the list asks for no restart
    hosts.mark_started();
    b.account(AccountCmd::SignIn { target: "@bob:new-server.example".into(), legacy: false });
    events_until(&b, "the second sign-in", |e| e.iter().any(|e| matches!(e, AccountEvent::SignedIn { .. } | AccountEvent::Failed { .. })));
    assert_eq!(rig.restarts.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(seen.lock().unwrap().len(), 2);
    assert_eq!(seen.lock().unwrap()[1], (false, false), "the host was on the list already");
}

// spec: EXT-172
#[test]
fn ext_172_the_server_of_a_typed_sign_in_target_is_its_host_and_its_port_and_a_broken_one_is_none() {
    // the break: in `target_server` answer `.map(|o| (o.host, 443))`, or split a user ID at its last colon (`rsplit_once`)
    for (typed, host, port) in [
        ("example.org", "example.org", 443),
        (" Example.ORG:8448 ", "example.org", 8448),
        ("@anna:example.org", "example.org", 443),
        ("@anna:example.org:8448", "example.org", 8448),
        ("https://matrix.example.org", "matrix.example.org", 443),
        ("https://matrix.example.org:8448/", "matrix.example.org", 8448),
        ("https://matrix.example.org:8448/matrix/", "matrix.example.org", 8448),
        ("https://localhost:18443", "localhost", 18443),
        ("http://127.0.0.1:8008", "127.0.0.1", 8008),
        ("http://127.0.0.1", "127.0.0.1", 80),
        ("[2001:db8::1]", "[2001:db8::1]", 443),
        ("[2001:db8::1]:8448", "[2001:db8::1]", 8448),
        ("@anna:[2001:db8::1]:8448", "[2001:db8::1]", 8448),
        ("https://[2001:db8::1]:8448", "[2001:db8::1]", 8448),
    ] {
        assert_eq!(target_server(typed), Some((host.to_string(), port)), "{typed}");
    }
    for bad in [
        "",
        "@anna",
        "example.org:99999",
        "example.org:0",
        "example.org:abc",
        "example.org:",
        "@anna:example.org:0",
        "https://example.org:99999",
        "https://example.org:abc",
        "ftp://example.org",
        "example.org/path",
        "anna@example.org",
        "2001:db8::1",
    ] {
        assert_eq!(target_server(bad), None, "{bad:?}");
    }
}

// spec: EXT-172
#[test]
fn ext_172_a_sign_in_with_a_typed_port_grants_that_host_and_port_and_nothing_else() {
    // the break: in `sign_in` put `(host, 443)` on the list of the account again, or both ports
    let rig = Rig::new("typed-port");
    let hosts = super::hosts::hosts_for(&rig.addon);
    let (b, _book) = backend(&rig, vec![], browser_that_answers("CODE-3"));
    b.account(AccountCmd::SignIn { target: "@anna:example.org:8448".into(), legacy: false });
    events_until(&b, "the sign-in", |e| e.iter().any(|e| matches!(e, AccountEvent::SignedIn { .. } | AccountEvent::Failed { .. })));
    assert_eq!(hosts.union(), [("example.org".to_string(), 8448)]);
}

// spec: CHAT-156, EXT-170
#[test]
fn chat_156_the_updates_of_an_account_reach_the_source_of_that_account_only_and_its_commands_go_to_its_own_account() {
    let rig = Rig::new("two-accounts");
    let (mut one, mut two) = (rig.source("m1"), rig.source("m2"));
    wait_for("both accounts to be open", || {
        rig.pump();
        one.poll();
        two.poll();
        one.is_open() && two.is_open()
    });
    let names = |updates: &[ChatUpdate]| -> Vec<String> {
        updates
            .iter()
            .filter_map(|u| if let ChatUpdate::Rooms(d) = u { Some(d) } else { None })
            .flatten()
            .filter_map(|d| if let RoomDiff::Reset(list) = d { Some(list.iter().map(|r| r.name.clone()).collect::<Vec<_>>()) } else { None })
            .flatten()
            .collect()
    };
    rig.emit_rooms("m1", true, &[("!a:x", "Garden")]);
    let got = collect(&rig, &mut one, "the rooms of the first account", |u| u.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))));
    assert_eq!(names(&got), ["Garden"]);
    assert!(names(&two.poll()).is_empty(), "the other account's source hears nothing of it");
    rig.emit_rooms("m2", true, &[("!b:x", "Cooking")]);
    let got = collect(&rig, &mut two, "the rooms of the second account", |u| u.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))));
    assert_eq!(names(&got), ["Cooking"]);
    assert!(names(&one.poll()).is_empty(), "and the first one hears nothing of the second");
    // the commands of each go to the add-on under their own account
    one.command(ChatCommand::Send { room: "!a:x".into(), message: outgoing("for one") });
    two.command(ChatCommand::Send { room: "!b:x".into(), message: outgoing("for two") });
    wait_for("both commands", || {
        rig.pump();
        one.poll();
        two.poll();
        rig.fake.requests(CHAT_COMMAND).len() == 2
    });
    let mut sent: Vec<(String, String)> = rig.fake.requests(CHAT_COMMAND).into_iter().map(|p| serde_json::from_value::<shale_source_protocol::ChatCommandParams>(p).unwrap()).map(|p| (p.account, format!("{:?}", p.command))).collect();
    sent.sort();
    assert!(sent[0].0 == "m1" && sent[0].1.contains("!a:x") && sent[1].0 == "m2" && sent[1].1.contains("!b:x"), "{sent:?}");
}

// spec: CHAT-156
#[test]
fn chat_156_the_backend_tells_the_settings_of_the_accounts_only_and_the_chats_stay_out_of_them() {
    let rig = Rig::new("settings-and-chats");
    kept_session(&rig.addon, "s1");
    let (b, _book) = backend(&rig, vec![row("s1")], Arc::new(|_| Ok(())));
    b.account(AccountCmd::Restore);
    let events = events_until(&b, "the accounts", |e| e.iter().any(|e| matches!(e, AccountEvent::Accounts(_))));
    assert!(matches!(&events[0], AccountEvent::SignedIn { account, restored: true } if account.id == "s1"));
    // what the chat of that account says goes to its inbox, and the settings hear none of it
    rig.host.allow_account("s1");
    rig.emit_rooms("s1", true, &[("!a:x", "Garden")]);
    rig.emit(vec![(CHAT_UPDATE, json!({"account": "s1", "notice": serde_json::to_value(ChatNotice::Error { message: "boom".into() }).unwrap()}))]);
    let mut waiting = 0;
    wait_for("the chat to reach the inbox", || {
        rig.pump();
        waiting += rig.inbox.take("s1").items.len();
        waiting >= 2
    });
    assert!(b.poll_accounts().is_empty(), "no chat update is an event of the settings");
    session::clear(&rig.addon, "s1");
}
