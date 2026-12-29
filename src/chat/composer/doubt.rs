//! A message that may have been sent already, and what its box says about it (#1541, CHAT-565, EXT-325).
//!
//! When the add-on stopped before it answered for a message, or the file of the last run holds a message that "may have been sent", the text comes back **only into a free box**
//! (no text, not editing, no reply strip) and the box shows a strip beside it: "may have been sent already, look in the room first, send it only if it is not there". The strip
//! stays until the person has sent or cleared the text. A box that is not free is **never touched**: the message is offered in a strip above it, with **Put in the box** (the
//! person's own act, it goes in front of what is typed), **Copy** and **Delete…** (which asks once). It is never put in by itself later, because somebody who sends with Enter
//! twice would send it again.

use super::{BoxRef, Composer};
use crate::chat::state::ChatState;
use crate::theme;
use eframe::egui::{self, Rect, RichText, Ui};

/// What the strip at a box says of its text.
pub const MARK: &str = "This text may have been sent already. Look in the room first, and send it only if it is not there.";

/// The longest text of a message that an offer shows (it is cut; Copy copies all of it).
const SHOWN: usize = 80;

impl Composer {
    /// A box that can take a message that may have been sent without touching anything: no text, not editing, no reply strip.
    pub fn is_free(&self, b: &BoxRef) -> bool {
        self.drafts.get(b).is_none_or(|d| d.text.trim().is_empty() && d.editing.is_none() && d.reply.is_none())
    }

    /// Whether the box holds text; the text that an edit has parked counts as held.
    pub fn holds_text(&self, b: &BoxRef) -> bool {
        self.drafts.get(b).is_some_and(|d| !d.text.trim().is_empty() || d.editing.as_ref().is_some_and(|e| !e.parked.trim().is_empty()))
    }

    /// Whether the box **shows** text (the text that an edit has parked is not shown).
    pub fn shows_text(&self, b: &BoxRef) -> bool {
        self.drafts.get(b).is_some_and(|d| !d.text.trim().is_empty())
    }

    /// Whether an offered message can go into this box without changing what it is (#1541): a plain message may go in front of typed text when the box is neither editing nor
    /// answering; an edit or a reply only goes into a free box (else it would join a text in front of another reply, or put its text into an edit of another message).
    pub fn can_take(&self, b: &BoxRef, e: &crate::chat::undelivered::Entry) -> bool {
        if e.edit.is_some() || e.reply.is_some() {
            return self.is_free(b);
        }
        self.drafts.get(b).is_none_or(|d| d.editing.is_none() && d.reply.is_none())
    }
}

/// Said beside a **Put in the box** that cannot be used.
pub const BUSY: &str = "Send or clear what is in the box first.";

/// The strips of a box that concern a message that may have been sent: the offers above the box, and the mark at the text. Called where the strips of the box are drawn.
pub fn strips(ui: &mut Ui, st: &mut ChatState, b: &BoxRef, rects: &mut Vec<(String, Rect)>) {
    for (id, text) in st.offered_in(b) {
        offer(ui, st, id, &text, rects);
    }
    // while Shale waits for the add-on's answer about a message or a file of this box (EXT-414): a line that does not block typing or sending
    for line in st.checking_lines(b) {
        let l = ui.label(RichText::new(line).color(theme::palette().muted));
        rects.push(("doubt-checking".into(), l.rect));
    }
    if st.doubt_mark(b) {
        let l = ui.label(RichText::new(format!("⚠ {MARK}")).color(theme::palette().warn));
        rects.push(("doubt-mark".into(), l.rect));
    }
}

/// One offered message: what it is, and the three things the person can do with it.
fn offer(ui: &mut Ui, st: &mut ChatState, id: u64, text: &str, rects: &mut Vec<(String, Rect)>) {
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let shown = crate::ui_text::short(first, SHOWN);
    ui.horizontal_wrapped(|ui| {
        let l = ui.label(RichText::new(format!("⚠ A message of yours may have been sent already: “{shown}”. Look in the room first. Its text was not put in the box, because something else was in it.")).color(theme::palette().warn));
        rects.push((format!("doubt-offer:{id}"), l.rect));
    });
    ui.horizontal_wrapped(|ui| {
        let can = st.can_put_offered(id);
        let put = crate::clickable::pointer(ui.add_enabled(can, egui::Button::new("Put in the box").small()));
        rects.push((format!("doubt-put:{id}"), put.rect));
        if !can {
            ui.label(RichText::new(BUSY).color(theme::palette().muted));
        } else if put.clicked() {
            st.put_offered_in_box(id);
        }
        let copy = crate::clickable::pointer(ui.small_button("Copy"));
        rects.push((format!("doubt-copy:{id}"), copy.rect));
        if copy.clicked() {
            ui.ctx().copy_text(text.to_string());
        }
        if st.waiting.delete_offered == Some(id) {
            ui.label("Delete this message?");
            let yes = crate::clickable::pointer(ui.small_button("Delete"));
            rects.push((format!("doubt-delete-yes:{id}"), yes.rect));
            if yes.clicked() {
                st.waiting.delete_offered = None;
                st.delete_waiting(id);
            }
            let no = crate::clickable::pointer(ui.small_button("Cancel"));
            rects.push((format!("doubt-delete-no:{id}"), no.rect));
            if no.clicked() {
                st.waiting.delete_offered = None;
            }
        } else {
            let delete = crate::clickable::pointer(ui.small_button("Delete…"));
            rects.push((format!("doubt-delete:{id}"), delete.rect));
            if delete.clicked() {
                st.waiting.delete_offered = Some(id);
            }
        }
    });
}
