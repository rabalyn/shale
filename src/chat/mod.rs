//! Chat (Matrix): the reading side of an embedded chat client, built against a source that is
//! not the network (CHAT-100…, #761, epic #764).
//!
//! The module has no SDK types and is always compiled. What a Matrix client delivers is a
//! [`ChatSource`]: the window sends it [`ChatCommand`]s and drains its [`ChatUpdate`]s every
//! frame, neither ever waits (CHAT-101). The real source (the Matrix SDK on a background thread,
//! `matrix/`, CHAT-150) maps the SDK's room list and timelines onto these types; [`fake`] is the
//! made-up one that tests, the demo and the screenshots use. `backend` is the seam to the client
//! (its accounts and sources), `signin_ui` the state of the settings' sign-in.
//!
//! - `mod.rs` (this file): the data model and the source's interface.
//! - `rooms`: the room list and its tree (spaces, direct messages, other rooms).
//! - `notify`: a room's notification setting, its badge and the one "should notify" decision (CHAT-170).
//! - `jump`: a search hit's request to show a message, and its highlight (CHAT-419).
//! - `timeline`: a room's or a thread's items and the reducer that applies diffs to them.
//! - `state`: [`state::ChatState`], the sub-state of the window: the accounts, their sources,
//!   what they delivered and the media cache.
//! - `trust` and `trust_ui`: whether the device is verified, the key backup, the verification with another
//!   device and the recovery key (CHAT-300…), as plain types and the dialogs that show them.
//! - `media`: decrypted attachments and pictures, cached in memory, shown as textures.
//! - `composer`: the input box under a room's timeline, its draft, the conversion of Markdown to the HTML subset of the
//!   Matrix spec, the undo hold and the typing notices (CHAT-502…CHAT-518, #847).
//! - `receipts`: when a read receipt goes out (CHAT-517).
//! - `view` (the tab), `item_ui` (one timeline item), `sidebar_pane`, `accounts_ui` (settings).
//!
//! Read-only toward every real server except for the commands that the person starts in the box and the menus
//! ([`ChatCommand::Send`], `SendFile`, `Cancel`, `Retry`, `RetryChange`, `DiscardChange`, `Edit`, `Delete`, `Reply`, `SendThread`, `React`, `Typing`, `MarkRead`, `ResolveIdentity`, `SetNotifyMode`, `SetFavourite`, `Held`), which only
//! `matrix/chat_send.rs` carries out (CHAT-501, #847).

pub mod accounts_ui;
pub mod archive;
pub mod backend;
pub mod composer;
pub mod fake;
pub mod held_ui;
pub mod item_ui;
pub mod jump;
pub mod media;
pub mod notify;
pub mod notify_ui;
pub mod receipts;
pub mod rooms;
pub mod sidebar_pane;
pub mod signin_ui;
pub mod state;
pub mod timeline;
pub mod trust;
pub mod trust_ui;
pub mod undelivered;
pub mod view;
#[cfg(test)]
mod view_tests;
pub mod waiting_ui;

use notify::NotifyMode;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// What a source calls when it has an update ready, so that the window draws a frame and drains
/// it. Cheap to call from any thread.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// An account as the settings file holds it. A real account's session is kept elsewhere (the
/// keyring, #759); nothing secret is here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatAccountEntry {
    /// any unique text, e.g. "matrix:@ada:demo.test"
    pub id: String,
    /// "@ada:demo.test"
    pub user_id: String,
    /// the https address of the homeserver
    pub homeserver: String,
    pub display_name: String,
    /// a made-up account that talks to the fake source (no network)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub demo: bool,
    /// when the person typed the consent to store this account's decrypted chats as notes in the
    /// vault (CHAT-400): the date and time; without it nothing is archived
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_consent: Option<String>,
    /// the rooms this account archives by itself, month by month (CHAT-409)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auto_archive: Vec<archive::AutoRoom>,
}

/// What a tab of the chat view shows: a room of an account. Saved in `state.json` with the tabs.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct ChatRef {
    pub account: String,
    pub room: String,
}

/// Names a media file (the Matrix `mxc://` address, or whatever the source needs to fetch it).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MediaKey(pub String);

/// Where an account's connection is.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum SyncState {
    /// not connected (also: no source at all)
    #[default]
    Offline,
    Connecting,
    Syncing,
    Error(String),
}

impl SyncState {
    pub fn label(&self) -> String {
        match self {
            SyncState::Offline => "Offline".into(),
            SyncState::Connecting => "Connecting…".into(),
            SyncState::Syncing => "Up to date".into(),
            SyncState::Error(e) => format!("Sync problem: {e}"),
        }
    }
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

impl TrustState {
    pub fn label(self) -> &'static str {
        match self {
            TrustState::Unverified => "This device is not verified",
            TrustState::Verified => "This device is verified",
            TrustState::NeedsRecoveryKey => "Enter the recovery key to read older encrypted messages",
        }
    }
}

/// What the source knows about the account itself. A new snapshot replaces the old one.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct AccountInfo {
    pub display_name: String,
    pub avatar: Option<MediaKey>,
    pub sync: SyncState,
    pub trust: TrustState,
    /// what the key backup is doing (CHAT-300)
    pub backup: trust::BackupStatus,
}

/// Whether a room is encrypted (CHAT-514): the SDK's `EncryptionState`. A message is not written to a room whose
/// state is not known yet.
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
    /// what the account's push rules say about this room (CHAT-170): the counts above are all
    /// there is, `notify::badge` says which of them show
    pub notify: NotifyMode,
    /// the room carries the `m.favourite` tag (CHAT-542)
    pub favourite: bool,
    /// whether the room is end-to-end encrypted, as far as the device knows (CHAT-514)
    pub encryption: Encryption,
    /// how many people are in the room (joined), 0 when not known: what a file sent to it reaches (CHAT-525)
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
    /// the sender's device has not shared the key with this one (yet): the SDK keeps asking
    MissingKeys,
    /// sent before this device was added, and this device is not verified: its key is in the key backup, which
    /// the recovery key (or another device) unlocks
    Historical,
    /// sent before this device was added, and the account has no key backup: no key can come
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

/// What helps with a message that cannot be read: the button next to it (CHAT-311).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UtdHelp {
    /// open "Enter recovery key or passphrase"
    RecoveryKey,
    /// open "Verify this device" (another device, or the recovery key)
    Verify,
}

impl UtdReason {
    pub fn text(self) -> &'static str {
        match self {
            UtdReason::MissingKeys => "Unable to decrypt: the sender has not shared the key for this message with this device yet",
            UtdReason::Historical => "Unable to decrypt: this message was sent before this device was added. Its key is in the key backup; enter the recovery key to read it",
            UtdReason::NoBackup => "Unable to decrypt: this message was sent before this device was added, and the account has no key backup, so its key is gone",
            UtdReason::SentBeforeJoin => "Unable to decrypt: this message was sent before you joined the room",
            UtdReason::UnverifiedSender => "Unable to decrypt: the sender's device is not verified",
            UtdReason::WithheldUnverified => "Unable to decrypt: the sender did not share the key because this device is not verified",
            UtdReason::Withheld => "Unable to decrypt: the sender did not share the key for this message with this device",
            UtdReason::Unknown => "Unable to decrypt this message",
        }
    }

    /// The action that can turn this message readable (None: nothing a person here can do, or the device has
    /// what it needs already).
    pub fn help(self, trust: TrustState) -> Option<UtdHelp> {
        match (self, trust) {
            (UtdReason::Historical, _) => Some(UtdHelp::RecoveryKey),
            (UtdReason::WithheldUnverified | UtdReason::MissingKeys, TrustState::Unverified) => Some(UtdHelp::Verify),
            _ => None,
        }
    }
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

/// How far an event of an encrypted room can be trusted to be from who it says (SEC-052): the SDK's shield of the
/// event. A message that is not `Sound` looks like any other one, so the window and the archive say it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shield {
    /// nothing to say: the room is not encrypted, or the sender's device is verified (or a message that cannot be read)
    #[default]
    Sound,
    /// the sender is not verified: Shale cannot vouch that the message is from them
    Unverified,
    /// the sender's device is unknown, was changed or does not match: the message may not be from who it says
    Suspect,
    /// the room is encrypted and this message was not: anyone with access to the server could have written it
    InTheClear,
}

impl Shield {
    /// The sentence that goes with the badge and the archive's marker; None for `Sound`.
    pub fn words(self) -> Option<&'static str> {
        match self {
            Shield::Sound => None,
            Shield::Unverified => Some("Not verified: the sender or their device is not verified, so this message may not be from them."),
            Shield::Suspect => Some("Not trusted: the sending device is unknown or does not match the sender, so this message may not be from them."),
            Shield::InTheClear => Some("Not encrypted: this message was sent in the clear into an encrypted room, so it may not be from who it says."),
        }
    }

    /// The short word of the badge; None for `Sound`.
    pub fn badge(self) -> Option<&'static str> {
        match self {
            Shield::Sound => None,
            Shield::Unverified => Some("unverified"),
            Shield::Suspect => Some("not trusted"),
            Shield::InTheClear => Some("not encrypted"),
        }
    }
}

/// Where a message of this account that has not reached the server stands (CHAT-510): the SDK's local echo, in words.
/// An event the server has carries none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendState {
    /// on its way (`NotSentYet`), or waiting in the send queue, which is stored: after a restart too
    Sending,
    /// a file that is being uploaded, `percent` of it so far (CHAT-528: "Uploading photo.png 40 %")
    Uploading { percent: u8 },
    /// the queue waits for the connection or for the account to come back, and sends by itself
    Waiting,
    /// the queue gave up on it until the person says so: `why` is in words and never holds the message's text;
    /// `identities` are the other people whose device or identity stopped the send, never the sender (CHAT-516, #919)
    Failed { why: String, identities: Vec<String> },
}

/// Which change of an own message the server has is on its way (CHAT-533, CHAT-534, #863).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    /// an edit: the item shows the new text meanwhile
    Edit,
    /// a deletion: the item shows as deleted meanwhile
    Delete,
}

/// An edit or a deletion of an own message that the server has, which the SDK's send queue has not got through yet or has
/// given up on (#863): the SDK reports it on the item itself (`EventTimelineItem::edit_send_state`, `redaction_send_state`),
/// and it comes back from the stored queue after a restart. `state` is `Sending`, `Waiting` or `Failed` (a change has no
/// upload), and the reason in `Failed` holds no text of the message.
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
    /// a local echo that the server does not have yet (CHAT-510); its `event_id` is the SDK's own id of the item, not
    /// an event id, and **the archive never takes it** (CHAT-511)
    pub send: Option<SendState>,
    /// an own message that the server has, whose edit or deletion is on its way or was given up on (#863)
    pub change: Option<Change>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimelineItem {
    Event(Box<EventItem>),
    /// a divider before the first event of a day (unix seconds of that day's start)
    DayDivider(i64),
}

/// A change of a timeline, by position (the shape of the SDK's `VectorDiff`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimelineDiff {
    /// the whole timeline (also after a gap)
    Reset(Vec<TimelineItem>),
    /// newer items at the end
    Append(Vec<TimelineItem>),
    /// older items at the start (a page of the history)
    Prepend(Vec<TimelineItem>),
    Insert {
        index: usize,
        item: TimelineItem,
    },
    Set {
        index: usize,
        item: TimelineItem,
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

/// What the window asks of a source. Sending messages adds variants here (CHAT-501), each issued by the window on a
/// person's action in the input box, and handled by `matrix/chat_send.rs` in the real source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatCommand {
    /// start the timeline of a room: the latest items arrive as a `Reset`
    OpenRoom { room: String },
    /// start the timeline of a thread
    OpenThread { room: String, root: String },
    /// the window does not show this timeline any more
    CloseTimeline(TimelineId),
    /// ask for older items: they arrive as a `Prepend`, then `Pagination`
    Paginate(TimelineId),
    /// the decrypted bytes of a picture or a file
    FetchMedia(MediaKey),
    /// the decrypted bytes of a file for the automatic archive (CHAT-420): not kept in the SDK's cache
    /// of media, and answered as `ArchiveFile`
    /// (`u64`: the most bytes that are read, the size the message claims)
    ArchiveFile(MediaKey, u64),
    /// the archive follows the server (CHAT-438): ask for these events of a room by their ids, each as the server has
    /// it now (its latest text, deleted, or readable at last), answered as `ArchiveEvents`. Reads only.
    ArchiveRefresh { room: String, events: Vec<String> },
    /// the archive missed nothing while Shale was closed (CHAT-441): look through the latest `limit` events of the
    /// room for those whose block id is in `anchors` and that were edited or deleted since, and answer them as
    /// `ArchiveEvents`. Reads only.
    ArchiveCatchUp { room: String, anchors: Arc<std::collections::HashSet<String>>, limit: usize },
    /// verify this device, enter the recovery key (CHAT-300): the one thing besides the sign-in that writes to the
    /// server, and only what verification and the key backup need
    Trust(trust::TrustCmd),
    /// a message of the box, whose hold is over (CHAT-509): the Markdown as typed after the rewrite of CHAT-505, and its
    /// HTML subset (no HTML: a plain message). The real source gives it to the SDK's send queue (CHAT-510).
    Send { room: String, message: Outgoing },
    /// a file of the vault, after the person confirmed it (CHAT-525) and its text went (CHAT-528): the real source gives it
    /// to the room's send queue as `m.file` (or `m.image`, `m.video`, `m.audio`), encrypted by the SDK in an encrypted room
    /// (CHAT-501). Answered as `FileQueued` or `FileNotSent`.
    SendFile { room: String, file: FileOut },
    /// ask for the largest file the account's server takes (CHAT-524, CHAT-525): answered as `UploadLimit`. Reads only.
    UploadLimit,
    /// change a room's notification mode on the server (CHAT-530, #800): the one write the room menu starts; answered
    /// by the changed list of rooms (CHAT-170), or `NotifyModeFailed`
    SetNotifyMode { room: String, mode: notify::NotifyMode },
    /// mark a room as a favourite, or take the mark off (CHAT-543, #1043): the one other write of the room menus; the real source
    /// sets Matrix's `m.favourite` tag. Answered by the changed list of rooms (CHAT-542), or `FavouriteFailed`
    SetFavourite { room: String, on: bool },
    /// the person's answer about messages of a room that waited too long (CHAT-583): `send` true allows them, false removes them
    Held { room: String, send: bool, set: u64 },
    /// take back a message that has not reached the server (CHAT-510): `item` is the `event_id` of its local echo
    Cancel { room: String, item: String },
    /// try a message that failed again (CHAT-510)
    Retry { room: String, item: String },
    /// try the edit or the deletion of an own message again, which the send queue gave up on (#863, CHAT-533, CHAT-534): `timeline`
    /// is the one that shows the message. The real source calls `Timeline::retry_send` with the edit or the redaction as target.
    RetryChange { timeline: TimelineId, item: String, kind: ChangeKind },
    /// drop the edit or the deletion that the send queue gave up on (#863): the message shows what it said before again. The real
    /// source calls `Timeline::abort_send`.
    DiscardChange { timeline: TimelineId, item: String, kind: ChangeKind },
    /// an edit of an own message of the box, whose hold is over (CHAT-533): `timeline` is the one the box is under (the room's, or
    /// a thread's panel, #871), `item` the event id of the message; the
    /// message is the text as typed after the rewrite of CHAT-505 and its HTML subset, like a new one. The real source
    /// gives it to `Timeline::edit`, which sends the `m.replace`.
    Edit { timeline: TimelineId, item: String, message: Outgoing },
    /// delete an own sent message for everyone (CHAT-534), after the dialog that named the room; `reason` is the
    /// redaction's. The purge of the archive follows the redaction that the sync brings, not this command (CHAT-438).
    Delete { room: String, item: String, reason: Option<String> },
    /// a message of the box of a thread's panel, whose hold is over (CHAT-536): the real source sends it through the thread's
    /// timeline (`Timeline::send`), which makes it a thread reply with the reply fallback
    SendThread { room: String, root: String, message: Outgoing },
    /// a reply to a message, whose hold is over (CHAT-535): `timeline` is the one the box is under (the room's, or a thread's),
    /// `to` the event id of the message answered. The real source gives it to `Timeline::send_reply`.
    Reply { timeline: TimelineId, to: String, message: Outgoing },
    /// toggle the account's own reaction `key` on the message `item` of a timeline (CHAT-537): added when it is not there,
    /// taken back when it is. No hold, no question; a failure comes as `ChatUpdate::Error`.
    React { timeline: TimelineId, item: String, key: String },
    /// tell the room that the person types, or no longer does (CHAT-518); only issued when the setting is on
    Typing { room: String, on: bool },
    /// tell the room that the person has read it (CHAT-517); only issued when the setting is on
    MarkRead { room: String, public: bool },
    /// a person whose device or identity stopped a send: stop trusting them, or trust their new identity (CHAT-516),
    /// after the person confirmed it in a dialog that names them
    ResolveIdentity { user: String, action: IdentityAction },
    /// ask the source which of these message IDs the account's add-on has stored, and tell it which it may forget (EXT-414, #1545). The source answers **every** such command
    /// with one [`ChatUpdate::StoredIds`], one request at a time for the account. It reads no server. With nothing to ask the answer is still given (the window ignores it).
    StoredIds { ask: Vec<String>, forget: Vec<String> },
}

/// The answer of a source to a question about stored IDs (EXT-414).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoredAnswer {
    /// the IDs of the question that the account's store knows
    Stored(Vec<String>),
    /// not known now: the account is not open, the add-on did not answer in time, its store could not be read. The window asks again until its limit.
    NotNow,
    /// the connection that is open has no `chat-stored`: it will never tell; the path of an unanswered message follows at once. Only a connection that is open says it.
    Never,
}

/// A file to send (CHAT-528): its name (never its path, CHAT-527), its type and its bytes, which were read after the
/// confirmation and are those that were confirmed (CHAT-524). The bytes are **never printed**.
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

impl ReceiptMode {
    /// The value of the setting; anything else is `off`, the default.
    pub fn parse(value: &str) -> ReceiptMode {
        match value {
            "private" => ReceiptMode::Private,
            "public" => ReceiptMode::Public,
            _ => ReceiptMode::Off,
        }
    }
}

/// A message to send: the plain text and the HTML subset of CHAT-503. What the person wrote is **never printed** (the
/// `Debug` of a command says how long it is, as the updates do), so it cannot end up in a log or a panic message.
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
    /// the sync brought an edit or a deletion of these events of a room (CHAT-438), loaded in a timeline or not
    ArchiveTouched {
        room: String,
        events: Vec<String>,
    },
    /// message keys arrived (by a verification, the key backup, another device or an import) for these rooms (CHAT-439)
    KeysArrived {
        rooms: Vec<String>,
    },
    /// the answer to `ArchiveRefresh` and `ArchiveCatchUp`: the events as the server has them now (the text of an
    /// edit applied, deleted, or readable now); `failed` are the ones that could not be had or are still not readable
    ArchiveEvents {
        room: String,
        events: Vec<EventItem>,
        failed: Vec<String>,
    },
    /// the devices of the account, the verification and the recovery key (CHAT-300)
    Trust(trust::TrustUpdate),
    /// the answer to `SetNotifyMode` that failed: nothing was changed (CHAT-530)
    NotifyModeFailed {
        room: String,
        why: String,
    },
    /// the answer to `SetFavourite` that failed: nothing was changed (CHAT-543)
    FavouriteFailed {
        room: String,
        why: String,
    },
    /// so many messages of a room wait because they are older than a day (CHAT-583); 0: the question is over
    Held {
        room: String,
        count: u32,
        /// the number of the set counted (CHAT-583)
        set: u64,
    },
    /// a message was saved in the send queue, which is stored: it goes out even if Shale is closed now (CHAT-509, CHAT-510)
    Queued {
        room: String,
    },
    /// a message could not be handed to the send queue (CHAT-509, CHAT-510): it goes back to the box with the reason
    NotSent {
        room: String,
        message: Outgoing,
        why: String,
    },
    /// a reply, or a message of a thread's box, could not be handed to the SDK (CHAT-535, CHAT-536): the text goes back to the
    /// box it came from (`timeline` says which), with the strip of the reply it answered (`reply`: the event id), and the reason
    NotSentIn {
        timeline: TimelineId,
        reply: Option<String>,
        message: Outgoing,
        why: String,
    },
    /// a file is saved in the send queue (CHAT-528): it shows in the timeline as a local echo with its progress
    FileQueued {
        room: String,
        name: String,
    },
    /// a file could not be handed to the send queue (CHAT-528, CHAT-529): `why` is in words and holds nothing of the file
    FileNotSent {
        room: String,
        name: String,
        why: String,
    },
    /// the largest file the account's server takes, when it said (CHAT-524)
    UploadLimit(Option<u64>),
    /// an edit could not be handed to the SDK (CHAT-533): the text goes back to the box, in edit mode, with the reason
    EditNotSent {
        timeline: TimelineId,
        item: String,
        message: Outgoing,
        why: String,
    },
    /// a deletion could not be made (CHAT-534): the message stays, and says why in words
    DeleteFailed {
        room: String,
        item: String,
        why: String,
    },
    /// something went wrong that the person should hear about
    Error(String),
    /// A notice that tells what became of a command (`Queued`, `NotSent`, `NotSentIn`, `FileQueued`, `FileNotSent` or `EditNotSent`) of **an earlier connection** to the
    /// account: the add-on of the source that is gone told it late (#1532, EXT-165). It is not a confirmation of anything this source was given: nothing is counted
    /// and no kept message leaves the file for it. A refusal in it returns its text only when the window still holds that message as given to an earlier connection;
    /// else the text is already in its box, or waits (CHAT-565, CHAT-575). Nothing else is ever wrapped.
    Earlier(Box<ChatUpdate>),
    /// A message, an edit or a file was handed to the add-on and the add-on stopped **before it answered** (#1541, EXT-325): it is not known whether it took it, and the SDK may
    /// have stored a message already, which then goes out after the restart. The inside is the failure (`NotSent`, `NotSentIn`, `EditNotSent` or `FileNotSent`) that a refusal
    /// would have been; the window puts the text back into its box as for a refusal but keeps the entry as "may have been sent" and says so, never "not sent". From an older
    /// connection it comes as `Earlier(Unanswered(..))`. Nothing else is ever wrapped.
    Unanswered(Box<ChatUpdate>),
    /// The connection to the account's add-on is over (it stopped or was started again, #1532, EXT-308), and a new one follows with a new number. What the window handed
    /// over to the source is in doubt, except the newest `held_messages` messages and edits and `held_files` files, which the source still holds and gives to the next
    /// connection: the window freezes the others (as when the source is replaced, CHAT-565) and counts only the held ones as unconfirmed. Told once for each connection that
    /// was opened; never for a source that had not opened.
    ConnectionOver {
        held_messages: usize,
        held_files: usize,
    },
    /// The outcome inside it (`Queued`, `NotSent`, `NotSentIn`, `FileQueued`, `FileNotSent` or `EditNotSent`) is about exactly the message, edit or file that was given with
    /// this `send_id` (EXT-414, #1545): the add-on returned the ID Shale made. It is **innermost**: `Earlier` and `Unanswered` go outside it, always in this order
    /// (`Earlier(Unanswered(Identified(..)))`); [`ChatUpdate::open_outcome`] opens them, so no reader depends on the nesting. A source that did not send an ID never makes it.
    Identified {
        send_id: String,
        update: Box<ChatUpdate>,
    },
    /// The answer to a [`ChatCommand::StoredIds`]: the IDs that were asked, and what is known of them.
    StoredIds {
        ask: Vec<String>,
        answer: StoredAnswer,
    },
}

/// An outcome with its wrappers opened ([`ChatUpdate::open_outcome`]).
pub struct OpenedOutcome {
    /// it came from an earlier connection (`Earlier`)
    pub earlier: bool,
    /// the add-on stopped before it answered (`Unanswered`)
    pub unanswered: bool,
    /// the ID of the message, edit or file it is about
    pub send_id: Option<String>,
    pub update: ChatUpdate,
}

impl ChatUpdate {
    /// Opens `Earlier`, `Unanswered` and `Identified` (in this order, each at most once) and gives what is inside.
    pub fn open_outcome(self) -> OpenedOutcome {
        let (earlier, u) = match self {
            ChatUpdate::Earlier(inner) => (true, *inner),
            u => (false, u),
        };
        let (unanswered, u) = match u {
            ChatUpdate::Unanswered(inner) => (true, *inner),
            u => (false, u),
        };
        match u {
            ChatUpdate::Identified { send_id, update } => OpenedOutcome { earlier, unanswered, send_id: Some(send_id), update: *update },
            update => OpenedOutcome { earlier, unanswered, send_id: None, update },
        }
    }
}

/// A connection to one account. Both methods return at once (CHAT-101): the window calls them on
/// its drawing thread. The real source hands the command to its background thread and collects
/// what that thread sent back; it calls the [`Waker`] it was made with when it has something.
pub trait ChatSource: Send {
    fn command(&mut self, cmd: ChatCommand);
    /// A message, reply, thread message, edit or file with the random ID Shale made for it (EXT-414, #1545). A source whose add-on knows the ID gives it on and returns it on
    /// the outcome as [`ChatUpdate::Identified`]. The default hands the command on **without** the ID, so a source that does not know it behaves as before.
    fn command_with_id(&mut self, cmd: ChatCommand, _send_id: String) {
        self.command(cmd);
    }
    /// Whether this source gives the ID on and returns it (EXT-414): the window makes IDs only for such a source and waits for the answer about them. False by default.
    fn takes_ids(&self) -> bool {
        false
    }
    /// What arrived since the last call, in order.
    fn poll(&mut self) -> Vec<ChatUpdate>;
}

impl std::fmt::Debug for ChatUpdate {
    /// A picture's bytes are not printed (only how many there are).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ChatUpdate::Account(a) => f.debug_tuple("Account").field(a).finish(),
            ChatUpdate::Rooms(r) => f.debug_tuple("Rooms").field(r).finish(),
            ChatUpdate::Timeline { id, diffs } => f.debug_struct("Timeline").field("id", id).field("diffs", diffs).finish(),
            ChatUpdate::Pagination { id, state } => f.debug_struct("Pagination").field("id", id).field("state", state).finish(),
            ChatUpdate::Media { key, result } => {
                let shown = result.as_ref().map(|b| format!("{} bytes", b.len()));
                f.debug_struct("Media").field("key", key).field("result", &shown).finish()
            }
            ChatUpdate::ArchiveFile { key, result } => {
                let shown = result.as_ref().map(|b| format!("{} bytes", b.len()));
                f.debug_struct("ArchiveFile").field("key", key).field("result", &shown).finish()
            }
            ChatUpdate::ArchiveTouched { room, events } => f.debug_struct("ArchiveTouched").field("room", room).field("events", events).finish(),
            ChatUpdate::KeysArrived { rooms } => f.debug_struct("KeysArrived").field("rooms", rooms).finish(),
            // the texts of the messages are not printed (only how many there are)
            ChatUpdate::ArchiveEvents { room, events, failed } => f.debug_struct("ArchiveEvents").field("room", room).field("events", &events.len()).field("failed", failed).finish(),
            ChatUpdate::Trust(t) => f.debug_tuple("Trust").field(t).finish(),
            ChatUpdate::NotifyModeFailed { room, why } => f.debug_struct("NotifyModeFailed").field("room", room).field("why", why).finish(),
            ChatUpdate::FavouriteFailed { room, why } => f.debug_struct("FavouriteFailed").field("room", room).field("why", why).finish(),
            ChatUpdate::Held { room, count, set } => f.debug_struct("Held").field("room", room).field("count", count).field("set", set).finish(),
            ChatUpdate::Queued { room } => f.debug_struct("Queued").field("room", room).finish(),
            ChatUpdate::NotSent { room, message, why } => f.debug_struct("NotSent").field("room", room).field("message", message).field("why", why).finish(),
            ChatUpdate::NotSentIn { timeline, reply, message, why } => f.debug_struct("NotSentIn").field("timeline", timeline).field("reply", reply).field("message", message).field("why", why).finish(),
            ChatUpdate::FileQueued { room, name } => f.debug_struct("FileQueued").field("room", room).field("name", name).finish(),
            ChatUpdate::FileNotSent { room, name, why } => f.debug_struct("FileNotSent").field("room", room).field("name", name).field("why", why).finish(),
            ChatUpdate::UploadLimit(l) => f.debug_tuple("UploadLimit").field(l).finish(),
            ChatUpdate::EditNotSent { timeline, item, message, why } => f.debug_struct("EditNotSent").field("timeline", timeline).field("item", item).field("message", message).field("why", why).finish(),
            ChatUpdate::DeleteFailed { room, item, why } => f.debug_struct("DeleteFailed").field("room", room).field("item", item).field("why", why).finish(),
            ChatUpdate::Error(e) => f.debug_tuple("Error").field(e).finish(),
            ChatUpdate::Identified { send_id, update } => f.debug_struct("Identified").field("send_id", send_id).field("update", update).finish(),
            ChatUpdate::StoredIds { ask, answer } => f.debug_struct("StoredIds").field("ask", &ask.len()).field("answer", answer).finish(),
            ChatUpdate::Earlier(u) => f.debug_tuple("Earlier").field(u).finish(),
            ChatUpdate::Unanswered(u) => f.debug_tuple("Unanswered").field(u).finish(),
            ChatUpdate::ConnectionOver { held_messages, held_files } => f.debug_struct("ConnectionOver").field("held_messages", held_messages).field("held_files", held_files).finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-104
    #[test]
    fn entries_without_the_demo_flag_load_and_a_demo_account_keeps_it() {
        let e: ChatAccountEntry = serde_json::from_str(r#"{"id":"a","user_id":"@a:x","homeserver":"https://x","display_name":"A"}"#).unwrap();
        assert!(!e.demo);
        assert!(!serde_json::to_string(&e).unwrap().contains("demo"));
        let d = ChatAccountEntry { demo: true, ..e };
        assert!(serde_json::to_string(&d).unwrap().contains("\"demo\":true"));
    }

    // spec: CHAT-005, CHAT-156, CHAT-421
    #[test]
    fn a_pictures_bytes_are_not_printed() {
        let u = ChatUpdate::Media { key: MediaKey("mxc://x/a".into()), result: Ok(vec![7; 5000]) };
        let shown = format!("{u:?}");
        assert!(shown.contains("5000 bytes") && shown.len() < 200, "{shown}");
        let a = format!("{:?}", ChatUpdate::ArchiveFile { key: MediaKey("mxc://x/a".into()), result: Ok(vec![7; 5000]) });
        assert!(a.contains("5000 bytes") && a.len() < 200, "{a}");
        assert!(format!("{:?}", ChatUpdate::Error("x".into())).contains("Error"));
    }
}
