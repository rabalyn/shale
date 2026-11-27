//! Searching the messages (CHAT-413): the archived ones are notes and the vault search finds them
//! like any note (their front matter has `type`, `network`, `account`, `room`, `senders`). The
//! messages that are not archived are searched where they are, in memory: the timelines the
//! window has loaded, as a post is found in the feed that has it. There is no index of chat text on
//! disk: it would be the decrypted chat as plain text, which needs the consent (CHAT-400) and is
//! not wanted for a search.
//!
//! The search over everything (CHAT-417) asks the same matcher of a copy of them, a [`Snapshot`], on its
//! worker thread.
//!
//! The words of a query must all be in a message (case and accents do not matter); `from:name`
//! limits it to a sender (the name or the Matrix id) and `in:room` to rooms whose name has the text.
//! A phrase in quotes is one word.

use crate::chat::state::ChatState;
use crate::chat::{ChatRef, Content, EventItem, TimelineItem};
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

/// How many messages a search lists.
pub const LIMIT: usize = 60;

/// A message that a search found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub chat: ChatRef,
    pub room_name: String,
    pub event_id: String,
    /// the root of the thread the message is in, when it is a reply (CHAT-419)
    pub thread: Option<String>,
    pub sender: String,
    pub ts: i64,
    /// the start of the text, on one line
    pub snippet: String,
}

/// A text without case and accents, for comparing.
fn fold(s: &str) -> String {
    s.nfd().filter(|c| !is_combining_mark(*c)).collect::<String>().to_lowercase()
}

/// A query cut into the words that must be in the text, the senders and the rooms.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub words: Vec<String>,
    pub from: Vec<String>,
    pub room: Vec<String>,
}

impl Query {
    pub fn parse(text: &str) -> Query {
        let mut q = Query::default();
        let mut chars = text.chars().peekable();
        loop {
            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                chars.next();
            }
            if chars.peek().is_none() {
                break;
            }
            let mut word = String::new();
            let mut quoted = false;
            while let Some(&c) = chars.peek() {
                if c == '"' {
                    quoted = !quoted;
                    chars.next();
                } else if c.is_whitespace() && !quoted {
                    break;
                } else {
                    word.push(c);
                    chars.next();
                }
            }
            let folded = fold(&word);
            match folded.split_once(':') {
                Some(("from", v)) if !v.is_empty() => q.from.push(v.to_string()),
                Some(("in", v)) if !v.is_empty() => q.room.push(v.to_string()),
                _ if !folded.is_empty() => q.words.push(folded),
                _ => {}
            }
        }
        q
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.from.is_empty() && self.room.is_empty()
    }
}

/// The text of an event that a search looks in: the plain text and the name of an attachment.
fn text_of(e: &EventItem) -> Option<String> {
    match &e.content {
        Content::Message(m) => Some(match &m.attachment {
            Some(a) if m.body != a.name => format!("{} {}", m.body, a.name),
            Some(a) => a.name.clone(),
            None => m.body.clone(),
        }),
        _ => None,
    }
}

/// The words that limit a term of a chat search to a field (CHAT-417, QUERY-006): the sender and the room.
pub(crate) const FIELDS: [(&str, &str); 2] = [("from", "sender"), ("in", "room")];

/// A loaded message as a search reads it: copied out of the timelines, so that it can go to the
/// search worker's thread (CHAT-417).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Message {
    chat: ChatRef,
    room_name: String,
    event_id: String,
    thread: Option<String>,
    sender: String,
    /// the sender's name and Matrix id, folded, which `from:` and plain words look in
    who: String,
    ts: i64,
    text: String,
}

/// The loaded messages that can be searched, copied out of the chat state (memory only, CHAT-400).
/// A deleted message, one that could not be decrypted and a state line are not in it; an edited
/// one has its latest text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    messages: Vec<Message>,
}

/// The messages the timelines have loaded. `only`: this room alone.
pub fn snapshot(st: &ChatState, only: Option<&ChatRef>) -> Snapshot {
    let mut seen = std::collections::HashSet::new();
    let mut messages = vec![];
    for a in &st.accounts {
        for (id, tl) in &a.timelines {
            let chat = ChatRef { account: a.entry.id.clone(), room: id.room.clone() };
            if only.is_some_and(|o| *o != chat) {
                continue;
            }
            let room_name = a.rooms.get(&id.room).map(|r| r.name.clone()).unwrap_or_default();
            for item in &tl.items {
                let TimelineItem::Event(e) = item else { continue };
                let Some(text) = text_of(e) else { continue };
                // (a message of a thread is in the timeline of the room and in that of the thread)
                if seen.insert((chat.clone(), e.event_id.clone())) {
                    let who = fold(&format!("{} {}", e.sender.name, e.sender.user_id));
                    messages.push(Message { chat: chat.clone(), room_name: room_name.clone(), event_id: e.event_id.clone(), thread: e.thread_root.clone(), sender: e.sender.name.clone(), who, ts: e.ts, text });
                }
            }
        }
    }
    Snapshot { messages }
}

impl Snapshot {
    /// The messages that match, newest first, at most `limit`.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        let q = Query::parse(query);
        if q.is_empty() {
            return vec![];
        }
        let mut hits: Vec<Hit> = vec![];
        for m in &self.messages {
            if !q.room.iter().all(|r| fold(&m.room_name).contains(r.as_str())) || !q.from.iter().all(|f| m.who.contains(f.as_str())) {
                continue;
            }
            let hay = fold(&m.text);
            if q.words.iter().all(|w| hay.contains(w.as_str()) || m.who.contains(w.as_str())) {
                hits.push(Hit { chat: m.chat.clone(), room_name: m.room_name.clone(), event_id: m.event_id.clone(), thread: m.thread.clone(), sender: m.sender.clone(), ts: m.ts, snippet: crate::social::feed_ui::short(&m.text, 140) });
            }
        }
        hits.sort_by(|a, b| b.ts.cmp(&a.ts).then_with(|| a.event_id.cmp(&b.event_id)));
        hits.truncate(limit);
        hits
    }
}

/// The messages of the loaded timelines that match, newest first. `only`: this room alone.
pub fn search(st: &ChatState, query: &str, only: Option<&ChatRef>) -> Vec<Hit> {
    snapshot(st, only).search(query, LIMIT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::fake::{self, FakeData, DEV};
    use crate::chat::state::testing::state_with;
    use crate::chat::{ChatUpdate, TimelineDiff, TimelineId};

    fn loaded() -> (ChatState, String) {
        let (mut st, s) = state_with("ada");
        let id = st.accounts[0].entry.id.clone();
        st.open_room(&id, DEV);
        let items = FakeData::items(&FakeData::demo(1_800_000_000).events[DEV]);
        s.push(ChatUpdate::Rooms(vec![crate::chat::RoomDiff::Reset(FakeData::demo(1_800_000_000).rooms)]));
        s.push(ChatUpdate::Timeline { id: TimelineId::room(DEV), diffs: vec![TimelineDiff::Reset(items)] });
        st.poll();
        (st, id)
    }

    // spec: CHAT-413
    #[test]
    fn the_query_is_words_with_from_and_in_and_a_phrase_in_quotes() {
        let q = Query::parse("  Release \"Plan B\" from:Ben in:Dév extra:x from: ");
        assert_eq!(q, Query { words: vec!["release".into(), "plan b".into(), "extra:x".into(), "from:".into()], from: vec!["ben".into()], room: vec!["dev".into()] });
        assert!(Query::parse("   ").is_empty() && Query::parse("\"\"").is_empty());
        assert_eq!(fold("Grüße ÉCOLE"), "gruße ecole");
    }

    // spec: CHAT-418
    #[test]
    fn chat_418_the_snapshot_holds_each_readable_message_once_with_its_latest_text() {
        fn is_send<T: Send + 'static>() {}
        is_send::<Snapshot>();
        assert!(Snapshot::default().search("x", 5).is_empty());
        let (mut st, s) = state_with("ada");
        let id = st.accounts[0].entry.id.clone();
        st.open_room(&id, DEV);
        st.open_thread(&id, DEV, "$root");
        let items = FakeData::items(&FakeData::demo(1_800_000_000).events[DEV]);
        s.push(ChatUpdate::Rooms(vec![crate::chat::RoomDiff::Reset(FakeData::demo(1_800_000_000).rooms)]));
        s.push(ChatUpdate::Timeline { id: TimelineId::room(DEV), diffs: vec![TimelineDiff::Reset(items.clone())] });
        // the same messages also in the timeline of a thread of the room
        s.push(ChatUpdate::Timeline { id: TimelineId::thread(DEV, "$root"), diffs: vec![TimelineDiff::Reset(items)] });
        st.poll();
        assert_eq!(st.accounts[0].timelines.len(), 2, "the room and the thread are loaded");
        let one = snapshot(&st, None);
        let mut keys: Vec<_> = one.messages.iter().map(|m| (m.chat.account.clone(), m.chat.room.clone(), m.event_id.clone())).collect();
        let n = keys.len();
        keys.sort();
        keys.dedup();
        assert!(n > 3 && keys.len() == n, "a message of two timelines is in the snapshot once");
        // an edited message has its latest text, and a deleted one, an unreadable one and a state line are not there
        let standup = one.search("standup", 10);
        assert_eq!((standup.len(), standup[0].snippet.as_str()), (1, "Standup is at 10:30 now (moved from 10:00)."));
        assert!(["deleted", "decrypt", "joined"].iter().all(|w| one.search(w, 10).is_empty()));
        // the text is as the room search finds it: one matcher, one snapshot
        assert_eq!(one.search("release", LIMIT), search(&st, "release", None));
        assert_eq!(one.search("release", 1).len(), 1, "cut at the limit, newest first");
        // one room alone
        assert!(snapshot(&st, Some(&ChatRef { account: id, room: "!other:demo.test".into() })).messages.is_empty());
    }

    // spec: CHAT-413
    #[test]
    fn loaded_messages_are_found_by_their_words_sender_and_room_case_and_accents_aside() {
        let (st, id) = loaded();
        let all = |q: &str| search(&st, q, None);
        let hits = all("RELEASE");
        assert!(hits.iter().any(|h| h.snippet.starts_with("Release plan") && h.sender == "Ben Weber" && h.room_name == "Development" && h.chat.account == id), "{hits:?}");
        assert!(hits.iter().any(|h| h.snippet.contains("release candidate")), "{hits:?}");
        assert!(hits[0].ts >= hits[1].ts, "newest first");
        assert_eq!(all("release candidate").len(), 1, "all the words");
        assert_eq!(all("from:carla").iter().map(|h| h.sender.as_str()).collect::<std::collections::HashSet<_>>(), ["Carla Ruiz"].into());
        assert_eq!(all("from:@ben:demo.test merged").len(), 1, "the Matrix id counts");
        assert!(all("in:nothing release").is_empty());
        assert!(!all("in:develop release").is_empty());
        assert!(all("").is_empty() && all("zzzzqq").is_empty());
        // a file is found by its name, a state line, a deletion and an unreadable message never
        assert!(all("report.pdf").iter().any(|h| h.snippet == "report.pdf"));
        assert!(all("joined").is_empty() && all("deleted").is_empty() && all("decrypt").is_empty());
        // one room alone
        let here = ChatRef { account: id.clone(), room: DEV.into() };
        assert!(!search(&st, "release", Some(&here)).is_empty());
        assert!(search(&st, "release", Some(&ChatRef { account: id, room: "!design:demo.test".into() })).is_empty());
        assert!(search(&st, "older", None).len() <= LIMIT);
        assert_eq!(fake::DEV, DEV);
    }
}
