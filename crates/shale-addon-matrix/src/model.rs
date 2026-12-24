//! What the Matrix side says and is told, as plain Rust types with no SDK type in them (CHAT-100, EXT-163).
//!
//! These are the types of the chat model of the window (`src/chat`) that the Matrix code speaks, kept here so that the crate depends on
//! nothing of the host (EXT-179). [`crate::wire`] turns each of them into the protocol's chat types (`ChatEvent`, `ChatRoom`,
//! `ChatNotice`, …) and back; the day dividers of the window's timeline are made by the host from the events' times (EXT-164) and are not here.

use shale_source_protocol::ChatSecret;
use std::sync::Arc;

/// Names a media file (the Matrix `mxc://` address, or whatever the source needs to fetch it).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MediaKey(pub String);

/// Where an account's connection is.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum SyncState {
    #[default]
    Offline,
    Connecting,
    Syncing,
    Error(String),
}

/// Whether this device can read old encrypted messages (CHAT-300).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TrustState {
    #[default]
    Unverified,
    Verified,
    /// verified, but the message keys are missing: the recovery key is needed
    NeedsRecoveryKey,
}

/// What the source knows about the account itself. A new snapshot replaces the old one.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct AccountInfo {
    pub display_name: String,
    pub avatar: Option<MediaKey>,
    pub sync: SyncState,
    pub trust: TrustState,
    /// what the key backup is doing (CHAT-300)
    pub backup: BackupStatus,
}

/// Whether a room is encrypted (CHAT-514): the SDK's `EncryptionState`. A message is not written to a room whose state is not known yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Encryption {
    Encrypted,
    /// the server and its administrators can read the room
    Plain,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomKind {
    Space,
    Direct,
    Room,
}

/// How a room tells its account about new messages, as Element's "Notifications" setting of a room.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum NotifyMode {
    /// every message counts and notifies
    #[default]
    All,
    /// only a message that mentions the account or has one of its keywords
    Mentions,
    /// nothing counts and nothing notifies
    Mute,
}

/// One room (or space) of the room list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomSummary {
    pub id: String,
    pub name: String,
    pub kind: RoomKind,
    pub topic: String,
    /// a space: the ids of its child rooms
    pub children: Vec<String>,
    pub unread: u32,
    /// the unread messages that mention this account
    pub mentions: u32,
    /// what the account's push rules say about this room (CHAT-170)
    pub notify: NotifyMode,
    /// the room carries the `m.favourite` tag (CHAT-542)
    pub favourite: bool,
    /// whether the room is end-to-end encrypted, as far as the device knows (CHAT-514)
    pub encryption: Encryption,
    /// how many people are in the room (joined), 0 when not known (CHAT-525)
    pub members: u64,
    /// unix seconds of the last event
    pub last_activity: i64,
    /// the beginning of the last message
    pub last_message: String,
    pub avatar: Option<MediaKey>,
}

/// A change of the room list, by room id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoomDiff {
    /// the whole list (also when a room is gone)
    Reset(Vec<RoomSummary>),
    /// a new room, or a room that changed
    Upsert(RoomSummary),
}

/// A timeline: the main one of a room, or one thread of it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TimelineId {
    pub room: String,
    /// the event id of the thread's root
    pub thread: Option<String>,
}

impl TimelineId {
    pub fn room(room: &str) -> TimelineId {
        TimelineId { room: room.into(), thread: None }
    }
    pub fn thread(room: &str, root: &str) -> TimelineId {
        TimelineId { room: room.into(), thread: Some(root.into()) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sender {
    pub user_id: String,
    pub name: String,
    pub avatar: Option<MediaKey>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MsgKind {
    Text,
    /// "/me waves"
    Emote,
    /// a bot's or server's notice
    Notice,
    Image,
    /// anything else that is a file (a video or a sound is one too, for now)
    File,
}

/// A picture or a file of a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub source: MediaKey,
    /// a small picture to show instead of the whole file
    pub thumbnail: Option<MediaKey>,
    /// the picture's size in pixels (0: not known)
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub kind: MsgKind,
    /// the plain text (for a picture or a file: its caption or its name)
    pub body: String,
    /// the HTML of a formatted message
    pub formatted: Option<String>,
    /// the content is the latest edit
    pub edited: bool,
    pub attachment: Option<Attachment>,
}

/// Why a message cannot be read (CHAT-310).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UtdReason {
    /// the sender's device has not shared the key with this one (yet)
    MissingKeys,
    /// sent before this device was added, and this device is not verified
    Historical,
    /// sent before this device was added, and the account has no key backup
    NoBackup,
    /// sent before this account joined the room
    SentBeforeJoin,
    /// the sender's device is not verified, so its keys are not trusted
    UnverifiedSender,
    /// the sender kept the key back because this device is not verified
    WithheldUnverified,
    /// the sender kept the key back from this device on purpose, or could not share it
    Withheld,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Message(Message),
    /// "message deleted"
    Redacted,
    Undecryptable(UtdReason),
    /// a membership or room change, as one short line ("Ben joined")
    State(String),
}

/// What a message answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyTo {
    pub event_id: String,
    pub sender: String,
    /// the beginning of the quoted message (None: not loaded, or deleted)
    pub preview: Option<String>,
}

/// A thread root's summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadSummary {
    pub reply_count: u32,
    pub latest_sender: String,
    pub latest_preview: String,
}

/// A reaction key (an emoji) of a message, with who reacted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reaction {
    pub key: String,
    /// display names
    pub senders: Vec<String>,
    /// this account is among them
    pub own: bool,
}

/// How far an event of an encrypted room can be trusted to be from who it says (SEC-052): the SDK's shield of the event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shield {
    /// nothing to say: the room is not encrypted, or the sender's device is verified (or a message that cannot be read)
    #[default]
    Sound,
    /// the sender is not verified
    Unverified,
    /// the sender's device is unknown, was changed or does not match
    Suspect,
    /// the room is encrypted and this message was not
    InTheClear,
}

/// Where a message of this account that has not reached the server stands (CHAT-510): the SDK's local echo, in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendState {
    /// on its way, or waiting in the send queue, which is stored
    Sending,
    /// a file that is being uploaded, `percent` of it so far (CHAT-528)
    Uploading { percent: u8 },
    /// the queue waits for the connection or for the account to come back
    Waiting,
    /// the queue gave up on it until the person says so: `why` is in words and never holds the message's text; `identities` are the other people
    /// whose device or identity stopped the send (CHAT-516, #919)
    Failed { why: String, identities: Vec<String> },
}

/// Which change of an own message the server has is on its way (CHAT-533, CHAT-534, #863).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Edit,
    Delete,
}

/// An edit or a deletion of an own message that the server has, which the SDK's send queue has not got through yet or has given up on (#863).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub kind: ChangeKind,
    pub state: SendState,
}

/// One event of a timeline. The ids stay on the item: archiving needs them (#762).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventItem {
    pub event_id: String,
    pub room_id: String,
    pub sender: Sender,
    /// unix seconds
    pub ts: i64,
    /// sent by this account
    pub own: bool,
    pub content: Content,
    pub reactions: Vec<Reaction>,
    pub in_reply_to: Option<ReplyTo>,
    /// the root of the thread this event is part of
    pub thread_root: Option<String>,
    /// a thread's root: how many replies it has
    pub thread: Option<ThreadSummary>,
    /// how far the event can be trusted to be from its sender (SEC-052)
    pub shield: Shield,
    /// a local echo that the server does not have yet (CHAT-510); its `event_id` is the SDK's own id of the item
    pub send: Option<SendState>,
    /// an own message that the server has, whose edit or deletion is on its way or was given up on (#863)
    pub change: Option<Change>,
}

/// A change of a timeline, by position (the shape of the SDK's `VectorDiff`). The window's day dividers are not here: the host makes them (EXT-164).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimelineDiff {
    /// the whole timeline (also after a gap)
    Reset(Vec<EventItem>),
    /// newer items at the end
    Append(Vec<EventItem>),
    /// older items at the start (a page of the history)
    Prepend(Vec<EventItem>),
    Insert {
        index: usize,
        item: EventItem,
    },
    Set {
        index: usize,
        item: EventItem,
    },
    Remove {
        index: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Pagination {
    /// more history can be asked for
    #[default]
    Idle,
    Loading,
    /// the start of the room is reached
    Done,
}

/// A file to send (CHAT-528): its name (never its path, CHAT-527), its type and its bytes (read from the host's blob, EXT-167). The bytes are **never printed**.
#[derive(Clone, PartialEq, Eq)]
pub struct FileOut {
    pub name: String,
    pub mime: String,
    pub bytes: Arc<Vec<u8>>,
}

impl std::fmt::Debug for FileOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FileOut({}, {} bytes)", self.mime, self.bytes.len())
    }
}

/// What the person decided about someone whose identity changed (CHAT-516).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentityAction {
    /// the verification of that person is withdrawn
    Withdraw,
    /// their new identity is trusted as it is now
    Pin,
}

/// How the sending settings reach the Matrix client (CHAT-516, CHAT-517): global, for every account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct SendPolicy {
    /// `chat_exclude_insecure_devices`
    pub exclude_insecure: bool,
    /// `chat_read_receipts`
    pub receipts: ReceiptMode,
}

/// The values of `chat_read_receipts` (CHAT-517).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ReceiptMode {
    #[default]
    Off,
    Private,
    Public,
}

/// A message to send: the plain text and the HTML subset of CHAT-503. What the person wrote is **never printed**.
#[derive(Clone, PartialEq, Eq)]
pub struct Outgoing {
    pub body: String,
    pub html: Option<String>,
}

impl std::fmt::Debug for Outgoing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Outgoing({} characters, {})", self.body.chars().count(), if self.html.is_some() { "with HTML" } else { "plain" })
    }
}

/// What the window asks of a source (CHAT-100, CHAT-501): the commands of the protocol's `chat/*` requests (EXT-164 to EXT-169), as the Matrix code takes them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatCommand {
    /// which of these message IDs does the account's store know, and drop these (EXT-414, #1545): answered as `ChatUpdate::Stored`. Reads the local store only.
    Stored {
        /// the number of the request, so that two requests at once each get their own answer
        request: u64,
        ask: Vec<String>,
        forget: Vec<String>,
    },
    /// the person's answer about messages of a room that waited too long (CHAT-583): `send` true allows them, false removes them
    Held {
        room: String,
        send: bool,
        /// the number of the set the notice counted (CHAT-583)
        set: u64,
    },
    /// start the timeline of a room: the latest items arrive as a `Reset`
    OpenRoom {
        room: String,
    },
    /// start the timeline of a thread
    OpenThread {
        room: String,
        root: String,
    },
    /// the window does not show this timeline any more
    CloseTimeline(TimelineId),
    /// ask for older items: they arrive as a `Prepend`, then `Pagination`
    Paginate(TimelineId),
    /// the decrypted bytes of a picture or a file
    FetchMedia(MediaKey),
    /// the decrypted bytes of a file for the automatic archive (CHAT-420): not kept in the SDK's cache of media (`u64`: the most bytes that are read)
    ArchiveFile(MediaKey, u64),
    /// the archive follows the server (CHAT-438): these events of a room by their ids, each as the server has it now. Reads only.
    ArchiveRefresh {
        room: String,
        events: Vec<String>,
    },
    /// the archive missed nothing while Shale was closed (CHAT-441): look through the latest `limit` events of the room for those whose block id is
    /// in `anchors` and that were edited or deleted since. Reads only.
    ArchiveCatchUp {
        room: String,
        anchors: Arc<std::collections::HashSet<String>>,
        limit: usize,
    },
    /// verify this device, enter the recovery key (CHAT-300)
    Trust(TrustCmd),
    Send {
        room: String,
        message: Outgoing,
    },
    SendFile {
        room: String,
        file: FileOut,
    },
    /// ask for the largest file the account's server takes (CHAT-524): answered as `UploadLimit`. Reads only.
    UploadLimit,
    SetNotifyMode {
        room: String,
        mode: NotifyMode,
    },
    SetFavourite {
        room: String,
        on: bool,
    },
    /// take back a message that has not reached the server (CHAT-510): `item` is the `event_id` of its local echo
    Cancel {
        room: String,
        item: String,
    },
    Retry {
        room: String,
        item: String,
    },
    RetryChange {
        timeline: TimelineId,
        item: String,
        kind: ChangeKind,
    },
    DiscardChange {
        timeline: TimelineId,
        item: String,
        kind: ChangeKind,
    },
    Edit {
        timeline: TimelineId,
        item: String,
        message: Outgoing,
    },
    Delete {
        room: String,
        item: String,
        reason: Option<String>,
    },
    SendThread {
        room: String,
        root: String,
        message: Outgoing,
    },
    Reply {
        timeline: TimelineId,
        to: String,
        message: Outgoing,
    },
    /// toggle the account's own reaction `key` on the message `item` of a timeline (CHAT-537)
    React {
        timeline: TimelineId,
        item: String,
        key: String,
    },
    Typing {
        room: String,
        on: bool,
    },
    MarkRead {
        room: String,
        public: bool,
    },
    ResolveIdentity {
        user: String,
        action: IdentityAction,
    },
}

/// One of the seven pictures of the short authentication string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Emoji {
    pub symbol: String,
    /// "Dog", "Lock" …
    pub name: String,
}

/// A device of the account, with whether the account's identity vouches for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceRow {
    pub id: String,
    /// the name the device was given at sign-in (empty: none)
    pub name: String,
    pub verified: bool,
    /// the device this client talks through
    pub this: bool,
}

impl DeviceRow {
    /// "Laptop (ABCDEF)" or the ID alone.
    pub fn label(&self) -> String {
        if self.name.trim().is_empty() {
            self.id.clone()
        } else {
            format!("{} ({})", self.name.trim(), self.id)
        }
    }
}

/// What the key backup is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BackupStatus {
    #[default]
    Unknown,
    Busy,
    Restoring,
    On,
}

/// How far a verification with another device of the account is.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Verify {
    #[default]
    Idle,
    /// the other device asks: Accept, or Cancel
    Incoming {
        device: String,
    },
    /// waiting for the other device
    Waiting {
        device: String,
    },
    /// the seven pictures: they have to be the same on both devices
    Emoji {
        device: String,
        emoji: Vec<Emoji>,
    },
    /// "They match" was clicked; the other device has to confirm too
    Confirmed,
    Done,
    /// stopped, by whom and why in words
    Cancelled {
        reason: String,
    },
}

impl Verify {
    /// A verification is going on (the dialog stays until it ends and is closed).
    pub fn active(&self) -> bool {
        !matches!(self, Verify::Idle)
    }

    /// The end of the flow, good or bad: only Close is left.
    pub fn finished(&self) -> bool {
        matches!(self, Verify::Done | Verify::Cancelled { .. })
    }
}

/// How far entering the recovery key is.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Recover {
    #[default]
    Idle,
    Working,
    /// the keys of older messages are being downloaded from the backup (rooms done of rooms in all)
    Restoring {
        done: u32,
        total: u32,
    },
    Done,
    /// in words; nothing was changed
    Failed(String),
}

/// A secret text (the recovery key). Prints only its length; it is never stored (EXT-166).
pub type Secret = ChatSecret;

/// What the window asks of the trust of an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrustCmd {
    ListDevices,
    /// ask another device of the account to verify this one: one device, or every device that is not this one
    Request {
        device: Option<String>,
    },
    Accept,
    /// "They match": the pictures are the same on both devices
    Confirm,
    /// "They do not match"
    Mismatch,
    Cancel,
    /// unlock secret storage and the key backup with the recovery key or passphrase
    Recover(Secret),
}

/// What the source tells about trust (besides `AccountInfo`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrustUpdate {
    Devices(Vec<DeviceRow>),
    Verify(Verify),
    Recover(Recover),
}

/// What a source delivers.
#[derive(Clone, PartialEq, Eq)]
pub enum ChatUpdate {
    Account(AccountInfo),
    Rooms(Vec<RoomDiff>),
    Timeline {
        id: TimelineId,
        diffs: Vec<TimelineDiff>,
    },
    Pagination {
        id: TimelineId,
        state: Pagination,
    },
    /// the answer to `FetchMedia`: the decrypted bytes, or why not
    Media {
        key: MediaKey,
        result: Result<Vec<u8>, String>,
    },
    /// the answer to `ArchiveFile`: the decrypted bytes, or why not
    ArchiveFile {
        key: MediaKey,
        result: Result<Vec<u8>, String>,
    },
    /// the sync brought an edit or a deletion of these events of a room (CHAT-438)
    ArchiveTouched {
        room: String,
        events: Vec<String>,
    },
    /// message keys arrived for these rooms (CHAT-439)
    KeysArrived {
        rooms: Vec<String>,
    },
    /// the answer to `ArchiveRefresh` and `ArchiveCatchUp`; `failed` are the ones that could not be had or are still not readable
    ArchiveEvents {
        room: String,
        events: Vec<EventItem>,
        failed: Vec<String>,
    },
    Trust(TrustUpdate),
    NotifyModeFailed {
        room: String,
        why: String,
    },
    FavouriteFailed {
        room: String,
        why: String,
    },
    /// the account's client was built again (the key recipient strategy changed, CHAT-516): the host asks for its open timelines again
    Restarted,
    Queued {
        room: String,
    },
    NotSent {
        room: String,
        message: Outgoing,
        why: String,
    },
    NotSentIn {
        timeline: TimelineId,
        reply: Option<String>,
        message: Outgoing,
        why: String,
    },
    FileQueued {
        room: String,
        name: String,
    },
    FileNotSent {
        room: String,
        name: String,
        why: String,
    },
    /// the largest file the account's server takes, when it said (CHAT-524)
    UploadLimit(Option<u64>),
    EditNotSent {
        timeline: TimelineId,
        item: String,
        message: Outgoing,
        why: String,
    },
    DeleteFailed {
        room: String,
        item: String,
        why: String,
    },
    /// something went wrong that the person should hear about
    Error(String),
    /// The outcome of a command that came with the number of the host's connection or an ID (EXT-165, #1532, EXT-414): `update` is one of `Queued`, `NotSent`,
    /// `NotSentIn`, `FileQueued`, `FileNotSent` or `EditNotSent`, and `tag` what the command carried. A command with neither
    /// is answered with the bare `update`.
    Outcome {
        tag: Tag,
        update: Box<ChatUpdate>,
    },
    /// The answer to `ChatCommand::Stored` (EXT-414, #1545): the IDs of the question that the account's store knows.
    Stored {
        request: u64,
        /// the IDs that are stored, or why the store could not be asked (the chat is not running, the store cannot be read): the host asks again
        answer: Result<Vec<String>, String>,
    },
    /// So many messages of a room wait because they are older than a day (CHAT-583); 0: the question is over.
    Held {
        room: String,
        count: u32,
        /// the number of the set the notice counted (CHAT-583)
        set: u64,
    },
}

/// What a command of the host came with and gives back on its outcome (EXT-165, EXT-308, EXT-414): the number of the host's connection (#1532) and the random ID of the
/// message (#1545). It travels with the command, also while the command waits for the start, and is never kept as state of the account. Both absent: the command is
/// answered with the bare update.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tag {
    pub connection: Option<u64>,
    pub send_id: Option<String>,
}

impl Tag {
    pub fn connection(connection: u64) -> Tag {
        Tag { connection: Some(connection), send_id: None }
    }
}

impl std::fmt::Debug for ChatUpdate {
    /// A picture's bytes and the texts of messages are not printed (only how many there are).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn bytes(r: &Result<Vec<u8>, String>) -> Result<String, &String> {
            r.as_ref().map(|b| format!("{} bytes", b.len()))
        }
        match self {
            ChatUpdate::Account(a) => f.debug_tuple("Account").field(a).finish(),
            ChatUpdate::Rooms(r) => f.debug_tuple("Rooms").field(&r.len()).finish(),
            ChatUpdate::Timeline { id, diffs } => f.debug_struct("Timeline").field("id", id).field("diffs", &diffs.len()).finish(),
            ChatUpdate::Pagination { id, state } => f.debug_struct("Pagination").field("id", id).field("state", state).finish(),
            ChatUpdate::Media { key, result } => f.debug_struct("Media").field("key", key).field("result", &bytes(result)).finish(),
            ChatUpdate::ArchiveFile { key, result } => f.debug_struct("ArchiveFile").field("key", key).field("result", &bytes(result)).finish(),
            ChatUpdate::ArchiveTouched { room, events } => f.debug_struct("ArchiveTouched").field("room", room).field("events", events).finish(),
            ChatUpdate::KeysArrived { rooms } => f.debug_struct("KeysArrived").field("rooms", rooms).finish(),
            ChatUpdate::ArchiveEvents { room, events, failed } => f.debug_struct("ArchiveEvents").field("room", room).field("events", &events.len()).field("failed", failed).finish(),
            ChatUpdate::Trust(t) => f.debug_tuple("Trust").field(t).finish(),
            ChatUpdate::NotifyModeFailed { room, why } => f.debug_struct("NotifyModeFailed").field("room", room).field("why", why).finish(),
            ChatUpdate::FavouriteFailed { room, why } => f.debug_struct("FavouriteFailed").field("room", room).field("why", why).finish(),
            ChatUpdate::Restarted => f.write_str("Restarted"),
            ChatUpdate::Queued { room } => f.debug_struct("Queued").field("room", room).finish(),
            ChatUpdate::NotSent { room, message, why } => f.debug_struct("NotSent").field("room", room).field("message", message).field("why", why).finish(),
            ChatUpdate::NotSentIn { timeline, reply, message, why } => f.debug_struct("NotSentIn").field("timeline", timeline).field("reply", reply).field("message", message).field("why", why).finish(),
            ChatUpdate::FileQueued { room, name } => f.debug_struct("FileQueued").field("room", room).field("name", name).finish(),
            ChatUpdate::FileNotSent { room, name, why } => f.debug_struct("FileNotSent").field("room", room).field("name", name).field("why", why).finish(),
            ChatUpdate::UploadLimit(l) => f.debug_tuple("UploadLimit").field(l).finish(),
            ChatUpdate::EditNotSent { timeline, item, message, why } => f.debug_struct("EditNotSent").field("timeline", timeline).field("item", item).field("message", message).field("why", why).finish(),
            ChatUpdate::DeleteFailed { room, item, why } => f.debug_struct("DeleteFailed").field("room", room).field("item", item).field("why", why).finish(),
            ChatUpdate::Error(e) => f.debug_tuple("Error").field(e).finish(),
            ChatUpdate::Outcome { tag, update } => f.debug_struct("Outcome").field("tag", tag).field("update", update).finish(),
            ChatUpdate::Held { room, count, set } => f.debug_struct("Held").field("room", room).field("count", count).field("set", set).finish(),
            ChatUpdate::Stored { request, answer } => f.debug_struct("Stored").field("request", request).field("answer", &answer.as_ref().map(Vec::len)).finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-005, CHAT-156, CHAT-421, EXT-179
    #[test]
    fn a_pictures_bytes_and_a_messages_text_are_not_printed() {
        let u = ChatUpdate::Media { key: MediaKey("mxc://x/a".into()), result: Ok(vec![7; 5000]) };
        let shown = format!("{u:?}");
        assert!(shown.contains("5000 bytes") && shown.len() < 200, "{shown}");
        let a = format!("{:?}", ChatUpdate::ArchiveFile { key: MediaKey("mxc://x/a".into()), result: Ok(vec![7; 5000]) });
        assert!(a.contains("5000 bytes") && a.len() < 200, "{a}");
        let m = format!("{:?}", ChatUpdate::NotSent { room: "!r".into(), message: Outgoing { body: "the secret text".into(), html: None }, why: "x".into() });
        assert!(!m.contains("secret text") && m.contains("15 characters"), "{m}");
        assert!(format!("{:?}", ChatUpdate::Error("x".into())).contains("Error"));
    }
}
