//! The one place that reads the SDK's timeline and room types (CHAT-150): they become the plain raw types of
//! `chat_map`, which decide what the window shows. Nothing here writes to a server: it only reads what the SDK
//! already holds, and what the sync delivered.

use super::chat_map::{RawAttachment, RawContent, RawEvent, RawFailure, RawItem, RawMembership, RawMessage, RawPerson, RawReply, RawRoom, RawSend, RawThread};
use crate::chat::notify::NotifyMode;
use crate::chat::{Encryption, MediaKey, MsgKind, Shield, UtdReason};
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::notification_settings::{NotificationSettings, RoomNotificationMode};
use matrix_sdk::ruma::events::room::message::MessageType;
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::ruma::{OwnedMxcUri, OwnedUserId, UserId};
use matrix_sdk::Room;
use matrix_sdk_ui::timeline::{
    EmbeddedEvent, EncryptedMessage, EventSendState, LatestEventValue, MembershipChange, MsgLikeContent, MsgLikeKind, Profile, RoomExt, TimelineDetails, TimelineEventShieldState, TimelineEventShieldStateCode, TimelineItem,
    TimelineItemContent, TimelineItemKind, VirtualTimelineItem,
};

/// The key of a media source (CHAT-107): the `mxc://` address of a plain file, the JSON of an encrypted file's
/// description (its address, key and hashes). `source_of` is the way back.
pub fn media_key(source: &MediaSource) -> MediaKey {
    match source {
        MediaSource::Plain(uri) => MediaKey(uri.to_string()),
        // the description of an encrypted file is the key of its decryption: it stays in memory and in the
        // messages' items, and is never printed (the items' `Debug` is not logged)
        MediaSource::Encrypted(_) => MediaKey(serde_json::to_string(source).unwrap_or_default()),
    }
}

/// The media source a key stands for.
pub fn source_of(key: &MediaKey) -> Result<MediaSource, String> {
    if key.0.starts_with('{') {
        serde_json::from_str::<MediaSource>(&key.0).map_err(|e| format!("The address of this file is damaged: {e}"))
    } else if key.0.starts_with("mxc://") {
        Ok(MediaSource::Plain(OwnedMxcUri::from(key.0.as_str())))
    } else {
        Err("This is not the address of a file on the server.".to_string())
    }
}

fn person(user: &UserId, profile: Option<&Profile>) -> RawPerson {
    RawPerson { user_id: user.to_string(), name: profile.and_then(|p| p.display_name.clone()), avatar: profile.and_then(|p| p.avatar_url.as_ref()).map(ToString::to_string) }
}

fn ready<T>(details: &TimelineDetails<T>) -> Option<&T> {
    match details {
        TimelineDetails::Ready(v) => Some(v),
        _ => None,
    }
}

fn millis(ts: matrix_sdk::ruma::MilliSecondsSinceUnixEpoch) -> i64 {
    i64::try_from(u64::from(ts.0)).unwrap_or(i64::MAX)
}

/// The text of a quoted or summarised message, when it has one.
fn text_of(content: &TimelineItemContent) -> Option<String> {
    match content {
        TimelineItemContent::MsgLike(MsgLikeContent { kind: MsgLikeKind::Message(m), .. }) => Some(super::chat_map::preview(m.body())),
        _ => None,
    }
}

fn embedded(e: &EmbeddedEvent) -> (String, Option<String>) {
    let name = RawPerson { user_id: e.sender.to_string(), name: ready(&e.sender_profile).and_then(|p| p.display_name.clone()), avatar: None }.shown();
    (name, text_of(&e.content))
}

fn attachment(name: &str, mime: Option<&String>, size: Option<u64>, source: &MediaSource, thumbnail: Option<&MediaSource>, width: Option<u64>, height: Option<u64>) -> RawAttachment {
    RawAttachment {
        name: name.to_string(),
        mime: mime.cloned().unwrap_or_default(),
        size: size.unwrap_or(0),
        source: media_key(source),
        thumbnail: thumbnail.map(media_key),
        width: width.and_then(|w| u32::try_from(w).ok()).unwrap_or(0),
        height: height.and_then(|h| u32::try_from(h).ok()).unwrap_or(0),
    }
}

fn caption_or_name<'a>(caption: Option<&'a str>, name: &'a str) -> String {
    caption.filter(|c| !c.trim().is_empty()).unwrap_or(name).to_string()
}

fn html(formatted: Option<&matrix_sdk::ruma::events::room::message::FormattedBody>) -> Option<String> {
    use matrix_sdk::ruma::events::room::message::MessageFormat;
    formatted.filter(|f| f.format == MessageFormat::Html).map(|f| f.body.clone())
}

pub fn message(msgtype: &MessageType, edited: bool) -> RawMessage {
    let plain = |kind: MsgKind, body: &str, formatted| RawMessage { kind, body: body.to_string(), html: html(formatted), edited, attachment: None };
    match msgtype {
        MessageType::Text(t) => plain(MsgKind::Text, &t.body, t.formatted.as_ref()),
        MessageType::Emote(t) => plain(MsgKind::Emote, &t.body, t.formatted.as_ref()),
        MessageType::Notice(t) => plain(MsgKind::Notice, &t.body, t.formatted.as_ref()),
        MessageType::ServerNotice(t) => plain(MsgKind::Notice, &t.body, None),
        MessageType::Image(i) => {
            let info = i.info.as_deref();
            RawMessage {
                kind: MsgKind::Image,
                body: caption_or_name(i.caption(), i.filename()),
                html: html(i.formatted_caption()),
                edited,
                attachment: Some(attachment(
                    i.filename(),
                    info.and_then(|i| i.mimetype.as_ref()),
                    info.and_then(|i| i.size).map(u64::from),
                    &i.source,
                    info.and_then(|i| i.thumbnail_source.as_ref()),
                    info.and_then(|i| i.width).map(u64::from),
                    info.and_then(|i| i.height).map(u64::from),
                )),
            }
        }
        MessageType::File(f) => {
            let info = f.info.as_deref();
            RawMessage {
                kind: MsgKind::File,
                body: caption_or_name(f.caption(), f.filename()),
                html: html(f.formatted_caption()),
                edited,
                attachment: Some(attachment(f.filename(), info.and_then(|i| i.mimetype.as_ref()), info.and_then(|i| i.size).map(u64::from), &f.source, info.and_then(|i| i.thumbnail_source.as_ref()), None, None)),
            }
        }
        MessageType::Video(v) => {
            let info = v.info.as_deref();
            RawMessage {
                kind: MsgKind::File,
                body: caption_or_name(v.caption(), v.filename()),
                html: html(v.formatted_caption()),
                edited,
                attachment: Some(attachment(v.filename(), info.and_then(|i| i.mimetype.as_ref()), info.and_then(|i| i.size).map(u64::from), &v.source, info.and_then(|i| i.thumbnail_source.as_ref()), None, None)),
            }
        }
        MessageType::Audio(a) => {
            let info = a.info.as_deref();
            RawMessage {
                kind: MsgKind::File,
                body: caption_or_name(a.caption(), a.filename()),
                html: html(a.formatted_caption()),
                edited,
                attachment: Some(attachment(a.filename(), info.and_then(|i| i.mimetype.as_ref()), info.and_then(|i| i.size).map(u64::from), &a.source, None, None, None)),
            }
        }
        other => plain(MsgKind::Text, other.body(), None),
    }
}

fn membership(change: Option<MembershipChange>) -> RawMembership {
    match change {
        Some(MembershipChange::Joined) => RawMembership::Joined,
        Some(MembershipChange::Left) => RawMembership::Left,
        Some(MembershipChange::Invited) => RawMembership::Invited,
        Some(MembershipChange::InvitationAccepted) => RawMembership::InvitationAccepted,
        Some(MembershipChange::InvitationRejected) => RawMembership::InvitationRejected,
        Some(MembershipChange::InvitationRevoked) => RawMembership::InvitationRevoked,
        Some(MembershipChange::Kicked | MembershipChange::KickedAndBanned) => RawMembership::Kicked,
        Some(MembershipChange::Banned) => RawMembership::Banned,
        Some(MembershipChange::Unbanned) => RawMembership::Unbanned,
        Some(MembershipChange::Knocked) => RawMembership::Knocked,
        _ => RawMembership::Other,
    }
}

fn content(content: &TimelineItemContent) -> RawContent {
    match content {
        TimelineItemContent::MsgLike(m) => match &m.kind {
            MsgLikeKind::Message(msg) => RawContent::Message(message(msg.msgtype(), msg.is_edited())),
            MsgLikeKind::Redacted => RawContent::Redacted,
            MsgLikeKind::UnableToDecrypt(enc) => RawContent::Undecryptable(match enc {
                EncryptedMessage::MegolmV1AesSha2 { cause, .. } => super::chat_map::utd_reason(*cause),
                _ => UtdReason::Unknown,
            }),
            MsgLikeKind::Sticker(s) => RawContent::Message(RawMessage { kind: MsgKind::Text, body: format!("[Sticker] {}", s.content().body), html: None, edited: false, attachment: None }),
            MsgLikeKind::Poll(_) | MsgLikeKind::Other(_) | MsgLikeKind::LiveLocation(_) => {
                RawContent::Message(RawMessage { kind: MsgKind::Notice, body: "This kind of message is not shown yet.".into(), html: None, edited: false, attachment: None })
            }
        },
        TimelineItemContent::MembershipChange(m) => {
            let person = RawPerson { user_id: m.user_id().to_string(), name: m.display_name(), avatar: None };
            RawContent::Membership(person, membership(m.change()))
        }
        _ => RawContent::Hidden,
    }
}

/// The SDK's shield of an event as the window's (SEC-052): the lax reading that Element shows (a grey shield for a
/// sender that is not verified, a red one for a device that is unknown or does not match, red for a message that
/// was not encrypted in an encrypted room).
fn shield_of(s: TimelineEventShieldState) -> Shield {
    match s {
        TimelineEventShieldState::None => Shield::Sound,
        TimelineEventShieldState::Grey { .. } => Shield::Unverified,
        TimelineEventShieldState::Red { code: TimelineEventShieldStateCode::SentInClear } => Shield::InTheClear,
        TimelineEventShieldState::Red { .. } => Shield::Suspect,
    }
}

/// The shield of an event that was fetched by its id (SEC-052): the same reading, from what the SDK keeps of how the
/// event arrived. In an encrypted room an event without that was not encrypted.
fn fetched_shield(ev: &TimelineEvent, room_encrypted: bool) -> Shield {
    if !room_encrypted {
        return Shield::Sound;
    }
    match ev.encryption_info() {
        None => Shield::InTheClear,
        Some(info) => shield_of(TimelineEventShieldState::from(info.verification_state.to_shield_state_lax())),
    }
}

/// What the SDK's send queue says of a local echo (CHAT-510).
fn raw_send(state: &EventSendState) -> RawSend {
    match state {
        // a media upload of the send queue reports its progress in the echo (CHAT-528)
        EventSendState::NotSentYet { progress: Some(p) } if p.progress.total > 0 => RawSend::Uploading(super::chat_map::percent(p.progress.current, p.progress.total)),
        EventSendState::NotSentYet { .. } => RawSend::NotSentYet,
        EventSendState::SendingFailed { error, is_recoverable } => RawSend::Failed { recoverable: *is_recoverable, failure: failure(error) },
        EventSendState::Sent { .. } => RawSend::Sent,
    }
}

/// Why the queue could not send (CHAT-510, CHAT-516): the SDK's own reading of the error, as the queue stores it.
fn failure(error: &matrix_sdk::Error) -> RawFailure {
    use matrix_sdk::ruma::api::error::ErrorKind;
    use matrix_sdk::QueueWedgeError as Wedge;
    let users = |ids: Vec<&OwnedUserId>| ids.into_iter().map(ToString::to_string).collect::<Vec<_>>();
    match Wedge::from(error) {
        Wedge::InsecureDevices { user_device_map } => RawFailure::InsecureDevices(users(user_device_map.keys().collect())),
        Wedge::IdentityViolations { users: ids } => RawFailure::IdentityChanged(users(ids.iter().collect())),
        Wedge::CrossVerificationRequired => RawFailure::OwnVerification,
        Wedge::ExpiredAccessToken => RawFailure::SessionEnded,
        Wedge::MissingMediaContent => RawFailure::Other("the file is not there any more".into()),
        Wedge::InvalidMimeType { mime_type } => RawFailure::Other(format!("the type {mime_type} of the file is not valid")),
        Wedge::GenericApiError { msg } => match error.client_api_error_kind() {
            Some(ErrorKind::LimitExceeded(_)) => RawFailure::RateLimited,
            Some(ErrorKind::Forbidden) => RawFailure::Forbidden,
            Some(ErrorKind::TooLarge) => RawFailure::TooLarge,
            Some(ErrorKind::NotFound) => RawFailure::RoomGone,
            _ if matches!(error, matrix_sdk::Error::Http(h) if matches!(&**h, matrix_sdk::HttpError::Reqwest(r) if r.is_connect() || r.is_timeout())) => RawFailure::Offline,
            _ => RawFailure::Other(msg),
        },
    }
}

/// Whether a room is encrypted, as far as the SDK knows (CHAT-514).
pub fn encryption_of(state: matrix_sdk::EncryptionState) -> Encryption {
    if state.is_encrypted() {
        Encryption::Encrypted
    } else if matches!(state, matrix_sdk::EncryptionState::NotEncrypted) {
        Encryption::Plain
    } else {
        Encryption::Unknown
    }
}

/// Whether a timeline has the event of this id as an item, and if so whether it is the account's own (CHAT-533, CHAT-534: an
/// item is changed in the timeline that holds it; the replies of a thread are hidden in the room's own).
pub async fn find_own(timeline: &matrix_sdk_ui::Timeline, event_id: &str) -> Option<bool> {
    timeline.items().await.iter().filter_map(|i| i.as_event()).find(|e| e.event_id().is_some_and(|id| id == event_id)).map(|e| e.is_own())
}

/// One item of the timeline.
pub fn item(item: &TimelineItem) -> RawItem {
    match item.kind() {
        TimelineItemKind::Virtual(VirtualTimelineItem::DateDivider(ts)) => RawItem::DayDivider(millis(*ts)),
        TimelineItemKind::Virtual(_) => RawItem::Hidden,
        TimelineItemKind::Event(e) => {
            let profile = ready(e.sender_profile());
            let msglike = e.content().as_msglike();
            let reactions = e.reactions().iter().map(|(key, by)| (key.clone(), by.keys().map(|u| person(u, None)).collect())).collect();
            RawItem::Event(Box::new(RawEvent {
                // a local echo has no event ID yet; nothing is sent, so the unique ID of the item stands in
                event_id: e.event_id().map(ToString::to_string).unwrap_or_else(|| item.unique_id().0.clone()),
                sender: person(e.sender(), profile),
                ts_ms: millis(e.timestamp()),
                content: content(e.content()),
                reactions,
                in_reply_to: msglike.and_then(|m| m.in_reply_to.as_ref()).map(|r| {
                    let (sender, preview) = ready(&r.event).map(|e| embedded(e)).unwrap_or_default();
                    RawReply { event_id: r.event_id.to_string(), sender, preview }
                }),
                shield: shield_of(e.get_shield(false)),
                thread_root: msglike.and_then(|m| m.thread_root.as_ref()).map(ToString::to_string),
                thread: msglike.and_then(|m| m.thread_summary.as_ref()).map(|t| {
                    let (latest_sender, latest_preview) = ready(&t.latest_event).map(|e| embedded(e)).unwrap_or_default();
                    RawThread { replies: t.num_replies, latest_sender, latest_preview: latest_preview.unwrap_or_default() }
                }),
                send: e.send_state().map(raw_send),
                edit_send: e.edit_send_state().map(raw_send),
                redaction_send: e.redaction_send_state().map(raw_send),
            }))
        }
    }
}

/// What an event fetched by its id says now, for the archive (CHAT-438): who sent it and when, and what it is.
#[derive(Debug)]
pub struct Fetched {
    pub sender: OwnedUserId,
    pub ts_ms: i64,
    pub what: What,
    /// how far the event can be trusted to be from its sender (SEC-052)
    pub shield: Shield,
}

/// What a fetched event is.
#[derive(Debug)]
pub enum What {
    /// a message: its type as the timeline would show it, and whether an edit was applied
    Message(MessageType, bool),
    Redacted,
    /// still encrypted: the keys are missing
    Unreadable,
    /// an event the archive does not follow (a sticker, a poll, a state event)
    Other,
}

/// What a fetched event is, read the way the timeline reads it (CHAT-438): a message has its HTML cleaned and the
/// fallback of a reply taken out, as the timeline does, so that the same message gives the same block in the note.
pub fn fetched(ev: &TimelineEvent, room_encrypted: bool) -> Option<Fetched> {
    use matrix_sdk::ruma::events::room::message::Relation;
    use matrix_sdk::ruma::events::{AnySyncMessageLikeEvent as Any, AnySyncTimelineEvent, SyncMessageLikeEvent as Sync};
    use matrix_sdk::ruma::html::{HtmlSanitizerMode, RemoveReplyFallback};
    let AnySyncTimelineEvent::MessageLike(m) = ev.raw().deserialize().ok()? else { return None };
    let (sender, ts_ms) = (m.sender().to_owned(), millis(m.origin_server_ts()));
    let what = match m {
        Any::RoomMessage(Sync::Original(o)) => {
            let replying = match &o.content.relates_to {
                Some(Relation::Reply { .. }) => true,
                Some(Relation::Thread(t)) => t.in_reply_to.is_some() && !t.is_falling_back,
                _ => false,
            };
            let mut msgtype = o.content.msgtype;
            msgtype.sanitize(HtmlSanitizerMode::Compat, if replying { RemoveReplyFallback::Yes } else { RemoveReplyFallback::No });
            What::Message(msgtype, false)
        }
        Any::RoomMessage(Sync::Redacted(_)) | Any::RoomEncrypted(Sync::Redacted(_)) => What::Redacted,
        Any::RoomEncrypted(Sync::Original(_)) => What::Unreadable,
        _ => What::Other,
    };
    Some(Fetched { sender, ts_ms, what, shield: fetched_shield(ev, room_encrypted) })
}

/// Apply the latest edit among the events that replace a message (the newest one its sender made). False when the
/// answer cannot be trusted: a replacement that cannot be read could be newer than the ones that can, and the message
/// would be put back to an older text.
pub fn apply_edit(f: &mut Fetched, replacements: &[TimelineEvent]) -> bool {
    use matrix_sdk::ruma::events::room::message::Relation;
    use matrix_sdk::ruma::events::{AnySyncMessageLikeEvent as Any, AnySyncTimelineEvent, SyncMessageLikeEvent as Sync};
    use matrix_sdk::ruma::html::{HtmlSanitizerMode, RemoveReplyFallback};
    let What::Message(msgtype, edited) = &mut f.what else { return true };
    let mut newest: Option<(i64, MessageType)> = None;
    for ev in replacements {
        match ev.raw().deserialize() {
            Ok(AnySyncTimelineEvent::MessageLike(Any::RoomMessage(Sync::Original(e)))) => {
                if e.sender != f.sender {
                    continue;
                }
                let ts = millis(e.origin_server_ts);
                if let Some(Relation::Replacement(r)) = e.content.relates_to {
                    if newest.as_ref().is_none_or(|(t, _)| ts >= *t) {
                        let mut t = r.new_content.msgtype;
                        t.sanitize(HtmlSanitizerMode::Compat, RemoveReplyFallback::No);
                        newest = Some((ts, t));
                    }
                }
            }
            Ok(AnySyncTimelineEvent::MessageLike(Any::RoomMessage(Sync::Redacted(_)))) => {}
            _ => return false,
        }
    }
    if let Some((_, t)) = newest {
        *msgtype = t;
        *edited = true;
    }
    true
}

/// Does the event carry a mark that it was edited or deleted since it was sent: the edit the server bundled with it, or
/// the redaction (CHAT-441)?
pub fn changed_since_sent(ev: &TimelineEvent) -> bool {
    let Ok(Some(unsigned)) = ev.raw().get_field::<serde_json::Value>("unsigned") else { return false };
    unsigned.get("redacted_because").is_some() || unsigned.pointer("/m.relations/m.replace").is_some()
}

/// The SDK's notification mode of a room as the chat's (CHAT-170).
pub fn notify_mode(mode: RoomNotificationMode) -> NotifyMode {
    match mode {
        RoomNotificationMode::AllMessages => NotifyMode::All,
        RoomNotificationMode::MentionsAndKeywordsOnly => NotifyMode::Mentions,
        RoomNotificationMode::Mute => NotifyMode::Mute,
    }
}

/// What the account's push rules say about a room (CHAT-170): the rule the person made for this room (in Element:
/// the room's "Notifications"), else the default of the kind of room (encrypted or not, one to one or a group),
/// as Element does. Only reads what the SDK holds.
async fn room_mode(room: &Room, settings: &NotificationSettings) -> NotifyMode {
    if let Some(mode) = settings.get_user_defined_room_notification_mode(room.room_id()).await {
        return notify_mode(mode);
    }
    let encrypted = room.encryption_state().is_encrypted();
    notify_mode(settings.get_default_room_notification_mode(encrypted.into(), (room.active_members_count() == 2).into()).await)
}

/// What the SDK knows of a room, for the room list. `children` is not here (the space service knows).
pub async fn room(room: &Room, settings: &NotificationSettings) -> RawRoom {
    let name = match room.display_name().await {
        Ok(n) => n.to_string(),
        Err(_) => room.cached_display_name().map(|n| n.to_string()).unwrap_or_default(),
    };
    RawRoom {
        id: room.room_id().to_string(),
        name,
        topic: room.topic(),
        is_space: room.is_space(),
        is_direct: room.is_direct().await.unwrap_or(false),
        unread: room.num_unread_messages(),
        mentions: room.num_unread_mentions(),
        notify: room_mode(room, settings).await,
        favourite: room.is_favourite(),
        encrypted: encryption_of(room.encryption_state()),
        members: room.joined_members_count(),
        last_ms: room.latest_event_timestamp().map(millis),
        avatar: room.avatar_url().map(|u| u.to_string()),
        last_message: last_message(room).await,
    }
}

/// The preview of the room's latest event: its text, "Encrypted message" while it cannot be read (CHAT-320).
async fn last_message(room: &Room) -> String {
    let value = RoomExt::latest_event(room).await;
    match value {
        LatestEventValue::Remote { content: c, .. } | LatestEventValue::Local { content: c, .. } => super::chat_map::latest_preview(&content(&c)),
        LatestEventValue::None | LatestEventValue::RemoteInvite { .. } => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-107, CHAT-150, CHAT-155
    #[test]
    fn a_plain_files_key_is_its_address_and_an_encrypted_ones_is_its_description_and_both_come_back() {
        let plain = MediaSource::Plain(OwnedMxcUri::from("mxc://x.org/abc"));
        let key = media_key(&plain);
        assert_eq!(key.0, "mxc://x.org/abc");
        assert!(matches!(source_of(&key), Ok(MediaSource::Plain(u)) if u.as_str() == "mxc://x.org/abc"));
        let sample = r#"{"file":{"url":"mxc://x.org/enc","key":{"kty":"oct","key_ops":["encrypt","decrypt"],"alg":"A256CTR","k":"ZmFrZWtleWZha2VrZXlmYWtla2V5ZmFrZWtleWZha2U","ext":true},"iv":"AAAAAAAAAAAAAAAAAAAAAA","hashes":{"sha256":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"},"v":"v2"}}"#;
        let encrypted: MediaSource = serde_json::from_str(sample).expect("a description of an encrypted file");
        let key = media_key(&encrypted);
        assert!(key.0.starts_with('{') && key.0.contains("mxc://x.org/enc"));
        assert!(matches!(source_of(&key), Ok(MediaSource::Encrypted(f)) if f.url.as_str() == "mxc://x.org/enc"));
    }

    // spec: DEV-061
    #[test]
    fn dev_061_an_event_from_a_server_with_hostile_nested_json_is_read_without_overflowing_the_stack() {
        crate::limits::hostile_json_in_child("matrix::chat_sdk::tests::dev_061_an_event_from_a_server_with_hostile_nested_json_is_read_without_overflowing_the_stack", |payload| {
            // The hostile text is the event's `unsigned` field, which `changed_since_sent` reads as a `Value`.
            let raw = format!(r#"{{"type":"m.room.message","event_id":"$e:x.org","sender":"@a:x.org","origin_server_ts":1,"content":{{}},"unsigned":{payload}}}"#);
            // serde_json 1.0.157 already refuses the text here; 1.0.154 took it and overflowed the stack on the way.
            let Ok(raw) = matrix_sdk::ruma::serde::Raw::from_json_string(raw) else { return };
            let ev = TimelineEvent::from_plaintext(raw);
            let _ = changed_since_sent(&ev);
            let _ = fetched(&ev, false);
        });
    }

    // spec: CHAT-170
    #[test]
    fn the_sdks_notification_modes_are_the_chats() {
        assert_eq!(notify_mode(RoomNotificationMode::AllMessages), NotifyMode::All);
        assert_eq!(notify_mode(RoomNotificationMode::MentionsAndKeywordsOnly), NotifyMode::Mentions);
        assert_eq!(notify_mode(RoomNotificationMode::Mute), NotifyMode::Mute);
    }

    // spec: CHAT-107, CHAT-155
    #[test]
    fn a_key_that_is_no_address_is_refused_in_words() {
        assert!(source_of(&MediaKey("https://evil.example/x".into())).unwrap_err().contains("not the address of a file"));
        assert!(source_of(&MediaKey("{\"nope\":1}".into())).unwrap_err().contains("damaged"));
        assert!(source_of(&MediaKey(String::new())).is_err());
    }
}
