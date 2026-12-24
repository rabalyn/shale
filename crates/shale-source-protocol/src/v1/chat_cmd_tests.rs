use crate::v1::*;
use crate::validate::Validate;
use serde_json::json;

const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn round_trip<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(v: &T) {
    let text = serde_json::to_string(v).unwrap();
    assert_eq!(&serde_json::from_str::<T>(&text).unwrap(), v, "{text}");
}

fn msg(text: &str) -> ChatOutgoing {
    ChatOutgoing { body: text.into(), html: Some(format!("<p>{text}</p>")) }
}

fn room_tl() -> ChatTimeline {
    ChatTimeline::room("!r:x")
}

fn thread_tl() -> ChatTimeline {
    ChatTimeline::thread("!r:x", "$root")
}

fn blob() -> BlobHandle {
    BlobHandle { path: "chat/a1/photo.png".into(), size: 12, sha256: HASH.into() }
}

fn every_command() -> Vec<(&'static str, ChatCmd)> {
    vec![
        ("send", ChatCmd::Send { room: "!r:x".into(), message: msg("hi") }),
        ("send_file", ChatCmd::SendFile { room: "!r:x".into(), file: ChatFileOut { name: "photo.png".into(), mime: "image/png".into(), blob: blob() } }),
        ("send_thread", ChatCmd::SendThread { room: "!r:x".into(), root: "$root".into(), message: msg("hi") }),
        ("reply", ChatCmd::Reply { timeline: thread_tl(), to: "$e".into(), message: msg("hi") }),
        ("edit", ChatCmd::Edit { timeline: room_tl(), item: "$e".into(), message: msg("hi") }),
        ("delete", ChatCmd::Delete { room: "!r:x".into(), item: "$e".into(), reason: Some("spam".into()) }),
        ("react", ChatCmd::React { timeline: room_tl(), item: "$e".into(), key: "+1".into() }),
        ("cancel", ChatCmd::Cancel { room: "!r:x".into(), item: "txn".into() }),
        ("retry", ChatCmd::Retry { room: "!r:x".into(), item: "txn".into() }),
        ("retry_change", ChatCmd::RetryChange { timeline: room_tl(), item: "$e".into(), kind: ChatChangeKind::Edit }),
        ("discard_change", ChatCmd::DiscardChange { timeline: room_tl(), item: "$e".into(), kind: ChatChangeKind::Delete }),
        ("typing", ChatCmd::Typing { room: "!r:x".into(), on: true }),
        ("mark_read", ChatCmd::MarkRead { room: "!r:x".into(), public: false }),
        ("set_notify_mode", ChatCmd::SetNotifyMode { room: "!r:x".into(), mode: ChatNotifyMode::Mute }),
        ("set_favourite", ChatCmd::SetFavourite { room: "!r:x".into(), on: true }),
        ("upload_limit", ChatCmd::UploadLimit),
        ("resolve_identity", ChatCmd::ResolveIdentity { user: "@ben:x".into(), action: ChatIdentityAction::Pin }),
        ("policy", ChatCmd::Policy { exclude_insecure: true, receipts: ChatReceiptMode::Private }),
        ("held", ChatCmd::Held { room: "!r:x".into(), send: true, set: 7 }),
    ]
}

// spec: EXT-165
#[test]
fn ext_165_every_command_is_one_typed_request_that_round_trips_under_its_name() {
    for (name, cmd) in every_command() {
        let v = serde_json::to_value(&cmd).unwrap();
        assert_eq!(v["command"], json!(name), "{v}");
        round_trip(&cmd);
        let params = ChatCommandParams { account: "acct".into(), command: cmd, connection: None, send_id: None };
        round_trip(&params);
        params.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    assert_eq!(every_command().len(), 19, "the commands of the chat view, one by one");
    assert_eq!(serde_json::to_value(ChatCmd::UploadLimit).unwrap(), json!({"command": "upload_limit"}));
}

// spec: EXT-165
#[test]
fn ext_165_chat_has_its_own_request_names_and_never_uses_invoke() {
    assert_eq!(CHAT_COMMAND, "chat/command");
    assert_eq!(CHAT_METHODS, ["chat/open", "chat/close", "chat/paginate", "chat/command", "chat/trust", "chat/fetch_media", "chat/archive_file", "chat/archive_refresh", "chat/archive_catch_up", "chat/stored"]);
    for m in CHAT_METHODS.iter().chain(&[CHAT_ROOMS, CHAT_UPDATE, ACCOUNT_OPEN, ACCOUNT_CLOSE, ACCOUNT_SESSION, NET_ALLOW]) {
        assert_ne!(*m, methods::INVOKE);
        assert!(!methods::ALL.contains(m), "{m} is a method of 1.2 and not of the frozen list of 1.0");
    }
    assert_eq!((CHAT_ROOMS, CHAT_UPDATE), ("chat/rooms", "chat/update"));
    assert_eq!((ACCOUNT_OPEN, ACCOUNT_CLOSE, ACCOUNT_SESSION, NET_ALLOW), ("account/open", "account/close", "account/session", "net/allow"));
    let mut names: Vec<&str> = CHAT_METHODS.to_vec();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), CHAT_METHODS.len());
}

// spec: EXT-165
#[test]
fn ext_165_a_command_this_version_does_not_know_is_other_and_is_refused() {
    let c: ChatCmd = serde_json::from_value(json!({"command": "poll_create", "room": "!r:x"})).unwrap();
    assert_eq!(c, ChatCmd::Other);
    assert!(ChatCommandParams { account: "a".into(), command: c, connection: None, send_id: None }.validate().is_err());
    let kind: ChatChangeKind = serde_json::from_value(json!("hologram")).unwrap();
    let bad_kind = ChatCmd::RetryChange { timeline: room_tl(), item: "$e".into(), kind };
    assert!(bad_kind.validate().is_err(), "a change this version does not know is not retried");
    assert!(ChatCmd::SetNotifyMode { room: "!r:x".into(), mode: ChatNotifyMode::Other("loud".into()) }.validate().is_err());
    assert!(ChatCmd::Policy { exclude_insecure: false, receipts: ChatReceiptMode::Other("x".into()) }.validate().is_err());
    assert!(ChatCmd::ResolveIdentity { user: "@a:x".into(), action: ChatIdentityAction::Other("x".into()) }.validate().is_err());
}

// spec: EXT-165
#[test]
fn ext_165_a_command_is_checked_for_ids_and_sizes_and_never_prints_the_text() {
    let long = ChatOutgoing { body: "x".repeat(MAX_CHAT_TEXT + 1), html: None };
    assert!(ChatCmd::Send { room: "!r:x".into(), message: long }.validate().is_err());
    assert!(ChatCmd::Send { room: String::new(), message: msg("hi") }.validate().is_err());
    assert!(ChatCmd::Reply { timeline: ChatTimeline::room(""), to: "$e".into(), message: msg("hi") }.validate().is_err());
    assert!(ChatCommandParams { account: String::new(), command: ChatCmd::UploadLimit, connection: None, send_id: None }.validate().is_err());
    let mut file = ChatFileOut { name: "photo.png".into(), mime: "image/png".into(), blob: blob() };
    file.blob.path = "../escape".into();
    assert!(ChatCmd::SendFile { room: "!r:x".into(), file }.validate().is_err(), "an upload is a plain path in the spool");
    let shown = format!("{:?}", ChatCmd::Send { room: "!r:x".into(), message: msg("my secret plan") });
    assert!(!shown.contains("secret plan") && shown.contains("characters"), "{shown}");
}

// spec: EXT-165
#[test]
fn ext_165_the_answers_are_notices_that_round_trip_and_an_unknown_one_is_other() {
    let notices = [
        ChatNotice::Account {
            info: ChatAccountInfo { display_name: "Ann".into(), avatar: Some("mxc://x/a".into()), sync: ChatSync::Error { message: "offline".into() }, trust: ChatTrustState::NeedsRecoveryKey, backup: ChatBackup::Restoring },
        },
        ChatNotice::Pagination { collection: room_tl().collection_id(), state: ChatPagination::Done },
        ChatNotice::Trust { update: ChatTrustUpdate::Backup { backup: ChatBackup::On } },
        ChatNotice::Queued { room: "!r:x".into() },
        ChatNotice::NotSent { room: "!r:x".into(), message: msg("hi"), why: "no room".into() },
        ChatNotice::NotSentIn { timeline: thread_tl(), reply: Some("$e".into()), message: msg("hi"), why: "x".into() },
        ChatNotice::FileQueued { room: "!r:x".into(), name: "a.png".into() },
        ChatNotice::FileNotSent { room: "!r:x".into(), name: "a.png".into(), why: "too big".into() },
        ChatNotice::UploadLimit { bytes: Some(50 << 20) },
        ChatNotice::UploadLimit { bytes: None },
        ChatNotice::EditNotSent { timeline: room_tl(), item: "$e".into(), message: msg("hi"), why: "x".into() },
        ChatNotice::DeleteFailed { room: "!r:x".into(), item: "$e".into(), why: "x".into() },
        ChatNotice::NotifyModeFailed { room: "!r:x".into(), why: "x".into() },
        ChatNotice::FavouriteFailed { room: "!r:x".into(), why: "x".into() },
        ChatNotice::KeysArrived { rooms: vec!["!r:x".into()] },
        ChatNotice::ArchiveTouched { room: "!r:x".into(), events: vec!["$e".into()] },
        ChatNotice::Error { message: "something went wrong".into() },
    ];
    for n in notices {
        round_trip(&n);
        let wrapped = ChatNotification { account: "acct".into(), notice: n, connection: None, send_id: None };
        round_trip(&wrapped);
        wrapped.validate().unwrap();
    }
    let queued = serde_json::to_value(ChatNotification { account: "a".into(), notice: ChatNotice::Queued { room: "!r:x".into() }, connection: None, send_id: None }).unwrap();
    assert_eq!(queued, json!({"account": "a", "notice": {"notice": "queued", "room": "!r:x"}}));
    assert_eq!(serde_json::from_value::<ChatNotice>(json!({"notice": "poll_started", "x": 1})).unwrap(), ChatNotice::Other);
    assert!(ChatNotification { account: "a".into(), notice: ChatNotice::Error { message: "x".repeat(5000) }, connection: None, send_id: None }.validate().is_err());
    assert!(ChatNotice::NotSent { room: "!r:x".into(), message: msg("hi"), why: "x".repeat(5000) }.validate().is_err());
}

// spec: EXT-308, EXT-165, #1532
#[test]
fn ext_165_the_connection_number_is_optional_on_the_wire_and_goes_round() {
    // to fail: take `skip_serializing_if` off a `connection` field, or `default`
    let cmd = json!({"account": "a", "command": {"command": "upload_limit"}});
    let read: ChatCommandParams = serde_json::from_value(cmd.clone()).unwrap();
    assert_eq!(read.connection, None, "an older host names no connection");
    assert_eq!(serde_json::to_value(&read).unwrap(), cmd, "none is not written");
    let numbered = ChatCommandParams { connection: Some(7), ..read };
    assert_eq!(serde_json::to_value(&numbered).unwrap()["connection"], json!(7));
    round_trip(&numbered);
    let note = json!({"account": "a", "notice": {"notice": "queued", "room": "!r:x"}});
    let read: ChatNotification = serde_json::from_value(note.clone()).unwrap();
    assert_eq!(read.connection, None, "an add-on that does not know the field sends none");
    assert_eq!(serde_json::to_value(&read).unwrap(), note, "none is not written");
    let numbered = ChatNotification { connection: Some(u64::MAX), ..read };
    assert_eq!(serde_json::to_value(&numbered).unwrap()["connection"], json!(u64::MAX));
    round_trip(&numbered);
    numbered.validate().unwrap();
}

// spec: EXT-166
#[test]
fn ext_166_every_trust_command_round_trips_and_the_recovery_key_is_never_printed() {
    let key = ChatSecret::new("EsTx 1234 abcd");
    let cmds = [
        ("list_devices", ChatTrustCmd::ListDevices),
        ("request", ChatTrustCmd::Request { device: Some("DEV1".into()) }),
        ("request", ChatTrustCmd::Request { device: None }),
        ("accept", ChatTrustCmd::Accept),
        ("confirm", ChatTrustCmd::Confirm),
        ("mismatch", ChatTrustCmd::Mismatch),
        ("cancel", ChatTrustCmd::Cancel),
        ("recover", ChatTrustCmd::Recover { key: key.clone() }),
    ];
    for (name, command) in cmds {
        assert_eq!(serde_json::to_value(&command).unwrap()["cmd"], json!(name));
        let p = ChatTrustParams { account: "acct".into(), command };
        round_trip(&p);
        p.validate().unwrap();
        let shown = format!("{p:?}");
        assert!(!shown.contains("EsTx"), "the recovery key is not printed: {shown}");
    }
    assert_eq!(serde_json::to_value(ChatTrustCmd::Recover { key }).unwrap(), json!({"cmd": "recover", "key": "EsTx 1234 abcd"}), "it travels once, in the request");
    assert!(ChatTrustParams { account: "a".into(), command: ChatTrustCmd::Recover { key: ChatSecret::new("  ") } }.validate().is_err());
    assert!(ChatTrustParams { account: "a".into(), command: ChatTrustCmd::Other }.validate().is_err());
    assert_eq!(serde_json::from_value::<ChatTrustCmd>(json!({"cmd": "qr_scan"})).unwrap(), ChatTrustCmd::Other, "there is no QR step");
}

// spec: EXT-166
#[test]
fn ext_166_the_emoji_comparison_is_the_flow_step_confirm_emoji_and_no_answer_type_holds_the_key() {
    let entries: Vec<String> = [("🐶", "Dog"), ("🔒", "Lock"), ("📎", "Paper clip")].iter().map(|(s, n)| emoji_entry(s, n)).collect();
    assert_eq!(entries[2], "📎 Paper clip");
    assert_eq!(split_emoji_entry(&entries[2]), ("📎", "Paper clip"));
    assert_eq!(split_emoji_entry("🐶"), ("🐶", ""));
    let step = FlowStep::ConfirmEmoji { emoji: entries };
    let updates = [
        ChatTrustUpdate::Devices { devices: vec![ChatDevice { id: "D1".into(), name: "Laptop".into(), verified: true, this: true }, ChatDevice { id: "D2".into(), name: String::new(), verified: false, this: false }] },
        ChatTrustUpdate::Verify { verify: ChatVerify::Idle },
        ChatTrustUpdate::Verify { verify: ChatVerify::Incoming { device: "D2".into() } },
        ChatTrustUpdate::Verify { verify: ChatVerify::Waiting { device: "D2".into() } },
        ChatTrustUpdate::Verify { verify: ChatVerify::Emoji { device: "D2".into(), step: step.clone() } },
        ChatTrustUpdate::Verify { verify: ChatVerify::Confirmed },
        ChatTrustUpdate::Verify { verify: ChatVerify::Done },
        ChatTrustUpdate::Verify { verify: ChatVerify::Cancelled { reason: "the other device cancelled".into() } },
        ChatTrustUpdate::Recover { recover: ChatRecover::Idle },
        ChatTrustUpdate::Recover { recover: ChatRecover::Working },
        ChatTrustUpdate::Recover { recover: ChatRecover::Restoring { done: 2, total: 9 } },
        ChatTrustUpdate::Recover { recover: ChatRecover::Done },
        ChatTrustUpdate::Recover { recover: ChatRecover::Failed { message: "the key does not fit".into() } },
        ChatTrustUpdate::Backup { backup: ChatBackup::Busy },
    ];
    for u in updates {
        round_trip(&u);
        u.validate().unwrap();
        let notice = ChatNotice::Trust { update: u };
        round_trip(&notice);
    }
    let wrong = ChatTrustUpdate::Verify { verify: ChatVerify::Emoji { device: "D2".into(), step: FlowStep::ShowQr { data: "x".into() } } };
    assert!(wrong.validate().is_err(), "the comparison is ConfirmEmoji, no QR");
    let eight = FlowStep::ConfirmEmoji { emoji: vec!["a b".into(); MAX_EMOJI + 1] };
    assert!(ChatTrustUpdate::Verify { verify: ChatVerify::Emoji { device: "D".into(), step: eight } }.validate().is_err());
    assert_eq!(serde_json::from_value::<ChatTrustUpdate>(json!({"update": "qr"})).unwrap(), ChatTrustUpdate::Other);
    assert_eq!(serde_json::from_value::<ChatVerify>(json!({"state": "qr"})).unwrap(), ChatVerify::Other);
    assert!(ChatTrustUpdate::Devices { devices: vec![ChatDevice { id: String::new(), name: String::new(), verified: false, this: false }] }.validate().is_err());
}

// spec: EXT-167
#[test]
fn ext_167_media_and_uploads_are_blob_handles_and_never_bytes() {
    let req = ChatFetchMedia { account: "acct".into(), key: "mxc://x/abc".into(), max: 25 << 20 };
    round_trip(&req);
    req.validate().unwrap();
    assert!(ChatFetchMedia { max: 0, ..req.clone() }.validate().is_err());
    assert!(ChatFetchMedia { max: MAX_CHAT_BLOB_BYTES + 1, ..req.clone() }.validate().is_err());
    assert!(ChatFetchMedia { key: String::new(), ..req }.validate().is_err());

    let answer = ChatMediaBlob { blob: blob() };
    round_trip(&answer);
    let v = serde_json::to_value(&answer).unwrap();
    let mut keys: Vec<String> = v["blob"].as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["path", "sha256", "size"], "a handle, never inline bytes");
    answer.validate_within(12).unwrap();
    assert!(answer.validate_within(11).is_err(), "the host checks the cap again");
    assert!(ChatMediaBlob { blob: BlobHandle { path: "/etc/passwd".into(), ..blob() } }.validate_within(100).is_err());
    assert!(ChatMediaBlob { blob: BlobHandle { sha256: "zz".into(), ..blob() } }.validate_within(100).is_err());

    let upload = serde_json::to_value(ChatCmd::SendFile { room: "!r:x".into(), file: ChatFileOut { name: "p.png".into(), mime: "image/png".into(), blob: blob() } }).unwrap();
    assert_eq!(upload["file"]["blob"]["size"], json!(12));
    assert!(upload["file"].get("bytes").is_none() && upload["file"].get("data").is_none());
}

fn echo_event() -> ChatEvent {
    let mut e = sample_event("$e1");
    e.send = Some(ChatSendState::Sending);
    e
}

fn sample_event(id: &str) -> ChatEvent {
    ChatEvent {
        event_id: id.into(),
        room_id: "!r:x".into(),
        sender: ChatSender { user_id: "@ann:x".into(), name: "Ann".into(), avatar: None },
        ts: 5,
        own: false,
        content: ChatContent::Message(ChatMessage { kind: ChatMsgKind::Text, body: "hi".into(), formatted: None, edited: true, attachment: None }),
        reactions: vec![],
        in_reply_to: None,
        thread_root: None,
        thread: None,
        shield: ChatShield::Unverified,
        send: None,
        change: None,
    }
}

// spec: EXT-169
#[test]
fn ext_169_the_archive_requests_and_their_answers_round_trip_and_are_checked() {
    let refresh = ChatArchiveRefresh { account: "acct".into(), room: "!r:x".into(), events: vec!["$a".into(), "$b".into()] };
    round_trip(&refresh);
    refresh.validate().unwrap();
    let catch_up = ChatArchiveCatchUp { account: "acct".into(), room: "!r:x".into(), anchors: vec!["blk1".into()], limit: 300 };
    round_trip(&catch_up);
    catch_up.validate().unwrap();
    assert!(ChatArchiveCatchUp { limit: 0, ..catch_up.clone() }.validate().is_err());
    assert!(ChatArchiveCatchUp { limit: MAX_CATCH_UP_LIMIT + 1, ..catch_up }.validate().is_err());
    let too_many = ChatArchiveRefresh { events: (0..=MAX_ARCHIVE_EVENTS).map(|i| format!("$e{i}")).collect(), ..refresh.clone() };
    assert!(too_many.validate().is_err(), "the host asks in pages");
    assert!(ChatArchiveRefresh { room: String::new(), ..refresh }.validate().is_err());

    let answer = ChatArchiveEvents { room: "!r:x".into(), events: vec![sample_event("$a")], failed: vec!["$b".into()] };
    round_trip(&answer);
    answer.validate().unwrap();
    assert_eq!(answer.events[0].shield, ChatShield::Unverified, "the shield travels so that the archive can say it (SEC-052)");
    let with_echo = ChatArchiveEvents { events: vec![echo_event()], ..answer.clone() };
    assert!(with_echo.validate().is_err(), "the archive never takes a local echo (CHAT-511)");
    let long = ChatArchiveEvents { events: (0..=MAX_ARCHIVE_EVENTS).map(|i| sample_event(&format!("$e{i}"))).collect(), ..answer };
    assert!(long.validate().is_err());
    assert_eq!(CHAT_ARCHIVE_FILE, "chat/archive_file");
    assert_eq!((CHAT_ARCHIVE_REFRESH, CHAT_ARCHIVE_CATCH_UP), ("chat/archive_refresh", "chat/archive_catch_up"));
    let touched = ChatNotice::ArchiveTouched { room: "!r:x".into(), events: vec!["$a".into()] };
    touched.validate().unwrap();
    assert!(ChatNotice::ArchiveTouched { room: "!r:x".into(), events: vec![String::new()] }.validate().is_err());
}

const GOOD_ID: &str = "0123456789abcdef0123456789abcdef";

// spec: EXT-414
#[test]
fn ext_414_the_send_id_is_optional_on_the_wire_comes_back_and_is_32_lower_case_hex_digits() {
    // to fail: take `skip_serializing_if` or `default` off a `send_id` field, or let `check_send_id` accept any text
    let cmd = json!({"account": "a", "command": {"command": "upload_limit"}});
    let read: ChatCommandParams = serde_json::from_value(cmd.clone()).unwrap();
    assert_eq!(read.send_id, None, "an older host sends none");
    assert_eq!(serde_json::to_value(&read).unwrap(), cmd, "none is not written");
    let with = ChatCommandParams { send_id: Some(GOOD_ID.into()), ..read };
    assert_eq!(serde_json::to_value(&with).unwrap()["send_id"], json!(GOOD_ID));
    round_trip(&with);
    with.validate().unwrap();
    let note = json!({"account": "a", "notice": {"notice": "queued", "room": "!r:x"}});
    let read: ChatNotification = serde_json::from_value(note.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), note, "an add-on that does not know the field sends none");
    let with = ChatNotification { send_id: Some(GOOD_ID.into()), ..read };
    round_trip(&with);
    with.validate().unwrap();
    let bad_ids = [String::new(), "abc".into(), GOOD_ID.to_uppercase(), format!("{GOOD_ID}0"), GOOD_ID.replace('0', "g"), "é".repeat(16)];
    for bad in bad_ids {
        assert!(check_send_id("x", &bad).is_err(), "{bad:?}");
        assert!(ChatCommandParams { send_id: Some(bad.clone()), ..with_command() }.validate().is_err());
        assert!(ChatNotification { account: "a".into(), notice: ChatNotice::Queued { room: "!r:x".into() }, connection: None, send_id: Some(bad) }.validate().is_err());
    }
}

fn with_command() -> ChatCommandParams {
    ChatCommandParams { account: "a".into(), command: ChatCmd::UploadLimit, connection: None, send_id: None }
}

// spec: EXT-414
#[test]
fn ext_414_chat_stored_checks_the_count_and_the_form_of_every_id_in_both_directions() {
    // to fail: take the `check_len` out of `check_send_ids`, or the `forget` line out of `ChatStored::validate`
    let ids = |n: usize| (0..n).map(|i| format!("{i:032x}")).collect::<Vec<_>>();
    let ok = ChatStored { account: "a".into(), ask: ids(MAX_SEND_IDS), forget: ids(MAX_SEND_IDS) };
    ok.validate().unwrap();
    round_trip(&ok);
    assert!(ChatStored { ask: ids(MAX_SEND_IDS + 1), ..ok.clone() }.validate().is_err());
    assert!(ChatStored { forget: ids(MAX_SEND_IDS + 1), ..ok.clone() }.validate().is_err());
    assert!(ChatStored { forget: vec!["no".into()], ..ok.clone() }.validate().is_err());
    assert!(ChatStored { account: String::new(), ..ok }.validate().is_err());
    let none: ChatStored = serde_json::from_value(json!({"account": "a"})).unwrap();
    none.validate().unwrap();
    ChatStoredAnswer { stored: ids(MAX_SEND_IDS) }.validate().unwrap();
    assert!(ChatStoredAnswer { stored: ids(MAX_SEND_IDS + 1) }.validate().is_err());
    assert!(ChatStoredAnswer { stored: vec![format!("{GOOD_ID}0")] }.validate().is_err());
    assert_eq!(CHAT_STORED, "chat/stored");
    assert_eq!(feature::CHAT_STORED, "chat-stored");
    assert!(!feature::V1_2.contains(&feature::CHAT_STORED), "a feature of its own, no minor of its own");
}

// spec: EXT-500
#[test]
fn ext_500_the_held_notice_and_command_go_over_the_line_and_an_older_side_reads_them_as_other() {
    assert_eq!(feature::CHAT_HELD, "chat-held");
    assert!(!feature::V1_2.contains(&feature::CHAT_HELD), "a feature of its own, no minor of its own");
    let notice = ChatNotice::Held { room: "!r:x".into(), count: 3, set: 7 };
    assert_eq!(serde_json::to_value(&notice).unwrap(), json!({"notice": "held", "room": "!r:x", "count": 3, "set": 7}));
    notice.validate().unwrap();
    assert!(ChatNotice::Held { room: "".into(), count: 1, set: 7 }.validate().is_err());
    let command = ChatCmd::Held { room: "!r:x".into(), send: false, set: 7 };
    assert_eq!(serde_json::to_value(&command).unwrap(), json!({"command": "held", "room": "!r:x", "send": false, "set": 7}));
    // a partner that sends no number of the set names none, which changes nothing at the add-on (CHAT-583)
    assert_eq!(serde_json::from_value::<ChatCmd>(json!({"command": "held", "room": "!r:x", "send": false})).unwrap(), ChatCmd::Held { room: "!r:x".into(), send: false, set: 0 });
    // a side that does not know a name reads it as `Other`
    assert_eq!(serde_json::from_value::<ChatNotice>(json!({"notice": "held_by_a_newer_side", "room": "!r:x"})).unwrap(), ChatNotice::Other);
}
