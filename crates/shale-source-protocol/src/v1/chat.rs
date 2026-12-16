//! The chat payloads of protocol 1.2 (#1021, ADR-0072, EXT-163): the `EventItem` model of Shale's chat view as plain serde types, with no
//! I/O. A timeline event is an [`Item`] of the family `chat_event` whose payload is a [`ChatEvent`] (`ChatEvent::to_item`,
//! `ChatEvent::from_item`); the room list is a [`ChatRoom`] per room (a [`Collection`] of kind `Room` and its summary); what an add-on tells the
//! window besides that is a [`ChatNotice`]. Every enum has an `Other` arm and unknown fields are ignored (EXT-004), so a newer add-on never
//! stops an older host. Times are **unix seconds**, as in the window's model (the envelope's `times` are milliseconds, as everywhere else).
//! Belongs to the protocol feature `chat-timeline` ([`super::feature::CHAT_TIMELINE`]).

use super::flow::FlowStep;
use super::model::{Collection, CollectionCaps, CollectionKind, Counts, Envelope, Family, Item, Payload, Person, Times};
use crate::validate::{check_id, check_len, check_media_key, check_text, fail, Validate, ValidationError, MAX_ENTRIES, MAX_ID, MAX_SMALL_LIST, MAX_TEXT};
use serde::{Deserialize, Serialize};

/// The longest message text (plain or HTML), in bytes.
pub const MAX_CHAT_TEXT: usize = 128 * 1024;
/// The most people one reaction names.
pub const MAX_REACTION_SENDERS: usize = 1000;
/// The longest preview that goes into an item's snippet, in characters.
pub const MAX_CHAT_PREVIEW: usize = 200;
/// The most pictures of one emoji comparison (the short authentication string has seven).
pub const MAX_EMOJI: usize = 7;

open_enum! {
    /// What kind of message it is (`MsgKind`).
    ChatMsgKind {
        Text = "text",
        Emote = "emote",
        Notice = "notice",
        Image = "image",
        File = "file",
    }
}

open_enum! {
    /// Why a message cannot be read (`UtdReason`).
    ChatUtdReason {
        MissingKeys = "missing_keys",
        Historical = "historical",
        NoBackup = "no_backup",
        SentBeforeJoin = "sent_before_join",
        UnverifiedSender = "unverified_sender",
        WithheldUnverified = "withheld_unverified",
        Withheld = "withheld",
        Unknown = "unknown",
    }
}

open_enum! {
    /// How far an event can be trusted to be from its sender (`Shield`, SEC-052). A name this version does not know is not `Sound`.
    ChatShield {
        Sound = "sound",
        Unverified = "unverified",
        Suspect = "suspect",
        InTheClear = "in_the_clear",
    }
}

open_enum! {
    /// An own message's change on its way (`ChangeKind`).
    ChatChangeKind {
        Edit = "edit",
        Delete = "delete",
    }
}

open_enum! {
    /// Whether a room is end-to-end encrypted (`Encryption`).
    ChatEncryption {
        Encrypted = "encrypted",
        Plain = "plain",
        Unknown = "unknown",
    }
}

open_enum! {
    /// A room, a direct chat or a space (`RoomKind`).
    ChatRoomKind {
        Space = "space",
        Direct = "direct",
        Room = "room",
    }
}

open_enum! {
    /// What the account's push rules say about a room (`NotifyMode`).
    ChatNotifyMode {
        All = "all",
        Mentions = "mentions",
        Mute = "mute",
    }
}

open_enum! {
    /// Whether this device can read old encrypted messages (`TrustState`).
    ChatTrustState {
        Unverified = "unverified",
        Verified = "verified",
        NeedsRecoveryKey = "needs_recovery_key",
    }
}

open_enum! {
    /// What the key backup is doing (`BackupStatus`).
    ChatBackup {
        Unknown = "unknown",
        Busy = "busy",
        Restoring = "restoring",
        On = "on",
    }
}

open_enum! {
    /// How far the history of a timeline is loaded (`Pagination`).
    ChatPagination {
        Idle = "idle",
        Loading = "loading",
        Done = "done",
    }
}

fn shield_sound() -> ChatShield {
    ChatShield::Sound
}

fn trust_unverified() -> ChatTrustState {
    ChatTrustState::Unverified
}

fn backup_unknown() -> ChatBackup {
    ChatBackup::Unknown
}

fn encryption_unknown() -> ChatEncryption {
    ChatEncryption::Unknown
}

fn notify_all() -> ChatNotifyMode {
    ChatNotifyMode::All
}

fn room_kind_room() -> ChatRoomKind {
    ChatRoomKind::Room
}

pub(crate) fn pagination_idle() -> ChatPagination {
    ChatPagination::Idle
}

/// Who wrote an event (`Sender`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSender {
    pub user_id: String,
    #[serde(default)]
    pub name: String,
    /// A media key (EXT-167), fetched with `chat/fetch_media`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

/// A picture or a file of a message (`Attachment`). `source` and `thumbnail` are media keys, never bytes (EXT-167).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatAttachment {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mime: String,
    #[serde(default)]
    pub size: u64,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
    /// The picture's size in pixels (0: not known).
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
}

/// A readable message (`Message`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub kind: ChatMsgKind,
    /// The plain text (for a picture or a file: its caption or its name).
    #[serde(default)]
    pub body: String,
    /// The HTML subset of a formatted message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formatted: Option<String>,
    /// The content is the latest edit.
    #[serde(default)]
    pub edited: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment: Option<ChatAttachment>,
}

/// What an event holds (`Content`): `{"type": "message", ...}`. A type this version does not know is `Other`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatContent {
    Message(ChatMessage),
    /// "message deleted".
    Redacted,
    Undecryptable {
        reason: ChatUtdReason,
    },
    /// A membership or room change, as one short line.
    State {
        text: String,
    },
    #[serde(other)]
    Other,
}

/// What a message answers (`ReplyTo`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatReplyTo {
    pub event_id: String,
    #[serde(default)]
    pub sender: String,
    /// The beginning of the quoted message (none: not loaded, or deleted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

/// A thread root's summary (`ThreadSummary`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatThreadSummary {
    #[serde(default)]
    pub reply_count: u32,
    #[serde(default)]
    pub latest_sender: String,
    #[serde(default)]
    pub latest_preview: String,
}

/// A reaction key (an emoji) of a message, with who reacted (`Reaction`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatReaction {
    pub key: String,
    /// Display names.
    #[serde(default)]
    pub senders: Vec<String>,
    /// This account is among them.
    #[serde(default)]
    pub own: bool,
}

/// Where a message of this account that has not reached the server stands (`SendState`, CHAT-510): `{"state": "uploading", "percent": 40}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ChatSendState {
    Sending,
    Uploading {
        percent: u8,
    },
    Waiting,
    /// `why` is in words and never holds the message's text; `identities` are the other people whose device or identity stopped the send.
    Failed {
        why: String,
        #[serde(default)]
        identities: Vec<String>,
    },
    #[serde(other)]
    Other,
}

/// An edit or a deletion of an own message that the server has, which the send queue has not got through yet (`Change`, #863).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatChange {
    pub kind: ChatChangeKind,
    pub state: ChatSendState,
}

/// One event of a timeline (`EventItem`): the payload of an item of the family `chat_event` (EXT-163). Its `event_id` is the item's id, and **stable**
/// (EXT-164): a local echo that gets its event id is a remove of the old id and an insert of the new one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatEvent {
    pub event_id: String,
    #[serde(default)]
    pub room_id: String,
    pub sender: ChatSender,
    /// Unix seconds.
    #[serde(default)]
    pub ts: i64,
    /// Sent by this account.
    #[serde(default)]
    pub own: bool,
    pub content: ChatContent,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<ChatReaction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<ChatReplyTo>,
    /// The root of the thread this event is part of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_root: Option<String>,
    /// A thread's root: how many replies it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ChatThreadSummary>,
    #[serde(default = "shield_sound")]
    pub shield: ChatShield,
    /// A local echo the server does not have yet; its `event_id` is then the client's own id, and the archive never takes it (CHAT-511).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send: Option<ChatSendState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<ChatChange>,
}

impl ChatEvent {
    /// The first [`MAX_CHAT_PREVIEW`] characters of what the event says, for an item's snippet; empty for an event that cannot be read.
    pub fn preview(&self) -> String {
        let text = match &self.content {
            ChatContent::Message(m) => m.body.as_str(),
            ChatContent::State { text } => text.as_str(),
            ChatContent::Redacted | ChatContent::Undecryptable { .. } | ChatContent::Other => "",
        };
        text.chars().take(MAX_CHAT_PREVIEW).collect()
    }

    /// The item of this event in the collection `collection` (a timeline's, [`ChatTimeline::collection_id`](super::ChatTimeline::collection_id)): the id is
    /// the event id, the family `chat_event`, the envelope what the host's index needs, the payload this event.
    pub fn to_item(&self, collection: &str) -> Item {
        let sender = Person { name: Some(self.sender.name.clone()).filter(|n| !n.is_empty()), address: Some(self.sender.user_id.clone()) };
        let envelope = Envelope {
            title: self.sender.name.clone(),
            authors: vec![sender],
            snippet: self.preview(),
            times: Times { created: Some(self.ts.saturating_mul(1000)), ..Times::default() },
            flags: if self.own { vec!["own".to_string()] } else { Vec::new() },
            thread_key: self.thread_root.clone(),
            reply_to: self.in_reply_to.as_ref().map(|r| r.event_id.clone()),
            ..Envelope::default()
        };
        let payload = serde_json::to_value(self).ok().map(Payload::ChatEvent);
        Item { id: self.event_id.clone(), collection: collection.to_string(), family: Family::ChatEvent, envelope, body: None, attachments: Vec::new(), payload }
    }

    /// The event of an item: none when the item is not of the family `chat_event` or its payload does not read as one.
    pub fn from_item(item: &Item) -> Option<ChatEvent> {
        match (&item.family, &item.payload) {
            (Family::ChatEvent, Some(Payload::ChatEvent(v))) => serde_json::from_value(v.clone()).ok(),
            _ => None,
        }
    }
}

fn check_opt_id(field: &str, v: &Option<String>) -> Result<(), ValidationError> {
    v.as_deref().map_or(Ok(()), |s| check_id(field, s))
}

fn check_opt_media_key(field: &str, v: &Option<String>) -> Result<(), ValidationError> {
    v.as_deref().map_or(Ok(()), |s| check_media_key(field, s))
}

fn check_big(field: &str, text: &str) -> Result<(), ValidationError> {
    check_text(field, text, MAX_CHAT_TEXT)
}

impl Validate for ChatEvent {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("chat.event_id", &self.event_id)?;
        if !self.room_id.is_empty() {
            check_id("chat.room_id", &self.room_id)?;
        }
        check_id("chat.sender.user_id", &self.sender.user_id)?;
        check_text("chat.sender.name", &self.sender.name, MAX_TEXT)?;
        check_opt_media_key("chat.sender.avatar", &self.sender.avatar)?;
        match &self.content {
            ChatContent::Message(m) => {
                check_big("chat.message.body", &m.body)?;
                if let Some(f) = &m.formatted {
                    check_big("chat.message.formatted", f)?;
                }
                if let Some(a) = &m.attachment {
                    check_text("chat.attachment.name", &a.name, MAX_TEXT)?;
                    check_text("chat.attachment.mime", &a.mime, MAX_ID)?;
                    check_media_key("chat.attachment.source", &a.source)?;
                    check_opt_media_key("chat.attachment.thumbnail", &a.thumbnail)?;
                }
            }
            ChatContent::State { text } => check_text("chat.state.text", text, MAX_TEXT)?,
            ChatContent::Redacted | ChatContent::Undecryptable { .. } | ChatContent::Other => {}
        }
        check_len("chat.reactions", self.reactions.len(), MAX_SMALL_LIST)?;
        for r in &self.reactions {
            check_text("chat.reaction.key", &r.key, MAX_ID)?;
            check_len("chat.reaction.senders", r.senders.len(), MAX_REACTION_SENDERS)?;
            r.senders.iter().try_for_each(|s| check_text("chat.reaction.senders", s, MAX_TEXT))?;
        }
        if let Some(r) = &self.in_reply_to {
            check_id("chat.in_reply_to.event_id", &r.event_id)?;
            check_text("chat.in_reply_to.sender", &r.sender, MAX_TEXT)?;
            if let Some(p) = &r.preview {
                check_text("chat.in_reply_to.preview", p, MAX_TEXT)?;
            }
        }
        check_opt_id("chat.thread_root", &self.thread_root)?;
        if let Some(t) = &self.thread {
            check_text("chat.thread.latest_sender", &t.latest_sender, MAX_TEXT)?;
            check_text("chat.thread.latest_preview", &t.latest_preview, MAX_TEXT)?;
        }
        for s in self.send.iter().chain(self.change.as_ref().map(|c| &c.state)) {
            check_send_state(s)?;
        }
        Ok(())
    }
}

fn check_send_state(s: &ChatSendState) -> Result<(), ValidationError> {
    match s {
        ChatSendState::Uploading { percent } if *percent > 100 => Err(fail("chat.send.percent", "is over 100")),
        ChatSendState::Failed { why, identities } => {
            check_text("chat.send.why", why, MAX_TEXT)?;
            check_len("chat.send.identities", identities.len(), MAX_SMALL_LIST)?;
            identities.iter().try_for_each(|i| check_id("chat.send.identities", i))
        }
        _ => Ok(()),
    }
}

/// What the host's index and the room list hold of a room besides its collection (`RoomSummary`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatRoomSummary {
    #[serde(default = "room_kind_room")]
    pub kind: ChatRoomKind,
    #[serde(default)]
    pub topic: String,
    /// A space: the ids of its child rooms.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<String>,
    /// The unread messages that mention this account.
    #[serde(default)]
    pub mentions: u32,
    #[serde(default = "notify_all")]
    pub notify: ChatNotifyMode,
    #[serde(default)]
    pub favourite: bool,
    #[serde(default = "encryption_unknown")]
    pub encryption: ChatEncryption,
    /// Joined people, 0 when not known.
    #[serde(default)]
    pub members: u64,
    /// Unix seconds of the last event.
    #[serde(default)]
    pub last_activity: i64,
    /// The beginning of the last message.
    #[serde(default)]
    pub last_message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

impl Default for ChatRoomSummary {
    fn default() -> ChatRoomSummary {
        ChatRoomSummary {
            kind: ChatRoomKind::Room,
            topic: String::new(),
            children: Vec::new(),
            mentions: 0,
            notify: ChatNotifyMode::All,
            favourite: false,
            encryption: ChatEncryption::Unknown,
            members: 0,
            last_activity: 0,
            last_message: String::new(),
            avatar: None,
        }
    }
}

/// One room of the room list (EXT-163): a [`Collection`] of kind `Room` (its id is the room id, its `name` the room's name, its `parent` the space it is in,
/// `counts.unread` the unread messages) with the [`ChatRoomSummary`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatRoom {
    pub collection: Collection,
    #[serde(default)]
    pub summary: ChatRoomSummary,
}

impl ChatRoom {
    /// A room as the add-on lists it: `unread` goes into the collection's counts, the rest into the summary.
    pub fn new(account: &str, id: &str, name: &str, parent: Option<&str>, unread: u64, summary: ChatRoomSummary) -> ChatRoom {
        let collection = Collection {
            id: id.to_string(),
            account: account.to_string(),
            kind: CollectionKind::Room,
            name: name.to_string(),
            parent: parent.map(str::to_string),
            counts: Counts { total: summary.members, unread },
            caps: CollectionCaps { read: true, write: true, create: false },
            sync_token: None,
            color: None,
            url: None,
        };
        ChatRoom { collection, summary }
    }
}

impl Validate for ChatRoom {
    fn validate(&self) -> Result<(), ValidationError> {
        self.collection.validate()?;
        if self.collection.kind != CollectionKind::Room {
            return Err(fail("chat.room.collection.kind", "is not a room"));
        }
        let s = &self.summary;
        check_text("chat.room.topic", &s.topic, MAX_TEXT)?;
        check_len("chat.room.children", s.children.len(), MAX_ENTRIES)?;
        s.children.iter().try_for_each(|c| check_id("chat.room.children", c))?;
        check_text("chat.room.last_message", &s.last_message, MAX_TEXT)?;
        check_opt_media_key("chat.room.avatar", &s.avatar)
    }
}

/// The most parts one room list may come in (EXT-309).
pub const MAX_ROOM_PARTS: u32 = 256;
/// The most rooms one list holds when its parts are put together; the host throws away a list that grows past it (EXT-309).
pub const MAX_LIST_ROOMS: usize = 100_000;

/// Which part of a room list a `chat/rooms` notification is (EXT-309): `index` counts from 0, `of` is the number of parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatRoomsPart {
    pub index: u32,
    pub of: u32,
}

impl Validate for ChatRoomsPart {
    fn validate(&self) -> Result<(), ValidationError> {
        if self.of < 2 || self.of > MAX_ROOM_PARTS {
            return Err(fail("chat.rooms.part.of", format!("is not a number of parts from 2 to {MAX_ROOM_PARTS}")));
        }
        if self.index >= self.of {
            return Err(fail("chat.rooms.part.index", "is not less than the number of parts"));
        }
        Ok(())
    }
}

/// The `chat/rooms` notification (add-on to host): the room list, or a change of it. `reset` means `rooms` is the whole list (also when a room is gone);
/// otherwise each room is an upsert by id. A list that does not fit in one line comes in `part`s (EXT-309): the first has `reset` true, the others
/// false, in order; the host puts them together and shows the list only when the last part is there. A list without `part` is whole, as it always was.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatRooms {
    pub account: String,
    #[serde(default)]
    pub reset: bool,
    #[serde(default)]
    pub rooms: Vec<ChatRoom>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<ChatRoomsPart>,
}

impl Validate for ChatRooms {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("chat.rooms.account", &self.account)?;
        check_len("chat.rooms.rooms", self.rooms.len(), MAX_ENTRIES)?;
        if let Some(part) = &self.part {
            part.validate()?;
            if self.reset != (part.index == 0) {
                return Err(fail("chat.rooms.reset", "is true for the first part and for no other"));
            }
        }
        self.rooms.iter().try_for_each(Validate::validate)
    }
}

/// What the source knows about the account itself (`AccountInfo`); a new snapshot replaces the old one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatAccountInfo {
    #[serde(default)]
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    pub sync: ChatSync,
    #[serde(default = "trust_unverified")]
    pub trust: ChatTrustState,
    #[serde(default = "backup_unknown")]
    pub backup: ChatBackup,
}

/// Where an account's connection is (`SyncState`): `{"state": "error", "message": "..."}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ChatSync {
    Offline,
    Connecting,
    Syncing,
    Error {
        message: String,
    },
    #[serde(other)]
    Other,
}

/// A message to send (`Outgoing`): the plain text and its HTML subset. What the person wrote is **never printed** by `Debug`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatOutgoing {
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
}

impl std::fmt::Debug for ChatOutgoing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ChatOutgoing({} characters, {})", self.body.chars().count(), if self.html.is_some() { "with HTML" } else { "plain" })
    }
}

impl Validate for ChatOutgoing {
    fn validate(&self) -> Result<(), ValidationError> {
        check_big("chat.outgoing.body", &self.body)?;
        self.html.as_deref().map_or(Ok(()), |h| check_big("chat.outgoing.html", h))
    }
}

/// An emoji of the comparison as one entry of the flow step `ConfirmEmoji` (EXT-166): the symbol, a space and its name ("🐶 Dog").
pub fn emoji_entry(symbol: &str, name: &str) -> String {
    format!("{symbol} {name}")
}

/// The symbol and the name of an [`emoji_entry`]; an entry with no space is all symbol.
pub fn split_emoji_entry(entry: &str) -> (&str, &str) {
    entry.split_once(' ').unwrap_or((entry, ""))
}

/// The check of the step of an emoji comparison: a `ConfirmEmoji` of at most [`MAX_EMOJI`] entries.
pub(crate) fn check_emoji_step(step: &FlowStep) -> Result<(), ValidationError> {
    let FlowStep::ConfirmEmoji { emoji } = step else { return Err(fail("chat.verify.step", "is not a ConfirmEmoji step")) };
    check_len("chat.verify.emoji", emoji.len(), MAX_EMOJI)?;
    emoji.iter().try_for_each(|e| check_text("chat.verify.emoji", e, MAX_ID))
}

/// The most room ids one notice or request names.
pub(crate) const MAX_ROOM_IDS: usize = MAX_ENTRIES;

#[cfg(test)]
#[path = "chat_tests.rs"]
mod tests;
