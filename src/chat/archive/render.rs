//! One chat event as the Markdown block of an archive note (CHAT-405): the quoted reply, the text, the
//! attachment and the reactions, the block id `^m-…` of the event at the end (the heading with the
//! sender and the time is the transcript's, CHAT-432). Pure: no vault, no network. The block id is what finds the event
//! again (CHAT-406): the same event gives the same id in every note.

use super::super::*;
use crate::import::local_stamp;

/// The block id of an event, as written at the end of the message (`m-` and 16 hex digits). Not the event
/// id itself: that holds characters that no block id may (`$`, `:`, `!`).
pub fn anchor(event_id: &str) -> String {
    format!("m-{:016x}", crate::social::images::fnv(event_id))
}

/// The block id a line ends with, or is (the line starts at the left edge and is no quote). The id is
/// returned with its `m-`.
pub fn anchor_of_line(line: &str) -> Option<&str> {
    if line.starts_with(char::is_whitespace) || line.starts_with('>') {
        return None;
    }
    let text = line.trim_end();
    let id = text.rsplit_once(" ^").map(|(_, id)| id).or_else(|| text.strip_prefix('^'))?;
    let hex = id.strip_prefix("m-")?;
    (hex.len() == 16 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))).then_some(id)
}

/// A text for one line of Markdown: no line break, and no character that starts emphasis, a link or
/// a block id.
pub fn inline(s: &str) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::with_capacity(one.len());
    for c in one.chars() {
        if matches!(c, '*' | '_' | '[' | ']' | '`' | '^' | '|' | '\\' | '<') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// What a block needs from its surroundings.
pub struct Cx<'a> {
    /// the note and block id (`Note#^m-…`) of an event that is archived already, to link a reply to it
    pub link_of: &'a dyn Fn(&str) -> Option<String>,
}

/// The line that stands for an attachment that was not saved.
pub fn missing_attachment(a: &Attachment) -> String {
    format!("_Attachment not saved: {} ({})_", inline(&a.name), crate::media::download::size_text(a.size))
}

/// The line of a block that links the saved file of its attachment, if it has one: a line that is
/// only a link or an embed of a file in the media folder.
pub fn saved_attachment_line(block: &str) -> Option<String> {
    let dir = format!("[[{}/", crate::media::MEDIA_DIR);
    block.lines().map(str::trim).find(|l| (l.starts_with(&dir) || l.starts_with(&format!("!{dir}"))) && l.ends_with("]]")).map(String::from)
}

/// The text of a message as Markdown: the formatted body as for a post, else the plain text.
fn text_of(m: &Message) -> String {
    let md = match &m.formatted {
        Some(html) => crate::social::markup::html_to_markdown(html),
        None => m.body.clone(),
    };
    md.lines().map(super::transcript::defang).collect::<Vec<_>>().join("\n").trim().to_string()
}

/// "👍 2 (Ada, Ben) · 🎉 1 (Carla)".
fn reactions_line(e: &EventItem) -> String {
    let parts: Vec<String> = e.reactions.iter().map(|r| format!("{} {} ({})", r.key, r.senders.len(), inline(&r.senders.join(", ")))).collect();
    format!("Reactions: {}", parts.join(" · "))
}

/// One message of an archive note (CHAT-405, CHAT-432): who wrote it and when, the block id that
/// identifies it, and its text. How it is headed (a heading of the sender, or only the time when it
/// follows a message of the same sender) and where its id goes is the transcript's business
/// ([`super::transcript`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Msg {
    /// `m-…`
    pub anchor: String,
    /// "2026-11-20 14:05" (local time)
    pub stamp: String,
    /// seconds of the message's time, for the order of messages of one minute (0 when not known)
    pub sec: u32,
    /// the sender's name, escaped for one line of Markdown
    pub name: String,
    /// the sender's Matrix user id (empty when the note does not say)
    pub user: String,
    /// the paragraphs of the message, without blank lines around them and without its block id
    pub body: String,
}

/// The message of an event; None for an event that is no message (a state line: "Ben joined" is
/// not archived). `attachment`: the line that links the saved file of the event's attachment;
/// without one the message says it was not saved.
pub fn message(e: &EventItem, attachment: Option<&str>, cx: &Cx) -> Option<Msg> {
    if matches!(e.content, Content::State(_)) {
        return None;
    }
    let mut parts: Vec<String> = vec![];
    if let Some(root) = e.thread_root.as_deref().filter(|r| *r != e.event_id) {
        parts.push(match (cx.link_of)(root) {
            Some(target) => format!("> ↳ in thread: [[{target}|thread]]"),
            None => "> ↳ in thread".into(),
        });
    }
    if let Some(r) = &e.in_reply_to {
        let who = inline(&r.sender);
        let preview = r.preview.as_deref().map(|p| inline(&crate::social::feed_ui::short(p, 120))).filter(|p| !p.is_empty());
        parts.push(match ((cx.link_of)(&r.event_id), preview) {
            (Some(target), p) => format!("> ↩ **{who}**: [[{target}|{}]]", p.unwrap_or_else(|| "message".into())),
            (None, Some(p)) => format!("> ↩ **{who}**: {p}"),
            (None, None) => format!("> ↩ **{who}**: (message not available)"),
        });
    }
    match &e.content {
        Content::Redacted => parts.push("*Message deleted*".into()),
        Content::Undecryptable(reason) => parts.push(format!("> [!warning] {}", reason.text())),
        Content::State(_) => return None,
        Content::Message(m) => {
            let text = text_of(m);
            match (&m.attachment, m.kind) {
                (Some(a), _) => {
                    // the caption, when the body is more than the file's name
                    if !text.is_empty() && text != a.name {
                        parts.push(text);
                    }
                    parts.push(attachment.map(String::from).unwrap_or_else(|| missing_attachment(a)));
                }
                (None, MsgKind::Emote) => parts.push(format!("*{} {}*", inline(&e.sender.name), inline(&m.body))),
                (None, MsgKind::Notice) => parts.push(format!("**Notice:** {text}")),
                (None, _) => parts.push(text),
            }
            if m.edited {
                // subtle: at the end of the text, not a line of its own
                match parts.last_mut().filter(|l| !l.starts_with("![[") && !l.starts_with("[[") && !l.starts_with('>') && !l.starts_with("_Attachment") && !l.contains('\n') && !l.starts_with("```") && !l.starts_with("    ")) {
                    Some(last) => last.push_str(" *(edited)*"),
                    None => parts.push("*(edited)*".into()),
                }
            }
        }
    }
    if let Some(t) = &e.thread {
        parts.push(format!("Thread: {} {}", t.reply_count, if t.reply_count == 1 { "reply" } else { "replies" }));
    }
    if !e.reactions.is_empty() {
        parts.push(reactions_line(e));
    }
    Some(Msg { anchor: anchor(&e.event_id), stamp: local_stamp(e.ts, false), sec: e.ts.rem_euclid(60) as u32, name: inline(&e.sender.name), user: e.sender.user_id.replace(char::is_whitespace, ""), body: parts.join("\n\n") })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::chat::fake::{FakeData, DEV, THREAD_ROOT};

    pub const BASE: i64 = 1_800_000_000;

    /// An event of the demo room by what it says (the beginning of its text or file name).
    pub fn demo_event(start: &str) -> EventItem {
        let data = FakeData::demo(BASE);
        data.events[DEV]
            .iter()
            .find(|e| match &e.content {
                Content::Message(m) => m.body.starts_with(start),
                _ => false,
            })
            .unwrap_or_else(|| panic!("no event {start}"))
            .clone()
    }

    pub fn no_links() -> Cx<'static> {
        Cx { link_of: &|_| None }
    }

    fn msg(e: &EventItem) -> Msg {
        message(e, None, &no_links()).unwrap()
    }

    fn body(e: &EventItem) -> String {
        msg(e).body
    }

    // spec: CHAT-405
    #[test]
    fn the_block_id_is_the_same_for_the_same_event_and_a_line_with_one_is_a_header() {
        assert_eq!(anchor("$a:x"), anchor("$a:x"));
        assert_ne!(anchor("$a:x"), anchor("$b:x"));
        assert_eq!(anchor("$a:x").len(), 18);
        let line = format!("**14:05** Ben · @ben:x ^{}", anchor("$a:x"));
        assert_eq!(anchor_of_line(&line), Some(anchor("$a:x").as_str()));
        assert_eq!(anchor_of_line(&format!("*14:07* ^{}", anchor("$a:x"))), Some(anchor("$a:x").as_str()), "a header of only the time");
        assert_eq!(anchor_of_line(&format!("last line of a message ^{}", anchor("$a:x"))), Some(anchor("$a:x").as_str()), "the id ends the last line");
        assert_eq!(anchor_of_line(&format!("^{}", anchor("$a:x"))), Some(anchor("$a:x").as_str()), "or is a line of its own");
        assert_eq!(anchor_of_line(&format!("> {line}")), None, "a quote is no header");
        assert_eq!(anchor_of_line(&format!("  {line}")), None);
        assert_eq!(anchor_of_line("text ^m-123"), None);
        assert_eq!(anchor_of_line("text ^m-0123456789abcdeg"), None);
        // a message that says such a line does not make a second block, nor a day heading or the line to the neighbours
        let mut e = demo_event("Back from lunch");
        if let Content::Message(m) = &mut e.content {
            m.body = format!("look\n{line}\n## 2026-11-20 Fri\n← [[A]] · [[B]] →\n#### 09:12 · Ben\n*09:14*\n*@ben:x*\n^m-0123456789abcdef\nends like one ^m-0123456789abcdef");
        }
        let b = body(&e);
        assert_eq!(b.lines().filter(|l| anchor_of_line(l).is_some()).count(), 0, "{b}");
        assert!(!b.lines().any(|l| super::super::transcript::is_structure(l) || super::super::transcript::is_nav(l)), "{b}");
        assert!(b.contains("\\#### 09:12 · Ben\n\\*09:14*\n\\*@ben:x*\n\\^m-0123456789abcdef\nends like one \\^m-0123456789abcdef"), "{b}");
    }

    // spec: CHAT-405, CHAT-432
    #[test]
    fn a_text_message_has_its_time_sender_and_text() {
        let m = msg(&demo_event("Back from lunch"));
        assert_eq!((m.name.as_str(), m.user.as_str(), m.body.as_str()), ("Ada Demo", "@ada:demo.test", "Back from lunch."));
        assert!(m.stamp.starts_with("20") && m.stamp.len() == 16 && m.anchor.starts_with("m-"), "{m:?}");
    }

    // spec: CHAT-405
    #[test]
    fn a_formatted_message_keeps_its_bold_link_and_code_as_markdown() {
        let b = body(&demo_event("Release plan"));
        assert_eq!(b, "**Release plan**: see [the plan](https://demo.test/plan), then run `cargo test`.");
    }

    // spec: CHAT-405
    #[test]
    fn an_emote_and_a_notice_are_marked_as_what_they_are() {
        assert_eq!(body(&demo_event("waves")), "*Ben Weber waves at everyone*");
        assert_eq!(body(&demo_event("Build #812")), "**Notice:** Build #812 passed (14 tests added)");
    }

    // spec: CHAT-405, CHAT-432
    #[test]
    fn an_edit_shows_its_latest_text_and_says_so_at_the_end_of_the_text() {
        assert_eq!(body(&demo_event("Standup")), "Standup is at 10:30 now (moved from 10:00). *(edited)*");
        // an edited message with no text of its own says so on a line
        let mut e = demo_event("report.pdf");
        if let Content::Message(m) = &mut e.content {
            m.edited = true;
        }
        assert!(body(&e).ends_with("\n\n*(edited)*"), "{}", body(&e));
    }

    // spec: CHAT-405
    #[test]
    fn a_deleted_message_says_so_and_an_unreadable_one_says_why_and_never_shows_made_up_text() {
        let data = FakeData::demo(BASE);
        let redacted = data.events[DEV].iter().find(|e| e.content == Content::Redacted).unwrap();
        assert_eq!(body(redacted), "*Message deleted*");
        let utd = data.events[DEV].iter().find(|e| matches!(e.content, Content::Undecryptable(_))).unwrap();
        assert_eq!(body(utd), "> [!warning] Unable to decrypt: the sender has not shared the key for this message with this device yet");
    }

    // spec: CHAT-405, CHAT-432
    #[test]
    fn a_reply_quotes_the_message_and_links_it_when_it_is_archived() {
        let e = demo_event("Agreed");
        let plain = body(&e);
        assert!(plain.starts_with("> ↩ **Ben Weber**: Release plan: see the plan, then run cargo test.\n\n"), "{plain}");
        let replied = e.in_reply_to.as_ref().unwrap().event_id.clone();
        let linked = message(&e, None, &Cx { link_of: &|id| (id == replied).then(|| "Dev 2026-11#^m-1".to_string()) }).unwrap().body;
        assert!(linked.contains("> ↩ **Ben Weber**: [[Dev 2026-11#^m-1|Release plan: see the plan, then run cargo test.]]"), "{linked}");
        let mut gone = e.clone();
        gone.in_reply_to.as_mut().unwrap().preview = None;
        assert!(body(&gone).contains("> ↩ **Ben Weber**: (message not available)"));
    }

    // spec: CHAT-432, CHAT-405
    #[test]
    fn a_message_of_a_thread_is_marked_and_links_the_root_when_it_is_archived() {
        let all = FakeData::demo(BASE).events[DEV].clone();
        let reply = all.iter().find(|e| e.thread_root.as_deref() == Some(THREAD_ROOT)).unwrap();
        assert!(body(reply).starts_with("> ↳ in thread\n\n"), "{}", body(reply));
        let linked = message(reply, None, &Cx { link_of: &|id| (id == THREAD_ROOT).then(|| "Dev 2026-11-20#^m-9".to_string()) }).unwrap().body;
        assert!(linked.starts_with("> ↳ in thread: [[Dev 2026-11-20#^m-9|thread]]\n\n"), "{linked}");
        let root = all.iter().find(|e| e.event_id == THREAD_ROOT).unwrap();
        assert!(!body(root).contains("in thread"), "the root is not in a thread of its own");
    }

    // spec: CHAT-405
    #[test]
    fn reactions_and_a_thread_are_summarized() {
        let b = body(&demo_event("Sounds good"));
        assert!(b.ends_with("Reactions: 👍 2 (Ben Weber, Carla Ruiz) · 🎉 2 (Ben Weber, Ada Demo)"), "{b}");
        let root = FakeData::demo(BASE).events[DEV].iter().find(|e| e.event_id == THREAD_ROOT).unwrap().clone();
        assert!(body(&root).ends_with("\n\nThread: 3 replies"));
    }

    // spec: CHAT-405, CHAT-407
    #[test]
    fn an_attachment_is_linked_when_saved_and_says_it_was_not_when_it_was_not() {
        let e = demo_event("report.pdf");
        let not = body(&e);
        assert_eq!(not, "_Attachment not saved: report.pdf (2 MB)_");
        let saved = message(&e, Some("[[z_media/2026/11/261120_report.pdf]]"), &no_links()).unwrap().body;
        assert_eq!(saved, "[[z_media/2026/11/261120_report.pdf]]");
        assert_eq!(saved_attachment_line(&saved).as_deref(), Some("[[z_media/2026/11/261120_report.pdf]]"));
        assert_eq!(saved_attachment_line(&not), None);
        let pic = message(&demo_event("build-graph"), Some("![[z_media/2026/11/261120_build-graph.png]]"), &no_links()).unwrap().body;
        assert_eq!(pic, "![[z_media/2026/11/261120_build-graph.png]]", "a picture is embedded, the file's name is no caption");
        assert_eq!(saved_attachment_line(&pic).as_deref(), Some("![[z_media/2026/11/261120_build-graph.png]]"));
        // a caption is kept
        let mut cap = demo_event("build-graph");
        if let Content::Message(m) = &mut cap.content {
            m.body = "The build graph".into();
        }
        assert_eq!(body(&cap), "The build graph\n\n_Attachment not saved: build-graph.png (84 kB)_");
    }

    // spec: CHAT-405
    #[test]
    fn a_state_line_is_not_archived_and_names_with_markdown_characters_are_escaped() {
        let data = FakeData::demo(BASE);
        let state = data.events[DEV].iter().find(|e| matches!(e.content, Content::State(_))).unwrap();
        assert_eq!(message(state, None, &no_links()), None);
        assert_eq!(inline("a*b_c [d] |e|\nf"), "a\\*b\\_c \\[d\\] \\|e\\| f");
        let mut e = demo_event("Back from lunch");
        e.sender.name = "Ada *the* [Great]".into();
        assert_eq!(msg(&e).name, "Ada \\*the\\* \\[Great\\]");
    }
}
