//! What the SDK shows, as the chat model (CHAT-150, #761): the conversion of rooms, timeline items and the diffs of a
//! timeline onto `chat::{RoomSummary, TimelineItem, TimelineDiff}`.
//!
//! Nothing here needs a server: `chat_sdk` reads the SDK's types into the small plain "raw" types of this file (the
//! one place that touches the SDK's item types), and everything that decides something, in the order of things
//! here, is a function of those: which items are shown, how an SDK `VectorDiff` (whose positions count items that are
//! not shown, like the read marker) becomes diffs by position of the shown ones, how a reason a message cannot be read
//! is worded, what a membership line says. So the tests build raw items and SDK diffs by hand.

use crate::chat::notify::NotifyMode;
use crate::chat::{Attachment, Change, ChangeKind, Content, Encryption, EventItem, MediaKey, Message, MsgKind, Reaction, ReplyTo, RoomKind, RoomSummary, SendState, Sender, Shield, ThreadSummary, TimelineDiff, TimelineItem, UtdReason};
use matrix_sdk_base::crypto::types::events::UtdCause;
use matrix_sdk_ui::eyeball_im::VectorDiff;

/// Who sent something: the user ID, and what the room calls them if it is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawPerson {
    pub user_id: String,
    pub name: Option<String>,
    /// the `mxc://` address of the avatar
    pub avatar: Option<String>,
}

impl RawPerson {
    /// What the window shows: the name, else the part of the user ID before the colon (`@ada:x.org` → `ada`).
    pub fn shown(&self) -> String {
        // no line breaks, zero-width or direction-changing characters in a name (SEC-042)
        let name = self.name.as_deref().map(crate::remote_text::plain_name).filter(|n| !n.is_empty());
        name.unwrap_or_else(|| self.user_id.trim_start_matches('@').split(':').next().unwrap_or_default().to_string())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawAttachment {
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub source: MediaKey,
    pub thumbnail: Option<MediaKey>,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawMessage {
    pub kind: MsgKind,
    pub body: String,
    /// the HTML of a formatted message
    pub html: Option<String>,
    pub edited: bool,
    pub attachment: Option<RawAttachment>,
}

/// What a person's membership did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawMembership {
    Joined,
    Left,
    Invited,
    InvitationAccepted,
    InvitationRejected,
    InvitationRevoked,
    Kicked,
    Banned,
    Unbanned,
    Knocked,
    /// nothing worth a line (a change that does not change who is in the room)
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RawContent {
    Message(RawMessage),
    Redacted,
    Undecryptable(UtdReason),
    Membership(RawPerson, RawMembership),
    /// not shown (a profile change, a state the window has no line for)
    Hidden,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawReply {
    pub event_id: String,
    pub sender: String,
    pub preview: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawThread {
    pub replies: u32,
    pub latest_sender: String,
    pub latest_preview: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawEvent {
    pub event_id: String,
    pub sender: RawPerson,
    /// milliseconds since 1970
    pub ts_ms: i64,
    pub content: RawContent,
    /// by key, with who reacted
    pub reactions: Vec<(String, Vec<RawPerson>)>,
    pub in_reply_to: Option<RawReply>,
    pub thread_root: Option<String>,
    pub thread: Option<RawThread>,
    /// the SDK's shield of the event (SEC-052)
    pub shield: Shield,
    /// the SDK's send state when the item is a local echo (CHAT-510)
    pub send: Option<RawSend>,
    /// the SDK's send state of the account's own pending edit of the event (`edit_send_state`, #863)
    pub edit_send: Option<RawSend>,
    /// the SDK's send state of the account's own pending redaction of the event (`redaction_send_state`, #863)
    pub redaction_send: Option<RawSend>,
}

/// What the SDK says of a local echo (`EventSendState`), without its types (CHAT-510).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RawSend {
    NotSentYet,
    /// a file that is uploading: how much of it has gone, in percent (CHAT-528)
    Uploading(u8),
    /// the queue gave up for now; `recoverable`: it sends by itself when the connection (or the account) is back
    Failed {
        recoverable: bool,
        failure: RawFailure,
    },
    /// the server has it: the remote echo replaces the local one
    Sent,
}

/// Why the queue could not send (CHAT-510, CHAT-516), sorted by the SDK's reading of the error (`chat_sdk::failure`).
/// The words are [`failure_words`]; none holds the message's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RawFailure {
    /// the server could not be reached
    Offline,
    RateLimited,
    /// the person may not write in this room
    Forbidden,
    RoomGone,
    TooLarge,
    /// people that the person verified have a device that is not signed (the default strategy refuses, CHAT-516)
    InsecureDevices(Vec<String>),
    /// people that the person verified have a new identity
    IdentityChanged(Vec<String>),
    /// this device cannot send until it is verified (CHAT-515)
    OwnVerification,
    /// the server rejected the sign-in
    SessionEnded,
    /// the SDK's text
    Other(String),
}

/// The failure of a send in words for the person (CHAT-510); the message's text is not in it.
pub fn failure_words(failure: &RawFailure) -> String {
    let names = |users: &[String]| users.join(", ");
    match failure {
        RawFailure::Offline => "The server could not be reached.".into(),
        RawFailure::RateLimited => "The server is limiting how fast you can send. Try again in a moment.".into(),
        RawFailure::Forbidden => "You may not write in this room.".into(),
        RawFailure::RoomGone => "The room is gone.".into(),
        RawFailure::TooLarge => "The message is too large for the server.".into(),
        RawFailure::InsecureDevices(users) => format!("{} has a device that is not signed by them, and you verified them. Withdraw your verification of them, then try again.", names(users)),
        RawFailure::IdentityChanged(users) => format!("{} has changed their identity, and you had verified them. Withdraw your verification of them or pin their new identity, then try again.", names(users)),
        RawFailure::OwnVerification => "This device cannot send until it is verified. Verify it in Settings → Matrix, then try again.".into(),
        RawFailure::SessionEnded => "The server ended this sign-in. Sign in again.".into(),
        RawFailure::Other(text) => format!("Something else went wrong: {text}"),
    }
}

/// How far an upload is, in percent, from the SDK's abstract progress (CHAT-528): never over 100, and 0 for a total of 0.
pub fn percent(current: usize, total: usize) -> u8 {
    (current.min(total) * 100).checked_div(total).unwrap_or(0) as u8
}

/// The state a local echo is shown in (CHAT-510): `None` for an event the server has (a `Sent` echo is the event, and
/// the remote echo replaces it).
/// The people the dialog of CHAT-516 may offer are the failure's users without the sender (`own`): withdrawing the
/// verification of oneself, or pinning one's own identity, is not what the row offers; the sender's own unsigned device
/// is a different case (verify this device, CHAT-515).
pub fn send_state(raw: RawSend, own: &str) -> Option<SendState> {
    match raw {
        RawSend::Sent => None,
        RawSend::NotSentYet => Some(SendState::Sending),
        RawSend::Uploading(percent) => Some(SendState::Uploading { percent }),
        RawSend::Failed { recoverable: true, .. } => Some(SendState::Waiting),
        RawSend::Failed { recoverable: false, failure } => {
            let others = |users: &[String]| users.iter().filter(|u| *u != own).cloned().collect::<Vec<_>>();
            // the words name the other people; a list of only the sender keeps its own words and offers nobody
            let (failure, identities) = match failure {
                RawFailure::InsecureDevices(users) => match others(&users) {
                    o if o.is_empty() => (RawFailure::InsecureDevices(users), o),
                    o => (RawFailure::InsecureDevices(o.clone()), o),
                },
                RawFailure::IdentityChanged(users) => match others(&users) {
                    o if o.is_empty() => (RawFailure::IdentityChanged(users), o),
                    o => (RawFailure::IdentityChanged(o.clone()), o),
                },
                other => (other, Vec::new()),
            };
            Some(SendState::Failed { why: failure_words(&failure), identities })
        }
    }
}

/// The pending edit or deletion of an own message that the server has (#863, CHAT-533, CHAT-534): the deletion wins when both
/// are on their way (the item is shown as deleted then). `None` when nothing is pending or the server has the change (`Sent`).
/// A failure is worded as a new message's is (CHAT-510); an upload cannot be the state of a change.
pub fn change_of(edit: Option<RawSend>, redaction: Option<RawSend>, own: &str) -> Option<Change> {
    let state = |raw: Option<RawSend>, kind: ChangeKind| raw.and_then(|r| send_state(r, own)).map(|state| Change { kind, state });
    state(redaction, ChangeKind::Delete).or_else(|| state(edit, ChangeKind::Edit))
}

/// One item of an SDK timeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RawItem {
    Event(Box<RawEvent>),
    /// a divider before a day: milliseconds since 1970 of a moment of that day
    DayDivider(i64),
    /// the read marker and the start of the timeline: not shown
    Hidden,
}

/// What the conversion needs to know about the timeline.
pub struct Ctx<'a> {
    pub room_id: &'a str,
    /// the account's user ID: its reactions and messages are its own
    pub own_user: &'a str,
}

/// The first line of a text, short enough for a quote or a preview.
pub fn preview(text: &str) -> String {
    const MAX: usize = 120;
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    if line.chars().count() <= MAX {
        return line.to_string();
    }
    let cut: String = line.chars().take(MAX).collect();
    format!("{}…", cut.trim_end())
}

/// Why a message cannot be read, as the window says it (CHAT-310).
pub fn utd_reason(cause: UtdCause) -> UtdReason {
    match cause {
        UtdCause::HistoricalMessageAndDeviceIsUnverified => UtdReason::Historical,
        UtdCause::HistoricalMessageAndBackupIsDisabled => UtdReason::NoBackup,
        UtdCause::SentBeforeWeJoined => UtdReason::SentBeforeJoin,
        UtdCause::VerificationViolation | UtdCause::UnsignedDevice | UtdCause::UnknownDevice => UtdReason::UnverifiedSender,
        UtdCause::WithheldForUnverifiedOrInsecureDevice => UtdReason::WithheldUnverified,
        UtdCause::WithheldBySender => UtdReason::Withheld,
        // the SDK has no better guess: the key has not come yet, and it keeps asking
        UtdCause::Unknown => UtdReason::MissingKeys,
        UtdCause::Malformed => UtdReason::Unknown,
    }
}

/// What the room list shows of a room's latest event (CHAT-320): the first line of a message, "Encrypted message"
/// while it cannot be read, "Message deleted", and nothing for what has no line.
pub fn latest_preview(content: &RawContent) -> String {
    match content {
        RawContent::Message(m) => match &m.attachment {
            Some(a) if m.body.is_empty() => a.name.clone(),
            _ => preview(&m.body),
        },
        RawContent::Undecryptable(_) => "Encrypted message".to_string(),
        RawContent::Redacted => "Message deleted".to_string(),
        RawContent::Membership(..) | RawContent::Hidden => String::new(),
    }
}

/// The line of a membership change ("Ben joined"); None when it says nothing.
pub fn membership_line(who: &str, change: RawMembership) -> Option<String> {
    Some(match change {
        RawMembership::Joined => format!("{who} joined"),
        RawMembership::Left => format!("{who} left"),
        RawMembership::Invited => format!("{who} was invited"),
        RawMembership::InvitationAccepted => format!("{who} accepted the invitation"),
        RawMembership::InvitationRejected => format!("{who} declined the invitation"),
        RawMembership::InvitationRevoked => format!("The invitation of {who} was withdrawn"),
        RawMembership::Kicked => format!("{who} was removed from the room"),
        RawMembership::Banned => format!("{who} was banned"),
        RawMembership::Unbanned => format!("{who} was unbanned"),
        RawMembership::Knocked => format!("{who} asked to join"),
        RawMembership::Other => return None,
    })
}

fn message(raw: RawMessage) -> Message {
    Message {
        kind: raw.kind,
        body: raw.body,
        formatted: raw.html,
        edited: raw.edited,
        attachment: raw.attachment.map(|a| Attachment { name: a.name, mime: a.mime, size: a.size, source: a.source, thumbnail: a.thumbnail, width: a.width, height: a.height }),
    }
}

/// The item of an SDK item, or None when the window shows nothing for it.
pub fn item(raw: RawItem, ctx: &Ctx<'_>) -> Option<TimelineItem> {
    match raw {
        RawItem::Hidden => None,
        RawItem::DayDivider(ms) => Some(TimelineItem::DayDivider(ms.div_euclid(1000))),
        RawItem::Event(e) => event(*e, ctx).map(|e| TimelineItem::Event(Box::new(e))),
    }
}

fn event(raw: RawEvent, ctx: &Ctx<'_>) -> Option<EventItem> {
    let content = match raw.content {
        RawContent::Hidden => return None,
        RawContent::Message(m) => Content::Message(message(m)),
        RawContent::Redacted => Content::Redacted,
        RawContent::Undecryptable(r) => Content::Undecryptable(r),
        RawContent::Membership(who, change) => Content::State(membership_line(&who.shown(), change)?),
    };
    let reactions = raw.reactions.into_iter().map(|(key, senders)| Reaction { key, own: senders.iter().any(|s| s.user_id == ctx.own_user), senders: senders.iter().map(RawPerson::shown).collect() }).collect();
    Some(EventItem {
        event_id: raw.event_id,
        room_id: ctx.room_id.to_string(),
        own: raw.sender.user_id == ctx.own_user,
        sender: Sender { user_id: raw.sender.user_id.clone(), name: raw.sender.shown(), avatar: raw.sender.avatar.map(MediaKey) },
        ts: raw.ts_ms.div_euclid(1000),
        content,
        reactions,
        in_reply_to: raw.in_reply_to.map(|r| ReplyTo { event_id: r.event_id, sender: r.sender, preview: r.preview }),
        thread_root: raw.thread_root,
        thread: raw.thread.map(|t| ThreadSummary { reply_count: t.replies, latest_sender: t.latest_sender, latest_preview: t.latest_preview }),
        shield: raw.shield,
        send: raw.send.and_then(|s| send_state(s, ctx.own_user)),
        change: change_of(raw.edit_send, raw.redaction_send, ctx.own_user),
    })
}

/// Follows the positions of an SDK timeline, which counts items the window does not show (the read marker, the start
/// of the timeline, a state without a line), and says what happens at the positions of the shown ones. Older items
/// put in front are a `Prepend` (the view keeps the scroll where it was, CHAT-102).
#[derive(Default)]
pub struct DiffMapper {
    /// one entry per SDK item: is it shown?
    shown: Vec<bool>,
}

impl DiffMapper {
    /// The position among the shown items of the SDK item at `index`: how many shown ones come before it.
    fn at(&self, index: usize) -> usize {
        self.shown.iter().take(index).filter(|s| **s).count()
    }

    /// The diffs of one SDK diff, whose items have been converted already (None: not shown).
    pub fn apply(&mut self, diff: VectorDiff<Option<TimelineItem>>) -> Vec<TimelineDiff> {
        match diff {
            VectorDiff::Reset { values } => {
                let values: Vec<Option<TimelineItem>> = values.into_iter().collect();
                self.shown = values.iter().map(Option::is_some).collect();
                vec![TimelineDiff::Reset(values.into_iter().flatten().collect())]
            }
            VectorDiff::Clear => {
                self.shown.clear();
                vec![TimelineDiff::Reset(vec![])]
            }
            VectorDiff::Append { values } => {
                let values: Vec<Option<TimelineItem>> = values.into_iter().collect();
                self.shown.extend(values.iter().map(Option::is_some));
                let items: Vec<TimelineItem> = values.into_iter().flatten().collect();
                if items.is_empty() {
                    vec![]
                } else {
                    vec![TimelineDiff::Append(items)]
                }
            }
            VectorDiff::PushBack { value } => {
                self.shown.push(value.is_some());
                value.map(|item| TimelineDiff::Append(vec![item])).into_iter().collect()
            }
            VectorDiff::PushFront { value } => {
                self.shown.insert(0, value.is_some());
                value.map(|item| TimelineDiff::Prepend(vec![item])).into_iter().collect()
            }
            VectorDiff::PopBack => match self.shown.pop() {
                Some(true) => vec![TimelineDiff::Remove { index: self.at(self.shown.len()) }],
                _ => vec![],
            },
            VectorDiff::PopFront => {
                if self.shown.is_empty() {
                    return vec![];
                }
                match self.shown.remove(0) {
                    true => vec![TimelineDiff::Remove { index: 0 }],
                    false => vec![],
                }
            }
            VectorDiff::Insert { index, value } => {
                let index = index.min(self.shown.len());
                let position = self.at(index);
                self.shown.insert(index, value.is_some());
                match value {
                    None => vec![],
                    Some(item) if position == 0 => vec![TimelineDiff::Prepend(vec![item])],
                    Some(item) => vec![TimelineDiff::Insert { index: position, item }],
                }
            }
            VectorDiff::Set { index, value } => {
                let Some(was) = self.shown.get(index).copied() else { return vec![] };
                let position = self.at(index);
                self.shown[index] = value.is_some();
                match (was, value) {
                    (true, Some(item)) => vec![TimelineDiff::Set { index: position, item }],
                    (false, Some(item)) => vec![TimelineDiff::Insert { index: position, item }],
                    (true, None) => vec![TimelineDiff::Remove { index: position }],
                    (false, None) => vec![],
                }
            }
            VectorDiff::Remove { index } => {
                if index >= self.shown.len() {
                    return vec![];
                }
                let position = self.at(index);
                match self.shown.remove(index) {
                    true => vec![TimelineDiff::Remove { index: position }],
                    false => vec![],
                }
            }
            VectorDiff::Truncate { length } => {
                let mut out = vec![];
                // from the end, so that the positions of the ones still to remove stay right
                while self.shown.len() > length {
                    let was = self.shown.pop().unwrap_or(false);
                    if was {
                        out.push(TimelineDiff::Remove { index: self.at(self.shown.len()) });
                    }
                }
                out
            }
        }
    }
}

/// What the SDK knows of a room, as plain values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawRoom {
    pub id: String,
    pub name: String,
    pub topic: Option<String>,
    pub is_space: bool,
    pub is_direct: bool,
    pub unread: u64,
    pub mentions: u64,
    /// the account's push rules for this room (CHAT-170)
    pub notify: NotifyMode,
    /// the room carries the `m.favourite` tag (CHAT-542)
    pub favourite: bool,
    pub encrypted: Encryption,
    /// joined members
    pub members: u64,
    /// milliseconds since 1970 of the last event, when known
    pub last_ms: Option<i64>,
    pub avatar: Option<String>,
    pub last_message: String,
}

/// The room of the list. `children`: the rooms of a space.
pub fn room_summary(raw: RawRoom, children: &[String]) -> RoomSummary {
    RoomSummary {
        name: if raw.name.trim().is_empty() { raw.id.clone() } else { raw.name },
        kind: if raw.is_space {
            RoomKind::Space
        } else if raw.is_direct {
            RoomKind::Direct
        } else {
            RoomKind::Room
        },
        topic: raw.topic.unwrap_or_default().lines().next().unwrap_or_default().to_string(),
        children: if raw.is_space { children.to_vec() } else { vec![] },
        unread: u32::try_from(raw.unread).unwrap_or(u32::MAX),
        mentions: u32::try_from(raw.mentions).unwrap_or(u32::MAX),
        notify: raw.notify,
        favourite: raw.favourite,
        encryption: raw.encrypted,
        members: raw.members,
        last_activity: raw.last_ms.map_or(0, |ms| ms.div_euclid(1000)),
        last_message: raw.last_message,
        avatar: raw.avatar.map(MediaKey),
        id: raw.id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk_ui::eyeball_im::Vector;

    const ME: &str = "@me:x";
    const CTX: Ctx<'static> = Ctx { room_id: "!r:x", own_user: "@me:x" };

    fn person(n: &str) -> RawPerson {
        RawPerson { user_id: format!("@{n}:x"), name: None, avatar: None }
    }

    fn text(id: &str, who: &str, body: &str) -> RawEvent {
        RawEvent {
            event_id: id.into(),
            sender: person(who),
            ts_ms: 1_700_000_123_456,
            content: RawContent::Message(RawMessage { kind: MsgKind::Text, body: body.into(), html: None, edited: false, attachment: None }),
            reactions: vec![],
            in_reply_to: None,
            thread_root: None,
            thread: None,
            shield: Shield::Sound,
            send: None,
            edit_send: None,
            redaction_send: None,
        }
    }

    // spec: CHAT-539, SEC-052
    #[test]
    fn the_shield_of_an_event_is_kept_on_its_item() {
        for shield in [Shield::Sound, Shield::Unverified, Shield::Suspect, Shield::InTheClear] {
            let Some(TimelineItem::Event(e)) = item(RawItem::Event(Box::new(RawEvent { shield, ..text("$s", "ada", "x") })), &CTX) else { panic!("an event") };
            assert_eq!(e.shield, shield);
        }
    }

    fn shown(id: &str) -> Option<TimelineItem> {
        item(RawItem::Event(Box::new(text(id, "ada", id))), &CTX)
    }

    fn ids(diffs: &[TimelineDiff]) -> Vec<String> {
        fn name(i: &TimelineItem) -> String {
            match i {
                TimelineItem::Event(e) => e.event_id.clone(),
                TimelineItem::DayDivider(d) => format!("day{d}"),
            }
        }
        diffs
            .iter()
            .map(|d| match d {
                TimelineDiff::Reset(v) => format!("reset[{}]", v.iter().map(name).collect::<Vec<_>>().join(",")),
                TimelineDiff::Append(v) => format!("append[{}]", v.iter().map(name).collect::<Vec<_>>().join(",")),
                TimelineDiff::Prepend(v) => format!("prepend[{}]", v.iter().map(name).collect::<Vec<_>>().join(",")),
                TimelineDiff::Insert { index, item } => format!("insert@{index}:{}", name(item)),
                TimelineDiff::Set { index, item } => format!("set@{index}:{}", name(item)),
                TimelineDiff::Remove { index } => format!("remove@{index}"),
            })
            .collect()
    }

    fn vector(items: Vec<Option<TimelineItem>>) -> Vector<Option<TimelineItem>> {
        items.into_iter().collect()
    }

    // spec: CHAT-150, CHAT-154
    #[test]
    fn a_message_becomes_an_event_with_its_sender_time_reactions_reply_and_thread() {
        let mut e = text("$1", "ada", "hello");
        e.sender.name = Some("Ada L.".into());
        e.sender.avatar = Some("mxc://x/ada".into());
        e.reactions = vec![("👍".into(), vec![person("me"), person("ben")]), ("🎉".into(), vec![RawPerson { name: Some("Cy".into()), ..person("cy") }])];
        e.in_reply_to = Some(RawReply { event_id: "$0".into(), sender: "Ben".into(), preview: Some("first".into()) });
        e.thread_root = Some("$root".into());
        e.thread = Some(RawThread { replies: 4, latest_sender: "Cy".into(), latest_preview: "last".into() });
        let Some(TimelineItem::Event(got)) = item(RawItem::Event(Box::new(e)), &CTX) else { panic!("an event") };
        assert_eq!((got.event_id.as_str(), got.room_id.as_str(), got.ts, got.own), ("$1", "!r:x", 1_700_000_123, false));
        assert_eq!((got.sender.name.as_str(), got.sender.avatar.clone()), ("Ada L.", Some(MediaKey("mxc://x/ada".into()))));
        assert_eq!(got.reactions, [Reaction { key: "👍".into(), senders: vec!["me".into(), "ben".into()], own: true }, Reaction { key: "🎉".into(), senders: vec!["Cy".into()], own: false }]);
        assert_eq!(got.in_reply_to, Some(ReplyTo { event_id: "$0".into(), sender: "Ben".into(), preview: Some("first".into()) }));
        assert_eq!(got.thread_root.as_deref(), Some("$root"));
        assert_eq!(got.thread, Some(ThreadSummary { reply_count: 4, latest_sender: "Cy".into(), latest_preview: "last".into() }));
        let mine = event(text("$2", "me", "x"), &CTX).unwrap();
        assert!(mine.own, "an event of the account is its own");
    }

    // spec: CHAT-150, CHAT-154
    #[test]
    fn edits_attachments_redactions_cannot_read_lines_and_dividers_keep_what_they_are() {
        let mut m = text("$1", "ada", "fixed");
        m.content = RawContent::Message(RawMessage {
            kind: MsgKind::Image,
            body: "a.png".into(),
            html: Some("<b>x</b>".into()),
            edited: true,
            attachment: Some(RawAttachment { name: "a.png".into(), mime: "image/png".into(), size: 9, source: MediaKey("mxc://x/a".into()), thumbnail: Some(MediaKey("mxc://x/t".into())), width: 3, height: 2 }),
        });
        let Some(TimelineItem::Event(got)) = item(RawItem::Event(Box::new(m)), &CTX) else { panic!() };
        let Content::Message(msg) = &got.content else { panic!() };
        assert!(msg.edited && msg.formatted.as_deref() == Some("<b>x</b>") && msg.kind == MsgKind::Image);
        let a = msg.attachment.as_ref().unwrap();
        assert_eq!((a.name.as_str(), a.mime.as_str(), a.size, a.width, a.height, a.source.0.as_str(), a.thumbnail.as_ref().map(|t| t.0.as_str())), ("a.png", "image/png", 9, 3, 2, "mxc://x/a", Some("mxc://x/t")));
        let with = |c| RawEvent { content: c, ..text("$9", "ada", "") };
        assert!(matches!(event(with(RawContent::Redacted), &CTX).unwrap().content, Content::Redacted));
        assert!(matches!(event(with(RawContent::Undecryptable(UtdReason::Historical)), &CTX).unwrap().content, Content::Undecryptable(UtdReason::Historical)));
        assert!(matches!(event(with(RawContent::Membership(person("ben"), RawMembership::Joined)), &CTX).unwrap().content, Content::State(s) if s == "ben joined"));
        assert!(event(with(RawContent::Membership(person("ben"), RawMembership::Other)), &CTX).is_none(), "no line for it");
        assert!(event(with(RawContent::Hidden), &CTX).is_none());
        assert_eq!(item(RawItem::DayDivider(1_700_000_123_456), &CTX), Some(TimelineItem::DayDivider(1_700_000_123)));
        assert_eq!(item(RawItem::Hidden, &CTX), None);
    }

    // spec: CHAT-011, CHAT-150, CHAT-154, CHAT-310
    #[test]
    fn every_reason_the_sdk_gives_for_a_message_that_cannot_be_read_is_worded() {
        use UtdCause::*;
        let all = [
            Unknown,
            SentBeforeWeJoined,
            VerificationViolation,
            UnsignedDevice,
            UnknownDevice,
            HistoricalMessageAndBackupIsDisabled,
            WithheldForUnverifiedOrInsecureDevice,
            WithheldBySender,
            HistoricalMessageAndDeviceIsUnverified,
            Malformed,
        ];
        let got: Vec<UtdReason> = all.iter().map(|c| utd_reason(*c)).collect();
        assert_eq!(
            got,
            [
                UtdReason::MissingKeys,
                UtdReason::SentBeforeJoin,
                UtdReason::UnverifiedSender,
                UtdReason::UnverifiedSender,
                UtdReason::UnverifiedSender,
                UtdReason::NoBackup,
                UtdReason::WithheldUnverified,
                UtdReason::Withheld,
                UtdReason::Historical,
                UtdReason::Unknown
            ]
        );
    }

    // spec: CHAT-320
    #[test]
    fn the_room_lists_preview_is_the_text_encrypted_message_or_deleted_and_nothing_for_the_rest() {
        let msg = |body: &str, attachment| RawContent::Message(RawMessage { kind: MsgKind::Text, body: body.into(), html: None, edited: false, attachment });
        assert_eq!(latest_preview(&msg("  First line\nsecond", None)), "First line");
        assert_eq!(latest_preview(&msg(&"x".repeat(300), None)).chars().count(), 121, "cut like a quote");
        let file = RawAttachment { name: "plan.pdf".into(), mime: String::new(), size: 1, source: MediaKey("mxc://x/p".into()), thumbnail: None, width: 0, height: 0 };
        assert_eq!(latest_preview(&msg("", Some(file))), "plan.pdf", "a file without a caption: its name");
        assert_eq!(latest_preview(&RawContent::Undecryptable(UtdReason::Historical)), "Encrypted message");
        assert_eq!(latest_preview(&RawContent::Redacted), "Message deleted");
        assert_eq!(latest_preview(&RawContent::Membership(person("ben"), RawMembership::Joined)), "");
        assert_eq!(latest_preview(&RawContent::Hidden), "");
    }

    // spec: CHAT-154
    #[test]
    fn membership_lines_name_who_and_what_and_a_preview_is_one_short_line() {
        assert_eq!(membership_line("Ben", RawMembership::Kicked).as_deref(), Some("Ben was removed from the room"));
        assert_eq!(membership_line("Ben", RawMembership::InvitationRevoked).as_deref(), Some("The invitation of Ben was withdrawn"));
        assert_eq!(membership_line("Ben", RawMembership::Other), None);
        for c in [RawMembership::Left, RawMembership::Invited, RawMembership::InvitationAccepted, RawMembership::InvitationRejected, RawMembership::Banned, RawMembership::Unbanned, RawMembership::Knocked] {
            assert!(membership_line("Ben", c).unwrap().contains("Ben"), "{c:?}");
        }
        assert_eq!(preview("\n\n  first line  \nsecond"), "first line");
        assert_eq!(preview(""), "");
        let long = "é".repeat(300);
        let p = preview(&long);
        assert_eq!(p.chars().count(), 121);
        assert!(p.ends_with('…'));
        assert_eq!(RawPerson { user_id: "@ada:x.org".into(), name: Some("  ".into()), avatar: None }.shown(), "ada", "an empty name is no name");
    }

    // spec: CHAT-150, CHAT-153
    #[test]
    fn diffs_by_position_skip_the_items_that_are_not_shown() {
        let mut m = DiffMapper::default();
        // [a, (hidden), b]
        let d = m.apply(VectorDiff::Reset { values: vector(vec![shown("$a"), None, shown("$b")]) });
        assert_eq!(ids(&d), ["reset[$a,$b]"]);
        // the hidden item between them is replaced by a shown one: it appears between the two
        assert_eq!(ids(&m.apply(VectorDiff::Set { index: 1, value: shown("$m") })), ["insert@1:$m"]);
        assert_eq!(ids(&m.apply(VectorDiff::Set { index: 1, value: shown("$m2") })), ["set@1:$m2"]);
        assert_eq!(ids(&m.apply(VectorDiff::Set { index: 1, value: None })), ["remove@1"]);
        assert!(m.apply(VectorDiff::Set { index: 1, value: None }).is_empty(), "hidden to hidden changes nothing");
        // new at the end, a hidden one, then a shown one: positions count only the shown
        assert_eq!(ids(&m.apply(VectorDiff::PushBack { value: shown("$c") })), ["append[$c]"]);
        assert!(m.apply(VectorDiff::PushBack { value: None }).is_empty());
        assert_eq!(ids(&m.apply(VectorDiff::Append { values: vector(vec![None, shown("$d"), shown("$e")]) })), ["append[$d,$e]"]);
        assert!(m.apply(VectorDiff::Append { values: vector(vec![None]) }).is_empty());
        // [a, hidden, b, c, hidden, hidden, d, e]: an insert after the hidden ones sits after c
        assert_eq!(ids(&m.apply(VectorDiff::Insert { index: 5, value: shown("$x") })), ["insert@3:$x"]);
        assert!(m.apply(VectorDiff::Insert { index: 1, value: None }).is_empty());
        // removing
        assert_eq!(ids(&m.apply(VectorDiff::Remove { index: 6 })), ["remove@3"], "$x was shown at position 3");
        assert!(m.apply(VectorDiff::Remove { index: 99 }).is_empty(), "a position past the end does no harm");
        assert!(m.apply(VectorDiff::Set { index: 99, value: shown("$z") }).is_empty());
    }

    // spec: CHAT-102, CHAT-150, CHAT-153
    #[test]
    fn older_items_in_front_are_a_prepend_and_the_other_ends_and_truncate_follow() {
        let mut m = DiffMapper::default();
        m.apply(VectorDiff::Reset { values: vector(vec![shown("$b"), shown("$c"), None]) });
        assert_eq!(ids(&m.apply(VectorDiff::PushFront { value: shown("$a") })), ["prepend[$a]"]);
        assert_eq!(ids(&m.apply(VectorDiff::Insert { index: 0, value: shown("$0") })), ["prepend[$0]"], "an insert at the very front is older history too");
        assert!(m.apply(VectorDiff::PushFront { value: None }).is_empty());
        // [hidden, 0, a, b, c, hidden]: an insert after the first hidden one is still at the front of the shown ones
        assert_eq!(ids(&m.apply(VectorDiff::Insert { index: 1, value: shown("$y") })), ["prepend[$y]"]);
        // [hidden, y, 0, a, b, c, hidden]
        assert_eq!(ids(&m.apply(VectorDiff::PopFront)), [] as [String; 0], "the hidden one at the front");
        assert_eq!(ids(&m.apply(VectorDiff::PopFront)), ["remove@0"]);
        // [0, a, b, c, hidden]
        assert!(m.apply(VectorDiff::PopBack).is_empty(), "the hidden one at the end");
        assert_eq!(ids(&m.apply(VectorDiff::PopBack)), ["remove@3"]);
        // [0, a, b]
        m.apply(VectorDiff::Append { values: vector(vec![None, shown("$p"), shown("$q")]) });
        assert_eq!(ids(&m.apply(VectorDiff::Truncate { length: 4 })), ["remove@4", "remove@3"]);
    }

    // spec: CHAT-150, CHAT-153
    #[test]
    fn clear_and_reset_start_over_and_truncate_removes_from_the_end() {
        let mut m = DiffMapper::default();
        m.apply(VectorDiff::Reset { values: vector(vec![shown("$a"), None, shown("$b"), shown("$c")]) });
        assert_eq!(ids(&m.apply(VectorDiff::Truncate { length: 2 })), ["remove@2", "remove@1"]);
        assert_eq!(ids(&m.apply(VectorDiff::Clear)), ["reset[]"]);
        assert!(m.apply(VectorDiff::PopFront).is_empty() && m.apply(VectorDiff::PopBack).is_empty(), "nothing to pop");
        assert_eq!(ids(&m.apply(VectorDiff::Reset { values: vector(vec![]) })), ["reset[]"]);
    }

    // spec: CHAT-150, CHAT-154, CHAT-170, CHAT-542
    #[test]
    fn a_room_of_the_list_has_its_kind_counts_time_and_a_name() {
        let raw = RawRoom {
            id: "!a:x".into(),
            name: "Dev".into(),
            topic: Some("Line one\nline two".into()),
            is_space: false,
            is_direct: false,
            unread: 3,
            mentions: 1,
            notify: NotifyMode::Mentions,
            favourite: true,
            encrypted: Encryption::Encrypted,
            members: 4,
            last_ms: Some(1_700_000_999_999),
            avatar: Some("mxc://x/r".into()),
            last_message: "hi".into(),
        };
        let r = room_summary(raw.clone(), &["!ignored".into()]);
        assert_eq!(r.notify, NotifyMode::Mentions);
        assert!(r.favourite && !room_summary(RawRoom { favourite: false, ..raw.clone() }, &[]).favourite, "the tag is carried over");
        assert_eq!((r.kind, r.unread, r.mentions, r.encryption == Encryption::Encrypted, r.last_activity, r.topic.as_str(), r.last_message.as_str()), (RoomKind::Room, 3, 1, true, 1_700_000_999, "Line one", "hi"));
        assert!(r.children.is_empty(), "only a space has children");
        assert_eq!(r.avatar, Some(MediaKey("mxc://x/r".into())));
        let dm = room_summary(RawRoom { is_direct: true, ..raw.clone() }, &[]);
        assert_eq!(dm.kind, RoomKind::Direct);
        let space = room_summary(RawRoom { is_space: true, is_direct: true, name: " ".into(), unread: u64::MAX, last_ms: None, topic: None, avatar: None, ..raw }, &["!k:x".into()]);
        assert_eq!((space.kind, space.name.as_str(), space.children.clone(), space.unread, space.last_activity), (RoomKind::Space, "!a:x", vec!["!k:x".to_string()], u32::MAX, 0), "a space is a space; no name: the id");
    }

    // spec: SEC-042
    #[test]
    fn a_shown_name_has_no_line_breaks_zero_width_or_direction_characters() {
        let p = RawPerson { user_id: "@eve:x.org".into(), name: Some("Ev\u{200B}e\u{202E}\nBoss".into()), avatar: None };
        assert_eq!(p.shown(), "Eve Boss");
        let only_invisible = RawPerson { name: Some("\u{200B}\u{202E}".into()), ..p };
        assert_eq!(only_invisible.shown(), "eve");
    }

    // spec: CHAT-528
    #[test]
    fn chat_528_a_local_echo_with_progress_is_uploading_with_its_percent() {
        assert_eq!(send_state(RawSend::Uploading(40), ME), Some(SendState::Uploading { percent: 40 }));
        assert_eq!((percent(0, 10), percent(4, 10), percent(10, 10), percent(12, 10), percent(5, 0)), (0, 40, 100, 100, 0), "never over 100, never a division by zero");
    }

    // spec: CHAT-510, CHAT-516, CHAT-515
    #[test]
    fn chat_510_each_send_state_of_a_local_echo_has_its_words() {
        assert_eq!(send_state(RawSend::NotSentYet, ME), Some(SendState::Sending));
        assert_eq!(send_state(RawSend::Sent, ME), None, "an event the server has carries no state");
        // a recoverable failure waits for the connection by itself
        assert_eq!(send_state(RawSend::Failed { recoverable: true, failure: RawFailure::Offline }, ME), Some(SendState::Waiting));
        let failed = |failure| match send_state(RawSend::Failed { recoverable: false, failure }, ME) {
            Some(SendState::Failed { why, identities }) => (why, identities),
            other => panic!("not failed: {other:?}"),
        };
        assert_eq!(failed(RawFailure::Offline).0, "The server could not be reached.");
        assert!(failed(RawFailure::RateLimited).0.contains("limiting"));
        assert!(failed(RawFailure::Forbidden).0.contains("may not write"));
        assert!(failed(RawFailure::RoomGone).0.contains("gone"));
        assert!(failed(RawFailure::TooLarge).0.contains("too large"));
        assert!(failed(RawFailure::SessionEnded).0.contains("Sign in again"));
        // this device's own state points at the verification (CHAT-515)
        assert!(failed(RawFailure::OwnVerification).0.contains("Verify it in Settings"));
        // a trust problem says whose device or identity it is, and names the person for the dialog (CHAT-516)
        let (why, who) = failed(RawFailure::InsecureDevices(vec!["@bob:x".into(), "@eve:x".into()]));
        assert!(why.starts_with("@bob:x, @eve:x has a device that is not signed") && why.contains("Withdraw"), "{why}");
        assert_eq!(who, ["@bob:x", "@eve:x"], "every person it names");
        let (why, who) = failed(RawFailure::IdentityChanged(vec!["@bob:x".into()]));
        assert!(why.contains("changed their identity") && why.contains("pin their new identity"), "{why}");
        assert_eq!(who, ["@bob:x"]);
        // #919: the SDK's list may start with the sender (her own unsigned device): the sender is never offered, the words name the others
        let (why, who) = failed(RawFailure::InsecureDevices(vec![ME.into(), "@bob:x".into()]));
        assert!(why.starts_with("@bob:x has a device") && !why.contains(ME), "{why}");
        assert_eq!(who, ["@bob:x"], "Bob, never the sender");
        let (why, who) = failed(RawFailure::IdentityChanged(vec![ME.into(), "@bob:x".into()]));
        assert!(why.starts_with("@bob:x has changed") && who == ["@bob:x"], "{why} {who:?}");
        // a list of only the sender offers nobody
        let (why, who) = failed(RawFailure::InsecureDevices(vec![ME.into()]));
        assert!(why.starts_with(ME) && who.is_empty(), "{why} {who:?}");
        // anything else says the SDK's text, and nothing here can hold the message
        let (why, who) = failed(RawFailure::Other("boom".into()));
        assert_eq!((why.as_str(), who.is_empty()), ("Something else went wrong: boom", true));
        // a local echo comes through the mapping with its state; the remote echo has none
        let echo = RawEvent { send: Some(RawSend::NotSentYet), ..text("txn1", "ada", "hi") };
        let Some(TimelineItem::Event(e)) = item(RawItem::Event(Box::new(echo)), &CTX) else { panic!("an event") };
        assert_eq!(e.send, Some(SendState::Sending));
        let remote = RawEvent { send: Some(RawSend::Sent), ..text("$e1", "ada", "hi") };
        let Some(TimelineItem::Event(e)) = item(RawItem::Event(Box::new(remote)), &CTX) else { panic!("an event") };
        assert_eq!(e.send, None);
    }

    // spec: CHAT-533, CHAT-534, CHAT-510
    #[test]
    fn chat_533_the_pending_edit_and_deletion_of_an_item_come_from_the_sdks_states() {
        let of = |edit: Option<RawSend>, redaction: Option<RawSend>| {
            let raw = RawEvent { edit_send: edit, redaction_send: redaction, ..text("$e1", "ada", "hi") };
            let Some(TimelineItem::Event(e)) = item(RawItem::Event(Box::new(raw)), &CTX) else { panic!("an event") };
            e.change
        };
        let failed = |recoverable, failure| Some(RawSend::Failed { recoverable, failure });
        // nothing pending, or the server has it (the SDK's `Sent`): nothing to show
        assert_eq!(of(None, None), None);
        assert_eq!(of(Some(RawSend::Sent), Some(RawSend::Sent)), None);
        // on its way, and waiting for the connection (the queue sends by itself, so there is no button)
        assert_eq!(of(Some(RawSend::NotSentYet), None), Some(Change { kind: ChangeKind::Edit, state: SendState::Sending }));
        assert_eq!(of(None, Some(RawSend::NotSentYet)), Some(Change { kind: ChangeKind::Delete, state: SendState::Sending }));
        assert_eq!(of(failed(true, RawFailure::Offline), None), Some(Change { kind: ChangeKind::Edit, state: SendState::Waiting }));
        // given up on: the reason in the words of a message that failed (CHAT-510), for the edit and for the deletion; the same state
        // comes out of the stored queue after a restart, which the SDK rebuilds with the error of a wedged request
        assert_eq!(of(failed(false, RawFailure::Forbidden), None), Some(Change { kind: ChangeKind::Edit, state: SendState::Failed { why: "You may not write in this room.".into(), identities: Vec::new() } }));
        assert_eq!(of(None, failed(false, RawFailure::RoomGone)), Some(Change { kind: ChangeKind::Delete, state: SendState::Failed { why: "The room is gone.".into(), identities: Vec::new() } }));
        assert!(matches!(of(failed(false, RawFailure::Other("boom".into())), None), Some(Change { state: SendState::Failed { why, .. }, .. }) if why == "Something else went wrong: boom"));
        // an identity problem names the other people, never the sender, as for a message (CHAT-516)
        let insecure = RawFailure::InsecureDevices(vec![ME.into(), "@bob:x".into()]);
        assert!(matches!(of(failed(false, insecure), None), Some(Change { state: SendState::Failed { identities, .. }, .. }) if identities == ["@bob:x"]));
        // both pending: the item is shown as deleted, so the deletion is what is told
        assert_eq!(of(Some(RawSend::NotSentYet), failed(false, RawFailure::Forbidden)).map(|c| c.kind), Some(ChangeKind::Delete));
    }
}
