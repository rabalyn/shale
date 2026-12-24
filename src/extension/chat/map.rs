//! The pure mapping between the chat model of `src/chat/` and the chat types of protocol 1.2 (EXT-170, EXT-163 to EXT-169): an event, a room, the account's
//! state, a command, a notice, the trust commands and updates. Nothing here does I/O or keeps state, so every branch is tested without an add-on.
//!
//! The wire types have an `Other` arm everywhere (EXT-004). What a newer add-on says that this Shale does not know is mapped to the **careful** reading, never
//! to a trusted one: an unknown shield is not `Sound`, an unknown state of a send is `Waiting`, an unknown kind of change is dropped, an unknown notice is
//! ignored. What the person wrote is never printed (`Outgoing` and `ChatOutgoing` print a length).

use crate::chat::notify::NotifyMode;
use crate::chat::trust::{BackupStatus, DeviceRow, Emoji, Recover, TrustCmd, TrustUpdate, Verify};
use crate::chat::{
    AccountInfo, Attachment, Change, ChangeKind, ChatCommand, ChatUpdate, Content, Encryption, EventItem, IdentityAction, MediaKey, Message, MsgKind, Outgoing, Pagination, Reaction, ReceiptMode, ReplyTo, RoomKind, RoomSummary, SendPolicy,
    SendState, Sender, Shield, SyncState, ThreadSummary, TimelineId, TrustState, UtdReason,
};
use shale_source_protocol::{
    split_emoji_entry, BlobHandle, ChatAccountInfo, ChatAttachment, ChatBackup, ChatChangeKind, ChatCmd, ChatContent, ChatEncryption, ChatEvent, ChatFileOut, ChatIdentityAction, ChatMessage, ChatMsgKind, ChatNotice, ChatNotifyMode,
    ChatOutgoing, ChatPagination, ChatReceiptMode, ChatRecover, ChatRoom, ChatRoomKind, ChatSecret, ChatSendState, ChatShield, ChatSync, ChatTimeline, ChatTrustCmd, ChatTrustState, ChatTrustUpdate, ChatUtdReason, ChatVerify, FlowStep,
};
// (what only the add-on's side of the mapping, `wire_event`, builds)
#[cfg(test)]
use shale_source_protocol::{ChatChange, ChatReaction, ChatReplyTo, ChatThreadSummary};

// ---------------------------------------------------------------- small values

pub fn wire_timeline(id: &TimelineId) -> ChatTimeline {
    ChatTimeline { room: id.room.clone(), thread: id.thread.clone() }
}

pub fn host_timeline(t: &ChatTimeline) -> TimelineId {
    TimelineId { room: t.room.clone(), thread: t.thread.clone() }
}

pub fn wire_outgoing(m: &Outgoing) -> ChatOutgoing {
    ChatOutgoing { body: m.body.clone(), html: m.html.clone() }
}

pub fn host_outgoing(m: &ChatOutgoing) -> Outgoing {
    Outgoing { body: m.body.clone(), html: m.html.clone() }
}

fn wire_change_kind(k: ChangeKind) -> ChatChangeKind {
    match k {
        ChangeKind::Edit => ChatChangeKind::Edit,
        ChangeKind::Delete => ChatChangeKind::Delete,
    }
}

fn host_change_kind(k: &ChatChangeKind) -> Option<ChangeKind> {
    match k {
        ChatChangeKind::Edit => Some(ChangeKind::Edit),
        ChatChangeKind::Delete => Some(ChangeKind::Delete),
        ChatChangeKind::Other(_) => None,
    }
}

fn wire_notify(m: NotifyMode) -> ChatNotifyMode {
    match m {
        NotifyMode::All => ChatNotifyMode::All,
        NotifyMode::Mentions => ChatNotifyMode::Mentions,
        NotifyMode::Mute => ChatNotifyMode::Mute,
    }
}

fn host_notify(m: &ChatNotifyMode) -> NotifyMode {
    match m {
        ChatNotifyMode::Mentions => NotifyMode::Mentions,
        ChatNotifyMode::Mute => NotifyMode::Mute,
        ChatNotifyMode::All | ChatNotifyMode::Other(_) => NotifyMode::All,
    }
}

pub fn host_pagination(p: &ChatPagination) -> Pagination {
    match p {
        ChatPagination::Loading => Pagination::Loading,
        ChatPagination::Done => Pagination::Done,
        ChatPagination::Idle | ChatPagination::Other(_) => Pagination::Idle,
    }
}

fn host_backup(b: &ChatBackup) -> BackupStatus {
    match b {
        ChatBackup::Busy => BackupStatus::Busy,
        ChatBackup::Restoring => BackupStatus::Restoring,
        ChatBackup::On => BackupStatus::On,
        ChatBackup::Unknown | ChatBackup::Other(_) => BackupStatus::Unknown,
    }
}

fn host_trust_state(t: &ChatTrustState) -> TrustState {
    match t {
        ChatTrustState::Verified => TrustState::Verified,
        ChatTrustState::NeedsRecoveryKey => TrustState::NeedsRecoveryKey,
        ChatTrustState::Unverified | ChatTrustState::Other(_) => TrustState::Unverified,
    }
}

fn host_sync(s: &ChatSync) -> SyncState {
    match s {
        ChatSync::Connecting => SyncState::Connecting,
        ChatSync::Syncing => SyncState::Syncing,
        ChatSync::Error { message } => SyncState::Error(message.clone()),
        ChatSync::Offline | ChatSync::Other => SyncState::Offline,
    }
}

// ---------------------------------------------------------------- the account

/// The account's state as the add-on told it. A state this version does not know reads as the careful one (not verified, offline).
pub fn account_info(info: &ChatAccountInfo) -> AccountInfo {
    AccountInfo { display_name: info.display_name.clone(), avatar: info.avatar.clone().map(MediaKey), sync: host_sync(&info.sync), trust: host_trust_state(&info.trust), backup: host_backup(&info.backup) }
}

/// The words of a state of the account that says **the server ended its session** (the add-on tells it as a sync error with nothing else of the account:
/// no name, not verified, no key backup), so that the settings ask the person to sign in again. An ordinary sync error has the name and trust of the account.
pub fn session_ended(info: &ChatAccountInfo) -> Option<&str> {
    match &info.sync {
        ChatSync::Error { message } if info.display_name.is_empty() && info.avatar.is_none() && info.trust == ChatTrustState::Unverified && info.backup == ChatBackup::Unknown => Some(message),
        _ => None,
    }
}

// ---------------------------------------------------------------- events

fn host_msg_kind(k: &ChatMsgKind) -> MsgKind {
    match k {
        ChatMsgKind::Text => MsgKind::Text,
        ChatMsgKind::Emote => MsgKind::Emote,
        ChatMsgKind::Image => MsgKind::Image,
        ChatMsgKind::File => MsgKind::File,
        // a kind this version does not know is shown as a line of a bot or the server
        ChatMsgKind::Notice | ChatMsgKind::Other(_) => MsgKind::Notice,
    }
}

fn host_utd(r: &ChatUtdReason) -> UtdReason {
    match r {
        ChatUtdReason::MissingKeys => UtdReason::MissingKeys,
        ChatUtdReason::Historical => UtdReason::Historical,
        ChatUtdReason::NoBackup => UtdReason::NoBackup,
        ChatUtdReason::SentBeforeJoin => UtdReason::SentBeforeJoin,
        ChatUtdReason::UnverifiedSender => UtdReason::UnverifiedSender,
        ChatUtdReason::WithheldUnverified => UtdReason::WithheldUnverified,
        ChatUtdReason::Withheld => UtdReason::Withheld,
        ChatUtdReason::Unknown | ChatUtdReason::Other(_) => UtdReason::Unknown,
    }
}

/// A shield this version does not know is not `Sound`: the message is marked as one that cannot be vouched for (SEC-052).
fn host_shield(s: &ChatShield) -> Shield {
    match s {
        ChatShield::Sound => Shield::Sound,
        ChatShield::Suspect => Shield::Suspect,
        ChatShield::InTheClear => Shield::InTheClear,
        ChatShield::Unverified | ChatShield::Other(_) => Shield::Unverified,
    }
}

fn host_send(s: &ChatSendState) -> SendState {
    match s {
        ChatSendState::Sending => SendState::Sending,
        ChatSendState::Uploading { percent } => SendState::Uploading { percent: (*percent).min(100) },
        ChatSendState::Failed { why, identities } => SendState::Failed { why: why.clone(), identities: identities.clone() },
        ChatSendState::Waiting | ChatSendState::Other => SendState::Waiting,
    }
}

fn host_attachment(a: &ChatAttachment) -> Attachment {
    Attachment { name: a.name.clone(), mime: a.mime.clone(), size: a.size, source: MediaKey(a.source.clone()), thumbnail: a.thumbnail.clone().map(MediaKey), width: a.width, height: a.height }
}

fn host_message(m: &ChatMessage) -> Message {
    Message { kind: host_msg_kind(&m.kind), body: m.body.clone(), formatted: m.formatted.clone(), edited: m.edited, attachment: m.attachment.as_ref().map(host_attachment) }
}

/// What a newer add-on sends as content that this version cannot show.
const UNSUPPORTED: &str = "This message cannot be shown by this version of Shale.";

fn host_content(c: &ChatContent) -> Content {
    match c {
        ChatContent::Message(m) => Content::Message(host_message(m)),
        ChatContent::Redacted => Content::Redacted,
        ChatContent::Undecryptable { reason } => Content::Undecryptable(host_utd(reason)),
        ChatContent::State { text } => Content::State(text.clone()),
        ChatContent::Other => Content::State(UNSUPPORTED.to_string()),
    }
}

/// The event as the window's model holds it (EXT-163: field by field).
pub fn event_item(e: &ChatEvent) -> EventItem {
    EventItem {
        event_id: e.event_id.clone(),
        room_id: e.room_id.clone(),
        sender: Sender { user_id: e.sender.user_id.clone(), name: e.sender.name.clone(), avatar: e.sender.avatar.clone().map(MediaKey) },
        ts: e.ts,
        own: e.own,
        content: host_content(&e.content),
        reactions: e.reactions.iter().map(|r| Reaction { key: r.key.clone(), senders: r.senders.clone(), own: r.own }).collect(),
        in_reply_to: e.in_reply_to.as_ref().map(|r| ReplyTo { event_id: r.event_id.clone(), sender: r.sender.clone(), preview: r.preview.clone() }),
        thread_root: e.thread_root.clone(),
        thread: e.thread.as_ref().map(|t| ThreadSummary { reply_count: t.reply_count, latest_sender: t.latest_sender.clone(), latest_preview: t.latest_preview.clone() }),
        shield: host_shield(&e.shield),
        send: e.send.as_ref().map(host_send),
        // a change of a kind this version does not know shows nothing: the message is as the server has it
        change: e.change.as_ref().and_then(|c| host_change_kind(&c.kind).map(|kind| Change { kind, state: host_send(&c.state) })),
    }
}

// ---------------------------------------------------------------- rooms

fn host_room_kind(k: &ChatRoomKind) -> RoomKind {
    match k {
        ChatRoomKind::Space => RoomKind::Space,
        ChatRoomKind::Direct => RoomKind::Direct,
        ChatRoomKind::Room | ChatRoomKind::Other(_) => RoomKind::Room,
    }
}

fn host_encryption(e: &ChatEncryption) -> Encryption {
    match e {
        ChatEncryption::Encrypted => Encryption::Encrypted,
        ChatEncryption::Plain => Encryption::Plain,
        ChatEncryption::Unknown | ChatEncryption::Other(_) => Encryption::Unknown,
    }
}

/// A room of the list as the window's model holds it: the id and the name are the collection's, the unread count its counts' (cut to `u32`).
pub fn room_summary(r: &ChatRoom) -> RoomSummary {
    let (c, s) = (&r.collection, &r.summary);
    RoomSummary {
        id: c.id.clone(),
        name: c.name.clone(),
        kind: host_room_kind(&s.kind),
        topic: s.topic.clone(),
        children: s.children.clone(),
        unread: u32::try_from(c.counts.unread).unwrap_or(u32::MAX),
        mentions: s.mentions,
        notify: host_notify(&s.notify),
        favourite: s.favourite,
        encryption: host_encryption(&s.encryption),
        members: s.members,
        last_activity: s.last_activity,
        last_message: s.last_message.clone(),
        avatar: s.avatar.clone().map(MediaKey),
    }
}

// ---------------------------------------------------------------- trust

/// What the window asks of the trust of an account. The recovery key is copied into one [`ChatSecret`] (its `Debug` prints a length) that goes into the
/// request and nowhere else (EXT-166).
pub fn trust_cmd(cmd: &TrustCmd) -> ChatTrustCmd {
    match cmd {
        TrustCmd::ListDevices => ChatTrustCmd::ListDevices,
        TrustCmd::Request { device } => ChatTrustCmd::Request { device: device.clone() },
        TrustCmd::Accept => ChatTrustCmd::Accept,
        TrustCmd::Confirm => ChatTrustCmd::Confirm,
        TrustCmd::Mismatch => ChatTrustCmd::Mismatch,
        TrustCmd::Cancel => ChatTrustCmd::Cancel,
        TrustCmd::Recover(key) => ChatTrustCmd::Recover { key: ChatSecret::new(key.expose()) },
    }
}

fn host_verify(v: &ChatVerify) -> Option<Verify> {
    Some(match v {
        ChatVerify::Idle => Verify::Idle,
        ChatVerify::Incoming { device } => Verify::Incoming { device: device.clone() },
        ChatVerify::Waiting { device } => Verify::Waiting { device: device.clone() },
        ChatVerify::Emoji { device, step: FlowStep::ConfirmEmoji { emoji } } => {
            Verify::Emoji { device: device.clone(), emoji: emoji.iter().map(|e| split_emoji_entry(e)).map(|(symbol, name)| Emoji { symbol: symbol.to_string(), name: name.to_string() }).collect() }
        }
        // a comparison that is no emoji step is not one this Shale can show
        ChatVerify::Emoji { .. } | ChatVerify::Other => return None,
        ChatVerify::Confirmed => Verify::Confirmed,
        ChatVerify::Done => Verify::Done,
        ChatVerify::Cancelled { reason } => Verify::Cancelled { reason: reason.clone() },
    })
}

fn host_recover(r: &ChatRecover) -> Option<Recover> {
    Some(match r {
        ChatRecover::Idle => Recover::Idle,
        ChatRecover::Working => Recover::Working,
        ChatRecover::Restoring { done, total } => Recover::Restoring { done: *done, total: *total },
        ChatRecover::Done => Recover::Done,
        ChatRecover::Failed { message } => Recover::Failed(message.clone()),
        ChatRecover::Other => return None,
    })
}

/// What the add-on tells about trust. `Backup` is not a trust update of the window's model: the key backup is a part of the account's state, so the
/// caller puts it there (`backup_of`).
pub fn trust_update(u: &ChatTrustUpdate) -> Option<TrustUpdate> {
    match u {
        ChatTrustUpdate::Devices { devices } => Some(TrustUpdate::Devices(devices.iter().map(|d| DeviceRow { id: d.id.clone(), name: d.name.clone(), verified: d.verified, this: d.this }).collect())),
        ChatTrustUpdate::Verify { verify } => host_verify(verify).map(TrustUpdate::Verify),
        ChatTrustUpdate::Recover { recover } => host_recover(recover).map(TrustUpdate::Recover),
        ChatTrustUpdate::Backup { .. } | ChatTrustUpdate::Other => None,
    }
}

/// The key backup an update names, when it is the `Backup` one.
pub fn backup_of(u: &ChatTrustUpdate) -> Option<BackupStatus> {
    match u {
        ChatTrustUpdate::Backup { backup } => Some(host_backup(backup)),
        _ => None,
    }
}

// ---------------------------------------------------------------- commands

fn wire_identity(a: IdentityAction) -> ChatIdentityAction {
    match a {
        IdentityAction::Withdraw => ChatIdentityAction::Withdraw,
        IdentityAction::Pin => ChatIdentityAction::Pin,
    }
}

fn wire_receipts(r: ReceiptMode) -> ChatReceiptMode {
    match r {
        ReceiptMode::Off => ChatReceiptMode::Off,
        ReceiptMode::Private => ChatReceiptMode::Private,
        ReceiptMode::Public => ChatReceiptMode::Public,
    }
}

/// The sending settings as the command every account gets (EXT-165).
pub fn policy_cmd(p: SendPolicy) -> ChatCmd {
    ChatCmd::Policy { exclude_insecure: p.exclude_insecure, receipts: wire_receipts(p.receipts) }
}

/// The typed command of a window command that is one of `chat/command` (EXT-165). None for the commands that are requests of their own: opening, closing and
/// extending a timeline, the media and the archive, the trust commands; and for `SendFile`, whose file the caller puts into the spool first
/// ([`send_file_cmd`]).
pub fn chat_cmd(cmd: &ChatCommand) -> Option<ChatCmd> {
    Some(match cmd {
        ChatCommand::Send { room, message } => ChatCmd::Send { room: room.clone(), message: wire_outgoing(message) },
        ChatCommand::SendThread { room, root, message } => ChatCmd::SendThread { room: room.clone(), root: root.clone(), message: wire_outgoing(message) },
        ChatCommand::Reply { timeline, to, message } => ChatCmd::Reply { timeline: wire_timeline(timeline), to: to.clone(), message: wire_outgoing(message) },
        ChatCommand::Edit { timeline, item, message } => ChatCmd::Edit { timeline: wire_timeline(timeline), item: item.clone(), message: wire_outgoing(message) },
        ChatCommand::Delete { room, item, reason } => ChatCmd::Delete { room: room.clone(), item: item.clone(), reason: reason.clone() },
        ChatCommand::React { timeline, item, key } => ChatCmd::React { timeline: wire_timeline(timeline), item: item.clone(), key: key.clone() },
        ChatCommand::Cancel { room, item } => ChatCmd::Cancel { room: room.clone(), item: item.clone() },
        ChatCommand::Retry { room, item } => ChatCmd::Retry { room: room.clone(), item: item.clone() },
        ChatCommand::RetryChange { timeline, item, kind } => ChatCmd::RetryChange { timeline: wire_timeline(timeline), item: item.clone(), kind: wire_change_kind(*kind) },
        ChatCommand::DiscardChange { timeline, item, kind } => ChatCmd::DiscardChange { timeline: wire_timeline(timeline), item: item.clone(), kind: wire_change_kind(*kind) },
        ChatCommand::Typing { room, on } => ChatCmd::Typing { room: room.clone(), on: *on },
        ChatCommand::MarkRead { room, public } => ChatCmd::MarkRead { room: room.clone(), public: *public },
        ChatCommand::SetNotifyMode { room, mode } => ChatCmd::SetNotifyMode { room: room.clone(), mode: wire_notify(*mode) },
        ChatCommand::SetFavourite { room, on } => ChatCmd::SetFavourite { room: room.clone(), on: *on },
        ChatCommand::Held { room, send, set } => ChatCmd::Held { room: room.clone(), send: *send, set: *set },
        ChatCommand::UploadLimit => ChatCmd::UploadLimit,
        ChatCommand::ResolveIdentity { user, action } => ChatCmd::ResolveIdentity { user: user.clone(), action: wire_identity(*action) },
        ChatCommand::SendFile { .. }
        | ChatCommand::OpenRoom { .. }
        | ChatCommand::OpenThread { .. }
        | ChatCommand::CloseTimeline(_)
        | ChatCommand::Paginate(_)
        | ChatCommand::FetchMedia(_)
        | ChatCommand::ArchiveFile(..)
        | ChatCommand::ArchiveRefresh { .. }
        | ChatCommand::ArchiveCatchUp { .. }
        | ChatCommand::Trust(_)
        | ChatCommand::StoredIds { .. } => return None,
    })
}

/// The `SendFile` command for a file that is in the spool as `blob` (EXT-167): its name and type, never its bytes or its path.
pub fn send_file_cmd(room: &str, name: &str, mime: &str, blob: BlobHandle) -> ChatCmd {
    ChatCmd::SendFile { room: room.to_string(), file: ChatFileOut { name: name.to_string(), mime: mime.to_string(), blob } }
}

/// Is this command a message of the window's (a new one, one in a thread, a reply or an edit), as told apart from a file (#1532)? The one place besides the mapping that
/// names the window's `Send`: the files that read the chat never issue it (CHAT-501, CHAT-513).
pub fn is_message(cmd: &ChatCommand) -> bool {
    matches!(cmd, ChatCommand::Send { .. } | ChatCommand::SendThread { .. } | ChatCommand::Reply { .. } | ChatCommand::Edit { .. })
}

/// Does this update tell what became of a message, an edit or a file given to the add-on (#1532)? Only these can come from an older connection and be told as
/// `ChatUpdate::Earlier`; every other update (a deletion that failed, a media read, the archive, an error) is answered bare, whatever connection it began with.
pub fn is_outcome(update: &ChatUpdate) -> bool {
    matches!(update, ChatUpdate::Queued { .. } | ChatUpdate::NotSent { .. } | ChatUpdate::NotSentIn { .. } | ChatUpdate::FileQueued { .. } | ChatUpdate::FileNotSent { .. } | ChatUpdate::EditNotSent { .. })
}

/// The update that tells the window a command did not work, when the add-on refused it or the host could not hand it over (a stopped add-on, a file that
/// does not fit the spool): the text of a message goes back to its box, a file says its name, anything else is a line of words. `why` names no secret.
pub fn failure(cmd: &ChatCommand, why: &str) -> ChatUpdate {
    let why = why.to_string();
    match cmd {
        ChatCommand::Send { room, message } => ChatUpdate::NotSent { room: room.clone(), message: message.clone(), why },
        ChatCommand::SendFile { room, file } => ChatUpdate::FileNotSent { room: room.clone(), name: file.name.clone(), why },
        ChatCommand::SendThread { room, root, message } => ChatUpdate::NotSentIn { timeline: TimelineId::thread(room, root), reply: None, message: message.clone(), why },
        ChatCommand::Reply { timeline, to, message } => ChatUpdate::NotSentIn { timeline: timeline.clone(), reply: Some(to.clone()), message: message.clone(), why },
        ChatCommand::Edit { timeline, item, message } => ChatUpdate::EditNotSent { timeline: timeline.clone(), item: item.clone(), message: message.clone(), why },
        ChatCommand::Delete { room, item, .. } => ChatUpdate::DeleteFailed { room: room.clone(), item: item.clone(), why },
        ChatCommand::SetNotifyMode { room, .. } => ChatUpdate::NotifyModeFailed { room: room.clone(), why },
        ChatCommand::SetFavourite { room, .. } => ChatUpdate::FavouriteFailed { room: room.clone(), why },
        // a failed read of the archive says which events could not be had
        ChatCommand::ArchiveRefresh { room, events } => ChatUpdate::ArchiveEvents { room: room.clone(), events: Vec::new(), failed: events.clone() },
        ChatCommand::ArchiveFile(key, _) => ChatUpdate::ArchiveFile { key: key.clone(), result: Err(why) },
        ChatCommand::FetchMedia(key) => ChatUpdate::Media { key: key.clone(), result: Err(why) },
        ChatCommand::OpenRoom { .. }
        | ChatCommand::OpenThread { .. }
        | ChatCommand::CloseTimeline(_)
        | ChatCommand::Paginate(_)
        | ChatCommand::ArchiveCatchUp { .. }
        | ChatCommand::Trust(_)
        | ChatCommand::StoredIds { .. }
        | ChatCommand::UploadLimit
        | ChatCommand::Cancel { .. }
        | ChatCommand::Retry { .. }
        | ChatCommand::RetryChange { .. }
        | ChatCommand::DiscardChange { .. }
        | ChatCommand::React { .. }
        | ChatCommand::Typing { .. }
        | ChatCommand::MarkRead { .. }
        | ChatCommand::ResolveIdentity { .. }
        | ChatCommand::Held { .. } => ChatUpdate::Error(why),
    }
}

// ---------------------------------------------------------------- notices

/// What a notice of the add-on says to the window. `last` is the account's state as it was told last: a `Backup` update changes only that part of it, so it
/// comes back as the new state in an `Account` update. A notice this version does not know says nothing.
pub fn notice_updates(notice: &ChatNotice, last: &mut Option<AccountInfo>) -> Vec<ChatUpdate> {
    match notice {
        ChatNotice::Account { info } => {
            let info = account_info(info);
            *last = Some(info.clone());
            vec![ChatUpdate::Account(info)]
        }
        ChatNotice::Pagination { collection, state } => ChatTimeline::from_collection_id(collection).map(|t| vec![ChatUpdate::Pagination { id: host_timeline(&t), state: host_pagination(state) }]).unwrap_or_default(),
        ChatNotice::Trust { update } => {
            let mut out = Vec::new();
            if let (Some(backup), Some(info)) = (backup_of(update), last.as_mut()) {
                info.backup = backup;
                out.push(ChatUpdate::Account(info.clone()));
            }
            out.extend(trust_update(update).map(ChatUpdate::Trust));
            out
        }
        ChatNotice::Queued { room } => vec![ChatUpdate::Queued { room: room.clone() }],
        ChatNotice::NotSent { room, message, why } => vec![ChatUpdate::NotSent { room: room.clone(), message: host_outgoing(message), why: why.clone() }],
        ChatNotice::NotSentIn { timeline, reply, message, why } => vec![ChatUpdate::NotSentIn { timeline: host_timeline(timeline), reply: reply.clone(), message: host_outgoing(message), why: why.clone() }],
        ChatNotice::FileQueued { room, name } => vec![ChatUpdate::FileQueued { room: room.clone(), name: name.clone() }],
        ChatNotice::FileNotSent { room, name, why } => vec![ChatUpdate::FileNotSent { room: room.clone(), name: name.clone(), why: why.clone() }],
        ChatNotice::UploadLimit { bytes } => vec![ChatUpdate::UploadLimit(*bytes)],
        ChatNotice::EditNotSent { timeline, item, message, why } => vec![ChatUpdate::EditNotSent { timeline: host_timeline(timeline), item: item.clone(), message: host_outgoing(message), why: why.clone() }],
        ChatNotice::DeleteFailed { room, item, why } => vec![ChatUpdate::DeleteFailed { room: room.clone(), item: item.clone(), why: why.clone() }],
        ChatNotice::NotifyModeFailed { room, why } => vec![ChatUpdate::NotifyModeFailed { room: room.clone(), why: why.clone() }],
        ChatNotice::FavouriteFailed { room, why } => vec![ChatUpdate::FavouriteFailed { room: room.clone(), why: why.clone() }],
        ChatNotice::Held { room, count, set } => vec![ChatUpdate::Held { room: room.clone(), count: *count, set: *set }],
        ChatNotice::KeysArrived { rooms } => vec![ChatUpdate::KeysArrived { rooms: rooms.clone() }],
        ChatNotice::ArchiveTouched { room, events } => vec![ChatUpdate::ArchiveTouched { room: room.clone(), events: events.clone() }],
        ChatNotice::Error { message } => vec![ChatUpdate::Error(message.clone())],
        ChatNotice::Other => Vec::new(),
    }
}

// ---------------------------------------------------------------- the other way round (the add-on's side, for the tests of both)

/// The wire form of an event of the window's model: what a fake add-on sends, and what the round-trip tests compare.
#[cfg(test)]
pub fn wire_event(e: &EventItem) -> ChatEvent {
    let send = |s: &SendState| match s {
        SendState::Sending => ChatSendState::Sending,
        SendState::Uploading { percent } => ChatSendState::Uploading { percent: *percent },
        SendState::Waiting => ChatSendState::Waiting,
        SendState::Failed { why, identities } => ChatSendState::Failed { why: why.clone(), identities: identities.clone() },
    };
    let content = match &e.content {
        Content::Message(m) => ChatContent::Message(ChatMessage {
            kind: match m.kind {
                MsgKind::Text => ChatMsgKind::Text,
                MsgKind::Emote => ChatMsgKind::Emote,
                MsgKind::Notice => ChatMsgKind::Notice,
                MsgKind::Image => ChatMsgKind::Image,
                MsgKind::File => ChatMsgKind::File,
            },
            body: m.body.clone(),
            formatted: m.formatted.clone(),
            edited: m.edited,
            attachment: m.attachment.as_ref().map(|a| ChatAttachment {
                name: a.name.clone(),
                mime: a.mime.clone(),
                size: a.size,
                source: a.source.0.clone(),
                thumbnail: a.thumbnail.as_ref().map(|t| t.0.clone()),
                width: a.width,
                height: a.height,
            }),
        }),
        Content::Redacted => ChatContent::Redacted,
        Content::Undecryptable(r) => ChatContent::Undecryptable {
            reason: match r {
                UtdReason::MissingKeys => ChatUtdReason::MissingKeys,
                UtdReason::Historical => ChatUtdReason::Historical,
                UtdReason::NoBackup => ChatUtdReason::NoBackup,
                UtdReason::SentBeforeJoin => ChatUtdReason::SentBeforeJoin,
                UtdReason::UnverifiedSender => ChatUtdReason::UnverifiedSender,
                UtdReason::WithheldUnverified => ChatUtdReason::WithheldUnverified,
                UtdReason::Withheld => ChatUtdReason::Withheld,
                UtdReason::Unknown => ChatUtdReason::Unknown,
            },
        },
        Content::State(text) => ChatContent::State { text: text.clone() },
    };
    ChatEvent {
        event_id: e.event_id.clone(),
        room_id: e.room_id.clone(),
        sender: shale_source_protocol::ChatSender { user_id: e.sender.user_id.clone(), name: e.sender.name.clone(), avatar: e.sender.avatar.as_ref().map(|a| a.0.clone()) },
        ts: e.ts,
        own: e.own,
        content,
        reactions: e.reactions.iter().map(|r| ChatReaction { key: r.key.clone(), senders: r.senders.clone(), own: r.own }).collect(),
        in_reply_to: e.in_reply_to.as_ref().map(|r| ChatReplyTo { event_id: r.event_id.clone(), sender: r.sender.clone(), preview: r.preview.clone() }),
        thread_root: e.thread_root.clone(),
        thread: e.thread.as_ref().map(|t| ChatThreadSummary { reply_count: t.reply_count, latest_sender: t.latest_sender.clone(), latest_preview: t.latest_preview.clone() }),
        shield: match e.shield {
            Shield::Sound => ChatShield::Sound,
            Shield::Unverified => ChatShield::Unverified,
            Shield::Suspect => ChatShield::Suspect,
            Shield::InTheClear => ChatShield::InTheClear,
        },
        send: e.send.as_ref().map(send),
        change: e.change.as_ref().map(|c| ChatChange { kind: wire_change_kind(c.kind), state: send(&c.state) }),
    }
}

#[cfg(test)]
#[path = "map_tests.rs"]
mod tests;
