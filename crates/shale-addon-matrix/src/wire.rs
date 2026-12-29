//! The chat model of [`crate::model`] as the protocol's chat types of protocol 1.2, and the commands back (EXT-163 to EXT-169). Pure: no I/O, no SDK.
//! A name the protocol does not know (`Other`) is refused or read as the safe default, never guessed.

use crate::model::*;
use shale_source_protocol::framing::{message_line, Message as Frame, MAX_LINE};
use shale_source_protocol::validate::MAX_ENTRIES;
use shale_source_protocol::*;
use std::collections::HashMap;
use std::sync::Arc;

fn media(key: &Option<MediaKey>) -> Option<String> {
    key.as_ref().map(|k| k.0.clone())
}

fn kind_of(k: MsgKind) -> ChatMsgKind {
    match k {
        MsgKind::Text => ChatMsgKind::Text,
        MsgKind::Emote => ChatMsgKind::Emote,
        MsgKind::Notice => ChatMsgKind::Notice,
        MsgKind::Image => ChatMsgKind::Image,
        MsgKind::File => ChatMsgKind::File,
    }
}

fn utd_of(r: UtdReason) -> ChatUtdReason {
    match r {
        UtdReason::MissingKeys => ChatUtdReason::MissingKeys,
        UtdReason::Historical => ChatUtdReason::Historical,
        UtdReason::NoBackup => ChatUtdReason::NoBackup,
        UtdReason::SentBeforeJoin => ChatUtdReason::SentBeforeJoin,
        UtdReason::UnverifiedSender => ChatUtdReason::UnverifiedSender,
        UtdReason::WithheldUnverified => ChatUtdReason::WithheldUnverified,
        UtdReason::Withheld => ChatUtdReason::Withheld,
        UtdReason::Unknown => ChatUtdReason::Unknown,
    }
}

fn shield_of(s: Shield) -> ChatShield {
    match s {
        Shield::Sound => ChatShield::Sound,
        Shield::Unverified => ChatShield::Unverified,
        Shield::Suspect => ChatShield::Suspect,
        Shield::InTheClear => ChatShield::InTheClear,
    }
}

fn change_kind_of(k: ChangeKind) -> ChatChangeKind {
    match k {
        ChangeKind::Edit => ChatChangeKind::Edit,
        ChangeKind::Delete => ChatChangeKind::Delete,
    }
}

/// The change kind of a command; a name this version does not know is refused.
fn change_kind_from(k: &ChatChangeKind) -> Result<ChangeKind, String> {
    match k {
        ChatChangeKind::Edit => Ok(ChangeKind::Edit),
        ChatChangeKind::Delete => Ok(ChangeKind::Delete),
        ChatChangeKind::Other(o) => Err(format!("{o:?} is not a change that this version knows")),
    }
}

fn send_state_of(s: &SendState) -> ChatSendState {
    match s {
        SendState::Sending => ChatSendState::Sending,
        SendState::Uploading { percent } => ChatSendState::Uploading { percent: *percent },
        SendState::Waiting => ChatSendState::Waiting,
        SendState::Failed { why, identities } => ChatSendState::Failed { why: why.clone(), identities: identities.clone() },
    }
}

/// One event of a timeline as the protocol's `ChatEvent` (EXT-163): field by field.
pub fn event_to_proto(e: &EventItem) -> ChatEvent {
    let content = match &e.content {
        Content::Message(m) => ChatContent::Message(ChatMessage {
            kind: kind_of(m.kind),
            body: m.body.clone(),
            formatted: m.formatted.clone(),
            edited: m.edited,
            attachment: m.attachment.as_ref().map(|a| ChatAttachment { name: a.name.clone(), mime: a.mime.clone(), size: a.size, source: a.source.0.clone(), thumbnail: media(&a.thumbnail), width: a.width, height: a.height }),
        }),
        Content::Redacted => ChatContent::Redacted,
        Content::Undecryptable(r) => ChatContent::Undecryptable { reason: utd_of(*r) },
        Content::State(text) => ChatContent::State { text: text.clone() },
    };
    ChatEvent {
        event_id: e.event_id.clone(),
        room_id: e.room_id.clone(),
        sender: ChatSender { user_id: e.sender.user_id.clone(), name: e.sender.name.clone(), avatar: media(&e.sender.avatar) },
        ts: e.ts,
        own: e.own,
        content,
        reactions: e.reactions.iter().map(|r| ChatReaction { key: r.key.clone(), senders: r.senders.clone(), own: r.own }).collect(),
        in_reply_to: e.in_reply_to.as_ref().map(|r| ChatReplyTo { event_id: r.event_id.clone(), sender: r.sender.clone(), preview: r.preview.clone() }),
        thread_root: e.thread_root.clone(),
        thread: e.thread.as_ref().map(|t| ChatThreadSummary { reply_count: t.reply_count, latest_sender: t.latest_sender.clone(), latest_preview: t.latest_preview.clone() }),
        shield: shield_of(e.shield),
        send: e.send.as_ref().map(send_state_of),
        change: e.change.as_ref().map(|c| ChatChange { kind: change_kind_of(c.kind), state: send_state_of(&c.state) }),
    }
}

fn notify_of(m: NotifyMode) -> ChatNotifyMode {
    match m {
        NotifyMode::All => ChatNotifyMode::All,
        NotifyMode::Mentions => ChatNotifyMode::Mentions,
        NotifyMode::Mute => ChatNotifyMode::Mute,
    }
}

fn encryption_of(e: Encryption) -> ChatEncryption {
    match e {
        Encryption::Encrypted => ChatEncryption::Encrypted,
        Encryption::Plain => ChatEncryption::Plain,
        Encryption::Unknown => ChatEncryption::Unknown,
    }
}

/// The rooms of a list as the protocol's `ChatRoom`s: a room's `parent` is the space whose children name it.
pub fn rooms_to_proto(account: &str, rooms: &[RoomSummary]) -> Vec<ChatRoom> {
    // the first space (in the order of the list) that names a room is its parent; found once, not by a search for each room
    let mut parents: HashMap<&str, &str> = HashMap::new();
    for space in rooms.iter().filter(|s| s.kind == RoomKind::Space) {
        for child in &space.children {
            parents.entry(child.as_str()).or_insert(space.id.as_str());
        }
    }
    rooms
        .iter()
        .map(|r| {
            let parent = parents.get(r.id.as_str()).copied();
            let summary = ChatRoomSummary {
                kind: match r.kind {
                    RoomKind::Space => ChatRoomKind::Space,
                    RoomKind::Direct => ChatRoomKind::Direct,
                    RoomKind::Room => ChatRoomKind::Room,
                },
                topic: r.topic.clone(),
                children: r.children.clone(),
                mentions: r.mentions,
                notify: notify_of(r.notify),
                favourite: r.favourite,
                encryption: encryption_of(r.encryption),
                members: r.members,
                last_activity: r.last_activity,
                last_message: r.last_message.clone(),
                avatar: media(&r.avatar),
            };
            ChatRoom::new(account, &r.id, &r.name, parent, u64::from(r.unread), summary)
        })
        .collect()
}

/// What the room list changed as one `chat/rooms` notification: a reset is the whole list, an upsert is one room (the parent of a single room is not
/// known without the list, so the host keeps the one it had when `rooms` has one room whose parent is none). A reset list that does not fit in one line
/// is made by [`rooms_reset_to_proto`] in parts; this gives it as one message, whatever its size.
pub fn rooms_diff_to_proto(account: &str, diff: &RoomDiff) -> ChatRooms {
    match diff {
        RoomDiff::Reset(rooms) => ChatRooms { account: account.to_string(), reset: true, rooms: rooms_to_proto(account, rooms), part: None },
        RoomDiff::Upsert(room) => ChatRooms { account: account.to_string(), reset: false, rooms: rooms_to_proto(account, std::slice::from_ref(room)), part: None },
    }
}

/// A whole room list as the messages that carry it (EXT-309).
#[derive(Debug, Clone, PartialEq)]
pub struct RoomsOut {
    /// One message without `part` when the list fits in one line, else the parts in order.
    pub messages: Vec<ChatRooms>,
    /// The names of the rooms that were too big for one line by themselves and are sent with fewer children.
    pub shortened: Vec<(String, String)>,
    /// How many rooms of a list longer than [`MAX_LIST_ROOMS`] are left out.
    pub left_out: usize,
}

/// The length of the JSON of `value`.
fn json_len(value: &impl serde::Serialize) -> usize {
    serde_json::to_vec(value).map_or(0, |v| v.len())
}

/// The bytes of a `chat/rooms` line without any room (its newline and `[]` included): what is left of a line is for the rooms.
fn envelope_len(account: &str, part: Option<ChatRoomsPart>, reset: bool) -> usize {
    let empty = ChatRooms { account: account.to_string(), reset, rooms: Vec::new(), part };
    message_line(&Frame::notification(CHAT_ROOMS, &empty)).map_or(MAX_LINE, |line| line.len())
}

/// A room that is too big for `cap` bytes (its JSON and a comma) by itself: the children are the only long list in it, so it keeps as many of them as fit.
/// Returns the room, its size and whether it was cut.
fn fit_room(mut room: ChatRoom, cap: usize) -> (ChatRoom, usize, bool) {
    let mut size = json_len(&room) + 1;
    if size <= cap {
        return (room, size, false);
    }
    let excess = size - cap;
    let (mut keep, mut saved) = (room.summary.children.len(), 0);
    while keep > 0 && saved < excess {
        keep -= 1;
        saved += json_len(&room.summary.children[keep]) + 1;
    }
    room.summary.children.truncate(keep);
    size = json_len(&room) + 1;
    // (the sum above may be a byte short: the comma of the last child)
    while size > cap && room.summary.children.pop().is_some() {
        size = json_len(&room) + 1;
    }
    (room, size, true)
}

/// The messages for a whole room list (EXT-309). A list that fits in one line, with at most [`MAX_ENTRIES`] rooms, is one message as it always was. A bigger
/// one is cut by the real size of each room (counted once, never by serializing the growing list again), so that every part fits in one line and
/// holds at most [`MAX_ENTRIES`] rooms: the first part resets the list, the others add to it. A room that does not fit in a line by itself is not dropped:
/// it keeps as many children as fit and is named in `shortened`.
pub fn rooms_reset_to_proto(account: &str, rooms: &[RoomSummary]) -> RoomsOut {
    let mut protos = rooms_to_proto(account, rooms);
    let mut left_out = protos.len().saturating_sub(MAX_LIST_ROOMS);
    protos.truncate(MAX_LIST_ROOMS);
    let whole_cap = MAX_LINE.saturating_sub(envelope_len(account, None, true));
    let part_cap = MAX_LINE.saturating_sub(envelope_len(account, Some(ChatRoomsPart { index: MAX_ROOM_PARTS, of: MAX_ROOM_PARTS }), false));
    let mut shortened = Vec::new();
    let mut sized = Vec::with_capacity(protos.len());
    for room in protos {
        let (room, size, cut) = fit_room(room, part_cap);
        if cut {
            shortened.push((room.collection.id.clone(), room.collection.name.clone()));
        }
        sized.push((room, size));
    }
    let total: usize = sized.iter().map(|(_, size)| size).sum();
    if total <= whole_cap && sized.len() <= MAX_ENTRIES {
        let rooms = sized.into_iter().map(|(room, _)| room).collect();
        return RoomsOut { messages: vec![ChatRooms { account: account.to_string(), reset: true, rooms, part: None }], shortened, left_out };
    }
    let mut parts: Vec<Vec<ChatRoom>> = Vec::new();
    let (mut current, mut used) = (Vec::new(), 0);
    for (room, size) in sized {
        if !current.is_empty() && (used + size > part_cap || current.len() >= MAX_ENTRIES) {
            parts.push(std::mem::take(&mut current));
            used = 0;
        }
        current.push(room);
        used += size;
    }
    parts.push(current);
    // (only rooms of a size no real account has fill more parts than the protocol allows; they are counted, not sent)
    if parts.len() > MAX_ROOM_PARTS as usize {
        left_out += parts.drain(MAX_ROOM_PARTS as usize..).map(|p| p.len()).sum::<usize>();
    }
    let of = u32::try_from(parts.len()).unwrap_or(u32::MAX);
    let messages = parts.into_iter().zip(0u32..).map(|(rooms, index)| ChatRooms { account: account.to_string(), reset: index == 0, rooms, part: Some(ChatRoomsPart { index, of }) }).collect();
    RoomsOut { messages, shortened, left_out }
}

fn sync_of(s: &SyncState) -> ChatSync {
    match s {
        SyncState::Offline => ChatSync::Offline,
        SyncState::Connecting => ChatSync::Connecting,
        SyncState::Syncing => ChatSync::Syncing,
        SyncState::Error(m) => ChatSync::Error { message: m.clone() },
    }
}

fn backup_of(b: BackupStatus) -> ChatBackup {
    match b {
        BackupStatus::Unknown => ChatBackup::Unknown,
        BackupStatus::Busy => ChatBackup::Busy,
        BackupStatus::Restoring => ChatBackup::Restoring,
        BackupStatus::On => ChatBackup::On,
    }
}

pub fn account_to_proto(a: &AccountInfo) -> ChatAccountInfo {
    ChatAccountInfo {
        display_name: a.display_name.clone(),
        avatar: media(&a.avatar),
        sync: sync_of(&a.sync),
        trust: match a.trust {
            TrustState::Unverified => ChatTrustState::Unverified,
            TrustState::Verified => ChatTrustState::Verified,
            TrustState::NeedsRecoveryKey => ChatTrustState::NeedsRecoveryKey,
        },
        backup: backup_of(a.backup),
    }
}

pub fn pagination_to_proto(p: Pagination) -> ChatPagination {
    match p {
        Pagination::Idle => ChatPagination::Idle,
        Pagination::Loading => ChatPagination::Loading,
        Pagination::Done => ChatPagination::Done,
    }
}

pub fn timeline_to_proto(id: &TimelineId) -> ChatTimeline {
    ChatTimeline { room: id.room.clone(), thread: id.thread.clone() }
}

pub fn timeline_from_proto(t: &ChatTimeline) -> TimelineId {
    TimelineId { room: t.room.clone(), thread: t.thread.clone() }
}

fn outgoing_to_proto(m: &Outgoing) -> ChatOutgoing {
    ChatOutgoing { body: m.body.clone(), html: m.html.clone() }
}

fn outgoing_from_proto(m: &ChatOutgoing) -> Outgoing {
    Outgoing { body: m.body.clone(), html: m.html.clone() }
}

/// The trust update of the model as the protocol's. The emoji comparison is the flow step `ConfirmEmoji` (EXT-166).
pub fn trust_to_proto(t: &TrustUpdate) -> ChatTrustUpdate {
    match t {
        TrustUpdate::Devices(d) => ChatTrustUpdate::Devices { devices: d.iter().map(|d| ChatDevice { id: d.id.clone(), name: d.name.clone(), verified: d.verified, this: d.this }).collect() },
        TrustUpdate::Verify(v) => ChatTrustUpdate::Verify {
            verify: match v {
                Verify::Idle => ChatVerify::Idle,
                Verify::Incoming { device } => ChatVerify::Incoming { device: device.clone() },
                Verify::Waiting { device } => ChatVerify::Waiting { device: device.clone() },
                Verify::Emoji { device, emoji } => ChatVerify::Emoji { device: device.clone(), step: FlowStep::ConfirmEmoji { emoji: emoji.iter().map(|e| emoji_entry(&e.symbol, &e.name)).collect() } },
                Verify::Confirmed => ChatVerify::Confirmed,
                Verify::Done => ChatVerify::Done,
                Verify::Cancelled { reason } => ChatVerify::Cancelled { reason: reason.clone() },
            },
        },
        TrustUpdate::Recover(r) => ChatTrustUpdate::Recover {
            recover: match r {
                Recover::Idle => ChatRecover::Idle,
                Recover::Working => ChatRecover::Working,
                Recover::Restoring { done, total } => ChatRecover::Restoring { done: *done, total: *total },
                Recover::Done => ChatRecover::Done,
                Recover::Failed(m) => ChatRecover::Failed { message: m.clone() },
            },
        },
    }
}

/// A trust request of the protocol as the model's command.
pub fn trust_cmd_from_proto(c: &ChatTrustCmd) -> Result<TrustCmd, String> {
    Ok(match c {
        ChatTrustCmd::ListDevices => TrustCmd::ListDevices,
        ChatTrustCmd::Request { device } => TrustCmd::Request { device: device.clone() },
        ChatTrustCmd::Accept => TrustCmd::Accept,
        ChatTrustCmd::Confirm => TrustCmd::Confirm,
        ChatTrustCmd::Mismatch => TrustCmd::Mismatch,
        ChatTrustCmd::Cancel => TrustCmd::Cancel,
        ChatTrustCmd::Recover { key } => TrustCmd::Recover(key.clone()),
        ChatTrustCmd::Other => return Err("that is not a trust command this version knows".to_string()),
    })
}

/// What a `ChatUpdate` says besides rooms, timelines and media, as the notice of `chat/update`; `None` for the updates that are answered another way.
pub fn notice_of(update: &ChatUpdate) -> Option<ChatNotice> {
    Some(match update {
        ChatUpdate::Account(a) => ChatNotice::Account { info: account_to_proto(a) },
        ChatUpdate::Pagination { id, state } => ChatNotice::Pagination { collection: timeline_to_proto(id).collection_id(), state: pagination_to_proto(*state) },
        ChatUpdate::Trust(t) => ChatNotice::Trust { update: trust_to_proto(t) },
        ChatUpdate::Queued { room } => ChatNotice::Queued { room: room.clone() },
        ChatUpdate::NotSent { room, message, why } => ChatNotice::NotSent { room: room.clone(), message: outgoing_to_proto(message), why: why.clone() },
        ChatUpdate::NotSentIn { timeline, reply, message, why } => ChatNotice::NotSentIn { timeline: timeline_to_proto(timeline), reply: reply.clone(), message: outgoing_to_proto(message), why: why.clone() },
        ChatUpdate::FileQueued { room, name } => ChatNotice::FileQueued { room: room.clone(), name: name.clone() },
        ChatUpdate::FileNotSent { room, name, why } => ChatNotice::FileNotSent { room: room.clone(), name: name.clone(), why: why.clone() },
        ChatUpdate::UploadLimit(bytes) => ChatNotice::UploadLimit { bytes: *bytes },
        ChatUpdate::EditNotSent { timeline, item, message, why } => ChatNotice::EditNotSent { timeline: timeline_to_proto(timeline), item: item.clone(), message: outgoing_to_proto(message), why: why.clone() },
        ChatUpdate::DeleteFailed { room, item, why } => ChatNotice::DeleteFailed { room: room.clone(), item: item.clone(), why: why.clone() },
        ChatUpdate::NotifyModeFailed { room, why } => ChatNotice::NotifyModeFailed { room: room.clone(), why: why.clone() },
        ChatUpdate::FavouriteFailed { room, why } => ChatNotice::FavouriteFailed { room: room.clone(), why: why.clone() },
        ChatUpdate::KeysArrived { rooms } => ChatNotice::KeysArrived { rooms: rooms.clone() },
        ChatUpdate::ArchiveTouched { room, events } => ChatNotice::ArchiveTouched { room: room.clone(), events: events.clone() },
        ChatUpdate::Held { room, count, set } => ChatNotice::Held { room: room.clone(), count: *count, set: *set },
        ChatUpdate::Error(message) => ChatNotice::Error { message: message.clone() },
        // the number is the caller's to put on the notice (`service::on_update`)
        ChatUpdate::Outcome { update, .. } => return notice_of(update),
        ChatUpdate::Rooms(_) | ChatUpdate::Timeline { .. } | ChatUpdate::Media { .. } | ChatUpdate::ArchiveFile { .. } | ChatUpdate::ArchiveEvents { .. } | ChatUpdate::Stored { .. } | ChatUpdate::Restarted => return None,
    })
}

/// The chat command of a `chat/command` request as the model's. `read_blob` gives the bytes of a file the host put in its spool (EXT-167); a
/// command this version does not know, or a name in it that it does not know, is refused in words.
pub fn command_from_proto(cmd: &ChatCmd, read_blob: &dyn Fn(&BlobHandle) -> Result<Vec<u8>, String>) -> Result<ChatCommand, String> {
    Ok(match cmd {
        ChatCmd::Send { room, message } => ChatCommand::Send { room: room.clone(), message: outgoing_from_proto(message) },
        ChatCmd::SendFile { room, file } => ChatCommand::SendFile { room: room.clone(), file: FileOut { name: file.name.clone(), mime: file.mime.clone(), bytes: Arc::new(read_blob(&file.blob)?) } },
        ChatCmd::SendThread { room, root, message } => ChatCommand::SendThread { room: room.clone(), root: root.clone(), message: outgoing_from_proto(message) },
        ChatCmd::Reply { timeline, to, message } => ChatCommand::Reply { timeline: timeline_from_proto(timeline), to: to.clone(), message: outgoing_from_proto(message) },
        ChatCmd::Edit { timeline, item, message } => ChatCommand::Edit { timeline: timeline_from_proto(timeline), item: item.clone(), message: outgoing_from_proto(message) },
        ChatCmd::Delete { room, item, reason } => ChatCommand::Delete { room: room.clone(), item: item.clone(), reason: reason.clone() },
        ChatCmd::React { timeline, item, key } => ChatCommand::React { timeline: timeline_from_proto(timeline), item: item.clone(), key: key.clone() },
        ChatCmd::Cancel { room, item } => ChatCommand::Cancel { room: room.clone(), item: item.clone() },
        ChatCmd::Retry { room, item } => ChatCommand::Retry { room: room.clone(), item: item.clone() },
        ChatCmd::RetryChange { timeline, item, kind } => ChatCommand::RetryChange { timeline: timeline_from_proto(timeline), item: item.clone(), kind: change_kind_from(kind)? },
        ChatCmd::DiscardChange { timeline, item, kind } => ChatCommand::DiscardChange { timeline: timeline_from_proto(timeline), item: item.clone(), kind: change_kind_from(kind)? },
        ChatCmd::Typing { room, on } => ChatCommand::Typing { room: room.clone(), on: *on },
        ChatCmd::MarkRead { room, public } => ChatCommand::MarkRead { room: room.clone(), public: *public },
        ChatCmd::SetNotifyMode { room, mode } => ChatCommand::SetNotifyMode {
            room: room.clone(),
            mode: match mode {
                ChatNotifyMode::All => NotifyMode::All,
                ChatNotifyMode::Mentions => NotifyMode::Mentions,
                ChatNotifyMode::Mute => NotifyMode::Mute,
                ChatNotifyMode::Other(m) => return Err(format!("{m:?} is not a notification mode that this version knows")),
            },
        },
        ChatCmd::SetFavourite { room, on } => ChatCommand::SetFavourite { room: room.clone(), on: *on },
        ChatCmd::Held { room, send, set } => ChatCommand::Held { room: room.clone(), send: *send, set: *set },
        ChatCmd::UploadLimit => ChatCommand::UploadLimit,
        ChatCmd::ResolveIdentity { user, action } => ChatCommand::ResolveIdentity {
            user: user.clone(),
            action: match action {
                ChatIdentityAction::Withdraw => IdentityAction::Withdraw,
                ChatIdentityAction::Pin => IdentityAction::Pin,
                ChatIdentityAction::Other(a) => return Err(format!("{a:?} is not an action that this version knows")),
            },
        },
        // the sending settings are not a chat command of the model: the service sets them (`policy_from_proto`)
        ChatCmd::Policy { .. } => return Err("the sending settings are not a command of a timeline".to_string()),
        ChatCmd::Other => return Err("that is not a command this version knows".to_string()),
    })
}

/// The sending settings of a `Policy` command.
pub fn policy_from_proto(cmd: &ChatCmd) -> Option<SendPolicy> {
    match cmd {
        ChatCmd::Policy { exclude_insecure, receipts } => Some(SendPolicy {
            exclude_insecure: *exclude_insecure,
            receipts: match receipts {
                ChatReceiptMode::Private => ReceiptMode::Private,
                ChatReceiptMode::Public => ReceiptMode::Public,
                // `off`, and a mode this version does not know (the command is refused by its check)
                _ => ReceiptMode::Off,
            },
        }),
        _ => None,
    }
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
