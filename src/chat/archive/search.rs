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

use super::render::anchor_of_line;
use super::{index, notes, transcript, NoteIo};
use crate::chat::state::ChatState;
use crate::chat::{ChatRef, Content, EventItem, TimelineItem};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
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
pub(crate) fn fold(s: &str) -> String {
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
                // (a local echo has no event id yet, CHAT-511)
                let Some(text) = text_of(e).filter(|_| e.send.is_none()) else { continue };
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
                hits.push(Hit { chat: m.chat.clone(), room_name: m.room_name.clone(), event_id: m.event_id.clone(), thread: m.thread.clone(), sender: m.sender.clone(), ts: m.ts, snippet: crate::ui_text::short(&m.text, 140) });
            }
        }
        hits.sort_by(|a, b| b.ts.cmp(&a.ts).then_with(|| a.event_id.cmp(&b.event_id)));
        hits.truncate(limit);
        hits
    }
}

/// The messages of the loaded timelines that match, newest first. `only`: this room alone.
pub fn search(st: &ChatState, query: &str, only: Option<&ChatRef>) -> Vec<Hit> {
    snapshot(st, only).search(query, usize::MAX)
}

/// A message of an archive note that the search of a room found (CHAT-435).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteHit {
    pub path: PathBuf,
    /// the line where the message starts in the note (from 0): its heading or the time above it
    pub line: usize,
    /// the block id of the message (`m-…`)
    pub anchor: String,
    /// "2026-11-20 14:05"
    pub stamp: String,
    pub sec: u32,
    pub sender: String,
    /// the start of the text, on one line
    pub snippet: String,
}

/// What the search of a room found: a message of a note, or one that is loaded (CHAT-435).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoomHit {
    Loaded(Hit),
    Note(NoteHit),
}

impl RoomHit {
    /// When the message was written: the time as a note's header says it, and its seconds.
    pub fn when(&self) -> (String, u32) {
        match self {
            RoomHit::Loaded(h) => (crate::import::local_stamp(h.ts, false), h.ts.rem_euclid(60) as u32),
            RoomHit::Note(n) => (n.stamp.clone(), n.sec),
        }
    }
}

/// The text of a message of a note that a search looks in: its lines without the quoted reply and the
/// thread marker (a reply is found by what it says, not by what it answers).
fn own_text(body: &str) -> String {
    body.lines().filter(|l| !l.starts_with('>')).collect::<Vec<_>>().join("\n")
}

/// A line of Markdown as plain text for a list: no emphasis, and a link as its words.
fn plain(line: &str) -> String {
    let s = line.replace("**", "").replace("![[", "").replace("[[", "").replace("]]", "");
    s.trim_matches('*').trim().to_string()
}

/// The messages of the archive notes of a room that match the query (CHAT-435): the notes whose front matter
/// has the room's id and the account, read the way the archive reads them (a note that is open counts
/// with its buffer). The query is the one of [`Snapshot::search`]: words that must all be in the
/// message or its sender, `from:`; `in:` means nothing for one room. Newest first, at most `limit`.
pub fn note_hits(io: &dyn NoteIo, user_id: &str, room_id: &str, query: &str, limit: usize) -> Vec<NoteHit> {
    let q = Query::parse(query);
    if q.words.is_empty() && q.from.is_empty() {
        return vec![];
    }
    let mut hits: Vec<NoteHit> = vec![];
    for (rel, n) in &io.vault().notes {
        if !index::looks_like_archive(&n.text) {
            continue;
        }
        let text = io.open_text(rel).unwrap_or(n.text.as_str());
        if notes::kind_of(text).is_none() || notes::front_value(text, "room-id").as_deref() != Some(room_id) || notes::front_value(text, "account").as_deref() != Some(user_id) {
            continue;
        }
        let all: Vec<&str> = text.lines().collect();
        let lines: HashMap<&str, usize> = all.iter().enumerate().filter_map(|(i, l)| anchor_of_line(l).map(|a| (a, i))).collect();
        for m in transcript::parse(text).msgs {
            let who = fold(&format!("{} {}", m.name.replace('\\', ""), m.user));
            let own = own_text(&m.body);
            let hay = fold(&own);
            if !q.from.iter().all(|f| who.contains(f.as_str())) || !q.words.iter().all(|w| hay.contains(w.as_str()) || who.contains(w.as_str())) {
                continue;
            }
            let Some(&end) = lines.get(m.anchor.as_str()) else { continue };
            let line = (0..=end).rev().find(|&i| transcript::starts_message(all[i])).unwrap_or(end);
            let first = own.lines().map(plain).find(|l| !l.is_empty()).unwrap_or_default();
            hits.push(NoteHit { path: rel.clone(), line, anchor: m.anchor, stamp: m.stamp, sec: m.sec, sender: m.name.replace('\\', ""), snippet: crate::ui_text::short(&first, 140) });
        }
    }
    hits.sort_by(|a, b| (&b.stamp, b.sec, &b.path, b.line).cmp(&(&a.stamp, a.sec, &a.path, a.line)));
    hits.truncate(limit);
    hits
}

/// The hits of a room's search in one list, newest first: the first `most` of them, and how many there are. The loaded messages, and the
/// messages of the notes that are not among them (a message that is loaded and archived is listed once,
/// as the loaded one, which the room scrolls to).
pub fn room_hits(loaded: Vec<Hit>, from_notes: &[NoteHit], most: usize) -> (Vec<RoomHit>, usize) {
    let loaded_ids: HashSet<String> = loaded.iter().map(|h| super::render::anchor(&h.event_id)).collect();
    let notes: Vec<&NoteHit> = from_notes.iter().filter(|n| !loaded_ids.contains(&n.anchor)).collect();
    let total = loaded.len() + notes.len();
    // both are newest first: the newer of the two heads is next, so a longer list begins with the rows of a shorter one
    let mut loaded = loaded.into_iter().map(RoomHit::Loaded).peekable();
    let mut notes = notes.into_iter().map(|n| RoomHit::Note(n.clone())).peekable();
    let rows = std::iter::from_fn(|| match (loaded.peek(), notes.peek()) {
        (Some(l), Some(n)) if n.when() > l.when() => notes.next(),
        (Some(_), _) => loaded.next(),
        (None, _) => notes.next(),
    });
    (rows.take(most).collect(), total)
}

/// Is the note one of the room that `wanted` (the text of `in:`, folded) says (CHAT-436)? The room's name
/// has the text, or the room's id is the text.
pub fn note_in_room(text: &str, wanted: &str) -> bool {
    let value = |key: &str| notes::front_value(text, key);
    value("room").is_some_and(|r| fold(&r).contains(wanted)) || value("room-id").is_some_and(|r| r.to_lowercase() == wanted)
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

    // spec: CHAT-435, CHAT-432
    #[test]
    fn a_room_search_reads_the_notes_of_all_three_layouts_and_goes_to_where_each_message_starts() {
        let dir = test_dir::TestDir::new("chat-room-layouts");
        let mut v = crate::vault::Vault::open(&dir).unwrap();
        let front = |kind: &str, extra: &str| format!("---\ntype: {kind}\nnetwork: matrix\naccount: \"@ada:x\"\nroom-id: \"{DEV}\"\n{extra}---\n\n# Dev\n\n");
        let new = format!("{}#### 09:12 · Ben Weber\n\n*@ben:x*\n\nfirst banana ^m-0000000000000001\n\n*09:14*\n\nsecond banana\nwith two lines ^m-0000000000000002\n", front("chat-archive", "date: 2026-11-27\n"));
        let bold = format!("{}**09:12** Ada · @ada:x ^m-0000000000000003\n\nthird banana\n\n*09:13* ^m-0000000000000004\n\nfourth banana\n", front("chat-archive", "date: 2026-11-26\n"));
        let first = format!("{}**Carla** · 2026-11-20 14:05 · @carla:x ^m-0000000000000005\n\nfifth banana\n", front("chat-archive", "month: 2026-11\n"));
        for (name, text) in [("new.md", &new), ("bold.md", &bold), ("first.md", &first)] {
            v.create_file(crate::git::TreeGuard::shared_test(), std::path::Path::new(name), text).unwrap();
        }
        let hits = note_hits(&v, "@ada:x", DEV, "banana", LIMIT);
        assert_eq!(hits.len(), 5, "{hits:?}");
        let line = |anchor: &str| {
            let h = hits.iter().find(|h| h.anchor == anchor).unwrap_or_else(|| panic!("{anchor}: {hits:?}"));
            let text = std::fs::read_to_string(v.root.join(&h.path)).unwrap();
            text.lines().nth(h.line).unwrap().to_string()
        };
        assert_eq!(line("m-0000000000000001"), "#### 09:12 · Ben Weber");
        assert_eq!(line("m-0000000000000002"), "*09:14*", "a message that follows another starts at its time");
        assert_eq!(line("m-0000000000000003"), "**09:12** Ada · @ada:x ^m-0000000000000003");
        assert_eq!(line("m-0000000000000004"), "*09:13* ^m-0000000000000004");
        assert_eq!(line("m-0000000000000005"), "**Carla** · 2026-11-20 14:05 · @carla:x ^m-0000000000000005");
        let senders: Vec<&str> = hits.iter().map(|h| h.sender.as_str()).collect();
        assert!(senders.contains(&"Ben Weber") && senders.iter().filter(|s| **s == "Ada").count() == 2 && senders.contains(&"Carla"), "{senders:?}");
        assert_eq!(note_hits(&v, "@ada:x", DEV, "from:@ben:x banana", LIMIT).len(), 2, "the user id under the heading counts, also for the message that follows");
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

    /// A vault with the archive of the demo room, and one saved by hand of another room.
    fn archived(tag: &str) -> (crate::vault::Vault, test_dir::TestDir, crate::chat::ChatAccountEntry) {
        let (mut v, d) = super::super::save::tests::vault(tag);
        let entry = super::super::save::tests::consenting();
        let events = FakeData::demo(1_800_000_000).events[DEV].clone();
        let room = super::super::auto::Room { entry: &entry, room_id: DEV, room_name: "Development", folder: std::path::Path::new("Chat"), since: 0 };
        super::super::auto::sync_room(&mut v, &room, &events).unwrap();
        let other = super::super::auto::Room { room_id: "!other:demo.test", room_name: "Other", ..room };
        let mut ev2 = events[events.len() - 1..].to_vec();
        ev2[0].event_id = "$other:x".into();
        if let Content::Message(m) = &mut ev2[0].content {
            m.body = "Merged elsewhere: the release candidate of the other room".into();
        }
        super::super::auto::sync_room(&mut v, &other, &ev2).unwrap();
        (v, d, entry)
    }

    // spec: CHAT-435
    #[test]
    fn the_archive_notes_of_a_room_are_searched_by_their_messages_not_by_what_they_quote() {
        let (v, _d, entry) = archived("chat-room-notes");
        let find = |q: &str| note_hits(&v, &entry.user_id, DEV, q, LIMIT);
        let hits = find("release candidate");
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].snippet.starts_with("Merged. The release candidate") && hits[0].sender == "Ben Weber", "{:?}", hits[0]);
        assert!(hits[0].path.starts_with(std::path::Path::new("Chat").join("ada-demo.test").join("Development")), "{:?}", hits[0].path);
        // the line is the heading of the message's group (or its time), which the note's reading view and editor can go to; the id ends the message
        let text = std::fs::read_to_string(v.root.join(&hits[0].path)).unwrap();
        assert!(text.lines().nth(hits[0].line).is_some_and(transcript::starts_message), "{text}");
        assert!(text.lines().skip(hits[0].line + 1).take_while(|l| !transcript::starts_message(l)).any(|l| l.ends_with(&format!("^{}", hits[0].anchor))), "{text}");
        // the reply "Agreed" quotes the release plan: a search for the plan finds the plan, not the quote
        let plan = find("release plan");
        assert_eq!(plan.len(), 1, "{plan:?}");
        assert!(plan[0].snippet.starts_with("Release plan"), "{plan:?}");
        // the sender, the fields, case and accents
        assert!(find("from:carla").iter().all(|h| h.sender == "Carla Ruiz") && !find("from:carla").is_empty());
        assert_eq!(find("from:@ben:demo.test CANDIDATE").len(), 1);
        assert!(find("agréed").len() == 1 && find("zzzzqq").is_empty() && find("").is_empty());
        // another room's notes are not this room's, and another account has none
        assert!(note_hits(&v, &entry.user_id, "!other:demo.test", "candidate", LIMIT).iter().all(|h| h.snippet.contains("elsewhere")));
        assert!(note_hits(&v, "@nobody:demo.test", DEV, "candidate", LIMIT).is_empty());
        assert!(note_hits(&v, &entry.user_id, "!nothing:x", "candidate", LIMIT).is_empty());
        // newest first, cut at the limit
        let many = find("from:@ben:demo.test");
        assert!(many.len() > 2 && many.windows(2).all(|w| (&w[0].stamp, w[0].sec) >= (&w[1].stamp, w[1].sec)));
        assert_eq!(note_hits(&v, &entry.user_id, DEV, "from:@ben:demo.test", 2).len(), 2);
    }

    // spec: CHAT-435
    // spec: CHAT-582
    #[test]
    fn loaded_and_archived_hits_are_one_list_and_a_message_in_both_is_listed_once() {
        let (st, id) = loaded();
        let (v, _d, entry) = archived("chat-room-merge");
        let here = ChatRef { account: id, room: DEV.into() };
        let from_notes = note_hits(&v, &entry.user_id, DEV, "release", LIMIT);
        let loaded_hits = search(&st, "release", Some(&here));
        assert!(!from_notes.is_empty() && !loaded_hits.is_empty());
        let both = room_hits(loaded_hits.clone(), &from_notes, LIMIT).0;
        assert_eq!(both.len(), loaded_hits.len(), "everything that is archived is loaded too: one entry each");
        assert!(both.iter().all(|h| matches!(h, RoomHit::Loaded(_))));
        // a message of a note that is not loaded (a page the window has not asked for) joins them, in time order
        let mut older = from_notes[0].clone();
        older.anchor = "m-ffffffffffffffff".into();
        older.stamp = "2001-01-01 00:00".into();
        let mixed = room_hits(loaded_hits.clone(), &[older.clone()], LIMIT).0;
        assert_eq!(mixed.len(), loaded_hits.len() + 1);
        assert_eq!(mixed.last(), Some(&RoomHit::Note(older)), "the oldest at the end");
        assert!(mixed.windows(2).all(|w| w[0].when() >= w[1].when()));
        // a page at a time, and every hit in the end
        let flood: Vec<NoteHit> = (0..LIMIT + 10).map(|i| NoteHit { anchor: format!("m-{i:016x}"), stamp: format!("2020-01-01 00:{:02}", i % 60), ..from_notes[0].clone() }).collect();
        let mut flood = flood;
        flood.sort_by(|a, b| (&b.stamp, b.sec).cmp(&(&a.stamp, a.sec)));
        let (first, total) = room_hits(vec![], &flood, LIMIT);
        assert_eq!((first.len(), total), (LIMIT, LIMIT + 10));
        let (all, _) = room_hits(vec![], &flood, 2 * LIMIT);
        assert_eq!(all.len(), LIMIT + 10);
        assert_eq!(all[..LIMIT], first[..], "the rows shown stay");
    }

    // spec: CHAT-436
    #[test]
    fn in_room_and_the_front_matter_fields_find_the_archive_notes_of_one_room() {
        let (v, _d, _entry) = archived("chat-in-room");
        let text = v.notes.values().map(|n| n.text.clone()).find(|t| t.contains("room-id: \"!dev:demo.test\"") && t.contains("Merged. The release candidate")).unwrap();
        assert!(note_in_room(&text, &fold("Develop")) && note_in_room(&text, &fold("DEVELOPMENT")), "the room's name has the text, case aside");
        assert!(note_in_room(&text, "!dev:demo.test"), "the room id");
        assert!(!note_in_room(&text, "other") && !note_in_room("no front matter", "dev"));
        assert!(note_in_room("---\nroom: \"Café\"\n---\n", &fold("cafe")), "accents aside");
    }
}
