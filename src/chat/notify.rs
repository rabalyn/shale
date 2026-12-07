//! What a room's notification setting (mute, mentions and keywords, all messages) means for the
//! chat: the badge of a room and the **one decision** "does this message notify?" (CHAT-170 to
//! CHAT-172, #797).
//!
//! The source reads the setting from the account's push rules (`RoomSummary::notify`); everything
//! the window shows or does about unread messages goes through this file, so a muted room is
//! silent everywhere alike. [`should_notify`] is also the hook for the planned app-wide
//! notification center: it takes what that center will know (the room, the event, whether the room
//! is on screen) and answers yes or no.

use super::{Content, EventItem, MsgKind, RoomKind, RoomSummary};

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

impl NotifyMode {
    pub fn label(self) -> &'static str {
        match self {
            NotifyMode::All => "All messages",
            NotifyMode::Mentions => "Mentions and keywords only",
            NotifyMode::Mute => "Muted",
        }
    }
}

/// What a room's badge says: how many unread messages count, and how many of them mention the
/// account (they get their own look, CHAT-171).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Badge {
    pub count: u32,
    pub mentions: u32,
}

impl Badge {
    pub fn is_empty(self) -> bool {
        self.count == 0 && self.mentions == 0
    }

    /// Two badges as one (a group's, an account's).
    pub fn add(self, other: Badge) -> Badge {
        Badge { count: self.count.saturating_add(other.count), mentions: self.mentions.saturating_add(other.mentions) }
    }

    /// "4", "@1" or "4 @1" (the count includes the mentions); nothing for an empty badge.
    pub fn text(self) -> String {
        if self.mentions > 0 && self.count > self.mentions {
            format!("{} @{}", self.count, self.mentions)
        } else if self.mentions > 0 {
            format!("@{}", self.mentions)
        } else if self.count > 0 {
            self.count.to_string()
        } else {
            String::new()
        }
    }
}

/// The badge of a room by its setting: all messages count; mentions-only counts the mentions; a
/// muted room has no badge. A space has none either (its group sums its rooms).
pub fn badge(room: &RoomSummary) -> Badge {
    if room.kind == RoomKind::Space {
        return Badge::default();
    }
    match room.notify {
        NotifyMode::All => Badge { count: room.unread.max(room.mentions), mentions: room.mentions },
        NotifyMode::Mentions => Badge { count: room.mentions, mentions: room.mentions },
        NotifyMode::Mute => Badge::default(),
    }
}

/// What [`should_notify`] needs to know besides the room and the message.
#[derive(Clone, Copy, Debug)]
pub struct NotifyContext<'a> {
    /// the account's Matrix ID ("@ada:demo.test")
    pub user_id: &'a str,
    /// its display name (the empty text: none)
    pub display_name: &'a str,
    /// the account's keywords (from the push rules)
    pub keywords: &'a [String],
    /// the room's timeline is on screen in a tab
    pub room_open: bool,
    /// the window has the focus
    pub window_focused: bool,
}

/// Does this message notify the person? No when the room is muted, the message is the account's
/// own, nothing the person could read (a state line, a deleted message, a bot's notice), the room
/// is open in the focused window, or the room says "mentions only" and the message mentions
/// neither the account nor a keyword. A message that cannot be decrypted counts like a message,
/// unless the room says "mentions only" (nobody can tell whether it mentions). The only decision
/// about this; the badge ([`badge`]) is its counting twin.
pub fn should_notify(room: &RoomSummary, item: &EventItem, ctx: &NotifyContext) -> bool {
    if item.own || item.room_id != room.id || room.notify == NotifyMode::Mute {
        return false;
    }
    let readable = match &item.content {
        Content::Message(m) => m.kind != MsgKind::Notice,
        Content::Undecryptable(_) => true,
        Content::Redacted | Content::State(_) => false,
    };
    if !readable || (room.notify == NotifyMode::Mentions && !mentions_account(item, ctx)) {
        return false;
    }
    !(ctx.room_open && ctx.window_focused)
}

/// The message names the account (its ID or display name) or has a keyword, as a whole word and
/// whatever the case.
pub fn mentions_account(item: &EventItem, ctx: &NotifyContext) -> bool {
    let Content::Message(m) = &item.content else { return false };
    let body = m.body.to_lowercase();
    let names = [ctx.user_id, ctx.display_name].into_iter().chain(ctx.keywords.iter().map(String::as_str));
    names.filter(|n| !n.trim().is_empty()).any(|n| has_word(&body, &n.trim().to_lowercase()))
}

/// `word` is in `text` with no letter or digit next to it.
fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let after = text[at + word.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        before && after
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::rooms::room;
    use crate::chat::{Message, Sender, UtdReason};

    fn item(room_id: &str, own: bool, content: Content) -> EventItem {
        EventItem {
            event_id: "$e".into(),
            room_id: room_id.into(),
            sender: Sender { user_id: "@ben:x".into(), name: "Ben".into(), avatar: None },
            ts: 1,
            own,
            content,
            reactions: vec![],
            in_reply_to: None,
            thread_root: None,
            thread: None,
            shield: crate::chat::Shield::Sound,
            send: None,
            change: None,
        }
    }
    fn say(body: &str) -> Content {
        Content::Message(Message { kind: MsgKind::Text, body: body.into(), formatted: None, edited: false, attachment: None })
    }
    fn ctx(keywords: &[String]) -> NotifyContext<'_> {
        NotifyContext { user_id: "@ada:x", display_name: "Ada", keywords, room_open: false, window_focused: false }
    }
    fn with(mode: NotifyMode, unread: u32, mentions: u32) -> RoomSummary {
        RoomSummary { notify: mode, unread, mentions, ..room("!r", "R", RoomKind::Room, 1) }
    }

    // spec: CHAT-171
    #[test]
    fn a_rooms_badge_follows_its_setting() {
        assert_eq!(badge(&with(NotifyMode::All, 5, 2)), Badge { count: 5, mentions: 2 });
        assert_eq!(badge(&with(NotifyMode::All, 0, 1)), Badge { count: 1, mentions: 1 }, "a mention is at least one unread message");
        assert_eq!(badge(&with(NotifyMode::Mentions, 5, 2)), Badge { count: 2, mentions: 2 }, "only the mentions count");
        assert_eq!(badge(&with(NotifyMode::Mentions, 5, 0)), Badge::default());
        assert_eq!(badge(&with(NotifyMode::Mute, 5, 2)), Badge::default(), "a muted room has no badge");
        let space = RoomSummary { unread: 9, ..room("!s", "S", RoomKind::Space, 1) };
        assert!(badge(&space).is_empty());
    }

    // spec: CHAT-171
    #[test]
    fn a_badge_is_written_by_what_it_counts_and_badges_add_up() {
        assert_eq!(Badge { count: 4, mentions: 0 }.text(), "4");
        assert_eq!(Badge { count: 4, mentions: 1 }.text(), "4 @1");
        assert_eq!(Badge { count: 2, mentions: 2 }.text(), "@2");
        assert_eq!(Badge::default().text(), "");
        assert_eq!(Badge { count: 1, mentions: 1 }.add(Badge { count: 3, mentions: 0 }), Badge { count: 4, mentions: 1 });
        assert_eq!(Badge { count: u32::MAX, mentions: 0 }.add(Badge { count: 1, mentions: 0 }).count, u32::MAX);
        assert_eq!(NotifyMode::default().label(), "All messages");
        assert_eq!((NotifyMode::Mentions.label(), NotifyMode::Mute.label()), ("Mentions and keywords only", "Muted"));
    }

    // spec: CHAT-172
    #[test]
    fn should_notify_follows_the_mode_the_message_and_the_screen() {
        let none: Vec<String> = vec![];
        let c = ctx(&none);
        let plain = item("!r", false, say("lunch?"));
        let mention = item("!r", false, say("Ada, lunch?"));
        assert!(should_notify(&with(NotifyMode::All, 0, 0), &plain, &c));
        assert!(!should_notify(&with(NotifyMode::Mute, 0, 0), &plain, &c) && !should_notify(&with(NotifyMode::Mute, 0, 0), &mention, &c), "muted: never, mention or not");
        assert!(!should_notify(&with(NotifyMode::Mentions, 0, 0), &plain, &c));
        assert!(should_notify(&with(NotifyMode::Mentions, 0, 0), &mention, &c));
        // the account's own message, another room's, what nobody reads
        assert!(!should_notify(&with(NotifyMode::All, 0, 0), &item("!r", true, say("hi")), &c));
        assert!(!should_notify(&with(NotifyMode::All, 0, 0), &item("!other", false, say("hi")), &c));
        let notice = Content::Message(Message { kind: MsgKind::Notice, body: "build done".into(), formatted: None, edited: false, attachment: None });
        for content in [Content::Redacted, Content::State("Ben joined".into()), notice] {
            assert!(!should_notify(&with(NotifyMode::All, 0, 0), &item("!r", false, content), &c));
        }
        // a message that cannot be read: a message, but not a mention
        let utd = item("!r", false, Content::Undecryptable(UtdReason::MissingKeys));
        assert!(should_notify(&with(NotifyMode::All, 0, 0), &utd, &c) && !should_notify(&with(NotifyMode::Mentions, 0, 0), &utd, &c));
        // the room is open: only a focused window is told nothing
        let open = |focused| NotifyContext { room_open: true, window_focused: focused, ..c };
        assert!(!should_notify(&with(NotifyMode::All, 0, 0), &plain, &open(true)));
        assert!(should_notify(&with(NotifyMode::All, 0, 0), &plain, &open(false)));
        assert!(should_notify(&with(NotifyMode::All, 0, 0), &plain, &NotifyContext { window_focused: true, ..c }), "focused, but on another room");
    }

    // spec: CHAT-172
    #[test]
    fn a_mention_is_the_account_or_a_keyword_as_a_whole_word() {
        let words = vec!["deploy".to_string(), "  ".to_string()];
        let c = ctx(&words);
        let m = |body: &str| mentions_account(&item("!r", false, say(body)), &c);
        assert!(m("hey @ada:x, look") && m("ADA!") && m("thanks, ada") && m("the Deploy is done"));
        assert!(!m("adam is here") && !m("canada") && !m("redeployed") && !m("nothing"));
        assert!(!mentions_account(&item("!r", false, Content::Redacted), &c));
        let nameless = NotifyContext { display_name: "", ..ctx(&[]) };
        assert!(!mentions_account(&item("!r", false, say("anything")), &nameless), "an empty name matches nothing");
    }
}
