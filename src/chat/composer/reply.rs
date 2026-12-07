//! Replies, and the way into a thread's box (CHAT-535, CHAT-536, #847).
//!
//! The menu of a message that can be read has **Reply**: a strip above the box says "Replying to ‹sender›: ‹first line›"
//! with a cross to drop it, and what is sent leaves as one [`ChatCommand::Reply`](crate::chat::ChatCommand::Reply) that
//! `matrix/chat_send.rs` hands to `Timeline::send_reply` (the `m.in_reply_to` relation and the mention of the person
//! answered, which the SDK adds). The strip is part of the held message: Undo gives text and strip back. **Reply in
//! thread** opens the thread's panel for the message, with the keyboard in its box.

use super::{BoxRef, Composer};
use crate::chat::state::ChatState;
use crate::chat::{Content, EventItem, TimelineId};
use crate::theme;
use eframe::egui::{Rect, RichText, Ui};

/// The longest the quoted first line is in the strip.
const PREVIEW: usize = 80;

/// The message a box answers: its event id, who wrote it and the beginning of it, as the strip shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyOf {
    pub event: String,
    pub sender: String,
    pub preview: String,
}

/// The first line of a message's text, shortened (CHAT-535).
pub fn first_line(body: &str) -> String {
    crate::ui_text::short(body.lines().find(|l| !l.trim().is_empty()).unwrap_or(""), PREVIEW)
}

/// What the strip says: "Replying to Ben: the first line".
pub fn strip_text(r: &ReplyOf) -> String {
    if r.preview.is_empty() {
        format!("Replying to {}", r.sender)
    } else {
        format!("Replying to {}: {}", r.sender, r.preview)
    }
}

/// What a reply to this message is, when the menu offers **Reply** (CHAT-535): a message the server has that can be read,
/// not a deleted or an undecryptable one, not a room change, and not a local echo (it has no event id yet).
pub fn reply_to(e: &EventItem) -> Option<ReplyOf> {
    match &e.content {
        Content::Message(m) if e.send.is_none() => Some(ReplyOf { event: e.event_id.clone(), sender: e.sender.name.clone(), preview: first_line(&m.body) }),
        _ => None,
    }
}

/// The root of the thread that a reply in a thread to this message belongs to: the message's own thread when it is part
/// of one, else the message itself (its first reply makes it the root, CHAT-536).
pub fn thread_root_of(e: &EventItem) -> String {
    e.thread_root.clone().unwrap_or_else(|| e.event_id.clone())
}

impl Composer {
    /// Begin to answer a message in a box (CHAT-535). A box that edits leaves the edit first (its parked text comes back).
    pub fn begin_reply(&mut self, b: impl Into<BoxRef>, of: ReplyOf) {
        let b = b.into();
        self.cancel_edit(&b);
        let draft = self.draft(&b);
        draft.reply = Some(of);
        draft.focus = true;
    }

    /// Drop the strip of a box (the cross).
    pub fn cancel_reply(&mut self, b: impl Into<BoxRef>) {
        if let Some(d) = self.drafts.get_mut(&b.into()) {
            d.reply = None;
        }
    }

    /// What a box answers.
    pub fn replying(&self, b: impl Into<BoxRef>) -> Option<&ReplyOf> {
        self.drafts.get(&b.into()).and_then(|d| d.reply.as_ref())
    }

    /// The keyboard goes to the box when it is next drawn (the thread's panel was opened for it, CHAT-536).
    pub fn focus_box(&mut self, b: impl Into<BoxRef>) {
        self.draft(b).focus = true;
    }

    /// A reply that was undone or could not be handed over goes back to its box with its strip when the box has none
    /// (and does not edit); otherwise its text goes in front of what is there, as a new message's does.
    pub fn put_back_reply(&mut self, b: impl Into<BoxRef>, of: ReplyOf, text: &str) {
        let b = b.into();
        let draft = self.draft(&b);
        if draft.reply.is_none() && draft.editing.is_none() {
            draft.reply = Some(of);
        }
        self.put_back(&b, text);
    }
}

/// The strip above a box that answers a message (CHAT-535): "Replying to ‹sender›: ‹first line›" with a cross. True when the
/// cross was clicked.
pub fn strip(ui: &mut Ui, st: &ChatState, b: &BoxRef, rects: &mut Vec<(String, Rect)>) -> bool {
    let Some(of) = st.composer.replying(b) else { return false };
    let pal = theme::palette();
    let mut cross = false;
    ui.horizontal_wrapped(|ui| {
        let l = ui.label(RichText::new(format!("↩ {}", strip_text(of))).color(pal.muted));
        rects.push(("reply-strip".into(), l.rect));
        let c = crate::clickable::pointer(ui.small_button("✕")).on_hover_text("Drop the reply");
        rects.push(("reply-cancel".into(), c.rect));
        cross = c.clicked();
    });
    cross
}

/// What the menu of a message asked for (CHAT-535, CHAT-536), done after the frame.
#[derive(Default)]
pub struct Asked {
    /// **Reply**: the timeline of the message (the room's, or a thread's: its box answers) and what is answered
    pub reply: Option<(TimelineId, ReplyOf)>,
    /// **Reply in thread**: the root of the thread whose panel is opened
    pub thread: Option<String>,
}

/// The entries **Reply** and **Reply in thread** of a message's menu (CHAT-535, CHAT-536); the panel of a thread has no
/// second thread to open. True when anything was drawn, so that the caller puts a separator after it.
pub fn menu(ui: &mut Ui, e: &EventItem, timeline: &TimelineId, asked: &mut Asked, rects: &mut Vec<(String, Rect)>) -> bool {
    let Some(of) = reply_to(e) else { return false };
    let mut item = |ui: &mut Ui, name: &str, label: &str| -> bool {
        let r = crate::clickable::pointer(ui.button(label));
        rects.push((format!("{name}:{}", e.event_id), r.rect));
        if r.clicked() {
            ui.close();
        }
        r.clicked()
    };
    if item(ui, "menu-reply", "Reply") {
        asked.reply = Some((timeline.clone(), of));
    }
    if timeline.thread.is_none() && item(ui, "menu-reply-thread", "Reply in thread") {
        asked.thread = Some(thread_root_of(e));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{ChatRef, Message, MsgKind, SendState, Sender, UtdReason};

    fn event(content: Content) -> EventItem {
        EventItem {
            event_id: "$e:x".into(),
            room_id: "!a".into(),
            sender: Sender { user_id: "@ben:x".into(), name: "Ben".into(), avatar: None },
            ts: 0,
            own: false,
            content,
            reactions: vec![],
            in_reply_to: None,
            thread_root: None,
            thread: None,
            send: None,
            change: None,
            shield: crate::chat::Shield::Sound,
        }
    }

    fn said(body: &str) -> Content {
        Content::Message(Message { kind: MsgKind::Text, body: body.into(), formatted: None, edited: false, attachment: None })
    }

    fn chat() -> ChatRef {
        ChatRef { account: "m".into(), room: "!a".into() }
    }

    // spec: CHAT-535
    #[test]
    fn chat_535_only_a_readable_sent_message_can_be_replied_to_and_the_strip_names_the_sender_and_the_first_line() {
        let e = event(said("\n  \nthe first line\nthe second"));
        let of = reply_to(&e).expect("a message can be replied to");
        assert_eq!(strip_text(&of), "Replying to Ben: the first line");
        assert_eq!(strip_text(&ReplyOf { event: "$e".into(), sender: "Ben".into(), preview: String::new() }), "Replying to Ben");
        assert!(first_line(&"x".repeat(200)).chars().count() <= PREVIEW + 1, "a long line is cut");
        for no in [Content::Redacted, Content::Undecryptable(UtdReason::Unknown), Content::State("Ben joined".into())] {
            assert!(reply_to(&event(no)).is_none());
        }
        let mut echo = event(said("not sent yet"));
        echo.send = Some(SendState::Sending);
        assert!(reply_to(&echo).is_none(), "a local echo has no event id to answer");
        // a message of a thread belongs to its thread, any other one starts its own
        let mut in_thread = event(said("a reply"));
        in_thread.thread_root = Some("$root:x".into());
        assert_eq!((thread_root_of(&in_thread), thread_root_of(&e)), ("$root:x".to_string(), "$e:x".to_string()));
    }

    // spec: CHAT-535
    #[test]
    fn chat_535_reply_shows_the_strip_sends_in_reply_to_with_the_mention_and_the_hold_gives_the_strip_back() {
        let mut c = Composer::default();
        let of = ReplyOf { event: "$e:x".into(), sender: "Ben".into(), preview: "hi".into() };
        c.draft(&chat()).text = "half a thought".into();
        c.begin_reply(&chat(), of.clone());
        assert_eq!(c.replying(&chat()), Some(&of));
        // the strip and the text are taken together, and the box is free of both
        let taken = c.take(&chat()).expect("taken");
        assert_eq!((taken.reply.clone(), taken.text.as_str()), (Some(of.clone()), "half a thought"));
        assert_eq!((c.replying(&chat()), c.text(&chat())), (None, ""));
        // Undo puts text and strip back
        c.put_back_reply(&chat(), of.clone(), "half a thought");
        assert_eq!((c.replying(&chat()), c.text(&chat())), (Some(&of), "half a thought"));
        // the cross drops the strip and keeps the text
        c.cancel_reply(&chat());
        assert_eq!((c.replying(&chat()), c.text(&chat())), (None, "half a thought"));
        // a box that answers another message keeps its own strip when a reply is put back in front of the text
        let other = ReplyOf { event: "$f:x".into(), sender: "Ada".into(), preview: String::new() };
        c.begin_reply(&chat(), other.clone());
        c.put_back_reply(&chat(), of, "undone");
        assert_eq!((c.replying(&chat()), c.text(&chat())), (Some(&other), "undone\n\nhalf a thought"));
        // an edit parks the strip with the text, and gives both back
        c.begin_edit(&chat(), crate::chat::composer::edit::EditOf { event: "$m:x".into(), original: "mine".into() });
        assert_eq!((c.replying(&chat()), c.text(&chat())), (None, "mine"));
        c.cancel_edit(&chat());
        assert_eq!((c.replying(&chat()), c.text(&chat())), (Some(&other), "undone\n\nhalf a thought"));
        // starting a reply ends an edit
        c.begin_edit(&chat(), crate::chat::composer::edit::EditOf { event: "$m:x".into(), original: "mine".into() });
        c.begin_reply(&chat(), other.clone());
        assert_eq!((c.editing(&chat()), c.replying(&chat())), (None, Some(&other)));
    }

    // spec: CHAT-536
    #[test]
    fn chat_536_a_draft_belongs_to_its_thread() {
        let mut c = Composer::default();
        let (room, t1, t2) = (BoxRef::from(&chat()), BoxRef::thread(&chat(), "$a:x"), BoxRef::thread(&chat(), "$b:x"));
        c.draft(&room).text = "in the room".into();
        c.draft(&t1).text = "in thread a".into();
        c.draft(&t2).text = "in thread b".into();
        assert_eq!((c.text(&room), c.text(&t1), c.text(&t2)), ("in the room", "in thread a", "in thread b"));
        let taken = c.take(&t1).expect("taken");
        assert_eq!(taken.text, "in thread a");
        assert_eq!((c.text(&room), c.text(&t1), c.text(&t2)), ("in the room", "", "in thread b"), "only the thread's box was emptied");
        assert_eq!((room.timeline(), t2.timeline()), (crate::chat::TimelineId::room("!a"), crate::chat::TimelineId::thread("!a", "$b:x")));
        // the drafts of an account that is gone are gone, threads too
        c.forget_account("m");
        assert_eq!((c.text(&room), c.text(&t2)), ("", ""));
    }
}
