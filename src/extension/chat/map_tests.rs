//! Tests of the mapping between the chat model and protocol 1.2 (EXT-170, EXT-184).

use super::*;
use crate::chat::trust::Secret;
use crate::extension::chat::testkit::{picture_event, text_event};
use shale_source_protocol::{ChatDevice, ChatRoomSummary};
use std::sync::Arc;

// spec: EXT-163, EXT-170
#[test]
fn ext_163_an_event_of_the_window_goes_to_the_wire_and_back_field_by_field() {
    let mut events = vec![text_event("$1", 10, "hello"), picture_event()];
    for content in [Content::Redacted, Content::State("Ben joined".into())] {
        let mut e = text_event("$c", 1, "x");
        e.content = content;
        events.push(e);
    }
    for reason in [UtdReason::MissingKeys, UtdReason::Historical, UtdReason::NoBackup, UtdReason::SentBeforeJoin, UtdReason::UnverifiedSender, UtdReason::WithheldUnverified, UtdReason::Withheld, UtdReason::Unknown] {
        let mut e = text_event("$u", 1, "x");
        e.content = Content::Undecryptable(reason);
        events.push(e);
    }
    for (kind, shield, send) in [(MsgKind::Emote, Shield::Sound, SendState::Sending), (MsgKind::Notice, Shield::Suspect, SendState::Waiting), (MsgKind::File, Shield::InTheClear, SendState::Uploading { percent: 100 })] {
        let mut e = text_event("$k", 1, "x");
        e.content = Content::Message(Message { kind, body: "b".into(), formatted: None, edited: false, attachment: None });
        e.shield = shield;
        e.send = Some(send);
        events.push(e);
    }
    for e in events {
        assert_eq!(event_item(&wire_event(&e)), e, "{:?}", e.event_id);
    }
}

// spec: EXT-163
#[test]
fn ext_163_what_this_version_does_not_know_is_read_the_careful_way() {
    let mut wire = wire_event(&text_event("$1", 1, "x"));
    wire.shield = ChatShield::Other("sparkly".into());
    wire.send = Some(ChatSendState::Other);
    wire.change = Some(ChatChange { kind: ChatChangeKind::Other("move".into()), state: ChatSendState::Sending });
    let item = event_item(&wire);
    assert_eq!(item.shield, Shield::Unverified, "an unknown shield is never Sound (SEC-052)");
    assert_eq!(item.send, Some(SendState::Waiting), "an unknown state of a send waits");
    assert_eq!(item.change, None, "a change of a kind this version does not know shows nothing");
    wire.content = ChatContent::Other;
    assert!(matches!(event_item(&wire).content, Content::State(t) if t.contains("cannot be shown")));
    wire.content = ChatContent::Message(ChatMessage { kind: ChatMsgKind::Other("poll".into()), body: "b".into(), formatted: None, edited: false, attachment: None });
    assert!(matches!(event_item(&wire).content, Content::Message(m) if m.kind == MsgKind::Notice));
    wire.content = ChatContent::Undecryptable { reason: ChatUtdReason::Other("new".into()) };
    assert!(matches!(event_item(&wire).content, Content::Undecryptable(UtdReason::Unknown)));
    wire.send = Some(ChatSendState::Uploading { percent: 250 });
    assert_eq!(event_item(&wire).send, Some(SendState::Uploading { percent: 100 }), "a percent over 100 is cut");
}

// spec: EXT-163
#[test]
fn ext_163_a_room_of_the_list_is_the_collection_and_its_summary() {
    let summary = ChatRoomSummary {
        kind: ChatRoomKind::Direct,
        topic: "Plans".into(),
        children: vec!["!c:x".into()],
        mentions: 2,
        notify: ChatNotifyMode::Mentions,
        favourite: true,
        encryption: ChatEncryption::Encrypted,
        members: 3,
        last_activity: 99,
        last_message: "see you".into(),
        avatar: Some("mxc://x/a".into()),
    };
    let room = room_summary(&ChatRoom::new("m1", "!r:x", "Garden", Some("!space:x"), 7, summary));
    assert_eq!(
        room,
        RoomSummary {
            id: "!r:x".into(),
            name: "Garden".into(),
            kind: RoomKind::Direct,
            topic: "Plans".into(),
            children: vec!["!c:x".into()],
            unread: 7,
            mentions: 2,
            notify: NotifyMode::Mentions,
            favourite: true,
            encryption: Encryption::Encrypted,
            members: 3,
            last_activity: 99,
            last_message: "see you".into(),
            avatar: Some(MediaKey("mxc://x/a".into())),
        }
    );
    let big = room_summary(&ChatRoom::new("m1", "!r:x", "Big", None, u64::MAX, ChatRoomSummary::default()));
    assert_eq!((big.unread, big.kind, big.notify, big.encryption), (u32::MAX, RoomKind::Room, NotifyMode::All, Encryption::Unknown), "an unread count that does not fit is the most, and the defaults are the plain ones");
    let odd = ChatRoomSummary { kind: ChatRoomKind::Other("x".into()), notify: ChatNotifyMode::Other("x".into()), encryption: ChatEncryption::Other("x".into()), ..ChatRoomSummary::default() };
    let odd = room_summary(&ChatRoom::new("m1", "!o:x", "Odd", None, 0, odd));
    assert_eq!((odd.kind, odd.notify, odd.encryption), (RoomKind::Room, NotifyMode::All, Encryption::Unknown));
}

// spec: EXT-163
#[test]
fn ext_163_the_state_of_the_account_is_mapped_and_an_unknown_one_is_the_careful_one() {
    let info = ChatAccountInfo { display_name: "Ada".into(), avatar: Some("mxc://x/ada".into()), sync: ChatSync::Error { message: "offline".into() }, trust: ChatTrustState::NeedsRecoveryKey, backup: ChatBackup::Restoring };
    assert_eq!(account_info(&info), AccountInfo { display_name: "Ada".into(), avatar: Some(MediaKey("mxc://x/ada".into())), sync: SyncState::Error("offline".into()), trust: TrustState::NeedsRecoveryKey, backup: BackupStatus::Restoring });
    let unknown = ChatAccountInfo { display_name: String::new(), avatar: None, sync: ChatSync::Other, trust: ChatTrustState::Other("x".into()), backup: ChatBackup::Other("x".into()) };
    assert_eq!(account_info(&unknown), AccountInfo { display_name: String::new(), avatar: None, sync: SyncState::Offline, trust: TrustState::Unverified, backup: BackupStatus::Unknown });
    for (wire, host) in [(ChatSync::Offline, SyncState::Offline), (ChatSync::Connecting, SyncState::Connecting), (ChatSync::Syncing, SyncState::Syncing)] {
        assert_eq!(host_sync(&wire), host);
    }
    for (wire, host) in [(ChatTrustState::Unverified, TrustState::Unverified), (ChatTrustState::Verified, TrustState::Verified)] {
        assert_eq!(host_trust_state(&wire), host);
    }
    for (wire, host) in [(ChatBackup::Unknown, BackupStatus::Unknown), (ChatBackup::Busy, BackupStatus::Busy), (ChatBackup::On, BackupStatus::On)] {
        assert_eq!(host_backup(&wire), host);
    }
}

fn timeline() -> TimelineId {
    TimelineId::thread("!r:x", "$root")
}

fn outgoing() -> Outgoing {
    Outgoing { body: "hello *there*".into(), html: Some("hello <em>there</em>".into()) }
}

// spec: EXT-165, EXT-170, CHAT-583
#[test]
fn ext_165_every_command_of_the_window_that_is_a_chat_command_maps_to_its_typed_command() {
    let wire = wire_timeline(&timeline());
    let cases = [
        (ChatCommand::Send { room: "!r:x".into(), message: outgoing() }, ChatCmd::Send { room: "!r:x".into(), message: wire_outgoing(&outgoing()) }),
        (ChatCommand::SendThread { room: "!r:x".into(), root: "$root".into(), message: outgoing() }, ChatCmd::SendThread { room: "!r:x".into(), root: "$root".into(), message: wire_outgoing(&outgoing()) }),
        (ChatCommand::Reply { timeline: timeline(), to: "$a".into(), message: outgoing() }, ChatCmd::Reply { timeline: wire.clone(), to: "$a".into(), message: wire_outgoing(&outgoing()) }),
        (ChatCommand::Edit { timeline: timeline(), item: "$a".into(), message: outgoing() }, ChatCmd::Edit { timeline: wire.clone(), item: "$a".into(), message: wire_outgoing(&outgoing()) }),
        (ChatCommand::Delete { room: "!r:x".into(), item: "$a".into(), reason: Some("spam".into()) }, ChatCmd::Delete { room: "!r:x".into(), item: "$a".into(), reason: Some("spam".into()) }),
        (ChatCommand::React { timeline: timeline(), item: "$a".into(), key: "👍".into() }, ChatCmd::React { timeline: wire.clone(), item: "$a".into(), key: "👍".into() }),
        (ChatCommand::Cancel { room: "!r:x".into(), item: "t1".into() }, ChatCmd::Cancel { room: "!r:x".into(), item: "t1".into() }),
        (ChatCommand::Retry { room: "!r:x".into(), item: "t1".into() }, ChatCmd::Retry { room: "!r:x".into(), item: "t1".into() }),
        (ChatCommand::RetryChange { timeline: timeline(), item: "$a".into(), kind: ChangeKind::Delete }, ChatCmd::RetryChange { timeline: wire.clone(), item: "$a".into(), kind: ChatChangeKind::Delete }),
        (ChatCommand::DiscardChange { timeline: timeline(), item: "$a".into(), kind: ChangeKind::Edit }, ChatCmd::DiscardChange { timeline: wire.clone(), item: "$a".into(), kind: ChatChangeKind::Edit }),
        (ChatCommand::Typing { room: "!r:x".into(), on: true }, ChatCmd::Typing { room: "!r:x".into(), on: true }),
        (ChatCommand::MarkRead { room: "!r:x".into(), public: false }, ChatCmd::MarkRead { room: "!r:x".into(), public: false }),
        (ChatCommand::SetNotifyMode { room: "!r:x".into(), mode: NotifyMode::Mute }, ChatCmd::SetNotifyMode { room: "!r:x".into(), mode: ChatNotifyMode::Mute }),
        (ChatCommand::SetFavourite { room: "!r:x".into(), on: true }, ChatCmd::SetFavourite { room: "!r:x".into(), on: true }),
        (ChatCommand::UploadLimit, ChatCmd::UploadLimit),
        (ChatCommand::Held { room: "!r:x".into(), send: true, set: 7 }, ChatCmd::Held { room: "!r:x".into(), send: true, set: 7 }),
        (ChatCommand::Held { room: "!r:x".into(), send: false, set: 7 }, ChatCmd::Held { room: "!r:x".into(), send: false, set: 7 }),
        (ChatCommand::ResolveIdentity { user: "@x:y".into(), action: IdentityAction::Pin }, ChatCmd::ResolveIdentity { user: "@x:y".into(), action: ChatIdentityAction::Pin }),
    ];
    for (command, expected) in cases {
        let got = chat_cmd(&command).unwrap_or_else(|| panic!("{command:?} is a chat command"));
        assert_eq!(got, expected);
        got.validate_ok();
    }
    assert_eq!(policy_cmd(SendPolicy { exclude_insecure: true, receipts: ReceiptMode::Private }), ChatCmd::Policy { exclude_insecure: true, receipts: ChatReceiptMode::Private });
    for (host, wire) in [(ReceiptMode::Off, ChatReceiptMode::Off), (ReceiptMode::Public, ChatReceiptMode::Public)] {
        assert_eq!(wire_receipts(host), wire);
    }
    assert_eq!(wire_identity(IdentityAction::Withdraw), ChatIdentityAction::Withdraw);
}

/// The commands that are requests of their own, or need the spool, are not `chat/command`s.
// spec: EXT-165, EXT-167, EXT-169
#[test]
fn ext_165_the_requests_of_their_own_are_not_chat_commands() {
    let own = [
        ChatCommand::OpenRoom { room: "!r:x".into() },
        ChatCommand::OpenThread { room: "!r:x".into(), root: "$r".into() },
        ChatCommand::CloseTimeline(timeline()),
        ChatCommand::Paginate(timeline()),
        ChatCommand::FetchMedia(MediaKey("mxc://x/a".into())),
        ChatCommand::ArchiveFile(MediaKey("mxc://x/a".into()), 10),
        ChatCommand::ArchiveRefresh { room: "!r:x".into(), events: vec![] },
        ChatCommand::ArchiveCatchUp { room: "!r:x".into(), anchors: Arc::default(), limit: 5 },
        ChatCommand::Trust(TrustCmd::Accept),
        ChatCommand::SendFile { room: "!r:x".into(), file: crate::chat::FileOut { name: "a.txt".into(), mime: "text/plain".into(), bytes: Arc::new(vec![1]) } },
    ];
    for c in own {
        assert_eq!(chat_cmd(&c), None, "{c:?}");
    }
    let blob = BlobHandle { path: "ab/x.blob".into(), size: 1, sha256: "0".repeat(64) };
    let cmd = send_file_cmd("!r:x", "a.txt", "text/plain", blob.clone());
    assert_eq!(cmd, ChatCmd::SendFile { room: "!r:x".into(), file: ChatFileOut { name: "a.txt".into(), mime: "text/plain".into(), blob } });
    assert!(!format!("{cmd:?}").contains('\u{0}'));
}

trait ValidOk {
    fn validate_ok(&self);
}

impl ValidOk for ChatCmd {
    fn validate_ok(&self) {
        use shale_source_protocol::validate::Validate;
        self.validate().unwrap_or_else(|e| panic!("{self:?} is not valid: {e}"));
    }
}

// spec: EXT-165
#[test]
fn ext_165_a_command_that_failed_comes_back_as_the_update_of_its_own_box_and_never_prints_the_text() {
    let why = "the add-on is not running";
    let box_text = outgoing();
    assert_eq!(failure(&ChatCommand::Send { room: "!r:x".into(), message: box_text.clone() }, why), ChatUpdate::NotSent { room: "!r:x".into(), message: box_text.clone(), why: why.into() });
    assert_eq!(
        failure(&ChatCommand::SendThread { room: "!r:x".into(), root: "$r".into(), message: box_text.clone() }, why),
        ChatUpdate::NotSentIn { timeline: TimelineId::thread("!r:x", "$r"), reply: None, message: box_text.clone(), why: why.into() }
    );
    assert_eq!(
        failure(&ChatCommand::Reply { timeline: TimelineId::room("!r:x"), to: "$a".into(), message: box_text.clone() }, why),
        ChatUpdate::NotSentIn { timeline: TimelineId::room("!r:x"), reply: Some("$a".into()), message: box_text.clone(), why: why.into() }
    );
    assert_eq!(
        failure(&ChatCommand::Edit { timeline: TimelineId::room("!r:x"), item: "$a".into(), message: box_text.clone() }, why),
        ChatUpdate::EditNotSent { timeline: TimelineId::room("!r:x"), item: "$a".into(), message: box_text, why: why.into() }
    );
    let file = crate::chat::FileOut { name: "a.txt".into(), mime: "text/plain".into(), bytes: Arc::new(vec![9; 3]) };
    assert_eq!(failure(&ChatCommand::SendFile { room: "!r:x".into(), file }, why), ChatUpdate::FileNotSent { room: "!r:x".into(), name: "a.txt".into(), why: why.into() });
    assert_eq!(failure(&ChatCommand::Delete { room: "!r:x".into(), item: "$a".into(), reason: None }, why), ChatUpdate::DeleteFailed { room: "!r:x".into(), item: "$a".into(), why: why.into() });
    assert_eq!(failure(&ChatCommand::SetNotifyMode { room: "!r:x".into(), mode: NotifyMode::All }, why), ChatUpdate::NotifyModeFailed { room: "!r:x".into(), why: why.into() });
    assert_eq!(failure(&ChatCommand::SetFavourite { room: "!r:x".into(), on: true }, why), ChatUpdate::FavouriteFailed { room: "!r:x".into(), why: why.into() });
    assert_eq!(failure(&ChatCommand::ArchiveRefresh { room: "!r:x".into(), events: vec!["$1".into(), "$2".into()] }, why), ChatUpdate::ArchiveEvents { room: "!r:x".into(), events: vec![], failed: vec!["$1".into(), "$2".into()] });
    assert_eq!(failure(&ChatCommand::FetchMedia(MediaKey("k".into())), why), ChatUpdate::Media { key: MediaKey("k".into()), result: Err(why.into()) });
    assert_eq!(failure(&ChatCommand::ArchiveFile(MediaKey("k".into()), 5), why), ChatUpdate::ArchiveFile { key: MediaKey("k".into()), result: Err(why.into()) });
    assert_eq!(failure(&ChatCommand::Typing { room: "!r:x".into(), on: true }, why), ChatUpdate::Error(why.into()));
    assert!(!format!("{:?}", failure(&ChatCommand::Send { room: "!r:x".into(), message: outgoing() }, why)).contains("hello"), "the text of the message is not printed");
}

// spec: EXT-166, EXT-170
#[test]
fn ext_166_the_trust_commands_map_and_the_recovery_key_is_one_secret_that_prints_a_length() {
    assert_eq!(trust_cmd(&TrustCmd::ListDevices), ChatTrustCmd::ListDevices);
    assert_eq!(trust_cmd(&TrustCmd::Request { device: Some("D2".into()) }), ChatTrustCmd::Request { device: Some("D2".into()) });
    assert_eq!(trust_cmd(&TrustCmd::Request { device: None }), ChatTrustCmd::Request { device: None });
    for (host, wire) in [(TrustCmd::Accept, ChatTrustCmd::Accept), (TrustCmd::Confirm, ChatTrustCmd::Confirm), (TrustCmd::Mismatch, ChatTrustCmd::Mismatch), (TrustCmd::Cancel, ChatTrustCmd::Cancel)] {
        assert_eq!(trust_cmd(&host), wire);
    }
    let sent = trust_cmd(&TrustCmd::Recover(Secret::new("EsTd 1234 KEY")));
    assert_eq!(sent, ChatTrustCmd::Recover { key: ChatSecret::new("EsTd 1234 KEY") });
    assert!(!format!("{sent:?}").contains("1234"), "{sent:?}");
}

// spec: EXT-166, EXT-170
#[test]
fn ext_166_the_trust_updates_map_and_the_emoji_comparison_is_the_confirm_emoji_step() {
    let devices = ChatTrustUpdate::Devices { devices: vec![ChatDevice { id: "D1".into(), name: "Laptop".into(), verified: true, this: true }, ChatDevice { id: "D2".into(), name: String::new(), verified: false, this: false }] };
    assert_eq!(trust_update(&devices), Some(TrustUpdate::Devices(vec![DeviceRow { id: "D1".into(), name: "Laptop".into(), verified: true, this: true }, DeviceRow { id: "D2".into(), name: String::new(), verified: false, this: false }])));
    let emoji = vec![shale_source_protocol::emoji_entry("🐶", "Dog"), shale_source_protocol::emoji_entry("🔒", "Lock")];
    let step = ChatTrustUpdate::Verify { verify: ChatVerify::Emoji { device: "D2".into(), step: FlowStep::ConfirmEmoji { emoji } } };
    assert_eq!(trust_update(&step), Some(TrustUpdate::Verify(Verify::Emoji { device: "D2".into(), emoji: vec![Emoji { symbol: "🐶".into(), name: "Dog".into() }, Emoji { symbol: "🔒".into(), name: "Lock".into() }] })));
    for (wire, host) in [
        (ChatVerify::Idle, Verify::Idle),
        (ChatVerify::Incoming { device: "D".into() }, Verify::Incoming { device: "D".into() }),
        (ChatVerify::Waiting { device: "D".into() }, Verify::Waiting { device: "D".into() }),
        (ChatVerify::Confirmed, Verify::Confirmed),
        (ChatVerify::Done, Verify::Done),
        (ChatVerify::Cancelled { reason: "they said no".into() }, Verify::Cancelled { reason: "they said no".into() }),
    ] {
        assert_eq!(trust_update(&ChatTrustUpdate::Verify { verify: wire }), Some(TrustUpdate::Verify(host)));
    }
    for (wire, host) in [
        (ChatRecover::Idle, Recover::Idle),
        (ChatRecover::Working, Recover::Working),
        (ChatRecover::Restoring { done: 1, total: 4 }, Recover::Restoring { done: 1, total: 4 }),
        (ChatRecover::Done, Recover::Done),
        (ChatRecover::Failed { message: "wrong key".into() }, Recover::Failed("wrong key".into())),
    ] {
        assert_eq!(trust_update(&ChatTrustUpdate::Recover { recover: wire }), Some(TrustUpdate::Recover(host)));
    }
    // what this version cannot show is no update
    let not_emoji = ChatTrustUpdate::Verify { verify: ChatVerify::Emoji { device: "D".into(), step: FlowStep::Done } };
    assert_eq!(
        (trust_update(&not_emoji), trust_update(&ChatTrustUpdate::Verify { verify: ChatVerify::Other }), trust_update(&ChatTrustUpdate::Recover { recover: ChatRecover::Other }), trust_update(&ChatTrustUpdate::Other)),
        (None, None, None, None)
    );
}

// spec: EXT-165, EXT-169, EXT-170
#[test]
fn ext_165_every_notice_is_the_update_the_window_knows_and_an_unknown_one_says_nothing() {
    let mut last = None;
    let tl = ChatTimeline::thread("!r:x", "$r");
    let cases: Vec<(ChatNotice, Vec<ChatUpdate>)> = vec![
        (ChatNotice::Queued { room: "!r:x".into() }, vec![ChatUpdate::Queued { room: "!r:x".into() }]),
        (ChatNotice::NotSent { room: "!r:x".into(), message: wire_outgoing(&outgoing()), why: "w".into() }, vec![ChatUpdate::NotSent { room: "!r:x".into(), message: outgoing(), why: "w".into() }]),
        (
            ChatNotice::NotSentIn { timeline: tl.clone(), reply: Some("$a".into()), message: wire_outgoing(&outgoing()), why: "w".into() },
            vec![ChatUpdate::NotSentIn { timeline: TimelineId::thread("!r:x", "$r"), reply: Some("$a".into()), message: outgoing(), why: "w".into() }],
        ),
        (ChatNotice::FileQueued { room: "!r:x".into(), name: "a.txt".into() }, vec![ChatUpdate::FileQueued { room: "!r:x".into(), name: "a.txt".into() }]),
        (ChatNotice::FileNotSent { room: "!r:x".into(), name: "a.txt".into(), why: "w".into() }, vec![ChatUpdate::FileNotSent { room: "!r:x".into(), name: "a.txt".into(), why: "w".into() }]),
        (ChatNotice::UploadLimit { bytes: Some(50) }, vec![ChatUpdate::UploadLimit(Some(50))]),
        (ChatNotice::UploadLimit { bytes: None }, vec![ChatUpdate::UploadLimit(None)]),
        (
            ChatNotice::EditNotSent { timeline: tl.clone(), item: "$a".into(), message: wire_outgoing(&outgoing()), why: "w".into() },
            vec![ChatUpdate::EditNotSent { timeline: TimelineId::thread("!r:x", "$r"), item: "$a".into(), message: outgoing(), why: "w".into() }],
        ),
        (ChatNotice::DeleteFailed { room: "!r:x".into(), item: "$a".into(), why: "w".into() }, vec![ChatUpdate::DeleteFailed { room: "!r:x".into(), item: "$a".into(), why: "w".into() }]),
        (ChatNotice::NotifyModeFailed { room: "!r:x".into(), why: "w".into() }, vec![ChatUpdate::NotifyModeFailed { room: "!r:x".into(), why: "w".into() }]),
        (ChatNotice::FavouriteFailed { room: "!r:x".into(), why: "w".into() }, vec![ChatUpdate::FavouriteFailed { room: "!r:x".into(), why: "w".into() }]),
        (ChatNotice::KeysArrived { rooms: vec!["!r:x".into()] }, vec![ChatUpdate::KeysArrived { rooms: vec!["!r:x".into()] }]),
        (ChatNotice::ArchiveTouched { room: "!r:x".into(), events: vec!["$1".into()] }, vec![ChatUpdate::ArchiveTouched { room: "!r:x".into(), events: vec!["$1".into()] }]),
        (ChatNotice::Held { room: "!r:x".into(), count: 2, set: 7 }, vec![ChatUpdate::Held { room: "!r:x".into(), count: 2, set: 7 }]),
        (ChatNotice::Error { message: "boom".into() }, vec![ChatUpdate::Error("boom".into())]),
        (ChatNotice::Other, vec![]),
    ];
    for (notice, expected) in cases {
        assert_eq!(notice_updates(&notice, &mut last), expected, "{notice:?}");
    }
    let page = ChatNotice::Pagination { collection: tl.collection_id(), state: ChatPagination::Done };
    assert_eq!(notice_updates(&page, &mut last), vec![ChatUpdate::Pagination { id: TimelineId::thread("!r:x", "$r"), state: Pagination::Done }]);
    assert!(notice_updates(&ChatNotice::Pagination { collection: "not-a-timeline".into(), state: ChatPagination::Loading }, &mut last).is_empty(), "a collection that is no timeline's is nothing");
    assert_eq!(last, None, "no state of the account was told yet");
}

// spec: EXT-166, EXT-170
#[test]
fn ext_166_the_key_backup_changes_the_account_state_that_was_told_last() {
    let mut last = None;
    let info = ChatAccountInfo { display_name: "Ada".into(), avatar: None, sync: ChatSync::Syncing, trust: ChatTrustState::Verified, backup: ChatBackup::Unknown };
    let first = notice_updates(&ChatNotice::Account { info }, &mut last);
    assert!(matches!(&first[..], [ChatUpdate::Account(a)] if a.backup == BackupStatus::Unknown));
    let busy = notice_updates(&ChatNotice::Trust { update: ChatTrustUpdate::Backup { backup: ChatBackup::Busy } }, &mut last);
    let [ChatUpdate::Account(a)] = &busy[..] else { panic!("one account update: {busy:?}") };
    assert_eq!((a.backup, a.display_name.as_str(), a.trust), (BackupStatus::Busy, "Ada", TrustState::Verified), "only the backup changed");
    assert_eq!(last.as_ref().map(|a| a.backup), Some(BackupStatus::Busy));
    // a trust update that is none of the model's, before any account state, says nothing
    assert!(notice_updates(&ChatNotice::Trust { update: ChatTrustUpdate::Backup { backup: ChatBackup::On } }, &mut None).is_empty());
    let devices = notice_updates(&ChatNotice::Trust { update: ChatTrustUpdate::Devices { devices: vec![] } }, &mut last);
    assert_eq!(devices, vec![ChatUpdate::Trust(TrustUpdate::Devices(vec![]))]);
}

/// The code of a source file: without its tests (from the first `#[cfg(test)]` on) and without comment lines.
fn code_of(source: &str) -> String {
    let end = source.find("#[cfg(test)]").unwrap_or(source.len());
    source[..end].lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

/// The `.rs` files below `dir`, except the files that are only tests.
fn host_sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            host_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let name = path.file_name().unwrap().to_string_lossy();
            if !(name == "tests.rs" || name == "testkit.rs" || name.ends_with("_tests.rs")) {
                out.push(path);
            }
        }
    }
}

// spec: CHAT-501, CHAT-100, CHAT-513
#[test]
fn chat_501_the_reading_files_of_the_host_issue_no_send_command() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![];
    host_sources(&root.join("extension").join("chat"), &mut files);
    for name in ["backend.rs", "notify.rs", "rooms.rs", "timeline.rs"] {
        files.push(root.join("chat").join(name));
    }
    host_sources(&root.join("chat").join("archive"), &mut files);
    assert!(files.len() > 15, "the sources of the chat's reading are read ({})", files.len());
    for path in files {
        let name = path.strip_prefix(&root).unwrap().display().to_string().replace('\\', "/");
        // the mapping to the wire is the one place of this folder that names the command: it turns the window's command into the add-on's
        if name == "extension/chat/map.rs" {
            continue;
        }
        let code = code_of(&std::fs::read_to_string(&path).unwrap());
        // (`SendFile` and `SendThread` are other commands: only the name itself counts)
        let names_send = code.match_indices("ChatCommand::Send").any(|(i, m)| !code[i + m.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_'));
        assert!(!names_send, "{name} names ChatCommand::Send: the window issues it, no source or archive file does (CHAT-501, CHAT-513)");
    }
}

// spec: EXT-285
#[test]
fn ext_285_a_status_of_an_older_helper_without_a_reason_still_parses_and_shows() {
    let old: ChatSync = serde_json::from_str(r#"{"state":"error","message":"the room list could not be synced"}"#).unwrap();
    assert_eq!(host_sync(&old), SyncState::Error("the room list could not be synced".into()));
    assert_eq!(host_sync(&old).label(), "Sync problem: the room list could not be synced");
}
