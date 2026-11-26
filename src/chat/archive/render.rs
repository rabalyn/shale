//! One chat event as the Markdown block of an archive note (CHAT-405): a header line with the
//! sender, the time and the block id `^m-…` of the event, then the quoted reply, the text, the
//! attachment and the reactions. Pure: no vault, no network. The block id is what finds the event
//! again (CHAT-406): the same event gives the same id in every note.

use super::super::*;
use crate::import::local_stamp;

/// The block id of an event, as written after the header (`m-` and 16 hex digits). Not the event
/// id itself: that holds characters that no block id may (`$`, `:`, `!`).
pub fn anchor(event_id: &str) -> String {
    format!("m-{:016x}", crate::social::images::fnv(event_id))
}

/// The block id a line ends with, when it is the header line of a block (the line starts at the left
/// edge and is no quote). The id is returned with its `m-`.
pub fn anchor_of_line(line: &str) -> Option<&str> {
    if line.starts_with(char::is_whitespace) || line.starts_with('>') {
        return None;
    }
    let (_, id) = line.trim_end().rsplit_once(" ^")?;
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
    md.lines().map(defang).collect::<Vec<_>>().join("\n").trim().to_string()
}

/// A line of text that would read as the header of a block is changed so that it does not.
fn defang(line: &str) -> String {
    if anchor_of_line(line).is_some() {
        line.replacen(" ^m-", " \\^m-", 1)
    } else {
        line.to_string()
    }
}

/// "👍 2 (Ada, Ben) · 🎉 1 (Carla)".
fn reactions_line(e: &EventItem) -> String {
    let parts: Vec<String> = e.reactions.iter().map(|r| format!("{} {} ({})", r.key, r.senders.len(), inline(&r.senders.join(", ")))).collect();
    format!("Reactions: {}", parts.join(" · "))
}

/// The Markdown block of an event, without a line break at its end; None for an event that is no
/// message (a state line: "Ben joined" is not archived). `attachment`: the line that links the
/// saved file of the event's attachment; without one the block says it was not saved.
pub fn block(e: &EventItem, attachment: Option<&str>, cx: &Cx) -> Option<String> {
    if matches!(e.content, Content::State(_)) {
        return None;
    }
    let mut parts = vec![format!("**{}** · {} · {} ^{}", inline(&e.sender.name), local_stamp(e.ts, false), e.sender.user_id.replace(char::is_whitespace, ""), anchor(&e.event_id))];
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
                parts.push("*(edited)*".into());
            }
        }
    }
    if let Some(t) = &e.thread {
        parts.push(format!("Thread: {} {}", t.reply_count, if t.reply_count == 1 { "reply" } else { "replies" }));
    }
    if !e.reactions.is_empty() {
        parts.push(reactions_line(e));
    }
    Some(parts.join("\n\n"))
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

    fn body(e: &EventItem) -> String {
        block(e, None, &no_links()).unwrap()
    }

    // spec: CHAT-405
    #[test]
    fn the_block_id_is_the_same_for_the_same_event_and_a_line_with_one_is_a_header() {
        assert_eq!(anchor("$a:x"), anchor("$a:x"));
        assert_ne!(anchor("$a:x"), anchor("$b:x"));
        assert_eq!(anchor("$a:x").len(), 18);
        let line = format!("**Ben** · 2026-11-20 14:05 · @ben:x ^{}", anchor("$a:x"));
        assert_eq!(anchor_of_line(&line), Some(anchor("$a:x").as_str()));
        assert_eq!(anchor_of_line(&format!("> {line}")), None, "a quote is no header");
        assert_eq!(anchor_of_line(&format!("  {line}")), None);
        assert_eq!(anchor_of_line("text ^m-123"), None);
        assert_eq!(anchor_of_line("text ^m-0123456789abcdeg"), None);
        // a message that says such a line does not make a second block
        let mut e = demo_event("Back from lunch");
        if let Content::Message(m) = &mut e.content {
            m.body = format!("look\n{line}");
        }
        let b = body(&e);
        assert_eq!(b.lines().filter(|l| anchor_of_line(l).is_some()).count(), 1, "{b}");
    }

    // spec: CHAT-405
    #[test]
    fn a_text_message_is_a_header_and_its_text() {
        let b = body(&demo_event("Back from lunch"));
        let (head, text) = b.split_once("\n\n").unwrap();
        assert!(head.starts_with("**Ada Demo** · 20") && head.contains(" · @ada:demo.test ^m-"), "{b}");
        assert_eq!(text, "Back from lunch.");
    }

    // spec: CHAT-405
    #[test]
    fn a_formatted_message_keeps_its_bold_link_and_code_as_markdown() {
        let b = body(&demo_event("Release plan"));
        assert!(b.ends_with("**Release plan**: see [the plan](https://demo.test/plan), then run `cargo test`."), "{b}");
    }

    // spec: CHAT-405
    #[test]
    fn an_emote_and_a_notice_are_marked_as_what_they_are() {
        assert!(body(&demo_event("waves")).ends_with("\n\n*Ben Weber waves at everyone*"));
        assert!(body(&demo_event("Build #812")).ends_with("\n\n**Notice:** Build #812 passed (14 tests added)"));
    }

    // spec: CHAT-405
    #[test]
    fn an_edit_shows_its_latest_text_and_says_so() {
        let b = body(&demo_event("Standup"));
        assert!(b.ends_with("Standup is at 10:30 now (moved from 10:00).\n\n*(edited)*"), "{b}");
    }

    // spec: CHAT-405
    #[test]
    fn a_deleted_message_says_so_and_an_unreadable_one_says_why_and_never_shows_made_up_text() {
        let data = FakeData::demo(BASE);
        let redacted = data.events[DEV].iter().find(|e| e.content == Content::Redacted).unwrap();
        assert!(body(redacted).ends_with("\n\n*Message deleted*"));
        let utd = data.events[DEV].iter().find(|e| matches!(e.content, Content::Undecryptable(_))).unwrap();
        let b = body(utd);
        assert!(b.ends_with("\n\n> [!warning] Unable to decrypt: the sender has not shared the key for this message with this device yet"), "{b}");
        assert_eq!(b.split("\n\n").count(), 2, "the header and the placeholder: nothing else");
    }

    // spec: CHAT-405
    #[test]
    fn a_reply_quotes_the_message_and_links_it_when_it_is_archived() {
        let e = demo_event("Agreed");
        let plain = body(&e);
        assert!(plain.contains("\n\n> ↩ **Ben Weber**: Release plan: see the plan, then run cargo test.\n\n"), "{plain}");
        let replied = e.in_reply_to.as_ref().unwrap().event_id.clone();
        let linked = block(&e, None, &Cx { link_of: &|id| (id == replied).then(|| "Dev 2026-11#^m-1".to_string()) }).unwrap();
        assert!(linked.contains("> ↩ **Ben Weber**: [[Dev 2026-11#^m-1|Release plan: see the plan, then run cargo test.]]"), "{linked}");
        let mut gone = e.clone();
        gone.in_reply_to.as_mut().unwrap().preview = None;
        assert!(body(&gone).contains("> ↩ **Ben Weber**: (message not available)"));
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
        assert!(not.ends_with("\n\n_Attachment not saved: report.pdf (2 MB)_"), "{not}");
        let saved = block(&e, Some("[[z_media/2026/11/261120_report.pdf]]"), &no_links()).unwrap();
        assert!(saved.ends_with("\n\n[[z_media/2026/11/261120_report.pdf]]"), "{saved}");
        assert_eq!(saved_attachment_line(&saved).as_deref(), Some("[[z_media/2026/11/261120_report.pdf]]"));
        assert_eq!(saved_attachment_line(&not), None);
        let pic = block(&demo_event("build-graph"), Some("![[z_media/2026/11/261120_build-graph.png]]"), &no_links()).unwrap();
        assert!(pic.ends_with("\n\n![[z_media/2026/11/261120_build-graph.png]]") && !pic.contains("\n\nbuild-graph.png\n"), "the file's name is no caption: {pic}");
        assert_eq!(saved_attachment_line(&pic).as_deref(), Some("![[z_media/2026/11/261120_build-graph.png]]"));
        // a caption is kept
        let mut cap = demo_event("build-graph");
        if let Content::Message(m) = &mut cap.content {
            m.body = "The build graph".into();
        }
        assert!(block(&cap, None, &no_links()).unwrap().contains("\n\nThe build graph\n\n_Attachment not saved"));
    }

    // spec: CHAT-405
    #[test]
    fn a_state_line_is_not_archived_and_names_with_markdown_characters_are_escaped() {
        let data = FakeData::demo(BASE);
        let state = data.events[DEV].iter().find(|e| matches!(e.content, Content::State(_))).unwrap();
        assert_eq!(block(state, None, &no_links()), None);
        assert_eq!(inline("a*b_c [d] |e|\nf"), "a\\*b\\_c \\[d\\] \\|e\\| f");
        let mut e = demo_event("Back from lunch");
        e.sender.name = "Ada *the* [Great]".into();
        assert!(body(&e).starts_with("**Ada \\*the\\* \\[Great\\]** · "));
    }
}
