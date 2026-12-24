//! The requests of the chat of protocol 1.2 (#1021, ADR-0072): the method names, the typed `chat/command` (EXT-165), the notices an add-on sends
//! back (EXT-165, EXT-169), the trust and verification requests (EXT-166), and media and the archive by blob handle (EXT-167, EXT-169).
//! The features are `chat-send`, `chat-trust` and `chat-media`; the timeline's own methods are in `chat_timeline`.
//!
//! A request is answered when the add-on **took** it ([`ChatAck`]); what comes of it (a message queued, not sent, an edit refused) is a `changes`
//! batch or a [`ChatNotice`], because the client's send queue answers long after the call. `invoke` is not used for chat.

use super::chat::{check_emoji_step, ChatAccountInfo, ChatBackup, ChatEvent, ChatNotifyMode, ChatOutgoing, ChatPagination, MAX_ROOM_IDS};
use super::chat_timeline::ChatTimeline;
use super::flow::FlowStep;
use super::model::BlobHandle;
use crate::validate::{check_id, check_len, check_media_key, check_text, fail, Validate, ValidationError, MAX_ENTRIES, MAX_ID, MAX_TEXT};
use serde::{Deserialize, Serialize};

/// Host to add-on: start a timeline ([`ChatOpen`](super::ChatOpen)).
pub const CHAT_OPEN: &str = "chat/open";
/// Host to add-on: the window does not show the timeline any more ([`ChatClose`](super::ChatClose)).
pub const CHAT_CLOSE: &str = "chat/close";
/// Host to add-on: ask for older events ([`ChatPaginate`](super::ChatPaginate)).
pub const CHAT_PAGINATE: &str = "chat/paginate";
/// Host to add-on: one typed command ([`ChatCommandParams`]).
pub const CHAT_COMMAND: &str = "chat/command";
/// Host to add-on: a trust command ([`ChatTrustParams`]).
pub const CHAT_TRUST: &str = "chat/trust";
/// Host to add-on: the file of a picture or attachment, as a blob ([`ChatFetchMedia`], answered with [`ChatMediaBlob`]).
pub const CHAT_FETCH_MEDIA: &str = "chat/fetch_media";
/// Host to add-on: the file of a message for the archive, as a blob ([`ChatFetchMedia`], answered with [`ChatMediaBlob`]); kept out of the client's media cache.
pub const CHAT_ARCHIVE_FILE: &str = "chat/archive_file";
/// Host to add-on: these events of a room as the server has them now ([`ChatArchiveRefresh`], answered with [`ChatArchiveEvents`]).
pub const CHAT_ARCHIVE_REFRESH: &str = "chat/archive_refresh";
/// Host to add-on: the events of a room edited or deleted since Shale was closed ([`ChatArchiveCatchUp`], answered with [`ChatArchiveEvents`]).
pub const CHAT_ARCHIVE_CATCH_UP: &str = "chat/archive_catch_up";
/// Host to add-on: which of these message IDs are stored, and forget these ([`ChatStored`], answered with [`ChatStoredAnswer`]); only with the feature `chat-stored` (EXT-414).
pub const CHAT_STORED: &str = "chat/stored";
/// Add-on to host, notification: the room list ([`ChatRooms`](super::ChatRooms)).
pub const CHAT_ROOMS: &str = "chat/rooms";
/// Add-on to host, notification: what the window should hear besides the timeline and the rooms ([`ChatNotification`]).
pub const CHAT_UPDATE: &str = "chat/update";

/// The requests of the chat, host to add-on. The `changes` notification (timelines) and the two notifications of the add-on are not in it.
pub const CHAT_METHODS: [&str; 10] = [CHAT_OPEN, CHAT_CLOSE, CHAT_PAGINATE, CHAT_COMMAND, CHAT_TRUST, CHAT_FETCH_MEDIA, CHAT_ARCHIVE_FILE, CHAT_ARCHIVE_REFRESH, CHAT_ARCHIVE_CATCH_UP, CHAT_STORED];

/// The most events one archive answer holds; the host asks in pages of this size.
pub const MAX_ARCHIVE_EVENTS: usize = 500;
/// The most events one `chat/archive_catch_up` looks through.
pub const MAX_CATCH_UP_LIMIT: u32 = 10_000;
/// The most bytes one media file may have (EXT-167); the account's own cap (`max`) is lower or equal.
pub const MAX_CHAT_BLOB_BYTES: u64 = 2 << 30;
/// The most devices one account lists.
pub const MAX_DEVICES: usize = 1000;

/// The empty answer of a request the add-on took.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatAck {}

open_enum! {
    /// What the person decided about someone whose identity changed (`IdentityAction`, CHAT-516).
    ChatIdentityAction {
        Withdraw = "withdraw",
        Pin = "pin",
    }
}

open_enum! {
    /// The values of `chat_read_receipts` (`ReceiptMode`, CHAT-517).
    ChatReceiptMode {
        Off = "off",
        Private = "private",
        Public = "public",
    }
}

/// A file to send (`FileOut`, EXT-167): its name (never its path), its type and **a blob handle** the host made in the spool; no bytes are in the message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatFileOut {
    pub name: String,
    pub mime: String,
    pub blob: BlobHandle,
}

/// What the window asks of a source (`ChatCommand`), `{"command": "send", ...}` (EXT-165). The commands that open timelines, fetch media, verify or
/// archive are requests of their own. A command this version does not know is `Other` and an add-on answers it with an error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum ChatCmd {
    Send {
        room: String,
        message: ChatOutgoing,
    },
    /// The file of the vault, after the person confirmed it; answered by `FileQueued` or `FileNotSent`.
    SendFile {
        room: String,
        file: ChatFileOut,
    },
    SendThread {
        room: String,
        root: String,
        message: ChatOutgoing,
    },
    Reply {
        timeline: ChatTimeline,
        to: String,
        message: ChatOutgoing,
    },
    Edit {
        timeline: ChatTimeline,
        item: String,
        message: ChatOutgoing,
    },
    Delete {
        room: String,
        item: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// Toggles the account's own reaction.
    React {
        timeline: ChatTimeline,
        item: String,
        key: String,
    },
    /// Takes back a message that has not reached the server; `item` is the id of its local echo.
    Cancel {
        room: String,
        item: String,
    },
    Retry {
        room: String,
        item: String,
    },
    RetryChange {
        timeline: ChatTimeline,
        item: String,
        kind: super::ChatChangeKind,
    },
    DiscardChange {
        timeline: ChatTimeline,
        item: String,
        kind: super::ChatChangeKind,
    },
    Typing {
        room: String,
        on: bool,
    },
    MarkRead {
        room: String,
        public: bool,
    },
    SetNotifyMode {
        room: String,
        mode: ChatNotifyMode,
    },
    SetFavourite {
        room: String,
        on: bool,
    },
    /// Asks for the largest file the account's server takes; answered by `UploadLimit`.
    UploadLimit,
    ResolveIdentity {
        user: String,
        action: ChatIdentityAction,
    },
    /// The sending settings, which are global; the host sends them to every account.
    Policy {
        exclude_insecure: bool,
        receipts: ChatReceiptMode,
    },
    /// What the person said about the messages of a room that waited too long (EXT-500, only with `chat-held`): `send` true allows them, false removes them.
    Held {
        room: String,
        send: bool,
        /// The number of the set of messages that was counted; an answer names the set the person saw, and one for another set changes nothing (0: none).
        #[serde(default)]
        set: u64,
    },
    #[serde(other)]
    Other,
}

/// The params of `chat/command`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatCommandParams {
    pub account: String,
    pub command: ChatCmd,
    /// The number of the host's connection that gives this command (EXT-165, #1532): a new number each time the host opens the account at the add-on
    /// (`account/open`), also after the add-on started again; a number is used once in a run (EXT-308). An add-on that knows the field returns it **unchanged** on the notice that tells what became of
    /// this command (queued, not sent, file queued, file not sent, edit not sent), so the host can tell the notice of an older connection from its own.
    /// It travels with the command and is never kept as state of the account. Absent: the host does not name its connection (the settings do not).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<u64>,
    /// A random ID that Shale made for this message, reply, thread message, edit or file (EXT-414, #1545; 32 lower-case hex digits, 128 bits, [`check_send_id`]), only
    /// when the add-on listed `chat-stored`. It says nothing of account, room or text, never goes into the event or to a server, and the add-on writes it into the account's own
    /// store after the client has stored the request and before it tells `queued`, then returns it **unchanged** on that command's outcome ([`ChatNotification::send_id`]).
    /// Absent: an add-on that does not know the field, or a command that is none of these.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_id: Option<String>,
}

/// The length of a send ID: 128 random bits as lower-case hex (EXT-414).
pub const SEND_ID_LEN: usize = 32;
/// The most IDs one `chat/stored` asks, forgets or answers (the host asks in pages of this size).
pub const MAX_SEND_IDS: usize = 200;

/// A send ID is exactly [`SEND_ID_LEN`] lower-case hexadecimal digits (input is hostile on both sides).
pub fn check_send_id(field: &str, id: &str) -> Result<(), ValidationError> {
    if id.len() == SEND_ID_LEN && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        Ok(())
    } else {
        Err(fail(field, format!("is not {SEND_ID_LEN} lower-case hexadecimal digits")))
    }
}

fn check_send_ids(field: &str, ids: &[String]) -> Result<(), ValidationError> {
    check_len(field, ids.len(), MAX_SEND_IDS)?;
    ids.iter().try_for_each(|i| check_send_id(field, i))
}

fn room_id(field: &str, id: &str) -> Result<(), ValidationError> {
    check_id(field, id)
}

impl Validate for ChatCmd {
    fn validate(&self) -> Result<(), ValidationError> {
        match self {
            ChatCmd::Send { room, message } => {
                room_id("chat.command.room", room)?;
                message.validate()
            }
            ChatCmd::SendFile { room, file } => {
                room_id("chat.command.room", room)?;
                check_id("chat.command.file.name", &file.name)?;
                check_text("chat.command.file.mime", &file.mime, MAX_ID)?;
                file.blob.validate()
            }
            ChatCmd::SendThread { room, root, message } => {
                room_id("chat.command.room", room)?;
                check_id("chat.command.root", root)?;
                message.validate()
            }
            ChatCmd::Reply { timeline, to, message } => {
                timeline.validate()?;
                check_id("chat.command.to", to)?;
                message.validate()
            }
            ChatCmd::Edit { timeline, item, message } => {
                timeline.validate()?;
                check_id("chat.command.item", item)?;
                message.validate()
            }
            ChatCmd::Delete { room, item, reason } => {
                room_id("chat.command.room", room)?;
                check_id("chat.command.item", item)?;
                reason.as_deref().map_or(Ok(()), |r| check_text("chat.command.reason", r, MAX_TEXT))
            }
            ChatCmd::React { timeline, item, key } => {
                timeline.validate()?;
                check_id("chat.command.item", item)?;
                check_id("chat.command.key", key)
            }
            ChatCmd::Cancel { room, item } | ChatCmd::Retry { room, item } => {
                room_id("chat.command.room", room)?;
                check_id("chat.command.item", item)
            }
            ChatCmd::RetryChange { timeline, item, kind } | ChatCmd::DiscardChange { timeline, item, kind } => {
                timeline.validate()?;
                check_id("chat.command.item", item)?;
                match kind {
                    super::ChatChangeKind::Other(k) => Err(fail("chat.command.kind", format!("{k:?} is not a change that this version knows"))),
                    _ => Ok(()),
                }
            }
            ChatCmd::Typing { room, .. } | ChatCmd::MarkRead { room, .. } | ChatCmd::SetFavourite { room, .. } | ChatCmd::Held { room, .. } => room_id("chat.command.room", room),
            ChatCmd::SetNotifyMode { room, mode } => {
                room_id("chat.command.room", room)?;
                match mode {
                    ChatNotifyMode::Other(m) => Err(fail("chat.command.mode", format!("{m:?} is not a notification mode that this version knows"))),
                    _ => Ok(()),
                }
            }
            ChatCmd::UploadLimit => Ok(()),
            ChatCmd::ResolveIdentity { user, action } => {
                check_id("chat.command.user", user)?;
                match action {
                    ChatIdentityAction::Other(a) => Err(fail("chat.command.action", format!("{a:?} is not an action that this version knows"))),
                    _ => Ok(()),
                }
            }
            ChatCmd::Policy { receipts, .. } => match receipts {
                ChatReceiptMode::Other(r) => Err(fail("chat.command.receipts", format!("{r:?} is not a receipt mode that this version knows"))),
                _ => Ok(()),
            },
            ChatCmd::Other => Err(fail("chat.command", "is not a command that this version knows")),
        }
    }
}

impl Validate for ChatCommandParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("chat.command.account", &self.account)?;
        self.send_id.as_deref().map_or(Ok(()), |i| check_send_id("chat.command.send_id", i))?;
        self.command.validate()
    }
}

/// What an add-on tells the window besides timelines and rooms (`ChatUpdate`, EXT-165, EXT-169): `{"notice": "queued", ...}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "notice", rename_all = "snake_case")]
pub enum ChatNotice {
    /// The account's own state: a new snapshot replaces the old one.
    Account {
        info: ChatAccountInfo,
    },
    /// The history of a timeline is being loaded, or is all there (`collection` is the timeline's, `ChatTimeline::collection_id`).
    Pagination {
        collection: String,
        state: ChatPagination,
    },
    /// Devices, a verification or the recovery key (EXT-166).
    Trust {
        update: ChatTrustUpdate,
    },
    /// A message was saved in the send queue, which is stored: it goes out even if Shale is closed now.
    Queued {
        room: String,
    },
    /// A message could not be handed to the send queue: it goes back to the box with the reason.
    NotSent {
        room: String,
        message: ChatOutgoing,
        why: String,
    },
    /// A reply or a message of a thread's box could not be handed on; `reply` is the event id of the message it answered.
    NotSentIn {
        timeline: ChatTimeline,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply: Option<String>,
        message: ChatOutgoing,
        why: String,
    },
    FileQueued {
        room: String,
        name: String,
    },
    /// `why` is in words and holds nothing of the file.
    FileNotSent {
        room: String,
        name: String,
        why: String,
    },
    /// The largest file the account's server takes, when it said.
    UploadLimit {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bytes: Option<u64>,
    },
    /// An edit could not be handed on: the text goes back to the box, in edit mode.
    EditNotSent {
        timeline: ChatTimeline,
        item: String,
        message: ChatOutgoing,
        why: String,
    },
    DeleteFailed {
        room: String,
        item: String,
        why: String,
    },
    NotifyModeFailed {
        room: String,
        why: String,
    },
    FavouriteFailed {
        room: String,
        why: String,
    },
    /// Message keys arrived for these rooms (CHAT-439).
    KeysArrived {
        rooms: Vec<String>,
    },
    /// The sync brought an edit or a deletion of these events of a room, loaded in a timeline or not (CHAT-438).
    ArchiveTouched {
        room: String,
        events: Vec<String>,
    },
    /// `count` messages of the room wait because they are older than a day or their age is unknown (EXT-500, only with `chat-held`); 0 ends the question.
    Held {
        room: String,
        count: u32,
        /// The number of the set of messages that was counted; an answer names the set the person saw, and one for another set changes nothing (0: none).
        #[serde(default)]
        set: u64,
    },
    /// Something went wrong that the person should hear about.
    Error {
        message: String,
    },
    #[serde(other)]
    Other,
}

/// The params of the `chat/update` notification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatNotification {
    pub account: String,
    pub notice: ChatNotice,
    /// On the notices that tell the outcome of a command (`queued`, `not_sent`, `not_sent_in`, `file_queued`, `file_not_sent`, `edit_not_sent`): the
    /// [`ChatCommandParams::connection`] of that command, unchanged (EXT-165, #1532). Every other notice carries none, and so does the outcome of a command
    /// that came without one. The host takes a notice of another number, or without one when its account had an earlier connection, as late.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<u64>,
    /// On the same six notices: the [`ChatCommandParams::send_id`] of that command, unchanged (EXT-414, #1545). Every other notice carries none, and so does the outcome of a
    /// command that came without one. The host takes it for certain: the notice is about exactly the entry with that ID, also when it is late.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_id: Option<String>,
}

fn check_ids(field: &str, ids: &[String], max: usize) -> Result<(), ValidationError> {
    check_len(field, ids.len(), max)?;
    ids.iter().try_for_each(|i| check_id(field, i))
}

impl Validate for ChatNotice {
    fn validate(&self) -> Result<(), ValidationError> {
        match self {
            ChatNotice::Account { info } => {
                check_text("chat.account.display_name", &info.display_name, MAX_TEXT)?;
                info.avatar.as_deref().map_or(Ok(()), |a| check_id("chat.account.avatar", a))?;
                match &info.sync {
                    super::ChatSync::Error { message } => check_text("chat.account.sync", message, MAX_TEXT),
                    _ => Ok(()),
                }
            }
            ChatNotice::Pagination { collection, .. } => check_id("chat.pagination.collection", collection),
            ChatNotice::Trust { update } => update.validate(),
            ChatNotice::Queued { room } | ChatNotice::Held { room, .. } => check_id("chat.notice.room", room),
            ChatNotice::NotSent { room, message, why } => {
                check_id("chat.notice.room", room)?;
                message.validate()?;
                check_text("chat.notice.why", why, MAX_TEXT)
            }
            ChatNotice::NotSentIn { timeline, reply, message, why } => {
                timeline.validate()?;
                reply.as_deref().map_or(Ok(()), |r| check_id("chat.notice.reply", r))?;
                message.validate()?;
                check_text("chat.notice.why", why, MAX_TEXT)
            }
            ChatNotice::FileQueued { room, name } => {
                check_id("chat.notice.room", room)?;
                check_text("chat.notice.name", name, MAX_TEXT)
            }
            ChatNotice::FileNotSent { room, name, why } => {
                check_id("chat.notice.room", room)?;
                check_text("chat.notice.name", name, MAX_TEXT)?;
                check_text("chat.notice.why", why, MAX_TEXT)
            }
            ChatNotice::UploadLimit { .. } | ChatNotice::Other => Ok(()),
            ChatNotice::EditNotSent { timeline, item, message, why } => {
                timeline.validate()?;
                check_id("chat.notice.item", item)?;
                message.validate()?;
                check_text("chat.notice.why", why, MAX_TEXT)
            }
            ChatNotice::DeleteFailed { room, item, why } => {
                check_id("chat.notice.room", room)?;
                check_id("chat.notice.item", item)?;
                check_text("chat.notice.why", why, MAX_TEXT)
            }
            ChatNotice::NotifyModeFailed { room, why } | ChatNotice::FavouriteFailed { room, why } => {
                check_id("chat.notice.room", room)?;
                check_text("chat.notice.why", why, MAX_TEXT)
            }
            ChatNotice::KeysArrived { rooms } => check_ids("chat.notice.rooms", rooms, MAX_ROOM_IDS),
            ChatNotice::ArchiveTouched { room, events } => {
                check_id("chat.notice.room", room)?;
                check_ids("chat.notice.events", events, MAX_ENTRIES)
            }
            ChatNotice::Error { message } => check_text("chat.notice.message", message, MAX_TEXT),
        }
    }
}

impl Validate for ChatNotification {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("chat.update.account", &self.account)?;
        self.send_id.as_deref().map_or(Ok(()), |i| check_send_id("chat.update.send_id", i))?;
        self.notice.validate()
    }
}

/// A device of the account, with whether the account's identity vouches for it (`DeviceRow`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatDevice {
    pub id: String,
    /// The name the device was given at sign-in (empty: none).
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub verified: bool,
    /// The device this window talks through.
    #[serde(default)]
    pub this: bool,
}

/// How far a verification with another device of the account is (`Verify`): `{"state": "emoji", ...}`. The comparison is the flow step `ConfirmEmoji`
/// (EXT-166, no QR); the person answers with the trust commands `confirm` or `mismatch`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ChatVerify {
    Idle,
    /// The other device asks: accept, or cancel.
    Incoming {
        device: String,
    },
    /// Waiting for the other device.
    Waiting {
        device: String,
    },
    /// The pictures, which have to be the same on both devices: a `ConfirmEmoji` step whose entries are [`emoji_entry`](super::emoji_entry)s.
    Emoji {
        device: String,
        step: FlowStep,
    },
    /// "They match" was clicked; the other device has to confirm too.
    Confirmed,
    Done,
    /// Stopped, by whom and why in words.
    Cancelled {
        reason: String,
    },
    #[serde(other)]
    Other,
}

/// How far entering the recovery key is (`Recover`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ChatRecover {
    Idle,
    Working,
    /// The keys of older messages are being downloaded: rooms done of rooms in all.
    Restoring {
        done: u32,
        total: u32,
    },
    Done,
    /// In words; nothing was changed.
    Failed {
        message: String,
    },
    #[serde(other)]
    Other,
}

/// What the add-on tells about trust (`TrustUpdate`): `{"update": "devices", ...}`. The key backup's state is in the account's [`ChatAccountInfo`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "update", rename_all = "snake_case")]
pub enum ChatTrustUpdate {
    Devices {
        devices: Vec<ChatDevice>,
    },
    Verify {
        verify: ChatVerify,
    },
    Recover {
        recover: ChatRecover,
    },
    /// The key backup alone changed.
    Backup {
        backup: ChatBackup,
    },
    #[serde(other)]
    Other,
}

impl Validate for ChatTrustUpdate {
    fn validate(&self) -> Result<(), ValidationError> {
        match self {
            ChatTrustUpdate::Devices { devices } => {
                check_len("chat.trust.devices", devices.len(), MAX_DEVICES)?;
                for d in devices {
                    check_id("chat.trust.device.id", &d.id)?;
                    check_text("chat.trust.device.name", &d.name, MAX_TEXT)?;
                }
                Ok(())
            }
            ChatTrustUpdate::Verify { verify } => match verify {
                ChatVerify::Incoming { device } | ChatVerify::Waiting { device } => check_id("chat.trust.device", device),
                ChatVerify::Emoji { device, step } => {
                    check_id("chat.trust.device", device)?;
                    check_emoji_step(step)
                }
                ChatVerify::Cancelled { reason } => check_text("chat.trust.reason", reason, MAX_TEXT),
                ChatVerify::Idle | ChatVerify::Confirmed | ChatVerify::Done | ChatVerify::Other => Ok(()),
            },
            ChatTrustUpdate::Recover { recover } => match recover {
                ChatRecover::Failed { message } => check_text("chat.trust.message", message, MAX_TEXT),
                _ => Ok(()),
            },
            ChatTrustUpdate::Backup { .. } | ChatTrustUpdate::Other => Ok(()),
        }
    }
}

/// What the window asks of the trust of an account (`TrustCmd`): `{"cmd": "request", ...}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum ChatTrustCmd {
    /// The devices of the account with their trust, answered as a `Devices` update.
    ListDevices,
    /// Ask another device of the account to verify this one: one device, or every device that is not this one.
    Request {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<String>,
    },
    Accept,
    /// "They match".
    Confirm,
    /// "They do not match".
    Mismatch,
    /// Stop the verification (or decline a request).
    Cancel,
    /// Unlock secret storage and the key backup with the recovery key or passphrase. The key reaches the add-on **once**, in this request, and is never
    /// stored, logged or echoed (EXT-166): its `Debug` prints only a length.
    Recover {
        key: super::ChatSecret,
    },
    #[serde(other)]
    Other,
}

/// The params of `chat/trust`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatTrustParams {
    pub account: String,
    pub command: ChatTrustCmd,
}

impl Validate for ChatTrustParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("chat.trust.account", &self.account)?;
        match &self.command {
            ChatTrustCmd::Request { device: Some(d) } => check_id("chat.trust.device", d),
            ChatTrustCmd::Recover { key } => {
                if key.expose().trim().is_empty() {
                    return Err(fail("chat.trust.key", "is empty"));
                }
                check_text("chat.trust.key", key.expose(), MAX_TEXT)
            }
            ChatTrustCmd::Other => Err(fail("chat.trust.cmd", "is not a trust command that this version knows")),
            _ => Ok(()),
        }
    }
}

/// The params of `chat/fetch_media` and `chat/archive_file` (EXT-167, EXT-169): the media key of a message's file and the most bytes the host takes, the
/// size the message claims capped by the account's limit. The add-on reads no more than `max` and answers with a blob; the host checks the size again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatFetchMedia {
    pub account: String,
    pub key: String,
    pub max: u64,
}

impl Validate for ChatFetchMedia {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("chat.media.account", &self.account)?;
        check_media_key("chat.media.key", &self.key)?;
        if self.max == 0 || self.max > MAX_CHAT_BLOB_BYTES {
            return Err(fail("chat.media.max", "is zero or over the cap"));
        }
        Ok(())
    }
}

/// The answer of `chat/fetch_media` and `chat/archive_file`: the decrypted file in the host's spool. A failure is an error answer with the reason in words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMediaBlob {
    pub blob: BlobHandle,
}

impl ChatMediaBlob {
    /// The checks the host runs on the answer to a request with `max`: the handle is a plain spool path and the file is not over the cap.
    pub fn validate_within(&self, max: u64) -> Result<(), ValidationError> {
        self.blob.validate()?;
        if self.blob.size > max {
            return Err(fail("chat.media.blob.size", "is over the most the host asked for"));
        }
        Ok(())
    }
}

/// The params of `chat/archive_refresh` (EXT-169): ask for these events of a room by their ids, each as the server has it now (its latest text, deleted,
/// or readable at last). Reads only; answered with [`ChatArchiveEvents`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatArchiveRefresh {
    pub account: String,
    pub room: String,
    pub events: Vec<String>,
}

/// The params of `chat/archive_catch_up` (EXT-169): look through the latest `limit` events of the room for those whose block id is in `anchors` and that were
/// edited or deleted since. Reads only; answered with [`ChatArchiveEvents`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatArchiveCatchUp {
    pub account: String,
    pub room: String,
    pub anchors: Vec<String>,
    pub limit: u32,
}

/// The answer of the two archive requests (`ArchiveEvents`): the events as the server has them now; `failed` are the ones that could not be had or are still
/// not readable. At most [`MAX_ARCHIVE_EVENTS`] events: a longer list is cut by the add-on, and the host asks again for what is missing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatArchiveEvents {
    pub room: String,
    #[serde(default)]
    pub events: Vec<ChatEvent>,
    #[serde(default)]
    pub failed: Vec<String>,
}

impl Validate for ChatArchiveRefresh {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("chat.archive.account", &self.account)?;
        check_id("chat.archive.room", &self.room)?;
        check_ids("chat.archive.events", &self.events, MAX_ARCHIVE_EVENTS)
    }
}

impl Validate for ChatArchiveCatchUp {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("chat.archive.account", &self.account)?;
        check_id("chat.archive.room", &self.room)?;
        check_ids("chat.archive.anchors", &self.anchors, MAX_ENTRIES)?;
        if self.limit == 0 || self.limit > MAX_CATCH_UP_LIMIT {
            return Err(fail("chat.archive.limit", "is zero or over the cap"));
        }
        Ok(())
    }
}

impl Validate for ChatArchiveEvents {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("chat.archive.room", &self.room)?;
        check_len("chat.archive.events", self.events.len(), MAX_ARCHIVE_EVENTS)?;
        check_ids("chat.archive.failed", &self.failed, MAX_ENTRIES)?;
        // a local echo is never archived (CHAT-511)
        if self.events.iter().any(|e| e.send.is_some()) {
            return Err(fail("chat.archive.events", "holds a local echo, which the archive never takes"));
        }
        self.events.iter().try_for_each(Validate::validate)
    }
}

/// The params of `chat/stored` (EXT-414, #1545): which of the `ask` IDs the account's own store knows (answered with [`ChatStoredAnswer`]), and the `forget` IDs
/// that the host has settled and the add-on may drop from its list. Reads the local store only: no server is asked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatStored {
    pub account: String,
    #[serde(default)]
    pub ask: Vec<String>,
    #[serde(default)]
    pub forget: Vec<String>,
}

/// The answer of `chat/stored`: the IDs of `ask` that are stored. An ID that was not asked is a refusal on the host's side.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatStoredAnswer {
    #[serde(default)]
    pub stored: Vec<String>,
}

impl Validate for ChatStored {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("chat.stored.account", &self.account)?;
        check_send_ids("chat.stored.ask", &self.ask)?;
        check_send_ids("chat.stored.forget", &self.forget)
    }
}

impl Validate for ChatStoredAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        check_send_ids("chat.stored.stored", &self.stored)
    }
}

#[cfg(test)]
#[path = "chat_cmd_tests.rs"]
mod tests;
