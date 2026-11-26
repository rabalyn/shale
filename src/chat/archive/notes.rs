//! The text of an archive note (CHAT-404): its front matter, its title and the blocks of its
//! messages, and the changes made to the text of a note that exists: a block is replaced in place or
//! added, and the counters of the front matter are brought up to date. Everything is a function of
//! the text, so that it works the same on a note on disk and on one open in a tab.

use super::super::*;
use super::render::{anchor, anchor_of_line};
use crate::import::{front, local_stamp, safe_title, yaml};
use crate::thread::set_property;

/// What an archive note holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// messages the person saved: a range, one message or its attachment
    Messages,
    /// a thread the person saved
    Thread,
    /// the messages of a room of one month, written by the automatic archive
    Month,
}

impl Kind {
    /// The `type` of the note's front matter.
    pub fn type_name(self) -> &'static str {
        match self {
            Kind::Messages => "chat-messages",
            Kind::Thread => "chat-thread",
            Kind::Month => "chat-archive",
        }
    }

    pub fn from_type(t: &str) -> Option<Kind> {
        [Kind::Messages, Kind::Thread, Kind::Month].into_iter().find(|k| k.type_name() == t.trim().to_lowercase())
    }
}

/// The kind of an archive note, from its front matter; None for any other note.
pub fn kind_of(text: &str) -> Option<Kind> {
    if !text.starts_with("---") {
        return None;
    }
    crate::markdown::front_matter_values(text).iter().find(|(k, _)| k == "type").and_then(|(_, v)| v.first()).and_then(|t| Kind::from_type(t))
}

/// One front matter value of a note (the first of a list), unquoted by the reader.
pub fn front_value(text: &str, key: &str) -> Option<String> {
    crate::markdown::front_matter_values(text).iter().find(|(k, _)| k == key).and_then(|(_, v)| v.first().map(|s| s.trim().to_string())).filter(|s| !s.is_empty())
}

/// What the front matter of a new note says.
pub struct Head<'a> {
    pub kind: Kind,
    /// the Matrix user id of the account
    pub user_id: &'a str,
    pub room_id: &'a str,
    pub room_name: &'a str,
    /// the root of the thread (a thread note)
    pub thread_root: Option<&'a str>,
    /// the month of a monthly note
    pub month: Option<(i32, u32)>,
}

/// The blocks of a note, in the order of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockPos {
    /// `m-…`
    pub anchor: String,
    /// the first byte of the header line and the end of the block (its trailing line breaks left out)
    pub start: usize,
    pub end: usize,
    /// "2026-11-20 14:05" (the header's time); empty when the header has none
    pub stamp: String,
    /// the user id in the header
    pub sender: String,
}

/// The blocks of a note's text.
pub fn blocks(text: &str) -> Vec<BlockPos> {
    let mut out: Vec<BlockPos> = vec![];
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if let Some(id) = anchor_of_line(line.trim_end_matches(['\n', '\r'])) {
            let head = line.trim_end();
            let mut parts = head.rsplit(" · ");
            let sender = parts.next().and_then(|s| s.rsplit_once(" ^")).map(|(u, _)| u.to_string()).unwrap_or_default();
            let stamp = parts.next().filter(|s| crate::thread::date_key(s).len() == 16 && s.len() == 16).unwrap_or("").to_string();
            out.push(BlockPos { anchor: id.to_string(), start: at, end: at, stamp, sender });
        }
        at += line.len();
    }
    for i in 0..out.len() {
        let stop = out.get(i + 1).map_or(text.len(), |n| n.start);
        out[i].end = out[i].start + text[out[i].start..stop].trim_end().len();
    }
    out
}

/// The text of the block with this id.
pub fn block_text<'a>(text: &'a str, id: &str) -> Option<&'a str> {
    blocks(text).into_iter().find(|b| b.anchor == id).map(|b| &text[b.start..b.end])
}

/// The ids of the blocks of a note.
pub fn anchors(text: &str) -> Vec<String> {
    text.lines().filter_map(anchor_of_line).map(String::from).collect()
}

/// `text` with the block `id` replaced by `new`; None when it has no such block or already reads so.
pub fn replace_block(text: &str, id: &str, new: &str) -> Option<String> {
    let b = blocks(text).into_iter().find(|b| b.anchor == id)?;
    if &text[b.start..b.end] == new {
        return None;
    }
    Some(format!("{}{}{}", &text[..b.start], new, &text[b.end..]))
}

/// Where a new block goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// at the end: the automatic archive writes messages as they arrive
    Append,
    /// before the first block that is later (a saved range keeps its messages in time order)
    ByTime,
}

/// `text` with the block added (the header's id must not be in it yet).
pub fn add_block(text: &str, stamp: &str, block: &str, order: Order) -> String {
    let all = blocks(text);
    let before = match order {
        Order::Append => None,
        Order::ByTime => all.iter().find(|b| !b.stamp.is_empty() && b.stamp.as_str() > stamp),
    };
    match before {
        Some(b) => format!("{}{}\n\n{}", &text[..b.start], block, &text[b.start..]),
        None => {
            let head = text.trim_end_matches(['\n', '\r']);
            format!("{head}\n\n{block}\n")
        }
    }
}

/// The text with the counters of the front matter brought up to date: how many messages, the time
/// of the last, who wrote them.
pub fn refresh(text: &str) -> String {
    let all = blocks(text);
    let last = all.iter().map(|b| b.stamp.as_str()).max().unwrap_or("");
    let mut senders: Vec<String> = vec![];
    for b in &all {
        if !b.sender.is_empty() && !senders.contains(&b.sender) {
            senders.push(b.sender.clone());
        }
    }
    let list = format!("[{}]", senders.iter().map(|s| yaml(s)).collect::<Vec<_>>().join(", "));
    let mut t = text.to_string();
    for (key, value) in [("messages", all.len().to_string()), ("date-end", last.to_string()), ("senders", list)] {
        if value.is_empty() || (key == "senders" && senders.is_empty()) {
            continue;
        }
        if let Some(n) = set_property(&t, key, &value) {
            t = n;
        }
    }
    t
}

/// The text of a saved note with the events it has been given since added to its front matter: their ids join
/// `thread-ids` (CHAT-408), and when the first message of the note is now another one, `post-id` and `date`
/// say so. `added`: the events and the time text of each.
pub fn note_events(text: &str, added: &[(&str, &str)]) -> String {
    let mut t = text.to_string();
    let mut ids: Vec<String> = crate::markdown::front_matter_values(&t).into_iter().find(|(k, _)| k == "thread-ids").map(|(_, v)| v.into_iter().map(|i| i.trim().to_string()).filter(|i| !i.is_empty()).collect()).unwrap_or_default();
    for (id, _) in added {
        if !ids.iter().any(|i| i == id) {
            ids.push(id.to_string());
        }
    }
    if let Some(n) = set_property(&t, "thread-ids", &format!("[{}]", ids.iter().map(|i| yaml(i)).collect::<Vec<_>>().join(", "))) {
        t = n;
    }
    // the first message of the note, when it is one that was just added
    if let Some(first) = blocks(&t).first() {
        if let Some((id, stamp)) = added.iter().find(|(id, _)| anchor(id) == first.anchor) {
            for (key, value) in [("post-id", yaml(id)), ("date", stamp.to_string())] {
                if let Some(n) = set_property(&t, key, &value) {
                    t = n;
                }
            }
        }
    }
    t
}

/// The front matter of a new note. The counters are filled by [`refresh`] when the blocks are in.
pub fn front_matter(h: &Head, first: &EventItem, ids: &[&str]) -> String {
    let month = h.month.map(|(y, m)| format!("{y:04}-{m:02}")).unwrap_or_default();
    let manual = h.kind != Kind::Month;
    front(
        &[
            ("type", h.kind.type_name().into()),
            ("network", "matrix".into()),
            ("account", yaml(h.user_id)),
            ("room", yaml(h.room_name)),
            ("room-id", yaml(h.room_id)),
            ("date", if h.kind == Kind::Month { String::new() } else { local_stamp(first.ts, false) }),
            ("month", month),
            ("post-id", if manual { yaml(&first.event_id) } else { String::new() }),
            ("thread-id", h.thread_root.map(yaml).unwrap_or_default()),
            ("thread-ids", if manual { format!("[{}]", ids.iter().map(|i| yaml(i)).collect::<Vec<_>>().join(", ")) } else { String::new() }),
            ("in-reply-to", if h.kind == Kind::Messages && ids.len() == 1 { first.in_reply_to.as_ref().map(|r| yaml(&r.event_id)).unwrap_or_default() } else { String::new() }),
        ],
        &[],
    )
}

/// A new note: front matter, title and the blocks; `events` are the events of the blocks in order.
pub fn new_note(h: &Head, title: &str, events: &[&EventItem], blocks: &[String]) -> String {
    let first = events[0];
    let ids: Vec<&str> = events.iter().map(|e| e.event_id.as_str()).collect();
    let mut s = front_matter(h, first, &ids);
    s.push_str(&format!("\n# {title}\n"));
    for b in blocks {
        s.push_str(&format!("\n{b}\n"));
    }
    refresh(&s)
}

/// The names of notes are kept to what any file system takes.
fn clean(raw: &str) -> String {
    let cleaned: String = raw.chars().map(|c| if matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '#' | '^' | '[' | ']') { ' ' } else { c }).filter(|c| !c.is_control()).collect();
    safe_title(&cleaned).trim_end_matches(['.', ' ']).to_string()
}

/// The first words of a message, for the name of a note.
fn words(e: &EventItem) -> String {
    let text = match &e.content {
        Content::Message(m) => m.attachment.as_ref().filter(|_| m.body.is_empty()).map(|a| a.name.clone()).unwrap_or_else(|| m.body.clone()),
        Content::Redacted => "deleted message".into(),
        _ => "message".into(),
    };
    let mut out = String::new();
    for w in text.split_whitespace() {
        if out.chars().count() + w.chars().count() > 50 || out.split(' ').count() >= 8 {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    if out.is_empty() {
        "message".into()
    } else {
        out
    }
}

/// "2026-11-20 Development – Ben Weber – Release plan": the name of a note of saved messages.
pub fn title(kind: Kind, room_name: &str, first: &EventItem) -> String {
    let day = local_stamp(first.ts, true);
    let what = if kind == Kind::Thread { format!("thread – {}", words(first)) } else { format!("{} – {}", first.sender.name, words(first)) };
    let t = clean(&format!("{day} {room_name} – {what}"));
    if t.is_empty() {
        format!("{day} chat")
    } else {
        t
    }
}

/// The title of a monthly note: "Development – 2026-11".
pub fn month_title(room_name: &str, month: (i32, u32)) -> String {
    format!("{} – {:04}-{:02}", clean(room_name), month.0, month.1)
}

/// `[[Note#^m-…]]` target of an event in a note: the note's name and the block id.
pub fn link_target(rel: &std::path::Path, event_id: &str) -> String {
    format!("{}#^{}", crate::markdown::strip_md_ext(&crate::vault::rel_to_string(rel)), anchor(event_id))
}

#[cfg(test)]
mod tests {
    use super::super::render::block;
    use super::super::render::tests::{demo_event, no_links, BASE};
    use super::*;

    fn head<'a>(kind: Kind) -> Head<'a> {
        Head { kind, user_id: "@ada:demo.test", room_id: "!dev:demo.test", room_name: "Development", thread_root: None, month: (kind == Kind::Month).then_some((2026, 11)) }
    }

    fn blk(start: &str) -> (EventItem, String) {
        let e = demo_event(start);
        let b = block(&e, None, &no_links()).unwrap();
        (e, b)
    }

    // spec: CHAT-404, CHAT-408
    #[test]
    fn a_note_of_saved_messages_has_the_front_matter_of_a_post_with_the_chat_keys() {
        let ((a, ba), (b, bb)) = (blk("Sounds good"), blk("Agreed"));
        let text = new_note(&head(Kind::Messages), "2026-11-20 Development – Ada Demo – Sounds good", &[&a, &b], &[ba, bb]);
        let front = text.split("\n---\n").next().unwrap();
        for line in ["type: chat-messages", "network: matrix", "account: \"@ada:demo.test\"", "room: \"Development\"", "room-id: \"!dev:demo.test\"", "messages: 2", "senders: [\"@ada:demo.test\", \"@carla:demo.test\"]"] {
            assert!(front.lines().any(|l| l == line), "missing {line:?} in\n{front}");
        }
        assert!(front.lines().any(|l| l.starts_with("date: 20")) && front.lines().any(|l| l.starts_with("date-end: 20")) && front.contains("post-id: \"$dev"), "{front}");
        assert!(front.contains(&format!("thread-ids: [\"{}\", \"{}\"]", a.event_id, b.event_id)), "{front}");
        assert!(!front.contains("in-reply-to: "), "two messages: no single reply: {front}");
        assert_eq!(kind_of(&text), Some(Kind::Messages));
        assert_eq!(front_value(&text, "room").as_deref(), Some("Development"));
        // the thread chain of ADR-0032 reads the note as it does a saved post
        let meta = crate::thread::Meta::parse(&text).unwrap();
        assert!(meta.ids.contains(&a.event_id) && meta.ids.contains(&b.event_id) && meta.network == "matrix", "{meta:?}");
        assert!(text.contains("\n# 2026-11-20 Development – Ada Demo – Sounds good\n\n**Ada Demo** · "), "{text}");
    }

    // spec: CHAT-404, CHAT-408
    #[test]
    fn a_thread_note_names_its_root_and_a_single_reply_names_what_it_answers() {
        let (e, b) = blk("Agreed");
        let single = new_note(&head(Kind::Messages), "t", &[&e], std::slice::from_ref(&b));
        assert!(single.contains(&format!("in-reply-to: \"{}\"\n", e.in_reply_to.as_ref().unwrap().event_id)), "{single}");
        let h = Head { thread_root: Some("$root:x"), ..head(Kind::Thread) };
        let thread = new_note(&h, "t", &[&e], &[b]);
        assert!(thread.contains("type: chat-thread\n") && thread.contains("thread-id: \"$root:x\"\n"), "{thread}");
    }

    // spec: CHAT-409, CHAT-404
    #[test]
    fn a_monthly_note_has_its_month_and_no_list_of_event_ids() {
        let (e, b) = blk("Back from lunch");
        let text = new_note(&head(Kind::Month), &month_title("Development", (2026, 11)), &[&e], &[b]);
        assert!(text.contains("type: chat-archive\n") && text.contains("month: 2026-11\n") && text.contains("\n# Development – 2026-11\n"), "{text}");
        assert!(!text.contains("thread-ids") && !text.contains("post-id") && !text.contains("\ndate: "), "{text}");
    }

    // spec: CHAT-405
    #[test]
    fn blocks_are_found_replaced_and_added_in_place_and_the_counters_follow() {
        let ((a, ba), (b, bb), (c, bc)) = (blk("Release plan"), blk("Sounds good"), blk("Back from lunch"));
        let text = new_note(&head(Kind::Month), "T", &[&a, &c], &[ba.clone(), bc.clone()]);
        assert_eq!(blocks(&text).len(), 2);
        assert_eq!(anchors(&text), [anchor(&a.event_id), anchor(&c.event_id)]);
        assert_eq!(block_text(&text, &anchor(&a.event_id)), Some(ba.as_str()));
        assert_eq!(block_text(&text, "m-0000000000000000"), None);
        // a block is replaced where it is, and the rest is untouched
        let new = ba.replace("Release plan", "Release schedule");
        let edited = replace_block(&text, &anchor(&a.event_id), &new).unwrap();
        assert_eq!(edited, text.replace(&ba, &new));
        assert_eq!(replace_block(&edited, &anchor(&a.event_id), &new), None, "already so");
        assert_eq!(replace_block(&edited, "m-0000000000000000", &new), None, "no such block");
        // by time: before the first later block; append: at the end
        let stamp = |e: &EventItem| local_stamp(e.ts, false);
        let by_time = add_block(&text, &stamp(&b), &bb, Order::ByTime);
        let order: Vec<String> = blocks(&by_time).into_iter().map(|p| p.anchor).collect();
        assert_eq!(order, [anchor(&a.event_id), anchor(&b.event_id), anchor(&c.event_id)], "{by_time}");
        let appended = add_block(&text, &stamp(&b), &bb, Order::Append);
        let order: Vec<String> = blocks(&appended).into_iter().map(|p| p.anchor).collect();
        assert_eq!(order, [anchor(&a.event_id), anchor(&c.event_id), anchor(&b.event_id)]);
        assert!(appended.ends_with(&format!("{bb}\n")) && !appended.contains("\n\n\n"), "{appended}");
        // the counters
        let counted = refresh(&appended);
        assert!(counted.contains("messages: 3\n") && counted.contains("senders: [\"@ben:demo.test\", \"@ada:demo.test\"]\n"), "{counted}");
        assert_eq!(refresh(&counted), counted, "refreshing twice changes nothing");
    }

    // spec: CHAT-405, CHAT-410
    #[test]
    fn what_a_person_wrote_around_the_blocks_stays_and_only_the_last_block_owns_what_follows_it() {
        let (a, ba) = blk("Release plan");
        let (c, bc) = blk("Back from lunch");
        let text = new_note(&head(Kind::Month), "T", &[&a, &c], &[ba.clone(), bc]);
        let mine = text.replacen("\n# T\n", "\n# T\n\nMy own paragraph.\n", 1);
        let edited = replace_block(&mine, &anchor(&a.event_id), &ba.replace("Release", "Plan")).unwrap();
        assert!(edited.contains("\n# T\n\nMy own paragraph.\n"), "{edited}");
        assert_eq!(blocks(&edited).len(), 2);
    }

    // spec: CHAT-412, CHAT-404
    #[test]
    fn titles_are_safe_names() {
        let mut e = demo_event("Release plan");
        e.sender.name = "Ben: \"B\" <b>".into();
        e.ts = BASE;
        let t = title(Kind::Messages, "Dev/Ops: #1 ?", &e);
        assert!(t.starts_with("20"), "{t}");
        assert!(!t.contains(['/', ':', '"', '?', '#', '<', '>', '*', '|', '\\']), "{t}");
        assert!(t.contains("Release plan"), "{t}");
        assert!(title(Kind::Thread, "R", &e).contains("thread – Release plan"));
        assert_eq!(month_title("A/B:C", (2026, 3)), "A B C – 2026-03");
        assert_eq!(link_target(std::path::Path::new("Chat/Dev/2026-11.md"), "$x:y"), format!("Chat/Dev/2026-11#^{}", anchor("$x:y")));
    }
}
