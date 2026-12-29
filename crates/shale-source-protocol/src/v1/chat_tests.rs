use crate::v1::*;
use crate::validate::{Validate, MAX_SMALL_LIST};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

fn event(id: &str, body: &str) -> ChatEvent {
    ChatEvent {
        event_id: id.into(),
        room_id: "!r:example.org".into(),
        sender: ChatSender { user_id: "@ann:example.org".into(), name: "Ann".into(), avatar: Some("mxc://example.org/ann".into()) },
        ts: 1_700_000_000,
        own: false,
        content: ChatContent::Message(ChatMessage { kind: ChatMsgKind::Text, body: body.into(), formatted: None, edited: false, attachment: None }),
        reactions: vec![],
        in_reply_to: None,
        thread_root: None,
        thread: None,
        shield: ChatShield::Sound,
        send: None,
        change: None,
    }
}

fn round_trip<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(v: &T) {
    let text = serde_json::to_string(v).unwrap();
    assert_eq!(&serde_json::from_str::<T>(&text).unwrap(), v, "{text}");
}

fn full_event() -> ChatEvent {
    let mut e = event("$e1", "hello <b>you</b>");
    e.own = true;
    e.content = ChatContent::Message(ChatMessage {
        kind: ChatMsgKind::Image,
        body: "photo.png".into(),
        formatted: Some("<b>photo</b>".into()),
        edited: true,
        attachment: Some(ChatAttachment { name: "photo.png".into(), mime: "image/png".into(), size: 1234, source: "mxc://example.org/p".into(), thumbnail: Some("mxc://example.org/t".into()), width: 640, height: 480 }),
    });
    e.reactions = vec![ChatReaction { key: "+1".into(), senders: vec!["Ben".into()], own: true }];
    e.in_reply_to = Some(ChatReplyTo { event_id: "$e0".into(), sender: "Ben".into(), preview: Some("earlier".into()) });
    e.thread_root = Some("$root".into());
    e.thread = Some(ChatThreadSummary { reply_count: 3, latest_sender: "Ben".into(), latest_preview: "ok".into() });
    e.shield = ChatShield::Suspect;
    e.send = Some(ChatSendState::Uploading { percent: 40 });
    e.change = Some(ChatChange { kind: ChatChangeKind::Edit, state: ChatSendState::Failed { why: "offline".into(), identities: vec!["@ben:example.org".into()] } });
    e
}

// spec: EXT-163
#[test]
fn ext_163_every_content_variant_and_send_state_round_trips() {
    round_trip(&full_event());
    for reason in
        [ChatUtdReason::MissingKeys, ChatUtdReason::Historical, ChatUtdReason::NoBackup, ChatUtdReason::SentBeforeJoin, ChatUtdReason::UnverifiedSender, ChatUtdReason::WithheldUnverified, ChatUtdReason::Withheld, ChatUtdReason::Unknown]
    {
        round_trip(&ChatContent::Undecryptable { reason });
    }
    round_trip(&ChatContent::Redacted);
    round_trip(&ChatContent::State { text: "Ben joined".into() });
    for s in [ChatSendState::Sending, ChatSendState::Waiting, ChatSendState::Uploading { percent: 100 }, ChatSendState::Failed { why: "x".into(), identities: vec![] }] {
        round_trip(&s);
    }
    assert_eq!(serde_json::to_value(ChatContent::Redacted).unwrap(), json!({"type": "redacted"}));
    assert_eq!(serde_json::to_value(ChatSendState::Uploading { percent: 40 }).unwrap(), json!({"state": "uploading", "percent": 40}));
    for (shield, name) in [(ChatShield::Sound, "sound"), (ChatShield::Unverified, "unverified"), (ChatShield::Suspect, "suspect"), (ChatShield::InTheClear, "in_the_clear")] {
        assert_eq!(serde_json::to_value(&shield).unwrap(), json!(name));
    }
}

// spec: EXT-163, EXT-004
#[test]
fn ext_163_an_unknown_field_or_variant_is_ignored_and_the_defaults_fill_the_rest() {
    let e: ChatEvent = serde_json::from_value(json!({
        "event_id": "$a", "sender": {"user_id": "@a:x", "more": 1}, "content": {"type": "hologram", "x": [1]},
        "shield": "glowing", "send": {"state": "teleporting"}, "from_the_future": {"a": 1}
    }))
    .unwrap();
    assert_eq!(e.content, ChatContent::Other);
    assert_eq!(e.shield, ChatShield::Other("glowing".into()));
    assert_eq!(e.send, Some(ChatSendState::Other));
    assert!(!e.own && e.ts == 0 && e.reactions.is_empty() && e.room_id.is_empty());
    let minimal: ChatEvent = serde_json::from_value(json!({"event_id": "$b", "sender": {"user_id": "@a:x"}, "content": {"type": "redacted"}})).unwrap();
    assert_eq!(minimal.shield, ChatShield::Sound, "a missing shield is nothing to say");
    let m: ChatMessage = serde_json::from_value(json!({"kind": "hologram"})).unwrap();
    assert_eq!(m.kind, ChatMsgKind::Other("hologram".into()));
    assert_eq!(serde_json::from_value::<ChatSync>(json!({"state": "dreaming"})).unwrap(), ChatSync::Other);
}

// spec: EXT-163
#[test]
fn ext_163_an_event_is_an_item_of_the_family_chat_event_and_reads_back() {
    let e = full_event();
    let item = e.to_item("room:!r:example.org");
    assert_eq!((item.id.as_str(), item.collection.as_str(), item.family.clone()), ("$e1", "room:!r:example.org", Family::ChatEvent));
    assert_eq!(item.envelope.title, "Ann");
    assert_eq!(item.envelope.times.created, Some(1_700_000_000_000), "the envelope's times are milliseconds");
    assert_eq!(item.envelope.thread_key.as_deref(), Some("$root"));
    assert_eq!(item.envelope.reply_to.as_deref(), Some("$e0"));
    assert_eq!(item.envelope.flags, vec!["own".to_string()]);
    assert_eq!(item.envelope.snippet, "photo.png");
    assert_eq!(ChatEvent::from_item(&item), Some(e));
    item.validate().unwrap();
    // through the wire as an item of a `changes` batch
    let wire = serde_json::to_string(&item).unwrap();
    assert_eq!(ChatEvent::from_item(&serde_json::from_str::<Item>(&wire).unwrap()), ChatEvent::from_item(&item));
    let mut other = item.clone();
    other.family = Family::Post;
    assert_eq!(ChatEvent::from_item(&other), None);
    other.family = Family::ChatEvent;
    other.payload = Some(Payload::ChatEvent(json!({"nonsense": true})));
    assert_eq!(ChatEvent::from_item(&other), None);
}

// spec: EXT-163
#[test]
fn ext_163_the_snippet_is_cut_and_a_message_that_cannot_be_read_has_none() {
    let long = event("$l", &"é".repeat(500));
    assert_eq!(long.preview().chars().count(), MAX_CHAT_PREVIEW);
    let mut hidden = event("$h", "x");
    hidden.content = ChatContent::Undecryptable { reason: ChatUtdReason::MissingKeys };
    assert_eq!(hidden.preview(), "");
    assert_eq!(hidden.to_item("c").envelope.snippet, "");
}

// spec: EXT-163
#[test]
fn ext_163_a_room_is_a_collection_of_kind_room_with_a_summary() {
    let summary = ChatRoomSummary {
        kind: ChatRoomKind::Direct,
        topic: "t".into(),
        children: vec![],
        mentions: 2,
        notify: ChatNotifyMode::Mentions,
        favourite: true,
        encryption: ChatEncryption::Encrypted,
        members: 2,
        last_activity: 1_700_000_000,
        last_message: "see you".into(),
        avatar: Some("mxc://x/a".into()),
    };
    let room = ChatRoom::new("acct", "!r:x", "Ben", Some("!space:x"), 5, summary);
    assert_eq!(room.collection.kind, CollectionKind::Room);
    assert_eq!((room.collection.counts.unread, room.collection.parent.as_deref()), (5, Some("!space:x")));
    room.validate().unwrap();
    round_trip(&room);
    let rooms = ChatRooms { account: "acct".into(), reset: true, rooms: vec![room.clone()], part: None };
    rooms.validate().unwrap();
    round_trip(&rooms);
    let minimal: ChatRoom = serde_json::from_value(json!({"collection": {"id": "!r:x", "account": "a", "kind": "room", "name": "N"}})).unwrap();
    assert_eq!(minimal.summary, ChatRoomSummary::default());
    assert_eq!((minimal.summary.kind, minimal.summary.notify, minimal.summary.encryption), (ChatRoomKind::Room, ChatNotifyMode::All, ChatEncryption::Unknown));
    let mut wrong = room;
    wrong.collection.kind = CollectionKind::Mailbox;
    assert!(wrong.validate().is_err(), "a room list entry is a collection of kind room");
    assert_eq!(serde_json::from_value::<ChatRoomKind>(json!("hologram")).unwrap(), ChatRoomKind::Other("hologram".into()));
}

// spec: EXT-163
#[test]
fn ext_163_limits_refuse_what_is_too_long_or_has_no_id() {
    full_event().validate().unwrap();
    let mut e = full_event();
    e.content = ChatContent::Message(ChatMessage { kind: ChatMsgKind::Text, body: "x".repeat(MAX_CHAT_TEXT + 1), formatted: None, edited: false, attachment: None });
    assert!(e.validate().unwrap_err().to_string().contains("chat.message.body"));
    let breakers: [fn(&mut ChatEvent); 3] = [|e| e.event_id = String::new(), |e| e.sender.user_id = "a\nb".into(), |e| e.send = Some(ChatSendState::Uploading { percent: 101 })];
    for bad in breakers {
        let mut e = full_event();
        bad(&mut e);
        assert!(e.validate().is_err());
    }
    let mut many = full_event();
    many.reactions = (0..=MAX_SMALL_LIST).map(|i| ChatReaction { key: format!("k{i}"), senders: vec![], own: false }).collect();
    assert!(many.validate().is_err());
    let mut crowd = full_event();
    crowd.reactions = vec![ChatReaction { key: "+1".into(), senders: vec!["x".into(); MAX_REACTION_SENDERS + 1], own: false }];
    assert!(crowd.validate().is_err());
    assert!(ChatRooms { account: String::new(), reset: false, rooms: vec![], part: None }.validate().is_err());
}

// spec: EXT-164
#[test]
fn ext_164_a_timeline_has_one_collection_id_and_it_never_clashes() {
    let main = ChatTimeline::room("!r:x");
    let thread = ChatTimeline::thread("!r:x", "$root");
    assert_eq!(main.collection_id(), "room:!r:x");
    assert_eq!(thread.collection_id(), "thread:4:!r:x$root");
    for t in [main.clone(), thread.clone(), ChatTimeline::thread("a:1", "b:2"), ChatTimeline::thread("é", "ü"), ChatTimeline::room("thread:1:a")] {
        assert_eq!(ChatTimeline::from_collection_id(&t.collection_id()), Some(t.clone()), "{}", t.collection_id());
    }
    // the same letters split differently are two timelines
    assert_ne!(ChatTimeline::thread("ab", "c").collection_id(), ChatTimeline::thread("a", "bc").collection_id());
    for not_a_timeline in ["", "x", "room", "thread:99:a", "thread:1:a", "thread:x:ab", "thread:1ab", "thread:2:é"] {
        assert_eq!(ChatTimeline::from_collection_id(not_a_timeline), None, "{not_a_timeline:?}");
    }
    round_trip(&thread);
    assert_eq!(serde_json::to_value(&main).unwrap(), json!({"room": "!r:x"}));
}

// spec: EXT-164
#[test]
fn ext_164_open_close_paginate_and_their_answer_round_trip_and_are_checked() {
    let t = ChatTimeline::thread("!r:x", "$root");
    let open = ChatOpen { account: "a".into(), timeline: t.clone() };
    round_trip(&open);
    open.validate().unwrap();
    round_trip(&ChatClose { account: "a".into(), timeline: t.clone() });
    round_trip(&ChatPaginate { account: "a".into(), timeline: t.clone() });
    assert!(ChatPaginate { account: String::new(), timeline: t.clone() }.validate().is_err());
    assert!(ChatOpen { account: "a".into(), timeline: ChatTimeline::room("") }.validate().is_err());
    let state = ChatTimelineState { collection: t.collection_id(), pagination: ChatPagination::Loading };
    state.validate().unwrap();
    round_trip(&state);
    let defaulted: ChatTimelineState = serde_json::from_value(json!({"collection": "room:!r:x"})).unwrap();
    assert_eq!(defaulted.pagination, ChatPagination::Idle, "the pagination state is part of the answer and starts idle");
    assert!(ChatTimelineState { collection: "inbox".into(), pagination: ChatPagination::Done }.validate().is_err());
    for (p, name) in [(ChatPagination::Idle, "idle"), (ChatPagination::Loading, "loading"), (ChatPagination::Done, "done")] {
        assert_eq!(serde_json::to_value(&p).unwrap(), json!(name));
    }
}

/// What the host does with a batch: the items by id and the order of the ids.
fn host_apply(order: &mut Vec<String>, items: &mut BTreeMap<String, Item>, c: &Changes) {
    if c.reset {
        items.clear();
    }
    for i in &c.upserts {
        items.insert(i.id.clone(), i.clone());
    }
    for d in &c.deletes {
        items.remove(d);
    }
    apply_order(order, c);
}

fn check_same(b: &TimelineBuilder, order: &[String], items: &BTreeMap<String, Item>) {
    assert_eq!(order, b.ids());
    let mut keys: Vec<&String> = items.keys().collect();
    keys.sort();
    let mut ids: Vec<&String> = order.iter().collect();
    ids.sort();
    assert_eq!(keys, ids, "the host holds an item for each id of its list and no other");
}

fn events(ids: &[&str]) -> Vec<ChatEvent> {
    ids.iter().map(|i| event(i, i)).collect()
}

// spec: EXT-164
#[test]
fn ext_164_reset_append_prepend_insert_set_and_remove_leave_the_host_with_the_same_order() {
    let t = ChatTimeline::room("!r:x");
    let mut b = TimelineBuilder::new("acct", &t);
    assert!(b.is_empty());
    let (mut order, mut items) = (Vec::new(), BTreeMap::new());

    b.reset(&events(&["a", "b", "c"]));
    let first = b.finish();
    assert!(first.reset && first.collection == t.collection_id() && first.account == "acct");
    check_changes(&first);
    host_apply(&mut order, &mut items, &first);
    check_same(&b, &order, &items);
    assert_eq!(order, ["a", "b", "c"]);
    assert!(b.is_empty(), "a finished batch leaves nothing behind");

    b.prepend(&events(&["x", "y"]));
    b.append(&events(&["d"]));
    let second = b.finish();
    assert!(!second.reset);
    host_apply(&mut order, &mut items, &second);
    check_same(&b, &order, &items);
    assert_eq!(order, ["x", "y", "a", "b", "c", "d"]);

    // calls that move the places of the later ones after an earlier insert: the batch still lands in the same order
    b.insert(2, &event("n1", "n1"));
    b.remove(0).unwrap();
    b.insert(0, &event("d", "d, edited"));
    b.set(1, &event("y2", "y2")).unwrap();
    b.insert(99, &event("z", "z"));
    let third = b.finish();
    assert!(third.list_diffs.iter().all(|d| d.kind == ListDiffKind::Insert || d.kind == ListDiffKind::Remove));
    host_apply(&mut order, &mut items, &third);
    check_same(&b, &order, &items);
    assert_eq!(order, ["d", "y2", "n1", "a", "b", "c", "z"]);
    assert!(items["d"].envelope.snippet.contains("edited"), "an event that moved is upserted with its new text");
}

fn check_changes(c: &Changes) {
    crate::validate::Validate::validate(c).unwrap();
    check_timeline_changes(c).unwrap();
}

// spec: EXT-164
#[test]
fn ext_164_a_local_echo_that_changes_id_is_one_delete_and_one_insert_in_the_same_batch() {
    let t = ChatTimeline::room("!r:x");
    let mut b = TimelineBuilder::new("acct", &t);
    let (mut order, mut items) = (Vec::new(), BTreeMap::new());
    let mut echo = event("txn-1", "hi");
    echo.send = Some(ChatSendState::Sending);
    b.reset(&[event("a", "a"), echo]);
    host_apply(&mut order, &mut items, &b.finish());

    b.set(1, &event("$real", "hi")).unwrap();
    let batch = b.finish();
    assert_eq!(batch.deletes, ["txn-1"], "the old id is removed");
    assert_eq!(batch.upserts.len(), 1);
    assert_eq!(batch.upserts[0].id, "$real");
    assert_eq!(batch.list_diffs, vec![ListDiff { kind: ListDiffKind::Insert, id: "$real".into(), index: 1 }], "and the new one inserted at the same place");
    host_apply(&mut order, &mut items, &batch);
    assert_eq!(order, ["a", "$real"]);
    assert!(!items.contains_key("txn-1"));
    assert!(ChatEvent::from_item(&items["$real"]).unwrap().send.is_none());

    // the same id is an upsert alone
    let mut edited = event("$real", "hi there");
    edited.content = ChatContent::Message(ChatMessage { kind: ChatMsgKind::Text, body: "hi there".into(), formatted: None, edited: true, attachment: None });
    b.set(1, &edited).unwrap();
    let again = b.finish();
    assert!(again.deletes.is_empty() && again.list_diffs.is_empty());
    assert_eq!(again.upserts.len(), 1);
}

// spec: EXT-164
#[test]
fn ext_164_a_reset_replaces_what_the_host_holds_and_the_builder_refuses_places_that_are_not_there() {
    let t = ChatTimeline::thread("!r:x", "$root");
    let mut b = TimelineBuilder::new("acct", &t);
    let (mut order, mut items) = (Vec::new(), BTreeMap::new());
    b.reset(&events(&["a", "b"]));
    host_apply(&mut order, &mut items, &b.finish());
    b.append(&events(&["c"]));
    b.reset(&events(&["p", "q"]));
    let gap = b.finish();
    assert!(gap.reset);
    assert_eq!(gap.upserts.len(), 2, "what came before the reset in the same batch is dropped");
    host_apply(&mut order, &mut items, &gap);
    check_same(&b, &order, &items);
    assert_eq!(order, ["p", "q"]);
    assert!(b.set(2, &event("x", "x")).is_err());
    assert!(b.remove(2).is_err());
    assert!(b.is_empty(), "a refused call records nothing");
    b.remove(0).unwrap();
    b.insert(0, &event("p", "back"));
    let bounce = b.finish();
    host_apply(&mut order, &mut items, &bounce);
    check_same(&b, &order, &items);
    assert_eq!(order, ["p", "q"]);
}

// spec: EXT-164
#[test]
fn ext_164_a_batch_for_a_timeline_is_checked_item_by_item() {
    let t = ChatTimeline::room("!r:x");
    let mut b = TimelineBuilder::new("acct", &t);
    b.reset(&events(&["a"]));
    let good = b.finish();
    check_timeline_changes(&good).unwrap();

    let mut wrong_collection = good.clone();
    wrong_collection.collection = "inbox".into();
    assert!(check_timeline_changes(&wrong_collection).is_err());

    let mut wrong_family = good.clone();
    wrong_family.upserts[0].family = Family::Post;
    assert!(check_timeline_changes(&wrong_family).is_err());

    let mut wrong_id = good.clone();
    wrong_id.upserts[0].id = "b".into();
    assert!(check_timeline_changes(&wrong_id).is_err(), "an item's id is its event id");

    let mut bad_event = good;
    bad_event.upserts[0] = event("a", &"x".repeat(MAX_CHAT_TEXT + 1)).to_item(&t.collection_id());
    assert!(check_timeline_changes(&bad_event).is_err());
}

// spec: EXT-167, EXT-164
#[test]
fn ext_167_the_media_key_of_an_encrypted_file_is_longer_than_an_id_and_has_its_own_limit() {
    use crate::validate::MAX_MEDIA_KEY;
    // an encrypted file's key is the whole description of the file (address, key, vector, hashes): several hundred bytes, which an id may not be
    let encrypted = format!("{{\"url\":\"mxc://example.org/{}\",\"key\":\"{}\",\"iv\":\"{}\",\"hashes\":{{\"sha256\":\"{}\"}}}}", "a".repeat(24), "k".repeat(180), "i".repeat(40), "h".repeat(60));
    assert!(encrypted.len() > crate::validate::MAX_ID && encrypted.len() < MAX_MEDIA_KEY);
    let mut e = full_event();
    if let ChatContent::Message(m) = &mut e.content {
        let a = m.attachment.as_mut().expect("the full event has a file");
        a.source = encrypted.clone();
        a.thumbnail = Some(encrypted.clone());
    }
    e.sender.avatar = Some(encrypted);
    e.validate().expect("a media key of an encrypted file is valid");
    // but not without a limit, and not with a control character
    let mut long = full_event();
    if let ChatContent::Message(m) = &mut long.content {
        m.attachment.as_mut().unwrap().source = "x".repeat(MAX_MEDIA_KEY + 1);
    }
    assert!(long.validate().unwrap_err().to_string().contains("chat.attachment.source"));
    let mut control = full_event();
    if let ChatContent::Message(m) = &mut control.content {
        m.attachment.as_mut().unwrap().source = "x".repeat(300) + "\n";
    }
    assert!(control.validate().is_err());
}

fn listed(i: usize) -> ChatRoom {
    ChatRoom::new("acct", &format!("!r{i}:x"), &format!("Room {i}"), None, 0, ChatRoomSummary::default())
}

// spec: EXT-309
#[test]
fn ext_309_a_part_round_trips_is_checked_and_a_list_without_one_is_byte_for_byte_what_it_was() {
    // take out the `if self.reset != (part.index == 0)` check of `ChatRooms::validate` and the second and fifth breakers are taken; take out `skip_serializing_if` of `part` and the whole list has a `part: null`
    let first = ChatRooms { account: "acct".into(), reset: true, rooms: vec![listed(1)], part: Some(ChatRoomsPart { index: 0, of: 2 }) };
    let last = ChatRooms { account: "acct".into(), reset: false, rooms: vec![listed(2)], part: Some(ChatRoomsPart { index: 1, of: 2 }) };
    for p in [&first, &last] {
        p.validate().unwrap();
        round_trip(p);
    }
    let breakers: [fn(&mut ChatRooms); 5] = [
        |r| r.part = Some(ChatRoomsPart { index: 0, of: 1 }),
        |r| r.reset = false,
        |r| r.part = Some(ChatRoomsPart { index: 2, of: 2 }),
        |r| r.part = Some(ChatRoomsPart { index: 0, of: MAX_ROOM_PARTS + 1 }),
        |r| r.part = Some(ChatRoomsPart { index: 1, of: 2 }),
    ];
    for bad in breakers {
        let mut r = first.clone();
        bad(&mut r);
        assert!(r.validate().is_err(), "{r:?}");
    }
    let whole = ChatRooms { account: "acct".into(), reset: true, rooms: vec![listed(1)], part: None };
    let json = serde_json::to_value(&whole).unwrap();
    assert!(json.get("part").is_none(), "{json}");
    assert_eq!(json.as_object().unwrap().keys().map(String::as_str).collect::<Vec<_>>(), ["account", "reset", "rooms"]);
    let parsed: ChatRooms = serde_json::from_value(json).unwrap();
    assert_eq!(parsed, whole, "what an add-on that knows no parts sends is read as a whole list");
    assert_eq!(serde_json::to_value(&first).unwrap()["part"], json!({"index": 0, "of": 2}));
}

// spec: EXT-309
#[test]
fn ext_309_a_shale_that_does_not_know_parts_ends_with_the_whole_list_from_the_first_reset_and_the_upserts_after_it() {
    // take out `reset: index == 0` in the add-on's parts (`wire::rooms_reset_to_proto`) or give the others `reset: true`: the old reader keeps only the last part
    #[derive(Deserialize)]
    struct Old {
        #[serde(default)]
        reset: bool,
        #[serde(default)]
        rooms: Vec<ChatRoom>,
    }
    let parts = [
        ChatRooms { account: "acct".into(), reset: true, rooms: (0..3).map(listed).collect(), part: Some(ChatRoomsPart { index: 0, of: 3 }) },
        ChatRooms { account: "acct".into(), reset: false, rooms: (3..5).map(listed).collect(), part: Some(ChatRoomsPart { index: 1, of: 3 }) },
        ChatRooms { account: "acct".into(), reset: false, rooms: (5..6).map(listed).collect(), part: Some(ChatRoomsPart { index: 2, of: 3 }) },
    ];
    let mut shown: Vec<String> = vec!["!gone:x".into()];
    for p in &parts {
        let old: Old = serde_json::from_value(serde_json::to_value(p).unwrap()).unwrap();
        let ids = old.rooms.iter().map(|r| r.collection.id.clone());
        if old.reset {
            shown = ids.collect();
        } else {
            shown.extend(ids);
        }
    }
    assert_eq!(shown, (0..6).map(|i| format!("!r{i}:x")).collect::<Vec<_>>());
}
