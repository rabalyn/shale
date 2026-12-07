//! Edit and delete of an own message (CHAT-533, CHAT-534, #847).
//!
//! **Edit**: the menu of an own, sent text message has **Edit**; the box then holds the message's text as the person
//! typed it, a strip says "Editing your message" with Cancel, and Send is "Save". Saving goes through the converter
//! of CHAT-503 to CHAT-505 and the undo hold of CHAT-509 like a new message, and leaves as one
//! [`ChatCommand::Edit`](crate::chat::ChatCommand::Edit) that `matrix/chat_send.rs` hands to `Timeline::edit`. An
//! unchanged text sends nothing. Whatever was in the box before is parked and comes back when the edit ends.
//!
//! **Delete**: the menu of an own, sent message has **Delete**; a dialog names the room, says what the deletion does
//! here and elsewhere, and takes an optional reason. Cancel has the focus, and there is no undo hold (a redaction cannot
//! be taken back). Confirming issues [`ChatCommand::Delete`](crate::chat::ChatCommand::Delete) and nothing else: the
//! purge of the archive runs when **the sync brings the redaction** (CHAT-438), never at the click.

use super::{BoxRef, Composer};
use crate::chat::state::ChatState;
use crate::chat::{ChatRef, Content, EventItem, MsgKind, TimelineId};
use crate::theme;
use eframe::egui::{self, Rect, RichText, Ui};

/// How long "Deleting…" is shown for a redaction that the sync has not brought, in seconds of the window's clock. The SDK
/// gives a queued redaction no state of its own, so a refusal that comes later than the call is not seen; the line then
/// says so instead of staying for ever.
pub const DELETING_FOR: f64 = 120.0;

/// The message an edit changes: its event id, and its text as it was when the edit began (an edit that leaves it as it is
/// sends nothing).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditOf {
    pub event: String,
    pub original: String,
}

/// A box that is in edit mode (CHAT-533): what it edits, and the text that was in it before, which comes back when the
/// edit is saved, cancelled or leaves nothing to save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Editing {
    pub of: EditOf,
    pub parked: String,
    /// the strip of a reply that the box had before the edit began (CHAT-535): it comes back with the parked text
    pub parked_reply: Option<super::reply::ReplyOf>,
}

/// Whether the menu of this message offers **Edit** (CHAT-533): an own message the server has, with a text, and no edit or deletion of
/// it on its way or given up on (#863: Retry or Discard comes first). This is what
/// `EventTimelineItem::is_editable()` allows (own; a text or an emote, or a file with a caption) narrowed by CHAT-523:
/// an attachment is not edited, and neither is an emote or a notice, whose text the box would turn into an ordinary one.
/// The SDK checks again when the edit is made.
pub fn editable(e: &EventItem) -> bool {
    e.own && e.send.is_none() && e.change.is_none() && matches!(&e.content, Content::Message(m) if m.kind == MsgKind::Text && m.attachment.is_none())
}

/// Whether the menu offers **Delete** (CHAT-534): an own message the server has, that is not deleted yet. A message that
/// is not sent yet is cancelled, not deleted (CHAT-510).
pub fn deletable(e: &EventItem) -> bool {
    e.own && e.send.is_none() && e.change.is_none() && matches!(e.content, Content::Message(_))
}

/// Whether the text of the box is what the message said when the edit began.
pub fn unchanged(original: &str, text: &str) -> bool {
    original.trim() == text.trim()
}

impl Composer {
    /// Begin to edit a message in a room's box (CHAT-533). What is typed is parked; when the box is in edit mode already,
    /// it is the same parked text that waits. The box gets the keyboard.
    pub fn begin_edit(&mut self, chat: impl Into<BoxRef>, of: EditOf) {
        let draft = self.draft(chat);
        let (parked, parked_reply) = match draft.editing.take() {
            Some(e) => (e.parked, e.parked_reply),
            None => (std::mem::take(&mut draft.text), draft.reply.take()),
        };
        draft.text = of.original.clone();
        draft.editing = Some(Editing { of, parked, parked_reply });
        draft.sel = draft.text.len()..draft.text.len();
        draft.focus = true;
    }

    /// Leave edit mode without saving: the parked text is back (CHAT-533, Cancel).
    pub fn cancel_edit(&mut self, chat: impl Into<BoxRef>) {
        if let Some(draft) = self.drafts.get_mut(&chat.into()) {
            if let Some(e) = draft.editing.take() {
                draft.text = e.parked;
                draft.reply = e.parked_reply;
            }
        }
    }

    /// What a room's box is editing, when it is in edit mode.
    pub fn editing(&self, chat: impl Into<BoxRef>) -> Option<&EditOf> {
        self.drafts.get(&chat.into()).and_then(|d| d.editing.as_ref()).map(|e| &e.of)
    }

    /// An edit that was undone or could not be handed over goes back to the box, in edit mode, when the box is free (empty
    /// and not editing); otherwise its text goes in front of what is there, as a new message's does.
    pub fn put_back_edit(&mut self, chat: impl Into<BoxRef>, of: EditOf, text: &str) {
        let chat = chat.into();
        let draft = self.draft(&chat);
        if draft.editing.is_none() && draft.text.trim().is_empty() {
            draft.text = text.to_string();
            draft.editing = Some(Editing { of, parked: String::new(), parked_reply: draft.reply.take() });
            draft.sel = text.len()..text.len();
            draft.focus = true;
        } else {
            self.put_back(&chat, text);
        }
    }
}

/// The strip above the box while it edits (CHAT-533): "Editing your message" with Cancel, and the line that says what an
/// edit leaves behind. True when Cancel was clicked.
pub fn strip(ui: &mut Ui, st: &ChatState, chat: &BoxRef, rects: &mut Vec<(String, Rect)>) -> bool {
    if st.composer.editing(chat).is_none() {
        return false;
    }
    let pal = theme::palette();
    let mut cancel = false;
    ui.horizontal_wrapped(|ui| {
        let l = ui.label(RichText::new("✎ Editing your message").strong().color(pal.accent));
        rects.push(("edit-strip".into(), l.rect));
        let c = crate::clickable::pointer(ui.small_button("Cancel"));
        rects.push(("edit-cancel".into(), c.rect));
        cancel = c.clicked();
    });
    let note = ui.label(RichText::new(EARLIER_VERSIONS).size(12.0).color(pal.faint));
    rects.push(("edit-earlier".into(), note.rect));
    cancel
}

/// The line under the strip (CHAT-533): an edit is not a deletion.
pub const EARLIER_VERSIONS: &str = "Earlier versions stay visible to others";

/// The entries of a message's menu for an own message (CHAT-533, CHAT-534): **Edit** and **Delete…**. What is asked
/// is collected in `edit` and `delete` and done after the frame. `timeline` is the one that is drawn: in a thread's panel
/// the edit opens in the thread's box and goes back to it when refused (CHAT-536, #871).
pub fn menu(ui: &mut Ui, e: &EventItem, timeline: &TimelineId, edit: &mut Option<(TimelineId, EditOf)>, delete: &mut Option<String>, rects: &mut Vec<(String, Rect)>) {
    let mut item = |ui: &mut Ui, name: &str, label: &str| -> bool {
        let r = crate::clickable::pointer(ui.button(label));
        rects.push((format!("{name}:{}", e.event_id), r.rect));
        if r.clicked() {
            ui.close();
        }
        r.clicked()
    };
    if editable(e) {
        ui.separator();
        if let Content::Message(m) = &e.content {
            if item(ui, "menu-edit", "Edit") {
                *edit = Some((timeline.clone(), EditOf { event: e.event_id.clone(), original: m.body.clone() }));
            }
        }
    }
    if deletable(e) {
        if !editable(e) {
            ui.separator();
        }
        if item(ui, "menu-delete", "Delete…") {
            *delete = Some(e.event_id.clone());
        }
    }
}

/// The question before a deletion (CHAT-534): a message of a room, the reason that may go with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteAsk {
    pub chat: ChatRef,
    pub event: String,
    /// the optional reason, sent as the redaction's `reason`
    pub reason: String,
    /// Cancel has the keyboard when the dialog opens
    pub fresh: bool,
}

/// What the dialog says (CHAT-534): who sees what, what Shale does with its own copies, and where the limits are said.
pub fn delete_words(room: &str) -> String {
    format!(
        "Delete this message for everyone in {room}? Other clients will show it as deleted. Shale also removes its own copies of the text (the vault's chat notes and what the deletion purge covers) when the deletion comes back from the server. Copies that Shale cannot reach are listed below."
    )
}

/// The reason as it is sent: none when it is empty or white space.
pub fn reason_of(typed: &str) -> Option<String> {
    let r = typed.trim();
    (!r.is_empty()).then(|| r.to_string())
}

/// The dialog of a deletion (CHAT-534), drawn every frame by the window. Cancel has the keyboard; nothing is sent until
/// **Delete** is clicked, and nothing can be undone after it.
pub fn delete_dialog(ctx: &egui::Context, st: &mut ChatState) {
    let Some(mut ask) = st.composer.delete.take() else { return };
    let room = st.account(&ask.chat.account).and_then(|a| a.rooms.get(&ask.chat.room)).map_or(ask.chat.room.clone(), |r| r.name.clone());
    let pal = theme::palette();
    let mut decided = None;
    egui::Window::new("Delete this message?").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
        ui.set_max_width(440.0);
        let w = ui.label(delete_words(&room));
        st.rects.push(("delete-words".into(), w.rect));
        ui.label(RichText::new(crate::git::purge::LIMITS).size(12.0).color(pal.faint));
        ui.add_space(4.0);
        ui.label("Reason (optional, the room sees it)");
        let r = ui.add(egui::TextEdit::singleline(&mut ask.reason).desired_width(f32::INFINITY));
        st.rects.push(("delete-reason".into(), r.rect));
        ui.horizontal(|ui| {
            let c = ui.button("Cancel");
            st.rects.push(("delete-cancel".into(), c.rect));
            if std::mem::take(&mut ask.fresh) {
                c.request_focus();
            }
            if c.clicked() {
                decided = Some(false);
            }
            let d = ui.button(RichText::new("Delete").color(pal.warn));
            st.rects.push(("delete-confirm".into(), d.rect));
            if d.clicked() {
                decided = Some(true);
            }
        });
    });
    match decided {
        Some(true) => st.delete_message(&ask.chat, &ask.event, reason_of(&ask.reason)),
        Some(false) => {}
        None => st.composer.delete = Some(ask),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{Message, SendState, Sender};

    fn event(own: bool, content: Content) -> EventItem {
        EventItem {
            event_id: "$e:x".into(),
            room_id: "!a".into(),
            sender: Sender { user_id: "@a:x".into(), name: "A".into(), avatar: None },
            ts: 0,
            own,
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

    fn said(kind: MsgKind, body: &str) -> Content {
        Content::Message(Message { kind, body: body.into(), formatted: None, edited: false, attachment: None })
    }

    fn chat() -> ChatRef {
        ChatRef { account: "m".into(), room: "!a".into() }
    }

    // spec: CHAT-533, CHAT-534
    #[test]
    fn chat_533_only_own_sent_text_messages_are_editable_and_only_own_sent_messages_are_deletable() {
        let text = event(true, said(MsgKind::Text, "hi"));
        assert!(editable(&text) && deletable(&text));
        assert!(!editable(&event(false, said(MsgKind::Text, "hi"))) && !deletable(&event(false, said(MsgKind::Text, "hi"))), "other people's messages are not ours to change");
        for kind in [MsgKind::Emote, MsgKind::Notice] {
            let e = event(true, said(kind, "waves"));
            assert!(!editable(&e) && deletable(&e), "{kind:?}: not edited from the box, but deleted");
        }
        let mut file = event(true, said(MsgKind::File, "report.pdf"));
        if let Content::Message(m) = &mut file.content {
            m.attachment = Some(crate::chat::Attachment { name: "report.pdf".into(), mime: "application/pdf".into(), size: 1, source: crate::chat::MediaKey("mxc://x/a".into()), thumbnail: None, width: 0, height: 0 });
        }
        assert!(!editable(&file) && deletable(&file), "an attachment is not edited (CHAT-523) but is deleted");
        let mut echo = text.clone();
        echo.send = Some(SendState::Sending);
        assert!(!editable(&echo) && !deletable(&echo), "a message that is not sent is cancelled, not edited or deleted");
        for gone in [Content::Redacted, Content::State("Ben joined".into())] {
            assert!(!editable(&event(true, gone.clone())) && !deletable(&event(true, gone)));
        }
    }

    // spec: CHAT-533
    #[test]
    fn chat_533_edit_loads_the_typed_text_saves_through_the_converter_and_the_hold_and_an_unchanged_text_sends_nothing() {
        let mut c = Composer::default();
        let of = EditOf { event: "$e:x".into(), original: "the **old** text".into() };
        // what was typed is parked, the box holds the message's own text
        c.draft(&chat()).text = "half a thought".into();
        c.begin_edit(&chat(), of.clone());
        assert_eq!((c.text(&chat()), c.editing(&chat())), ("the **old** text", Some(&of)));
        // an unchanged text sends nothing, and the edit ends with the parked text back
        assert_eq!(c.take(&chat()), None);
        assert_eq!((c.text(&chat()), c.editing(&chat())), ("half a thought", None));
        // a changed text goes through the converter of CHAT-503, names its message, and the parked text is back
        c.begin_edit(&chat(), of.clone());
        c.draft(&chat()).text = "the **new** text".into();
        let taken = c.take(&chat()).expect("a changed text is taken");
        assert_eq!(taken.edit, Some(of.clone()));
        assert_eq!(taken.message.as_ref().unwrap().body, "the **new** text");
        assert_eq!(taken.message.as_ref().unwrap().html.as_deref(), Some("<p>the <strong>new</strong> text</p>"));
        assert_eq!((c.text(&chat()), c.editing(&chat())), ("half a thought", None));
        // Cancel gives the parked text back and sends nothing
        c.begin_edit(&chat(), of.clone());
        c.draft(&chat()).text = "changed my mind".into();
        c.cancel_edit(&chat());
        assert_eq!((c.text(&chat()), c.editing(&chat())), ("half a thought", None));
        // an empty text is not saved (an edit is no deletion), and the box stays in edit mode
        c.begin_edit(&chat(), of.clone());
        c.draft(&chat()).text = "  ".into();
        assert_eq!(c.take(&chat()), None);
        assert_eq!(c.editing(&chat()), Some(&of));
        // editing another message while one is open keeps the first parked text
        let other = EditOf { event: "$f:x".into(), original: "another".into() };
        c.begin_edit(&chat(), other.clone());
        assert_eq!(c.text(&chat()), "another");
        c.cancel_edit(&chat());
        assert_eq!(c.text(&chat()), "half a thought");
        // an edit that was undone comes back as an edit when the box is free, else in front of what is typed
        c.draft(&chat()).text.clear();
        c.put_back_edit(&chat(), of.clone(), "undone edit");
        assert_eq!((c.text(&chat()), c.editing(&chat())), ("undone edit", Some(&of)));
        c.cancel_edit(&chat());
        c.draft(&chat()).text = "typed since".into();
        c.put_back_edit(&chat(), of, "undone edit");
        assert_eq!((c.text(&chat()), c.editing(&chat())), ("undone edit\n\ntyped since", None));
        assert!(unchanged(" a ", "a\n"));
    }

    // spec: CHAT-534
    #[test]
    fn chat_534_the_dialog_names_the_room_the_purge_and_the_limits_and_cancel_has_the_focus() {
        let words = delete_words("Development");
        assert!(words.starts_with("Delete this message for everyone in Development? Other clients will show it as deleted."), "{words}");
        assert!(words.contains("Shale also removes its own copies of the text") && words.contains("Copies that Shale cannot reach are listed below"), "{words}");
        assert!(crate::git::purge::LIMITS.contains("other chat clients") && crate::git::purge::LIMITS.contains("the Matrix server itself"));
        assert_eq!((reason_of(""), reason_of("  \n"), reason_of(" spam ")), (None, None, Some("spam".to_string())));
        assert_eq!(DELETING_FOR, 120.0);
    }
}
