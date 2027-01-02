//! The text of an archive note (CHAT-404): its front matter, its title and its messages, and the
//! changes made to the text of a note that exists: a message is replaced where it is or put at its
//! place in time, and the counters of the front matter are brought up to date. Everything is a
//! function of the text, so that it works the same on a note on disk and on one open in a tab. How
//! the messages are laid out is [`super::transcript`]'s.

use super::super::*;
use super::render::{self, anchor, anchor_of_line, Msg};
use super::{owned, transcript};
use crate::i18n::tr;
use crate::import::{front, local_stamp, safe_title, yaml};
use crate::own::line::Entry;
use crate::property_doc::{Holds, Property};
use crate::thread::set_property;
use crate::time as t;

/// What an archive note holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// messages the person saved: a range, one message or its attachment
    Messages,
    /// a thread the person saved
    Thread,
    /// the messages of a room of one day, written by the automatic archive (older notes: of one month)
    Archive,
}

impl Kind {
    /// The `type` of the note's front matter.
    pub fn type_name(self) -> &'static str {
        match self {
            Kind::Messages => "chat-messages",
            Kind::Thread => "chat-thread",
            Kind::Archive => "chat-archive",
        }
    }

    pub fn from_type(t: &str) -> Option<Kind> {
        [Kind::Messages, Kind::Thread, Kind::Archive].into_iter().find(|k| k.type_name() == t.trim().to_lowercase())
    }
}

/// The kind of an archive note, from its front matter; None for any other note.
pub fn kind_of(text: &str) -> Option<Kind> {
    // (behind a byte order mark too: #1479)
    crate::note_types::type_value(text).and_then(|t| Kind::from_type(&t))
}

/// The answer of `f` for `text` without a leading byte order mark, and when it is a changed text, with the mark on again (#1479): the one place where the rules of the archive
/// take the mark off and put it back, so that the rules read the front matter in the first line and the bytes they do not change stay. `None` stays `None`; a text that had
/// no mark gets none.
pub fn behind_mark(text: &str, f: impl FnOnce(&str) -> Option<String>) -> Option<String> {
    let bare = crate::vault::without_mark(text);
    let marked = bare.len() != text.len();
    f(bare).map(|new| if marked { format!("\u{feff}{new}") } else { new })
}

/// One front matter value of a note (the first of a list), unquoted by the reader.
pub fn front_value(text: &str, key: &str) -> Option<String> {
    crate::markdown::front_matter_values(crate::vault::without_mark(text)).iter().find(|(k, _)| k == key).and_then(|(_, v)| v.first().map(|s| s.trim().to_string())).filter(|s| !s.is_empty())
}

/// Is the note a note of one day of the automatic archive? (The notes of the first version were of
/// one month and have a `month`; they are read and changed as they are.)
pub fn is_daily(text: &str) -> bool {
    kind_of(text) == Some(Kind::Archive) && front_value(text, "month").is_none()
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
    /// the day of a daily note
    pub day: Option<(i32, u32, u32)>,
}

/// "2026-11-27"
pub fn day_text(day: (i32, u32, u32)) -> String {
    format!("{:04}-{:02}-{:02}", day.0, day.1, day.2)
}

/// The message with this id as it is in the note.
pub fn find(text: &str, id: &str) -> Option<Msg> {
    transcript::parse(text).msgs.into_iter().find(|m| m.anchor == id)
}

/// The ids of the messages of a note.
pub fn anchors(text: &str) -> Vec<String> {
    // a block id inside a block of the person's is no message (OWN-008)
    let (without, _) = crate::own::blocks::extract(text, &|l| anchor_of_line(l).is_some());
    without.lines().filter_map(anchor_of_line).map(String::from).collect()
}

/// `text` with the message `new` in the place of the one with its id; None when there is none, or it
/// already reads so. A note of the first version (monthly) is changed where the message is and
/// nothing else of it, any other note is written again from its messages. A message the person edited
/// is replaced by the three ways of OWN-009: `new` is what the source gives now, and their version goes
/// into a block below it, unless the source says nothing new.
#[cfg(test)]
pub fn replace_message(text: &str, new: &Msg) -> Option<String> {
    replace_message_owned(text, new).map(|(t, _)| t)
}

/// [`replace_message`], and whether the note is to be copied whole before the text is written (a message of unknown state is replaced, OWN-017).
pub fn replace_message_owned(text: &str, new: &Msg) -> Option<(String, bool)> {
    let mut doc = transcript::parse(text);
    if doc.foreign.is_some() {
        return None;
    }
    let i = doc.msgs.iter().position(|m| m.anchor == new.anchor)?;
    if front_value(text, "month").is_some() {
        return owned::replace_legacy(text, new);
    }
    let sec = doc.msgs[i].sec;
    let copy = match owned::update(&mut doc, i, new) {
        owned::Update::Same => return None,
        // (only the entry changed: the note is written as it is, with its new line)
        owned::Update::Line => return Some((owned::with_line(text, &doc), false)),
        owned::Update::Changed { copy } => copy,
    };
    doc.msgs[i].sec = sec;
    if copy {
        owned::after_copy(&mut doc);
    }
    Some((transcript::render(&doc, !is_daily(text)), copy))
}

#[cfg(test)]
/// `text` with these messages in it, each at its place in time: one that is in the note is replaced
/// where it is when it changed, a new one is put in. Returns the text and how many were added and
/// changed; the text itself when nothing was.
pub fn merge(text: &str, msgs: &[Msg]) -> (String, usize, usize) {
    let m = merge_owned(text, msgs);
    (m.text, m.added, m.changed)
}

/// [`merge`] with the rule of OWN-001: a message that is in the note is updated by the three ways, a note of a newer Shale is left as it is. `copy` of the
/// result: the note is to be copied whole before the text is written (OWN-017, OWN-019).
pub fn merge_owned(text: &str, msgs: &[Msg]) -> owned::Merged {
    let m = owned::merge(text, msgs, !is_daily(text));
    if m.added + m.changed == 0 {
        return m;
    }
    owned::Merged { text: refresh(&m.text), ..m }
}

/// `text` with the line to the neighbouring days set (None takes it away); None when it says so
/// already.
pub fn set_nav(text: &str, nav: Option<String>) -> Option<String> {
    let mut doc = transcript::parse(text);
    if doc.foreign.is_some() || doc.nav == nav {
        return None;
    }
    doc.nav = nav;
    Some(transcript::render(&doc, !is_daily(text)))
}

/// The text with the counters of the front matter brought up to date: how many messages, the time
/// of the last (not in a note of one day), who wrote them.
pub fn refresh(text: &str) -> String {
    let all = transcript::parse(text).msgs;
    let last = all.iter().map(|b| b.stamp.as_str()).max().unwrap_or("");
    let mut senders: Vec<String> = vec![];
    for b in &all {
        if !b.user.is_empty() && !senders.contains(&b.user) {
            senders.push(b.user.clone());
        }
    }
    let list = format!("[{}]", senders.iter().map(|s| yaml(s)).collect::<Vec<_>>().join(", "));
    let daily = is_daily(text);
    let mut t = text.to_string();
    for (key, value) in [("messages", all.len().to_string()), ("date-end", last.to_string()), ("senders", list)] {
        if value.is_empty() || (key == "senders" && senders.is_empty()) || (key == "date-end" && daily) {
            continue;
        }
        if let Some(n) = set_property(&t, key, &value) {
            t = n;
        }
    }
    t
}

/// The key of the front matter of an archive note that lists the events whose message the note could not show (CHAT-439):
/// the block ids of CHAT-406 are hashes, so a message that waits for its key is found again by its event id, kept
/// here until it is read; the list is empty (and the key gone) when every message of the note is.
pub const UNDECRYPTED: &str = "undecrypted-ids";

/// The event ids a note lists as not readable yet.
pub fn undecrypted_ids(text: &str) -> Vec<String> {
    crate::markdown::front_matter_values(crate::vault::without_mark(text)).into_iter().find(|(k, _)| k == UNDECRYPTED).map(|(_, v)| v.into_iter().map(|i| i.trim().to_string()).filter(|i| !i.is_empty()).collect()).unwrap_or_default()
}

/// `text` with the front matter line `key` (and the lines of its list) taken away; the text itself when it has none.
fn remove_property(text: &str, key: &str) -> String {
    let n = crate::markdown::front_matter_lines(text);
    if n == 0 {
        return text.to_string();
    }
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let close = n - 1;
    let Some(at) = (1..close).find(|&i| lines[i].split_once(':').is_some_and(|(k, _)| !k.starts_with(char::is_whitespace) && k.trim().eq_ignore_ascii_case(key))) else { return text.to_string() };
    let mut end = at + 1;
    while end < close && (lines[end].starts_with(char::is_whitespace) || lines[end].trim_start().starts_with("- ")) {
        end += 1;
    }
    lines[..at].iter().chain(&lines[end..]).copied().collect()
}

/// The text with the events it cannot show listed (CHAT-439): an event that is unreadable joins the list of the front
/// matter, one that is read leaves it, and when none is left the key goes. `events`: each event id, and whether it is
/// unreadable now.
pub fn track_undecrypted(text: &str, events: &[(&str, bool)]) -> String {
    let mut ids = undecrypted_ids(text);
    let before = ids.clone();
    for (id, unreadable) in events {
        let known = ids.iter().position(|i| i == id);
        match (unreadable, known) {
            (true, None) => ids.push(id.to_string()),
            (false, Some(i)) => {
                ids.remove(i);
            }
            _ => {}
        }
    }
    if ids == before {
        return text.to_string();
    }
    if ids.is_empty() {
        return remove_property(text, UNDECRYPTED);
    }
    set_property(text, UNDECRYPTED, &format!("[{}]", ids.iter().map(|i| yaml(i)).collect::<Vec<_>>().join(", "))).unwrap_or_else(|| text.to_string())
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
    if let Some(first) = transcript::parse(&t).msgs.first() {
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

/// The front matter of a new note. The counters are filled by [`refresh`] when the messages are in.
pub fn front_matter(h: &Head, first: &EventItem, ids: &[&str]) -> String {
    let manual = h.kind != Kind::Archive;
    front(
        &[
            ("type", h.kind.type_name().into()),
            ("network", "matrix".into()),
            ("account", yaml(h.user_id)),
            ("room", yaml(h.room_name)),
            ("room-id", yaml(h.room_id)),
            ("date", h.day.map(day_text).unwrap_or_else(|| local_stamp(first.ts, false))),
            ("post-id", if manual { yaml(&first.event_id) } else { String::new() }),
            ("thread-id", h.thread_root.map(yaml).unwrap_or_default()),
            ("thread-ids", if manual { format!("[{}]", ids.iter().map(|i| yaml(i)).collect::<Vec<_>>().join(", ")) } else { String::new() }),
            ("in-reply-to", if h.kind == Kind::Messages && ids.len() == 1 { first.in_reply_to.as_ref().map(|r| yaml(&r.event_id)).unwrap_or_default() } else { String::new() }),
        ],
        &[],
    )
}

/// A new note: front matter, title, the line to the neighbouring days (a daily note) and the
/// messages; `events` are the events of the messages.
pub fn new_note(h: &Head, title: &str, events: &[&EventItem], msgs: &[Msg], nav: Option<String>) -> String {
    let first = events[0];
    let ids: Vec<&str> = events.iter().map(|e| e.event_id.as_str()).collect();
    let mut sorted = msgs.to_vec();
    transcript::sort(&mut sorted);
    // what Shale wrote of each message is in the check line (OWN-003); a deleted message has no value
    let line = sorted.iter().filter(|m| m.body != render::DELETED).map(|m| Entry::new(m.anchor.clone(), crate::own::canon::value(&owned::hashed(m)))).collect();
    let doc = transcript::Doc { pre: format!("{}\n# {title}", front_matter(h, first, &ids)), msgs: sorted, own: vec![], nav, line, foreign: None };
    refresh(&transcript::render(&doc, h.day.is_none()))
}

/// The names of notes are kept to what any file system takes.
pub fn clean(raw: &str) -> String {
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

/// The longest name of a room in the name of a daily note (bytes).
const STEM_MAX: usize = 60;

/// The room's part of the name of its daily notes, `Development` in `Development 2026-11-27` (CHAT-434):
/// the room's name cleaned for any file system and for a link by name (no `[ ] # ^ |`).
pub fn room_stem(room_name: &str) -> String {
    let mut s = clean(room_name);
    while s.len() > STEM_MAX {
        s.pop();
    }
    let s = s.trim_end_matches(['.', ' ']).to_string();
    if s.is_empty() {
        "room".into()
    } else {
        s
    }
}

/// The same with a short code of the room's id, for a room whose name another room has already
/// (`Development (3f9a)`); `len` hex digits of the id's hash.
pub fn room_stem_with_id(room_name: &str, room_id: &str, len: usize) -> String {
    let h = format!("{:016x}", crate::digest::fnv(room_id));
    format!("{} ({})", room_stem(room_name), &h[..len.clamp(4, 16)])
}

/// The name of a daily note without its extension: `Development 2026-11-27`.
pub fn day_name(stem: &str, day: (i32, u32, u32)) -> String {
    format!("{stem} {}", day_text(day))
}

/// The title (first heading) of a daily note: `Development – 2026-11-27 (Fri)`.
pub fn day_title(room_name: &str, day: (i32, u32, u32)) -> String {
    let wd = t::WEEKDAYS[t::weekday(t::days_from_civil(day.0, day.1, day.2)) as usize];
    format!("{} – {} ({wd})", clean(room_name), day_text(day))
}

/// `[[Note#^m-…]]` target of an event in a note: the note's name (links resolve by name, not by
/// path, and the names of the archive's notes are their own, CHAT-434) and the block id.
pub fn link_target(rel: &std::path::Path, event_id: &str) -> String {
    format!("{}#^{}", name_of(rel), anchor(event_id))
}

/// The name of a note: its file name without the extension.
pub fn name_of(rel: &std::path::Path) -> String {
    rel.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The properties of a note read here (EDIT-485).
pub const PROPERTIES: &[Property] = &[
    Property::new("account", || tr("property-account")),
    Property::new("room", || tr("property-room")),
    Property::new("room-id", || tr("property-room-id")),
    Property::new("month", || tr("property-month")),
    Property::new("date-end", || tr("property-date-end")).holds(Holds::Date),
    Property::new("senders", || tr("property-senders")),
    Property::new("undecrypted", || tr("property-undecrypted")),
];

#[cfg(test)]
mod tests {
    use super::super::render::message;
    use super::super::render::tests::{demo_event, no_links, BASE};
    use super::*;

    // spec: CHAT-439
    #[test]
    fn the_undecrypted_ids_of_a_note_follow_the_messages_it_cannot_read() {
        let e = demo_event("Back from lunch");
        let text = new_note(&head(Kind::Archive), "T", &[&e], &[message(&e, None, &no_links()).unwrap()], None);
        assert_eq!(undecrypted_ids(&text), Vec::<String>::new());
        assert_eq!(track_undecrypted(&text, &[("$a:x", false)]), text, "a message that is read and was never listed changes nothing");
        let one = track_undecrypted(&text, &[("$a:x", true), ("$b:x", true), ("$a:x", true)]);
        assert!(one.contains("undecrypted-ids: [\"$a:x\", \"$b:x\"]\n"), "{one}");
        assert_eq!(undecrypted_ids(&one), ["$a:x", "$b:x"]);
        let two = track_undecrypted(&one, &[("$a:x", false)]);
        assert_eq!(undecrypted_ids(&two), ["$b:x"]);
        let none = track_undecrypted(&two, &[("$b:x", false)]);
        assert_eq!(none, text, "the key goes with the last id and nothing else changed");
        // a block list is removed with its lines
        let block = text.replacen("\n---\n", "\nundecrypted-ids:\n  - \"$z:x\"\n---\n", 1);
        assert_eq!(undecrypted_ids(&block), ["$z:x"]);
        assert_eq!(track_undecrypted(&block, &[("$z:x", false)]), text);
        assert_eq!(track_undecrypted("no front matter", &[("$a:x", true)]), "no front matter");
    }

    fn head<'a>(kind: Kind) -> Head<'a> {
        Head { kind, user_id: "@ada:demo.test", room_id: "!dev:demo.test", room_name: "Development", thread_root: None, day: (kind == Kind::Archive).then_some((2026, 11, 27)) }
    }

    fn blk(start: &str) -> (EventItem, Msg) {
        let e = demo_event(start);
        let m = message(&e, None, &no_links()).unwrap();
        (e, m)
    }

    // spec: CHAT-404, CHAT-408
    #[test]
    fn a_note_of_saved_messages_has_the_front_matter_of_a_post_with_the_chat_keys() {
        let ((a, ba), (b, bb)) = (blk("Sounds good"), blk("Agreed"));
        let text = new_note(&head(Kind::Messages), "2026-11-20 Development – Ada Demo – Sounds good", &[&a, &b], &[ba, bb], None);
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
        assert!(text.contains("\n# 2026-11-20 Development – Ada Demo – Sounds good\n\n## 20") && text.contains("\n\n#### "), "a saved range has a heading per day: {text}");
    }

    // spec: CHAT-404, CHAT-408
    #[test]
    fn a_thread_note_names_its_root_and_a_single_reply_names_what_it_answers() {
        let (e, b) = blk("Agreed");
        let single = new_note(&head(Kind::Messages), "t", &[&e], std::slice::from_ref(&b), None);
        assert!(single.contains(&format!("in-reply-to: \"{}\"\n", e.in_reply_to.as_ref().unwrap().event_id)), "{single}");
        let h = Head { thread_root: Some("$root:x"), ..head(Kind::Thread) };
        let thread = new_note(&h, "t", &[&e], &[b], None);
        assert!(thread.contains("type: chat-thread\n") && thread.contains("thread-id: \"$root:x\"\n"), "{thread}");
    }

    // spec: CHAT-404, CHAT-409, CHAT-434
    #[test]
    fn a_daily_note_has_the_date_of_its_day_and_no_month_no_end_and_no_list_of_event_ids() {
        let (e, b) = blk("Back from lunch");
        let text = new_note(&head(Kind::Archive), &day_title("Development", (2026, 11, 27)), &[&e], &[b], None);
        assert!(text.contains("type: chat-archive\n") && text.contains("date: 2026-11-27\n") && text.contains("\n# Development – 2026-11-27 (Fri)\n"), "{text}");
        assert!(!text.contains("thread-ids") && !text.contains("post-id") && !text.contains("month") && !text.contains("date-end"), "{text}");
        assert!(text.contains("messages: 1\n") && !text.contains("\n## "), "one day: no day heading: {text}");
        assert!(is_daily(&text));
    }

    // spec: CHAT-432, CHAT-410
    #[test]
    fn messages_are_merged_in_time_order_and_a_changed_one_is_replaced_where_it_is() {
        let ((a, ma), (b, mb), (c, mc)) = (blk("Release plan"), blk("Sounds good"), blk("Back from lunch"));
        let text = new_note(&head(Kind::Messages), "T", &[&a, &c], &[ma.clone(), mc.clone()], None);
        assert_eq!(anchors(&text), [anchor(&a.event_id), anchor(&c.event_id)]);
        assert_eq!(find(&text, &anchor(&a.event_id)).unwrap().body, ma.body);
        assert_eq!(find(&text, "m-0000000000000000"), None);
        // a message that is older than the others is put before them, not after
        let (with_b, added, changed) = merge(&text, std::slice::from_ref(&mb));
        assert_eq!((added, changed), (1, 0));
        let mut want = [(ma.stamp.clone(), anchor(&a.event_id)), (mb.stamp.clone(), anchor(&b.event_id)), (mc.stamp.clone(), anchor(&c.event_id))];
        want.sort();
        assert_eq!(anchors(&with_b), want.iter().map(|w| w.1.clone()).collect::<Vec<_>>(), "{with_b}");
        // again: nothing
        assert_eq!(merge(&with_b, &[ma.clone(), mb.clone(), mc.clone()]), (with_b.clone(), 0, 0));
        // changed: in its place, the others as they were
        let new = Msg { body: ma.body.replace("Release", "Plan"), ..ma.clone() };
        let (edited, added, changed) = merge(&with_b, std::slice::from_ref(&new));
        assert_eq!((added, changed), (0, 1));
        assert_eq!(anchors(&edited), anchors(&with_b));
        assert!(edited.contains("Plan plan") || edited.contains("Plan"), "{edited}");
        assert_eq!(replace_message(&edited, &new), None, "already so");
        assert_eq!(replace_message(&edited, &Msg { anchor: "m-0000000000000000".into(), ..new.clone() }), None, "no such message");
        let counted = refresh(&edited);
        assert!(counted.contains("messages: 3\n") && counted.contains("\"@ben:demo.test\""), "{counted}");
        assert_eq!(refresh(&counted), counted, "refreshing twice changes nothing");
    }

    // spec: CHAT-410
    #[test]
    fn what_a_person_wrote_above_the_messages_stays_and_a_note_of_the_first_version_is_changed_where_the_message_is() {
        let (a, ma) = blk("Release plan");
        let (c, mc) = blk("Back from lunch");
        let text = new_note(&head(Kind::Archive), "T", &[&a, &c], &[ma.clone(), mc], None);
        let mine = text.replacen("\n# T\n", "\n# T\n\nMy own paragraph.\n", 1);
        let (edited, _, changed) = merge(&mine, &[Msg { body: "changed".into(), ..ma.clone() }]);
        assert_eq!(changed, 1);
        assert!(edited.contains("\n# T\n\nMy own paragraph.\n"), "{edited}");
        // a monthly note as the first version wrote it
        let old = format!(
            "---\ntype: chat-archive\nmonth: 2026-11\ndate-end: x\n---\n\n# Development – 2026-11\n\nMy note.\n\n**Ada** · 2026-11-20 14:05 · @ada:x ^{}\n\nfirst\n\n**Ben** · 2026-11-21 08:00 · @ben:x ^m-0000000000000002\n\nsecond\n",
            ma.anchor
        );
        let new = Msg { name: "Ada".into(), user: "@ada:x".into(), stamp: "2026-11-20 14:05".into(), body: "first, edited".into(), ..ma.clone() };
        let changed = replace_message(&old, &new).unwrap();
        // (the note has its check line from the first change on, OWN-017: without it only the message changed, in the first version's layout)
        let taken = crate::own::line::take(&changed, &|_| false);
        assert!(matches!(taken.state, crate::own::line::State::Entries(_)), "{changed}");
        assert_eq!(taken.text.trim_end(), old.replace("first\n", "first, edited\n").trim_end(), "only the message changed, in the first version's layout");
        assert!(!is_daily(&old));
        // the state of its messages is unknown: the note is copied whole before a text that differs is written, and not when it is the same (OWN-017)
        let (done, copy) = replace_message_owned(&old, &new).unwrap();
        assert!(copy && done == changed);
        assert_eq!(replace_message_owned(&done, &new), None, "the same text is no change and no copy");
    }

    // spec: CHAT-433
    #[test]
    fn the_line_to_the_neighbours_is_set_and_taken_away() {
        let (e, m) = blk("Back from lunch");
        let text = new_note(&head(Kind::Archive), "T", &[&e], &[m], None);
        let nav = transcript::nav_line(Some("Development 2026-11-26"), None);
        let with = set_nav(&text, nav.clone()).unwrap();
        assert!(with.contains("# T\n\n← [[Development 2026-11-26]]\n\n#### ") && crate::own::line::take(&with, &|_| false).text.trim_end().ends_with("← [[Development 2026-11-26]]"), "{with}");
        assert_eq!(set_nav(&with, nav), None, "already so");
        let both = set_nav(&with, transcript::nav_line(Some("Development 2026-11-26"), Some("Development 2026-11-28"))).unwrap();
        assert_eq!(both.matches("[[Development 2026-11-28]]").count(), 2, "the top and the bottom: {both}");
        assert_eq!(set_nav(&both, None).unwrap(), text, "back to the note without neighbours");
    }

    // spec: CHAT-412, CHAT-404, CHAT-434
    #[test]
    fn titles_and_names_are_safe_names_whatever_the_room_is_called() {
        let mut e = demo_event("Release plan");
        e.sender.name = "Ben: \"B\" <b>".into();
        e.ts = BASE;
        let t = title(Kind::Messages, "Dev/Ops: #1 ?", &e);
        assert!(t.starts_with("20"), "{t}");
        assert!(!t.contains(['/', ':', '"', '?', '#', '<', '>', '*', '|', '\\']), "{t}");
        assert!(t.contains("Release plan"), "{t}");
        assert!(title(Kind::Thread, "R", &e).contains("thread – Release plan"));
        assert_eq!(link_target(std::path::Path::new("Chat/Dev/2026-11/Dev 2026-11-27.md"), "$x:y"), format!("Dev 2026-11-27#^{}", anchor("$x:y")), "by name, not by path");
        // the name of a daily note: no character that a file system or a link by name cannot take
        let stem = room_stem("A/B:C [x] #1 ^y |z| \"q\" <a> * ?  ...");
        assert!(!stem.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|', '[', ']', '#', '^']) && !stem.ends_with(['.', ' ']), "{stem:?}");
        assert_eq!(room_stem("..."), "room");
        assert_eq!(room_stem(""), "room");
        assert!(room_stem(&"x".repeat(300)).len() <= 60);
        assert_eq!(day_name("Development", (2026, 11, 27)), "Development 2026-11-27");
        let with_id = room_stem_with_id("Development", "!abc:demo.test", 4);
        assert!(with_id.starts_with("Development (") && with_id.ends_with(')') && with_id.len() == "Development (xxxx)".len(), "{with_id}");
        assert_eq!(with_id, room_stem_with_id("Development", "!abc:demo.test", 4), "deterministic");
        assert_ne!(with_id, room_stem_with_id("Development", "!other:demo.test", 4));
    }
}
