//! One chat event as the Markdown block of an archive note (CHAT-405): the quoted reply, the text, the
//! attachment and the reactions, the block id `^m-…` of the event at the end (the heading with the
//! sender and the time is the transcript's, CHAT-432). Pure: no vault, no network. The block id is what finds the event
//! again (CHAT-406): the same event gives the same id in every note.

use super::super::*;
use crate::import::local_stamp;
use crate::media::MediaFolder;

/// The block id of an event, as written at the end of the message (`m-` and 16 hex digits). Not the event
/// id itself: that holds characters that no block id may (`$`, `:`, `!`).
pub fn anchor(event_id: &str) -> String {
    format!("m-{:016x}", crate::digest::fnv(event_id))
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

/// The file a line links when the line is only one link or embed (`[[…]]`, `![[…]]`) of a file the archive
/// saves: in the media folder of the vault or its old default (what an older archive wrote, VAULT-053), or in the files folder of a note of a chat folder,
/// `<chat folder>/data/<YYYY>/<MM>/<note> files/<file>` (ADDON-014). The target is a vault path without `..`.
pub fn saved_link(line: &str, media: &MediaFolder) -> Option<std::path::PathBuf> {
    let inner = line.trim().strip_prefix('!').unwrap_or(line.trim()).strip_prefix("[[")?.strip_suffix("]]")?;
    if inner.contains("[[") || inner.contains("]]") {
        return None;
    }
    let target = inner.split(['|', '#']).next().unwrap_or("").trim();
    let parts: Vec<&str> = target.split('/').collect();
    if target.contains(['\\', '\0']) || parts.iter().any(|p| p.is_empty() || *p == ".." || *p == ".") {
        return None;
    }
    let in_media = media.holds_link(target);
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    // …/data/<YYYY>/<MM>/<note> files/<file>
    let in_data = parts.windows(5).any(|w| w[0] == crate::addons::layout::DATA_DIR && digits(w[1], 4) && digits(w[2], 2) && w[3].ends_with(" files"));
    (in_media || in_data).then(|| std::path::PathBuf::from(target))
}

/// The line of a block that links the saved file of its attachment, if it has one: a line that is
/// only a link or an embed of a file the archive saves ([`saved_link`]; the last one: the archive writes it after the text).
pub fn saved_attachment_line(block: &str, media: &MediaFolder) -> Option<String> {
    block.lines().map(str::trim).rev().find(|l| saved_link(l, media).is_some()).map(String::from)
}

/// The text of a message as Markdown: the formatted body as for a post, else the plain text.
fn text_of(m: &Message) -> String {
    let md = match &m.formatted {
        Some(html) => crate::html_markdown::html_to_markdown(html),
        None => m.body.clone(),
    };
    md.lines().map(|l| crate::remote_text::neutralise(&super::transcript::defang(l))).collect::<Vec<_>>().join("\n").trim().to_string()
}

/// "👍 2 (Ada, Ben) · 🎉 1 (Carla)".
fn reactions_line(e: &EventItem) -> String {
    let parts: Vec<String> = e.reactions.iter().map(|r| format!("{} {} ({})", inline(&r.key), r.senders.len(), inline(&r.senders.join(", ")))).collect();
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
    /// the person's blocks directly below the message, as they stand between their markers (OWN-006)
    pub blocks: Vec<String>,
}

/// What an event's content says, as the parts of its block (CHAT-405): the text and the attachment of a message
/// (`*(edited)*` at the end of the latest text), `*Message deleted*`, or the warning of a message that cannot be
/// read; None for a state line. The quotes of a reply and the counters of a thread and of reactions go around it
/// ([`message`]).
fn content_parts(e: &EventItem, attachment: Option<&str>) -> Option<Vec<String>> {
    let mut parts: Vec<String> = vec![];
    match &e.content {
        Content::Redacted => parts.push(DELETED.into()),
        Content::Undecryptable(reason) => parts.push(format!("{WARNING} {}", reason.text())),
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
    Some(parts)
}

/// What a block that cannot be read starts with (CHAT-405).
pub const WARNING: &str = "> [!warning]";

/// What the marker of a message that cannot be vouched for starts with (SEC-052): a callout at the end of the block.
pub const SHIELD: &str = "> [!caution] ";

/// The marker line of an event whose shield says something; None for a sound one.
fn shield_line(e: &EventItem) -> Option<String> {
    e.shield.words().map(|w| format!("{SHIELD}{w}"))
}

/// The block of a deleted message (CHAT-410): all it says.
pub const DELETED: &str = "*Message deleted*";

/// A block of the archive after its message changed where it cannot be seen with the rest (CHAT-438): `old` is the
/// block as it is in the note, `e` the message as the server has it now (its latest text, or deleted). The text and the
/// attachment are made new (a saved file stays linked); what the source of this change does not know stays as it is:
/// the quote of a reply, the mark of a thread, the count of its replies and the reactions. A deleted message is the
/// plain block of a deleted message, as the timeline writes it. None for an event that is no message.
pub fn refreshed(old: &str, e: &EventItem, media: &MediaFolder) -> Option<String> {
    if matches!(e.content, Content::Redacted) {
        return Some(DELETED.into());
    }
    let (lead, core, trail) = split_extras(old);
    let kept = saved_attachment_line(&core, media);
    let parts = content_parts(e, kept.as_deref())?;
    let trail = trail.into_iter().filter(|p| !p.starts_with(SHIELD)).chain(shield_line(e));
    Some(lead.into_iter().chain(parts).chain(trail).collect::<Vec<_>>().join("\n\n"))
}

/// A block as the paragraphs before its text (the quotes of a thread and of a reply), the paragraphs of its text,
/// and the paragraphs after it (the count of a thread's replies, the reactions).
fn split_extras(block: &str) -> (Vec<String>, String, Vec<String>) {
    let mut paras: Vec<&str> = block.split("\n\n").collect();
    let mut lead = vec![];
    while paras.first().is_some_and(|p| !p.contains('\n') && (p.starts_with("> ↳ in thread") || p.starts_with("> ↩ "))) {
        lead.push(paras.remove(0).to_string());
    }
    let mut trail = vec![];
    while paras.len() > 1 && paras.last().is_some_and(|p| !p.contains('\n') && (p.starts_with("Reactions: ") || p.starts_with(SHIELD) || is_thread_count(p))) {
        trail.insert(0, paras.pop().unwrap_or_default().to_string());
    }
    (lead, paras.join("\n\n"), trail)
}

/// "Thread: 4 replies"
fn is_thread_count(p: &str) -> bool {
    p.strip_prefix("Thread: ").and_then(|r| r.strip_suffix(" replies").or_else(|| r.strip_suffix(" reply"))).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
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
        let preview = r.preview.as_deref().map(|p| inline(&crate::ui_text::short(p, 120))).filter(|p| !p.is_empty());
        parts.push(match ((cx.link_of)(&r.event_id), preview) {
            (Some(target), p) => format!("> ↩ **{who}**: [[{target}|{}]]", p.unwrap_or_else(|| "message".into())),
            (None, Some(p)) => format!("> ↩ **{who}**: {p}"),
            (None, None) => format!("> ↩ **{who}**: (message not available)"),
        });
    }
    parts.extend(content_parts(e, attachment)?);
    if let Some(t) = &e.thread {
        parts.push(format!("Thread: {} {}", t.reply_count, if t.reply_count == 1 { "reply" } else { "replies" }));
    }
    if !e.reactions.is_empty() {
        parts.push(reactions_line(e));
    }
    parts.extend(shield_line(e));
    Some(Msg { anchor: anchor(&e.event_id), stamp: local_stamp(e.ts, false), sec: e.ts.rem_euclid(60) as u32, name: inline(&e.sender.name), user: e.sender.user_id.replace(char::is_whitespace, ""), body: parts.join("\n\n"), blocks: vec![] })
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

    // spec: CHAT-539, SEC-052
    #[test]
    fn a_message_that_cannot_be_vouched_for_carries_a_marker_that_a_refresh_keeps_and_updates() {
        use crate::chat::{Reaction, Shield};
        let mut e = demo_event("Back from lunch");
        assert!(!body(&e).contains("[!caution]"), "a sound message has no marker");
        e.shield = Shield::Unverified;
        e.reactions = vec![Reaction { key: "👍".into(), senders: vec!["Ben Weber".into()], own: false }];
        let marked = body(&e);
        assert!(marked.starts_with("Back from lunch.") && marked.ends_with(&format!("{SHIELD}{}", Shield::Unverified.words().unwrap())), "{marked}");
        assert!(marked.contains("Reactions: 👍 1 (Ben Weber)\n\n> [!caution] Not verified"), "{marked}");
        // read again, now sent in the clear: the one marker is the new one, the reactions stay
        let mut now = e.clone();
        now.shield = Shield::InTheClear;
        let again = refreshed(&marked, &now, &MediaFolder::default()).unwrap();
        assert_eq!(again.matches("[!caution]").count(), 1, "{again}");
        assert!(again.contains("Not encrypted") && again.contains("Reactions: 👍 1"), "{again}");
        // and a sound one loses it
        now.shield = Shield::Sound;
        assert!(!refreshed(&marked, &now, &MediaFolder::default()).unwrap().contains("[!caution]"));
    }

    // spec: VAULT-053, CHAT-407
    #[test]
    fn vault_053_the_saved_file_line_is_a_link_into_the_chosen_media_folder_or_the_old_default_and_nothing_else() {
        let media = MediaFolder { dir: "Pics/chat".into(), dated: false };
        for yes in ["![[Pics/chat/a.png]]", "[[Pics/chat/261120_a.pdf|name]]", "![[z_media/2026/11/a.png]]"] {
            assert_eq!(saved_attachment_line(&format!("text\n\n{yes}"), &media).as_deref(), Some(yes), "{yes}");
        }
        for no in ["![[Pics/a.png]]", "[[Pics/chat]]", "[[Other/z_media/a.png]]", "[[Pics/chat/a.png]] and [[Other]]", "![[Pics/chat/../../x.png]]", "see [[Pics/chat/a.png]]"] {
            assert_eq!(saved_attachment_line(&format!("text\n\n{no}"), &media), None, "{no}");
        }
        assert_eq!(saved_attachment_line("[[Pics/chat/a.png]]", &MediaFolder::default()), None, "the default folder does not hold it");
    }

    // spec: CHAT-438, CHAT-440
    #[test]
    fn a_refreshed_block_has_the_new_text_and_keeps_the_quotes_the_count_of_replies_and_the_reactions() {
        use crate::chat::{Reaction, ReplyTo, ThreadSummary};
        let mut e = demo_event("Back from lunch");
        e.in_reply_to = Some(ReplyTo { event_id: "$r:x".into(), sender: "Ben Weber".into(), preview: Some("the plan".into()) });
        e.thread_root = Some("$root:x".into());
        e.thread = Some(ThreadSummary { reply_count: 3, latest_sender: "Ben".into(), latest_preview: "ok".into() });
        e.reactions = vec![Reaction { key: "👍".into(), senders: vec!["Ben Weber".into()], own: false }];
        let old = body(&e);
        assert!(old.starts_with("> ↳ in thread\n\n> ↩ **Ben Weber**: the plan\n\nBack from lunch.") && old.ends_with("Thread: 3 replies\n\nReactions: 👍 1 (Ben Weber)"), "{old}");
        // what the source knows of an edit: the content, none of the rest
        let mut edited = demo_event("Back from lunch");
        edited.content = Content::Message(Message { kind: MsgKind::Text, body: "Back from lunch, late.\n\nSecond paragraph.".into(), formatted: None, edited: true, attachment: None });
        let now = refreshed(&old, &edited, &MediaFolder::default()).unwrap();
        // the same as the message written again with everything the timeline knows
        let whole = EventItem { content: edited.content.clone(), ..e.clone() };
        assert_eq!(now, body(&whole));
        assert!(now.contains("Back from lunch, late.\n\nSecond paragraph.\n\n*(edited)*\n\nThread: 3 replies"), "{now}");
        // read again: nothing changes
        assert_eq!(refreshed(&now, &edited, &MediaFolder::default()).as_deref(), Some(now.as_str()));
        // a deleted message keeps nothing of the text, the quote or the reactions
        let mut gone = edited.clone();
        gone.content = Content::Redacted;
        assert_eq!(refreshed(&now, &gone, &MediaFolder::default()).as_deref(), Some("*Message deleted*"));
        // a message that was not readable is read at last
        assert!(refreshed("> [!warning] Unable to decrypt: x", &edited, &MediaFolder::default()).unwrap().starts_with("Back from lunch, late."));
        // a state line is no message
        let mut state = edited.clone();
        state.content = Content::State("Ben joined".into());
        assert_eq!(refreshed(&now, &state, &MediaFolder::default()), None);
    }

    // spec: CHAT-438
    #[test]
    fn a_refreshed_block_keeps_the_saved_file_of_its_attachment_and_a_text_paragraph_that_looks_like_a_count_is_text() {
        let pic = demo_event("build-graph");
        let linked = message(&pic, Some("![[z_media/2026/11/build-graph.png]]"), &no_links()).unwrap().body;
        assert!(linked.contains("![[z_media/2026/11/build-graph.png]]"), "{linked}");
        let mut caption = pic.clone();
        if let Content::Message(m) = &mut caption.content {
            m.body = "A new caption".into();
        }
        let now = refreshed(&linked, &caption, &MediaFolder::default()).unwrap();
        assert!(now.contains("A new caption") && now.contains("![[z_media/2026/11/build-graph.png]]") && !now.contains("not saved"), "{now}");
        // a paragraph of the text that only looks like a mark of the archive is text: counts are "Thread: N reply|replies" at the end
        let (lead, core, trail) = split_extras("Hello\n\nReactions: none\n\nThread: lots\n\nThread: 1 reply");
        assert_eq!((lead.len(), trail.len()), (0, 1), "{core}");
        assert_eq!(core, "Hello\n\nReactions: none\n\nThread: lots");
        assert!(is_thread_count("Thread: 12 replies") && is_thread_count("Thread: 1 reply") && !is_thread_count("Thread:  replies") && !is_thread_count("Thread: x reply"));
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

    // spec: ADDON-014
    #[test]
    fn addon_014_a_file_in_the_files_folder_of_a_note_of_the_chat_folder_is_a_saved_file_and_nothing_else_is() {
        let ok = "![[addons/Chat/data/2026/11/Dev 2026-11-27 files/a b.png]]";
        assert_eq!(saved_link(ok, &MediaFolder::default()), Some(std::path::PathBuf::from("addons/Chat/data/2026/11/Dev 2026-11-27 files/a b.png")));
        assert_eq!(saved_attachment_line(&format!("text\n\n{ok}"), &MediaFolder::default()).as_deref(), Some(ok));
        assert!(saved_link("[[z_media/2026/11/a.pdf|a]]", &MediaFolder::default()).is_some(), "an older archive's file is one too");
        for no in [
            "[[Notes/Dev.md]]",
            "[[addons/Chat/data/2026/11/Dev/a.png]]",
            "[[addons/Chat/data/26/11/Dev files/a.png]]",
            "[[addons/Chat/data/2026/11/Dev files/../../../../x.png]]",
            "[[a/data/2026/11/x files/a]] and [[b]]",
            "[[z_media]]",
            "see [[z_media/a.png]]",
            "[[addons/Chat/data/2026/11/x files/a\\b.png]]",
        ] {
            assert_eq!(saved_link(no, &MediaFolder::default()), None, "{no}");
        }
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
        assert_eq!(saved_attachment_line(&saved, &MediaFolder::default()).as_deref(), Some("[[z_media/2026/11/261120_report.pdf]]"));
        assert_eq!(saved_attachment_line(&not, &MediaFolder::default()), None);
        let pic = message(&demo_event("build-graph"), Some("![[z_media/2026/11/261120_build-graph.png]]"), &no_links()).unwrap().body;
        assert_eq!(pic, "![[z_media/2026/11/261120_build-graph.png]]", "a picture is embedded, the file's name is no caption");
        assert_eq!(saved_attachment_line(&pic, &MediaFolder::default()).as_deref(), Some("![[z_media/2026/11/261120_build-graph.png]]"));
        // a caption is kept
        let mut cap = demo_event("build-graph");
        if let Content::Message(m) = &mut cap.content {
            m.body = "The build graph".into();
        }
        assert_eq!(body(&cap), "The build graph\n\n_Attachment not saved: build-graph.png (200 kB)_");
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

    // spec: SEC-041
    #[test]
    fn sec_041_a_message_never_writes_raw_html_a_live_link_or_a_file_address_and_a_less_than_sign_stays() {
        let evil = "<meta http-equiv=refresh content=0> <script src=/a.js></script> ![[Private/plan]] file:///etc/passwd <!-- c -->";
        let escaped = evil.replace('<', "&lt;").replace('>', "&gt;");
        for (plain, formatted) in [(evil.to_string(), None), (String::new(), Some(format!("<p>{escaped} a &lt; b</p>")))] {
            let mut e = demo_event("Back from lunch");
            if let Content::Message(m) = &mut e.content {
                m.body = if plain.is_empty() { "x".into() } else { format!("{plain} a < b") };
                m.formatted = formatted;
            }
            let b = body(&e);
            for (i, _) in b.match_indices('<') {
                let tag = b[i + 1..].chars().next().is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'));
                assert!(!tag || b[..i].ends_with('\\'), "raw HTML in {b}");
            }
            assert!(!b.contains("![[") && !b.to_ascii_lowercase().contains("file:/") && b.contains("a < b"), "{b}");
        }
    }
}
