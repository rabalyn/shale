use super::*;
use shale_source_protocol::validate::Validate;

fn event() -> EventItem {
    EventItem {
        event_id: "$e1".into(),
        room_id: "!r:x".into(),
        sender: Sender { user_id: "@ada:x".into(), name: "Ada".into(), avatar: Some(MediaKey("mxc://x/ada".into())) },
        ts: 1_700_000_000,
        own: true,
        content: Content::Message(Message {
            kind: MsgKind::Image,
            body: "a.png".into(),
            formatted: Some("<b>a</b>".into()),
            edited: true,
            attachment: Some(Attachment { name: "a.png".into(), mime: "image/png".into(), size: 9, source: MediaKey("mxc://x/a".into()), thumbnail: Some(MediaKey("mxc://x/t".into())), width: 3, height: 2 }),
        }),
        reactions: vec![Reaction { key: "👍".into(), senders: vec!["Ben".into()], own: false }],
        in_reply_to: Some(ReplyTo { event_id: "$e0".into(), sender: "Ben".into(), preview: Some("hi".into()) }),
        thread_root: Some("$root".into()),
        thread: Some(ThreadSummary { reply_count: 2, latest_sender: "Cy".into(), latest_preview: "ok".into() }),
        shield: Shield::Suspect,
        send: Some(SendState::Failed { why: "offline".into(), identities: vec!["@ben:x".into()] }),
        change: Some(Change { kind: ChangeKind::Delete, state: SendState::Uploading { percent: 40 } }),
    }
}

// spec: EXT-163
#[test]
fn ext_163_an_event_of_the_model_is_a_valid_chat_event_with_every_field_kept_and_the_media_as_keys() {
    let p = event_to_proto(&event());
    p.validate().unwrap();
    assert_eq!((p.event_id.as_str(), p.room_id.as_str(), p.ts, p.own, p.shield.clone()), ("$e1", "!r:x", 1_700_000_000, true, ChatShield::Suspect));
    assert_eq!(p.sender.avatar.as_deref(), Some("mxc://x/ada"), "a key, never bytes (EXT-167)");
    let ChatContent::Message(m) = &p.content else { panic!("a message") };
    assert_eq!((m.kind.clone(), m.edited, m.formatted.as_deref()), (ChatMsgKind::Image, true, Some("<b>a</b>")));
    let a = m.attachment.as_ref().unwrap();
    assert_eq!((a.source.as_str(), a.thumbnail.as_deref(), a.width, a.height, a.size), ("mxc://x/a", Some("mxc://x/t"), 3, 2, 9));
    assert_eq!(p.reactions[0].key, "👍");
    assert_eq!(p.in_reply_to.as_ref().map(|r| r.event_id.as_str()), Some("$e0"));
    assert_eq!(p.thread_root.as_deref(), Some("$root"));
    assert_eq!(p.thread.as_ref().map(|t| t.reply_count), Some(2));
    assert_eq!(p.send, Some(ChatSendState::Failed { why: "offline".into(), identities: vec!["@ben:x".into()] }));
    assert_eq!(p.change, Some(ChatChange { kind: ChatChangeKind::Delete, state: ChatSendState::Uploading { percent: 40 } }));
    // it is an item of the family `chat_event` and reads back
    let item = p.to_item("room:!r:x");
    assert_eq!(ChatEvent::from_item(&item), Some(p));
}

// spec: EXT-163
#[test]
fn ext_163_every_kind_of_content_is_mapped() {
    let mut e = event();
    for (content, check) in [(Content::Redacted, "redacted"), (Content::Undecryptable(UtdReason::Historical), "undecryptable"), (Content::State("Ben joined".into()), "state")] {
        e.content = content;
        e.send = None;
        e.change = None;
        let p = event_to_proto(&e);
        p.validate().unwrap();
        let json = serde_json::to_value(&p.content).unwrap();
        assert_eq!(json["type"], check);
    }
    assert_eq!(utd_of(UtdReason::WithheldUnverified), ChatUtdReason::WithheldUnverified);
}

fn room(id: &str, name: &str, kind: RoomKind, children: &[&str]) -> RoomSummary {
    RoomSummary {
        id: id.into(),
        name: name.into(),
        kind,
        topic: "t".into(),
        children: children.iter().map(|c| c.to_string()).collect(),
        unread: 3,
        mentions: 1,
        notify: NotifyMode::Mentions,
        favourite: true,
        encryption: Encryption::Encrypted,
        members: 5,
        last_activity: 10,
        last_message: "hi".into(),
        avatar: None,
    }
}

// spec: EXT-163
#[test]
fn ext_163_a_room_is_a_collection_of_kind_room_with_its_space_as_parent_and_its_counts() {
    let list = [room("!s:x", "Space", RoomKind::Space, &["!r:x"]), room("!r:x", "Room", RoomKind::Room, &[])];
    let rooms = rooms_to_proto("a1", &list);
    for r in &rooms {
        r.validate().unwrap();
    }
    assert_eq!((rooms[0].collection.parent.clone(), rooms[1].collection.parent.clone()), (None, Some("!s:x".to_string())));
    assert_eq!((rooms[1].collection.counts.unread, rooms[1].summary.mentions, rooms[1].summary.notify.clone(), rooms[1].summary.encryption.clone()), (3, 1, ChatNotifyMode::Mentions, ChatEncryption::Encrypted));
    assert_eq!(rooms[0].summary.children, vec!["!r:x".to_string()]);
    let reset = rooms_diff_to_proto("a1", &RoomDiff::Reset(list.to_vec()));
    assert!(reset.reset && reset.rooms.len() == 2);
    reset.validate().unwrap();
    let one = rooms_diff_to_proto("a1", &RoomDiff::Upsert(list[1].clone()));
    assert!(!one.reset && one.rooms.len() == 1);
}

// spec: EXT-165
#[test]
fn ext_165_the_answers_of_the_chat_are_notices_and_the_ones_that_are_not_are_none() {
    let n = notice_of(&ChatUpdate::NotSent { room: "!r".into(), message: Outgoing { body: "hello".into(), html: None }, why: "no".into() }).unwrap();
    assert!(matches!(&n, ChatNotice::NotSent { room, why, .. } if room == "!r" && why == "no"));
    n.validate().unwrap();
    assert_eq!(notice_of(&ChatUpdate::UploadLimit(Some(5))), Some(ChatNotice::UploadLimit { bytes: Some(5) }));
    assert_eq!(notice_of(&ChatUpdate::Pagination { id: TimelineId::thread("!r", "$t"), state: Pagination::Done }), Some(ChatNotice::Pagination { collection: ChatTimeline::thread("!r", "$t").collection_id(), state: ChatPagination::Done }));
    assert_eq!(notice_of(&ChatUpdate::Error("x".into())), Some(ChatNotice::Error { message: "x".into() }));
    for none in [ChatUpdate::Rooms(vec![]), ChatUpdate::Restarted, ChatUpdate::Media { key: MediaKey("k".into()), result: Ok(vec![]) }, ChatUpdate::Timeline { id: TimelineId::room("!r"), diffs: vec![] }] {
        assert_eq!(notice_of(&none), None, "{none:?}");
    }
    let account = notice_of(&ChatUpdate::Account(AccountInfo { display_name: "Ada".into(), sync: SyncState::Error("down".into()), trust: TrustState::NeedsRecoveryKey, backup: BackupStatus::On, avatar: None })).unwrap();
    account.validate().unwrap();
    assert!(matches!(account, ChatNotice::Account { info } if info.sync == ChatSync::Error { message: "down".into() } && info.trust == ChatTrustState::NeedsRecoveryKey && info.backup == ChatBackup::On));
}

// spec: EXT-500, CHAT-583
#[test]
fn chat_583_the_question_about_held_messages_and_its_answer_cross_the_wire() {
    let n = notice_of(&ChatUpdate::Held { room: "!r:x".into(), count: 3, set: 7 }).unwrap();
    assert_eq!(n, ChatNotice::Held { room: "!r:x".into(), count: 3, set: 7 });
    n.validate().unwrap();
    for send in [true, false] {
        assert_eq!(command_from_proto(&ChatCmd::Held { room: "!r:x".into(), send, set: 7 }, &no_blob).unwrap(), ChatCommand::Held { room: "!r:x".into(), send, set: 7 });
    }
}

fn no_blob(_: &BlobHandle) -> Result<Vec<u8>, String> {
    Err("no blob here".into())
}

// spec: EXT-165, EXT-167
#[test]
fn ext_165_a_command_of_the_protocol_is_the_models_and_a_file_is_read_from_its_blob_handle() {
    let timeline = ChatTimeline::thread("!r", "$root");
    let message = ChatOutgoing { body: "hi".into(), html: Some("<b>hi</b>".into()) };
    let got = command_from_proto(&ChatCmd::Reply { timeline: timeline.clone(), to: "$e".into(), message: message.clone() }, &no_blob).unwrap();
    assert_eq!(got, ChatCommand::Reply { timeline: TimelineId::thread("!r", "$root"), to: "$e".into(), message: Outgoing { body: "hi".into(), html: Some("<b>hi</b>".into()) } });
    let blob = BlobHandle { path: "spool/a".into(), size: 3, sha256: "0".repeat(64) };
    let file = ChatCmd::SendFile { room: "!r".into(), file: ChatFileOut { name: "a.txt".into(), mime: "text/plain".into(), blob: blob.clone() } };
    let ChatCommand::SendFile { room, file } = command_from_proto(&file, &|b| (b == &blob).then(|| b"abc".to_vec()).ok_or_else(|| "other".to_string())).unwrap() else { panic!("a file") };
    assert_eq!((room.as_str(), file.name.as_str(), file.mime.as_str(), file.bytes.as_slice()), ("!r", "a.txt", "text/plain", &b"abc"[..]));
    assert_eq!(command_from_proto(&ChatCmd::SendFile { room: "!r".into(), file: ChatFileOut { name: "a".into(), mime: "x/y".into(), blob } }, &no_blob).unwrap_err(), "no blob here");
    assert_eq!(command_from_proto(&ChatCmd::SetNotifyMode { room: "!r".into(), mode: ChatNotifyMode::Mute }, &no_blob).unwrap(), ChatCommand::SetNotifyMode { room: "!r".into(), mode: NotifyMode::Mute });
    assert_eq!(
        command_from_proto(&ChatCmd::RetryChange { timeline: ChatTimeline::room("!r"), item: "$e".into(), kind: ChatChangeKind::Edit }, &no_blob).unwrap(),
        ChatCommand::RetryChange { timeline: TimelineId::room("!r"), item: "$e".into(), kind: ChangeKind::Edit }
    );
}

// spec: EXT-165
#[test]
fn ext_165_a_name_this_version_does_not_know_is_refused_and_the_sending_settings_are_the_services() {
    assert!(command_from_proto(&ChatCmd::Other, &no_blob).is_err());
    assert!(command_from_proto(&ChatCmd::SetNotifyMode { room: "!r".into(), mode: ChatNotifyMode::Other("loud".into()) }, &no_blob).unwrap_err().contains("loud"));
    assert!(command_from_proto(&ChatCmd::ResolveIdentity { user: "@a:x".into(), action: ChatIdentityAction::Other("burn".into()) }, &no_blob).is_err());
    assert!(command_from_proto(&ChatCmd::DiscardChange { timeline: ChatTimeline::room("!r"), item: "$e".into(), kind: ChatChangeKind::Other("x".into()) }, &no_blob).is_err());
    let policy = ChatCmd::Policy { exclude_insecure: true, receipts: ChatReceiptMode::Private };
    assert!(command_from_proto(&policy, &no_blob).is_err(), "it is no command of a timeline");
    assert_eq!(policy_from_proto(&policy), Some(SendPolicy { exclude_insecure: true, receipts: ReceiptMode::Private }));
    assert_eq!(policy_from_proto(&ChatCmd::UploadLimit), None);
}

// spec: EXT-166
#[test]
fn ext_166_the_emoji_comparison_is_the_confirm_emoji_step_and_the_recovery_key_goes_in_once_without_being_printed() {
    let update = TrustUpdate::Verify(Verify::Emoji { device: "DEV".into(), emoji: vec![Emoji { symbol: "🐶".into(), name: "Dog".into() }, Emoji { symbol: "🔒".into(), name: "Lock".into() }] });
    let p = trust_to_proto(&update);
    p.validate().unwrap();
    let ChatTrustUpdate::Verify { verify: ChatVerify::Emoji { device, step } } = p else { panic!("emoji") };
    assert_eq!(device, "DEV");
    assert_eq!(step, FlowStep::ConfirmEmoji { emoji: vec!["🐶 Dog".into(), "🔒 Lock".into()] });
    let recover = trust_to_proto(&TrustUpdate::Recover(Recover::Restoring { done: 1, total: 4 }));
    assert_eq!(recover, ChatTrustUpdate::Recover { recover: ChatRecover::Restoring { done: 1, total: 4 } });
    let devices = trust_to_proto(&TrustUpdate::Devices(vec![DeviceRow { id: "D".into(), name: "Laptop".into(), verified: true, this: true }]));
    devices.validate().unwrap();
    let cmd = trust_cmd_from_proto(&ChatTrustCmd::Recover { key: ChatSecret::new("EsTc secret key") }).unwrap();
    assert!(!format!("{cmd:?}").contains("secret"), "{cmd:?}");
    assert!(matches!(cmd, TrustCmd::Recover(k) if k.expose() == "EsTc secret key"));
    assert_eq!(trust_cmd_from_proto(&ChatTrustCmd::Request { device: Some("D".into()) }).unwrap(), TrustCmd::Request { device: Some("D".into()) });
    assert!(trust_cmd_from_proto(&ChatTrustCmd::Other).is_err());
}

/// Every message of a room list: one line of the wire, valid, in order, and together the rooms of the list, none dropped.
fn assert_list_in_parts(list: &[RoomSummary], sent: &RoomsOut, parts_expected: bool) {
    let want: Vec<String> = rooms_to_proto("a1", list).iter().map(|r| r.collection.id.clone()).collect();
    let mut got = Vec::new();
    for (i, m) in sent.messages.iter().enumerate() {
        let line = shale_source_protocol::framing::message_line(&shale_source_protocol::framing::Message::notification(CHAT_ROOMS, m)).expect("one part is one line");
        assert!(line.len() <= shale_source_protocol::framing::MAX_LINE + 1);
        m.validate().expect("every part is valid by itself");
        assert_eq!(m.reset, i == 0, "only the first part resets");
        match &m.part {
            Some(p) => assert_eq!((p.index as usize, p.of as usize), (i, sent.messages.len())),
            None => assert_eq!((sent.messages.len(), parts_expected), (1, false)),
        }
        got.extend(m.rooms.iter().map(|r| r.collection.id.clone()));
    }
    assert_eq!(parts_expected, sent.messages.len() > 1);
    assert_eq!(got, want, "the same rooms in the same order");
}

// spec: EXT-309
#[test]
fn ext_309_a_list_of_more_than_one_line_goes_in_parts_that_each_fit_and_arrive_whole_and_in_order() {
    // take out the `used + size > part_cap` test in `rooms_reset_to_proto`: a part passes 1 MiB and `message_line` fails
    let fat: Vec<RoomSummary> = (0..700)
        .map(|i| {
            let mut r = room(&format!("!r{i}:x"), &format!("Room {i}"), RoomKind::Room, &[]);
            r.topic = "x".repeat(3000);
            r
        })
        .collect();
    assert!(serde_json::to_vec(&rooms_diff_to_proto("a1", &RoomDiff::Reset(fat.clone()))).unwrap().len() > shale_source_protocol::framing::MAX_LINE, "more than one line");
    let sent = rooms_reset_to_proto("a1", &fat);
    assert!(sent.messages.len() >= 2 && sent.shortened.is_empty() && sent.left_out == 0);
    assert_list_in_parts(&fat, &sent, true);
}

// spec: EXT-309
#[test]
fn ext_309_a_list_of_more_than_ten_thousand_rooms_goes_in_parts_of_at_most_ten_thousand() {
    // take out the `current.len() >= MAX_ENTRIES` test in `rooms_reset_to_proto`: a part has more rooms than the host takes and `validate` fails
    let many: Vec<RoomSummary> = (0..25_000).map(|i| room(&format!("!r{i}:x"), "R", RoomKind::Room, &[])).collect();
    let sent = rooms_reset_to_proto("a1", &many);
    assert!(sent.messages.len() >= 3);
    assert_list_in_parts(&many, &sent, true);
    assert!(sent.messages.iter().all(|m| m.rooms.len() <= shale_source_protocol::validate::MAX_ENTRIES));
}

// spec: EXT-309
#[test]
fn ext_309_a_list_that_fits_is_one_message_without_a_part_exactly_as_before() {
    // take out the `total <= whole_cap` early return in `rooms_reset_to_proto`: the small list gets a part
    let list = [room("!s:x", "Space", RoomKind::Space, &["!r:x"]), room("!r:x", "Room", RoomKind::Room, &[])];
    let sent = rooms_reset_to_proto("a1", &list);
    assert_eq!(sent.messages.len(), 1);
    assert_list_in_parts(&list, &sent, false);
    let old = serde_json::to_vec(&rooms_diff_to_proto("a1", &RoomDiff::Reset(list.to_vec()))).unwrap();
    assert_eq!(serde_json::to_vec(&sent.messages[0]).unwrap(), old, "byte for byte");
    assert!(!String::from_utf8(old).unwrap().contains("part"));
    let empty = rooms_reset_to_proto("a1", &[]);
    assert_eq!(empty.messages.len(), 1, "an empty list is a list too, and it resets");
    assert!(empty.messages[0].reset && empty.messages[0].rooms.is_empty());
}

// spec: EXT-309
#[test]
fn ext_309_a_room_that_is_too_big_by_itself_is_sent_with_the_children_that_fit_and_named_and_no_room_is_dropped() {
    // take out the `fit_room` call in `rooms_reset_to_proto`: the space is a line of its own that is too long and `message_line` fails
    let children: Vec<String> = (0..10_000).map(|i| format!("!{i:0>254}")).collect();
    assert!(children.iter().all(|c| c.len() == 255));
    let child_refs: Vec<&str> = children.iter().map(String::as_str).collect();
    let mut other = room("!r:x", "Room", RoomKind::Room, &[]);
    other.topic = "x".repeat(3000);
    let list = [room("!s:x", "Big space", RoomKind::Space, &child_refs), other];
    let sent = rooms_reset_to_proto("a1", &list);
    assert_list_in_parts(&list, &sent, true);
    assert_eq!(sent.shortened, vec![("!s:x".to_string(), "Big space".to_string())]);
    let space = sent.messages.iter().flat_map(|m| &m.rooms).find(|r| r.collection.id == "!s:x").unwrap();
    assert!(!space.summary.children.is_empty() && space.summary.children.len() < children.len());
    assert_eq!(space.summary.children[..], children[..space.summary.children.len()], "the first children, in order");
}
