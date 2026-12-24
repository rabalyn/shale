//! The one module of the Matrix side that writes to a room (CHAT-501, #847, restating CHAT-100).
//!
//! Every call that sends a message, an attachment, a reply, an edit, a deletion, a reaction, a receipt, a typing
//! notice or a notification setting, or that retries or cancels a send, lives **here and nowhere else**, and is
//! reached only through a variant of [`crate::model::ChatCommand`] that the window issues when the person acts in the
//! box, the confirmation or the menu. The rest of the chat (`chat_rt.rs`, `chat_sdk.rs`, `chat_map.rs`,
//! `chat_follow.rs`, `backend.rs`, the archive, the notification center) calls none of them; a test reads the sources
//! and says so (`chat_501_only_chat_send_calls_the_sdk_that_writes_and_the_other_files_call_none`).
//!
//! The writers so far: a room's notification mode (CHAT-530, #800), its favourite mark (CHAT-543, #1043), a message (CHAT-510: `Timeline::send`, after the
//! undo hold of CHAT-509, which is the window's), the retry and the cancel of a message that has not left
//! (`SendHandle::unwedge`, `abort`), the typing notice (CHAT-518), the read receipt (CHAT-517) and the two decisions
//! about someone whose identity changed (CHAT-516: `withdraw_verification`, `pin`), the edit of an own message
//! (CHAT-533: `Timeline::edit`), its deletion (CHAT-534: `Timeline::redact`), a file of the vault, given to the send queue
//! with `Timeline::send_attachment` (CHAT-528), a reply (CHAT-535: `Timeline::send_reply`) and the toggling of an own
//! reaction (CHAT-537: `Timeline::toggle_reaction`); a message of a thread's box is `Timeline::send` on the thread's
//! timeline (CHAT-536), and the send queues' switches (CHAT-584: `set_enabled`, the removal of held messages). Each part adds its calls at the
//! end of this file and names them in `ALLOWED_HERE` of its test. Two settings are applied here too, because they
//! decide who learns what: the key recipient strategy of CHAT-516 and the receipt tracking of CHAT-517.

use super::chat_ids::Kv;
use super::chat_resend::{Queues, Waiting};
use crate::model::NotifyMode;
use crate::model::{ChangeKind, Encryption, FileOut, IdentityAction, Outgoing, ReceiptMode};
use matrix_sdk::attachment::{AttachmentInfo, BaseAudioInfo, BaseFileInfo, BaseImageInfo, BaseVideoInfo};
use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::room::edit::EditedContent;
use matrix_sdk::ruma::api::client::receipt::create_receipt::v3::ReceiptType;
use matrix_sdk::ruma::events::room::message::{RoomMessageEventContent, RoomMessageEventContentWithoutRelation};
use matrix_sdk::ruma::{EventId, RoomId, UInt, UserId};
use matrix_sdk::send_queue::LocalEchoContent;
use matrix_sdk::{Client, Room};
use matrix_sdk_base::crypto::{CollectStrategy, DecryptionSettings, TrustRequirement};
use matrix_sdk_base::store::{DependentQueuedRequest, DependentQueuedRequestKind, QueuedRequest, QueuedRequestKind};
use matrix_sdk_ui::timeline::{AttachmentConfig, AttachmentSource, SendTarget, TimelineEventItemId, TimelineReadReceiptTracking};
use matrix_sdk_ui::Timeline;
use std::collections::BTreeSet;

/// Who gets the keys of an encrypted message, and whom Shale reads (CHAT-516), as Element X sets them. The default
/// is `ErrorOnVerifiedUserProblem` and `Untrusted` (everyone's messages are read); the switch `chat_exclude_insecure_devices`
/// is Element X's "Exclude insecure devices when sending/receiving messages": `IdentityBasedStrategy` and
/// `CrossSignedOrLegacy`. Set wherever a client is built (sign-in and restore), so a change ends the client and
/// builds it again.
pub fn strategies(exclude_insecure: bool) -> (CollectStrategy, DecryptionSettings) {
    if exclude_insecure {
        (CollectStrategy::IdentityBasedStrategy, DecryptionSettings { sender_device_trust_requirement: TrustRequirement::CrossSignedOrLegacy })
    } else {
        (CollectStrategy::ErrorOnVerifiedUserProblem, DecryptionSettings { sender_device_trust_requirement: TrustRequirement::Untrusted })
    }
}

/// What a timeline tracks of receipts (CHAT-517): nothing while the setting is `off`, which is what CHAT-100 did, so
/// the SDK sends none by itself either.
pub fn receipt_tracking(mode: ReceiptMode) -> TimelineReadReceiptTracking {
    match mode {
        ReceiptMode::Off => TimelineReadReceiptTracking::Disabled,
        ReceiptMode::Private | ReceiptMode::Public => TimelineReadReceiptTracking::MessageLikeEvents,
    }
}

/// The message as the SDK sends it: `body`, and `formatted_body` with the format `org.matrix.custom.html` when there is
/// HTML (CHAT-503).
pub fn content(message: &Outgoing) -> RoomMessageEventContent {
    match &message.html {
        Some(html) => RoomMessageEventContent::text_html(&message.body, html),
        None => RoomMessageEventContent::text_plain(&message.body),
    }
}

/// Give a message to the room's send queue (CHAT-510): it is a local echo of the timeline at once, and the queue sends
/// it. Called only after the hold (CHAT-509). The error says why in words and holds no text.
pub async fn send(timeline: &Timeline, message: &Outgoing) -> Result<(), String> {
    timeline.send(content(message).into()).await.map(|_| ()).map_err(|e| format!("The message could not be queued: {e}"))
}

/// Whether the room is encrypted, asked of the server when the device does not know yet (CHAT-514): the state at the
/// moment a message is sent.
pub async fn encryption_state(room: &Room) -> Result<Encryption, String> {
    room.latest_encryption_state().await.map(super::chat_sdk::encryption_of).map_err(|e| format!("Whether the room is encrypted could not be found out: {e}"))
}

/// The local echo of a timeline by its id (the `event_id` of its item), with its send handle.
async fn echo(timeline: &Timeline, item: &str) -> Result<matrix_sdk::send_queue::SendHandle, String> {
    let items = timeline.items().await;
    items.iter().find(|i| i.unique_id().0 == item).and_then(|i| i.as_event()).and_then(|e| e.local_echo_send_handle()).ok_or_else(|| "This message has left already, or is gone.".to_string())
}

/// Take back a message that has not reached the server (CHAT-510). False: it had left.
pub async fn cancel(timeline: &Timeline, item: &str) -> Result<bool, String> {
    echo(timeline, item).await?.abort().await.map_err(|e| format!("The message could not be taken back: {e}"))
}

/// Try a failed message again (CHAT-510): the queue sends it with the strategy of the client as it is now.
pub async fn retry(timeline: &Timeline, item: &str) -> Result<(), String> {
    echo(timeline, item).await?.unwedge().await.map_err(|e| format!("The message could not be tried again: {e}"))
}

/// Tell the room that the person types or has stopped (CHAT-518); the SDK sends at most one request per its own timeout.
pub async fn typing(room: &Room, on: bool) -> Result<(), String> {
    room.typing_notice(on).await.map_err(|e| format!("The typing notice could not be sent: {e}"))
}

/// Tell the room that the person has read up to its latest message (CHAT-517): `m.read` for `public`, else `m.read.private`.
pub async fn mark_read(timeline: &Timeline, public: bool) -> Result<bool, String> {
    let kind = if public { ReceiptType::Read } else { ReceiptType::ReadPrivate };
    timeline.mark_as_read(kind).await.map_err(|e| format!("The read receipt could not be sent: {e}"))
}

/// What the person decided about someone whose device or identity stopped a send (CHAT-516): withdraw the
/// verification of that person, or trust their identity as it is now. Never done by itself.
pub async fn resolve_identity(client: &Client, user: &str, action: IdentityAction) -> Result<(), String> {
    let user_id = UserId::parse(user).map_err(|_| "This is not a user's address.".to_string())?;
    let identity = client.encryption().get_user_identity(&user_id).await.map_err(|e| format!("The keys of {user} could not be read: {e}"))?.ok_or_else(|| format!("{user} has no keys that this device knows."))?;
    match action {
        IdentityAction::Withdraw => identity.withdraw_verification().await.map_err(|e| format!("The verification of {user} could not be withdrawn: {e}")),
        IdentityAction::Pin => identity.pin().await.map_err(|e| format!("The new identity of {user} could not be trusted: {e}")),
    }
}

/// The message as the SDK's content without a relation (CHAT-503): what an edit and a reply are made of, which the SDK
/// gives its relation (`m.replace`, `m.in_reply_to`) itself.
pub fn without_relation(message: &Outgoing) -> RoomMessageEventContentWithoutRelation {
    match &message.html {
        Some(html) => RoomMessageEventContentWithoutRelation::text_html(&message.body, html),
        None => RoomMessageEventContentWithoutRelation::text_plain(&message.body),
    }
}

/// The replacement of an own message (CHAT-533): the same `body` and `formatted_body` as a new message has (CHAT-503), as
/// the SDK's content without a relation, which `Timeline::edit` turns into the `m.replace`.
pub fn replacement(message: &Outgoing) -> EditedContent {
    EditedContent::RoomMessage(without_relation(message))
}

/// The id the SDK's timeline knows an event of the server by.
fn item_id(item: &str) -> Result<TimelineEventItemId, String> {
    let event = <&EventId>::try_from(item).map_err(|_| "This is not the address of a message.".to_string())?;
    Ok(TimelineEventItemId::EventId(event.to_owned()))
}

/// Edit an own message (CHAT-533): the SDK sends the `m.replace` through the room's send queue, and the timeline shows the
/// new text at once. Called only after the hold (CHAT-509). The SDK refuses a message that is not editable (not the
/// person's own, a state event, one that is gone); the error says why in words and holds no text.
pub async fn edit(timeline: &Timeline, item: &str, message: &Outgoing) -> Result<(), String> {
    timeline.edit(&item_id(item)?, replacement(message)).await.map_err(|e| format!("The message could not be edited: {e}"))
}

/// Delete an own message for everyone (CHAT-534): the SDK queues the redaction with the reason. Nothing is purged here: the
/// archive follows the redaction that the sync brings back (CHAT-438).
pub async fn redact(timeline: &Timeline, item: &str, reason: Option<&str>) -> Result<(), String> {
    timeline.redact(&item_id(item)?, reason).await.map_err(|e| format!("The message could not be deleted: {e}"))
}

/// What the SDK calls the pending change of an item (#863).
fn target(kind: ChangeKind) -> SendTarget {
    match kind {
        ChangeKind::Edit => SendTarget::Edit,
        ChangeKind::Delete => SendTarget::Redaction,
    }
}

/// Try the edit or the deletion of an own message again, which the send queue gave up on (#863): `Timeline::retry_send` unwedges the
/// request of that item (the earliest one pending, the ones behind it wait for it). False: nothing of that kind was left.
pub async fn retry_change(timeline: &Timeline, item: &str, kind: ChangeKind) -> Result<bool, String> {
    timeline.retry_send(&item_id(item)?, target(kind)).await.map_err(|e| format!("The change could not be tried again: {e}"))
}

/// Drop the edit or the deletion that the send queue gave up on (#863): `Timeline::abort_send` takes the request out of the queue and the
/// SDK shows the message as it was before (the earlier text, or the message that was to be deleted). False: nothing was left.
pub async fn discard_change(timeline: &Timeline, item: &str, kind: ChangeKind) -> Result<bool, String> {
    timeline.abort_send(&item_id(item)?, target(kind)).await.map_err(|e| format!("The change could not be taken back: {e}"))
}

/// Answer a message (CHAT-535): the SDK makes the `m.in_reply_to` relation, adds the mention of the person answered (not for
/// the account's own message) and, in a thread's timeline, marks the reply as one of the thread. Called only after the
/// hold (CHAT-509). The error says why in words and holds no text.
pub async fn reply(timeline: &Timeline, to: &str, message: &Outgoing) -> Result<(), String> {
    let event = <&EventId>::try_from(to).map_err(|_| "This is not the address of a message.".to_string())?.to_owned();
    timeline.send_reply(without_relation(message), event).await.map(|_| ()).map_err(|e| format!("The reply could not be queued: {e}"))
}

/// Toggle the account's own reaction `key` on a message (CHAT-537): the SDK adds it, or redacts the account's earlier one, and
/// shows the change as a local echo. `key` is the chip's own string when the message has one for it. True: added.
pub async fn react(timeline: &Timeline, item: &str, key: &str) -> Result<bool, String> {
    timeline.toggle_reaction(&item_id(item)?, key).await.map_err(|e| format!("The reaction could not be sent: {e}"))
}

/// The SDK's mode for the chat's (the other way of `chat_sdk::notify_mode`).
pub fn sdk_mode(mode: NotifyMode) -> RoomNotificationMode {
    match mode {
        NotifyMode::All => RoomNotificationMode::AllMessages,
        NotifyMode::Mentions => RoomNotificationMode::MentionsAndKeywordsOnly,
        NotifyMode::Mute => RoomNotificationMode::Mute,
    }
}

/// Change a room's notification mode (CHAT-530): the account's push rules for that room, nothing else. The window
/// learns of the new mode from the settings subscription (CHAT-170); the error says why in words.
pub async fn set_notify_mode(client: &Client, room: &str, mode: NotifyMode) -> Result<(), String> {
    let room_id = RoomId::parse(room).map_err(|_| "This is not the address of a room.".to_string())?;
    client.notification_settings().await.set_room_notification_mode(&room_id, sdk_mode(mode)).await.map_err(|e| format!("The notification setting could not be saved: {e}"))
}

/// Mark a room as a favourite or take the mark off (CHAT-543): the SDK writes the room's `m.favourite` tag (and removes
/// `m.lowpriority` when it adds the tag), nothing else. The window learns of the new tag from the room list (CHAT-542); the
/// error says why in words. A room the account does not know is an error before any call.
pub async fn set_favourite(client: &Client, room: &str, on: bool) -> Result<(), String> {
    let room_id = RoomId::parse(room).map_err(|_| "This is not the address of a room.".to_string())?;
    let room = client.get_room(&room_id).ok_or_else(|| "This room is not known to this account.".to_string())?;
    room.set_is_favourite(on, None).await.map_err(|e| format!("The favourite mark could not be saved: {e}"))
}

/// Give a file to the room's send queue (CHAT-528): `Timeline::send_attachment` with `.use_send_queue()`, so it is a local echo
/// of the timeline with its progress (`EventSendState::NotSentYet { progress }`, shown as "Uploading …") and a queued event
/// that `cancel` and `retry` reach like a message. The SDK encrypts the file in an encrypted room and uploads the bytes plain
/// in one that is not. It carries the file's name, its type and its size and nothing else: no path, no caption, no thumbnail
/// (nothing new is pulled in for one). The error says why in words and holds nothing of the file.
pub async fn send_file(timeline: &Timeline, file: &FileOut) -> Result<(), String> {
    let mime: mime::Mime = file.mime.parse().unwrap_or(mime::APPLICATION_OCTET_STREAM);
    let source = AttachmentSource::Data { bytes: file.bytes.as_ref().clone(), filename: file.name.clone() };
    let config = AttachmentConfig { info: Some(info_of(&mime, file.bytes.len() as u64)), ..AttachmentConfig::default() };
    timeline.send_attachment(source, mime, config).use_send_queue().await.map_err(|e| format!("The file could not be handed to the send queue: {e}."))
}

/// What the event says of the file besides its name and type: its size, in the kind of info that its type has (`m.image` has an
/// `ImageInfo`, `m.video`, `m.audio` and `m.file` theirs). Nothing else about it is looked at.
fn info_of(mime: &mime::Mime, size: u64) -> AttachmentInfo {
    let size = UInt::try_from(size).ok();
    match mime.type_() {
        mime::IMAGE => AttachmentInfo::Image(BaseImageInfo { size, ..Default::default() }),
        mime::VIDEO => AttachmentInfo::Video(BaseVideoInfo { size, ..Default::default() }),
        mime::AUDIO => AttachmentInfo::Audio(BaseAudioInfo { size, ..Default::default() }),
        _ => AttachmentInfo::File(BaseFileInfo { size }),
    }
}

/// For a host that can ask about old messages (EXT-500, CHAT-584): the SDK starts no room's send queue by itself; `chat_resend` switches each on.
pub(crate) async fn hold_queues(client: &Client) {
    client.send_queue().set_enabled(false).await;
}

/// What happens in the send queues of every room.
pub(crate) fn queue_updates(client: &Client) -> tokio::sync::broadcast::Receiver<matrix_sdk::send_queue::SendQueueUpdate> {
    client.send_queue().subscribe()
}

/// How long apart the two readings of a queue are: a time that differs between them was not stored but made up on reading.
const READ_APART: std::time::Duration = std::time::Duration::from_millis(5);

/// The send queues of an account as `chat_resend` sees them: what waits is read from the store, so that no queue object is made for it.
pub(crate) struct SdkQueues(pub(crate) Client);

fn words(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn room_of(room: &str) -> Result<matrix_sdk::ruma::OwnedRoomId, String> {
    RoomId::parse(room).map_err(|_| "This is not the address of a room.".to_string())
}

/// The id a request is known by: the upload of a file goes under the id of the file's event.
fn key_of(request: &QueuedRequest) -> String {
    match &request.kind {
        QueuedRequestKind::MediaUpload { related_to, .. } => related_to.to_string(),
        _ => request.transaction_id.to_string(),
    }
}

/// An upload's further steps belong to the file's event and are not things of their own.
fn part_of_an_upload(dependent: &DependentQueuedRequest) -> bool {
    matches!(dependent.kind, DependentQueuedRequestKind::UploadFileOrThumbnail { .. })
}

impl SdkQueues {
    async fn read(&self, room: &matrix_sdk::ruma::RoomId) -> Result<Vec<Waiting>, String> {
        let store = self.0.state_store();
        let requests = matrix_sdk::StateStore::load_send_queue_requests(store, room).await.map_err(words)?;
        let dependents = matrix_sdk::StateStore::load_dependent_queued_requests(store, room).await.map_err(words)?;
        let requests = requests.iter().map(|r| Waiting { key: key_of(r), created: Some(i64::from(r.created_at.0)), wedged: r.error.is_some(), deletion: matches!(r.kind, QueuedRequestKind::Redaction { .. }) });
        let dependents = dependents.iter().filter(|d| !part_of_an_upload(d)).map(|d| Waiting {
            key: d.own_transaction_id.to_string(),
            created: Some(i64::from(d.created_at.0)),
            wedged: false,
            deletion: matches!(d.kind, DependentQueuedRequestKind::RedactEventWithReason { .. }),
        });
        Ok(requests.chain(dependents).collect())
    }
}

impl Kv for SdkQueues {
    async fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, String> {
        Kv::get(self.0.state_store(), key).await
    }

    async fn set(&self, key: &[u8], value: Vec<u8>) -> Result<(), String> {
        Kv::set(self.0.state_store(), key, value).await
    }
}

impl Queues for SdkQueues {
    async fn rooms(&self) -> Result<Vec<String>, String> {
        let rooms = matrix_sdk::StateStore::load_rooms_with_unsent_requests(self.0.state_store()).await.map_err(words)?;
        Ok(rooms.iter().map(ToString::to_string).collect())
    }

    async fn waiting(&self, room: &str) -> Result<Vec<Waiting>, String> {
        let room = room_of(room)?;
        let first = self.read(&room).await?;
        if first.is_empty() {
            return Ok(first);
        }
        // the store says "now" for a request whose time it does not have: such a time differs between two readings
        tokio::time::sleep(READ_APART).await;
        let mut second = self.read(&room).await?;
        for w in &mut second {
            let mut before = first.iter().filter(|f| f.key == w.key).peekable();
            if before.peek().is_some() && !before.any(|f| f.created == w.created) {
                w.created = None;
            }
        }
        Ok(second)
    }

    async fn switch(&self, room: &str, on: bool) {
        if let Some(room) = room_of(room).ok().and_then(|id| self.0.get_room(&id)) {
            room.send_queue().set_enabled(on);
        }
    }

    async fn remove(&self, room: &str, keys: &BTreeSet<String>) -> Result<(), String> {
        let room_id = room_of(room)?;
        let store = self.0.state_store();
        // first what depends on something, straight from the store: a queue object, made below, would act on it
        for d in matrix_sdk::StateStore::load_dependent_queued_requests(store, &room_id).await.map_err(words)? {
            if !part_of_an_upload(&d) && !matches!(d.kind, DependentQueuedRequestKind::FinishUpload { .. }) && keys.contains(d.own_transaction_id.as_str()) {
                matrix_sdk::StateStore::remove_dependent_queued_request(store, &room_id, &d.own_transaction_id).await.map_err(words)?;
            }
        }
        // then each request through its local echo, so that the open timelines drop it (a file: with its upload)
        if let Some(room) = self.0.get_room(&room_id) {
            let (echoes, _) = room.send_queue().subscribe().await.map_err(words)?;
            for echo in echoes.into_iter().filter(|e| keys.contains(e.transaction_id.as_str())) {
                let handle = match echo.content {
                    LocalEchoContent::Event { send_handle, .. } | LocalEchoContent::React { send_handle, .. } | LocalEchoContent::Redaction { send_handle, .. } => send_handle,
                };
                handle.abort().await.map_err(words)?;
            }
        }
        // what has no echo (a room the account no longer knows)
        for r in matrix_sdk::StateStore::load_send_queue_requests(store, &room_id).await.map_err(words)? {
            if keys.contains(&key_of(&r)) {
                matrix_sdk::StateStore::remove_send_queue_request(store, &room_id, &r.transaction_id).await.map_err(words)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::chat_sdk::notify_mode;
    use super::*;
    use std::path::{Path, PathBuf};

    /// (A call is spelled with its opening bracket: the name of a setting such as `chat_typing_notices` is no call.)
    /// The calls and types that write to a room, send a receipt, a typing notice or a setting, or manage a send that
    /// is under way (CHAT-501's list, and what CHAT-100's test named before it).
    const WRITES: &[&str] = &[
        // messages and what goes with them
        "send_attachment(",
        "AttachmentConfig",
        "AttachmentInfo",
        "AttachmentSource",
        "send_reply(",
        "send_gallery(",
        "send_location(",
        "send_queue(",
        "SendHandle",
        "unwedge(",
        "retry_send(",
        "abort_send(",
        "SendTarget",
        "edit_with_attachment(",
        "EditedContent",
        "timeline.edit(",
        "timeline.send(",
        "send_with_extra_content(",
        "AnyMessageLikeEventContent",
        "RoomMessageEventContent",
        ".redact(",
        "toggle_reaction(",
        "toggle_reaction_with_extra_content(",
        // receipts, typing, flags
        "ReceiptType",
        "send_single_receipt(",
        "send_multiple_receipts(",
        "mark_as_read(",
        "typing_notice(",
        "set_unread_flag(",
        "TimelineReadReceiptTracking::AllEvents",
        "TimelineReadReceiptTracking::MessageLikeEvents",
        // rooms, accounts, notification settings
        "join_room_by_id(",
        "create_room(",
        "invite_user(",
        "set_account_data(",
        "set_room_notification_mode(",
        "set_is_favourite(",
        "set_is_low_priority(",
        "set_tag(",
        "remove_tag(",
        "set_default_room_notification_mode(",
        "set_push_rule_enabled(",
        "unmute_room(",
        "add_keyword(",
        "remove_keyword(",
        "delete_user_defined_room_rules(",
        // identities
        "withdraw_verification(",
        ".pin(",
    ];

    /// What `chat_send.rs` itself may contain of [`WRITES`], and exactly what the rows allow: a room's notification mode
    /// (CHAT-530), its favourite mark (CHAT-543), the message of the box and its queue (CHAT-510: the content, `SendHandle` with `unwedge` and `abort`),
    /// the typing notice (CHAT-518), the read receipt (CHAT-517: the type, the tracking that turns it on, `mark_as_read`),
    /// the two decisions about an identity (CHAT-516: `withdraw_verification`, `pin`), the edit of an own message (CHAT-533:
    /// `EditedContent`, `Timeline::edit`), its deletion (CHAT-534: `Timeline::redact`), the message of the box and of a thread's
    /// box (CHAT-510, CHAT-536: `Timeline::send`), a reply (CHAT-535: `Timeline::send_reply`) and the toggling of an own
    /// reaction (CHAT-537: `Timeline::toggle_reaction`). A part that builds a call adds
    /// it here, and the test then still says that no other file has it.
    const ALLOWED_HERE: &[&str] = &[
        "set_room_notification_mode(",
        // a room's favourite mark (CHAT-543): the SDK's `Room::set_is_favourite`, which writes the `m.favourite` tag
        "set_is_favourite(",
        "RoomMessageEventContent",
        "SendHandle",
        "unwedge(",
        // the edit or the deletion that the send queue gave up on (#863): `Timeline::retry_send` and `abort_send` with their target
        "retry_send(",
        "abort_send(",
        "SendTarget",
        "mark_as_read(",
        "ReceiptType",
        "typing_notice(",
        "TimelineReadReceiptTracking::MessageLikeEvents",
        "withdraw_verification(",
        ".pin(",
        // a file of the vault (CHAT-528): `send_attachment(` with the send queue, and the two types it takes
        "send_attachment(",
        "send_queue(",
        "AttachmentConfig",
        "AttachmentInfo",
        "AttachmentSource",
        "EditedContent",
        "timeline.edit(",
        ".redact(",
        "timeline.send(",
        "send_reply(",
        "toggle_reaction(",
    ];

    /// The code of a source: without its tests and without comment lines.
    fn code(source: &str) -> String {
        let end = source.find("#[cfg(test)]").unwrap_or(source.len());
        source[..end].lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
    }

    /// The `.rs` files below a folder of `src/`, except the files that are only tests.
    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let name = path.file_name().unwrap().to_string_lossy();
                if !(name == "tests.rs" || name.ends_with("_tests.rs")) {
                    out.push(path);
                }
            }
        }
    }

    // spec: CHAT-501, CHAT-100, CHAT-150, CHAT-170, CHAT-513, CHAT-528, CHAT-543
    #[test]
    fn chat_501_only_chat_send_calls_the_sdk_that_writes_and_the_other_files_call_none() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![];
        sources(&src, &mut files);
        assert!(files.len() > 20, "the helper's sources are read ({})", files.len());
        let this = src.join("chat_send.rs");
        let mut seen_this = false;
        for path in files {
            let name = path.strip_prefix(&src).unwrap().display().to_string();
            let text = std::fs::read_to_string(&path).unwrap();
            let code = code(&text);
            if path == this {
                seen_this = true;
                for w in WRITES {
                    // (this file's own list and its test are after `#[cfg(test)]`, which `code` drops)
                    assert!(!code.contains(w) || ALLOWED_HERE.contains(w), "{name} has {w}, which is not in ALLOWED_HERE");
                }
                continue;
            }
            for w in WRITES {
                assert!(!code.contains(w), "{name} uses {w}: only chat_send.rs writes to a room (CHAT-501)");
            }
            // the command that sends is made by the window: the files of the chat's reading do not issue it
            let reads = ["chat_sdk.rs", "chat_map.rs", "chat_follow.rs"];
            let norm = name.replace('\\', "/");
            if reads.contains(&norm.as_str()) {
                assert!(!code.contains("ChatCommand::Send"), "{name} names ChatCommand::Send: the window issues it (CHAT-501, CHAT-513)");
            }
        }
        assert!(seen_this, "chat_send.rs is among the files");
        // the real source's timelines are built with the tracking that the setting says (CHAT-100, CHAT-517): it
        // names no tracking of its own, so the SDK sends no receipt by itself unless the person turned them on
        let rt = code(include_str!("chat_rt.rs"));
        assert!(rt.contains("chat_send::receipt_tracking(") && !rt.contains("TimelineReadReceiptTracking::"), "the timelines track what the setting says");
    }

    // spec: CHAT-517, CHAT-100
    #[test]
    fn chat_517_receipts_are_tracked_only_when_the_setting_is_on() {
        assert!(!receipt_tracking(ReceiptMode::Off).is_enabled(), "off: the timelines track no receipts and the SDK sends none");
        assert!(receipt_tracking(ReceiptMode::Private).is_enabled() && receipt_tracking(ReceiptMode::Public).is_enabled());
        assert_eq!(ReceiptMode::default(), ReceiptMode::Off);
    }

    // spec: CHAT-516
    #[test]
    fn chat_516_the_default_is_error_on_verified_user_problem_with_untrusted_decryption_and_the_switch_is_identity_based_with_cross_signed_or_legacy() {
        let (send, read) = strategies(false);
        assert!(matches!(send, CollectStrategy::ErrorOnVerifiedUserProblem), "Element X's default, not the SDK's AllDevices");
        assert!(matches!(read.sender_device_trust_requirement, TrustRequirement::Untrusted));
        let (send, read) = strategies(true);
        assert!(matches!(send, CollectStrategy::IdentityBasedStrategy), "Element X's opt-in");
        assert!(matches!(read.sender_device_trust_requirement, TrustRequirement::CrossSignedOrLegacy));
    }

    // spec: CHAT-503, CHAT-504
    #[test]
    fn chat_510_a_message_goes_as_body_and_formatted_body_when_it_has_html() {
        use matrix_sdk::ruma::events::room::message::MessageType;
        let plain = content(&Outgoing { body: "hi".into(), html: None });
        assert!(matches!(&plain.msgtype, MessageType::Text(t) if t.body == "hi" && t.formatted.is_none()));
        let html = content(&Outgoing { body: "**hi**".into(), html: Some("<p><strong>hi</strong></p>".into()) });
        assert!(matches!(&html.msgtype, MessageType::Text(t) if t.body == "**hi**" && t.formatted.as_ref().is_some_and(|f| f.body == "<p><strong>hi</strong></p>")));
    }

    // spec: CHAT-528
    #[test]
    fn chat_528_the_event_carries_the_size_in_the_info_of_its_type() {
        let info = |mime: &str| match info_of(&mime.parse().unwrap(), 42) {
            AttachmentInfo::Image(i) => ("image", i.size),
            AttachmentInfo::Video(i) => ("video", i.size),
            AttachmentInfo::Audio(i) => ("audio", i.size),
            AttachmentInfo::File(i) => ("file", i.size),
            AttachmentInfo::Voice(_) => ("voice", None),
        };
        let size = Some(UInt::from(42u32));
        assert_eq!([info("image/png"), info("video/mp4"), info("audio/ogg"), info("text/markdown"), info("application/pdf")], [("image", size), ("video", size), ("audio", size), ("file", size), ("file", size)]);
    }

    // spec: CHAT-533, CHAT-503
    #[test]
    fn chat_533_an_edit_is_the_sdks_room_message_replacement_with_body_and_formatted_body() {
        use matrix_sdk::ruma::events::room::message::MessageType;
        let EditedContent::RoomMessage(plain) = replacement(&Outgoing { body: "new".into(), html: None }) else { panic!("a room message") };
        assert!(matches!(&plain.msgtype, MessageType::Text(t) if t.body == "new" && t.formatted.is_none()));
        let EditedContent::RoomMessage(html) = replacement(&Outgoing { body: "**new**".into(), html: Some("<p><strong>new</strong></p>".into()) }) else { panic!("a room message") };
        assert!(matches!(&html.msgtype, MessageType::Text(t) if t.body == "**new**" && t.formatted.as_ref().is_some_and(|f| f.body == "<p><strong>new</strong></p>")));
    }

    // spec: CHAT-534
    #[test]
    fn chat_534_a_deletion_is_the_sdks_redact_with_the_reason() {
        // the call is this module's alone, and carries the person's reason as it is
        let src = code(include_str!("chat_send.rs"));
        assert!(src.contains("timeline.redact(&item_id(item)?, reason)"), "the reason goes to the SDK as typed");
        assert!(src.contains("timeline.edit(&item_id(item)?, replacement(message))"));
        // an address that is no event is an error in words before any call
        assert_eq!(item_id("not an event").map(|_| ()), Err("This is not the address of a message.".to_string()));
        assert!(matches!(item_id("$abc:example.org"), Ok(TimelineEventItemId::EventId(e)) if e == "$abc:example.org"));
        // the runtime reaches both only through the commands of the window
        let rt = code(include_str!("chat_rt.rs"));
        assert!(!rt.contains("timeline.redact(") && !rt.contains("timeline.edit("), "chat_rt.rs does not write itself");
        assert!(rt.contains("ChatCommand::Delete") && rt.contains("chat_send::redact") && rt.contains("ChatCommand::Edit") && rt.contains("chat_send::edit"));
    }

    // spec: CHAT-533, CHAT-534
    #[test]
    fn chat_533_retry_and_discard_of_a_change_name_the_sdks_pending_edit_and_redaction() {
        // the edit of an item is the SDK's `SendTarget::Edit`, its deletion `SendTarget::Redaction`: the earliest pending request of that kind
        assert!(matches!(target(ChangeKind::Edit), SendTarget::Edit) && matches!(target(ChangeKind::Delete), SendTarget::Redaction));
        // both go through the timeline's own retry and abort (which unwedge and abort the request), and by the address of the message
        let src = code(include_str!("chat_send.rs"));
        assert!(src.contains("timeline.retry_send(&item_id(item)?, target(kind))") && src.contains("timeline.abort_send(&item_id(item)?, target(kind))"));
        // the runtime reaches them only through the commands of the window
        let rt = code(include_str!("chat_rt.rs"));
        assert!(!rt.contains("retry_send(") && !rt.contains("abort_send("), "chat_rt.rs does not write itself");
        assert!(rt.contains("ChatCommand::RetryChange") && rt.contains("chat_send::retry_change") && rt.contains("ChatCommand::DiscardChange") && rt.contains("chat_send::discard_change"));
        // the item carries the SDK's states of both (so a restart shows them too: the SDK rebuilds them from its stored queue)
        let sdk = code(include_str!("chat_sdk.rs"));
        assert!(sdk.contains("e.edit_send_state().map(raw_send)") && sdk.contains("e.redaction_send_state().map(raw_send)"));
    }

    // spec: CHAT-535, CHAT-503
    #[test]
    fn chat_535_a_reply_is_the_sdks_send_reply_with_body_and_formatted_body_and_an_address_that_is_no_event_is_refused() {
        use matrix_sdk::ruma::events::room::message::MessageType;
        let plain = without_relation(&Outgoing { body: "yes".into(), html: None });
        assert!(matches!(&plain.msgtype, MessageType::Text(t) if t.body == "yes" && t.formatted.is_none()));
        let html = without_relation(&Outgoing { body: "**yes**".into(), html: Some("<p><strong>yes</strong></p>".into()) });
        assert!(matches!(&html.msgtype, MessageType::Text(t) if t.formatted.as_ref().is_some_and(|f| f.body == "<p><strong>yes</strong></p>")));
        let src = code(include_str!("chat_send.rs"));
        assert!(src.contains("timeline.send_reply(without_relation(message), event)"), "the SDK makes the relation and the mention");
        // the runtime reaches it, and a message of a thread's box, only through the commands of the window
        let rt = code(include_str!("chat_rt.rs"));
        assert!(!rt.contains("send_reply(") && !rt.contains("timeline.send("), "chat_rt.rs does not write itself");
        assert!(rt.contains("ChatCommand::Reply") && rt.contains("chat_send::reply") && rt.contains("ChatCommand::SendThread"));
        // an address that is no event is refused before any call
        assert!(<&EventId>::try_from("not an event").is_err() && <&EventId>::try_from("$abc:example.org").is_ok());
    }

    // spec: CHAT-537
    #[test]
    fn chat_537_a_click_toggles_with_the_chips_own_key_and_a_failure_restores_the_chip() {
        let src = code(include_str!("chat_send.rs"));
        assert!(src.contains("timeline.toggle_reaction(&item_id(item)?, key)"), "the key goes to the SDK as it is");
        // the runtime reaches the call through the command, and tells a failure in words (the SDK has not changed the chip)
        let rt = code(include_str!("chat_rt.rs"));
        assert!(!rt.contains("toggle_reaction(") && rt.contains("ChatCommand::React") && rt.contains("chat_send::react"));
        assert!(rt.contains("ChatUpdate::Error(why)"), "a failure is told");
        assert_eq!(item_id("not an event").map(|_| ()), Err("This is not the address of a message.".to_string()));
    }

    // spec: CHAT-530, CHAT-174
    #[test]
    fn chat_530_each_mode_is_the_sdks_room_notification_mode() {
        assert_eq!(sdk_mode(NotifyMode::All), RoomNotificationMode::AllMessages);
        assert_eq!(sdk_mode(NotifyMode::Mentions), RoomNotificationMode::MentionsAndKeywordsOnly);
        assert_eq!(sdk_mode(NotifyMode::Mute), RoomNotificationMode::Mute);
        for mode in [NotifyMode::All, NotifyMode::Mentions, NotifyMode::Mute] {
            assert_eq!(notify_mode(sdk_mode(mode)), mode, "what is written is what is read back");
        }
    }

    // spec: CHAT-530, CHAT-501
    #[test]
    fn chat_530_the_call_is_this_modules_alone_and_the_runtime_reaches_it_through_the_command() {
        assert!(code(include_str!("chat_send.rs")).contains(".set_room_notification_mode("));
        let rt = code(include_str!("chat_rt.rs"));
        assert!(!rt.contains("set_room_notification_mode"), "chat_rt.rs does not write itself");
        assert!(rt.contains("ChatCommand::SetNotifyMode") && rt.contains("chat_send::set_notify_mode"), "the command is the way in");
    }

    // spec: CHAT-543, CHAT-501
    #[test]
    fn chat_543_the_call_is_this_modules_alone_and_the_runtime_reaches_it_through_the_command() {
        assert!(code(include_str!("chat_send.rs")).contains(".set_is_favourite(on, None)"), "no order of its own: the tag's order is kept as it is");
        let rt = code(include_str!("chat_rt.rs"));
        assert!(!rt.contains("set_is_favourite") && !rt.contains("set_tag("), "chat_rt.rs does not write itself");
        assert!(rt.contains("ChatCommand::SetFavourite") && rt.contains("chat_send::set_favourite"), "the command is the way in");
    }

    // spec: CHAT-543
    #[test]
    fn chat_543_an_address_that_is_no_room_or_not_this_accounts_is_an_error_in_words_before_any_call() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().expect("a runtime");
        let (bad, unknown) = rt.block_on(async {
            let client = Client::builder().homeserver_url("http://127.0.0.1:9").build().await.expect("a client without a session");
            (set_favourite(&client, "not a room", true).await.unwrap_err(), set_favourite(&client, "!nope:example.org", true).await.unwrap_err())
        });
        assert_eq!(bad, "This is not the address of a room.");
        assert_eq!(unknown, "This room is not known to this account.");
    }

    // spec: CHAT-530
    #[test]
    fn chat_530_an_address_that_is_no_room_is_an_error_in_words_before_any_call() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().expect("a runtime");
        let why = rt.block_on(async {
            let client = Client::builder().homeserver_url("http://127.0.0.1:9").build().await.expect("a client without a session");
            set_notify_mode(&client, "not a room", NotifyMode::Mute).await.unwrap_err()
        });
        assert_eq!(why, "This is not the address of a room.");
    }
}
