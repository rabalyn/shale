//! The input box as it is drawn under a room's timeline (CHAT-502, CHAT-507, CHAT-508): the field that grows to six
//! lines, the Send button, the Preview toggle with the preview of what will be sent, and the hint that names the key
//! that sends. The text and the toggle are the room's [`Draft`](super::Draft); what is asked (to send) is returned,
//! and the window does it after the frame.

use super::preview::{self, Preview};
use super::{availability, take_send_key, Availability};
use crate::chat::item_ui;
use crate::chat::state::ChatState;
use crate::chat::ChatRef;
use crate::theme;
use eframe::egui::{self, Rect, RichText, Ui};

/// How many lines the field grows to before it scrolls (CHAT-502).
const LINES: usize = 6;
/// The highest the preview grows before it scrolls.
const PREVIEW_HEIGHT: f32 = 220.0;

/// Draw the box of a room as a panel at the bottom of what is left of the view, under its timeline. True when the
/// person asked to send: the key that sends (CHAT-508) or the Send button, with something to send in the field.
/// `rects` collects the controls by name for the UI tests.
pub fn show(ui: &mut Ui, st: &mut ChatState, chat: &ChatRef, rects: &mut Vec<(String, Rect)>) -> bool {
    let avail = {
        let Some(a) = st.accounts.iter().find(|a| a.entry.id == chat.account) else { return false };
        let Some(room) = a.rooms.get(&chat.room) else { return false };
        availability(&a.entry, a, room)
    };
    let mut ask = false;
    egui::Panel::bottom("chat-composer").resizable(false).show(ui, |ui| {
        ui.add_space(4.0);
        match avail {
            Availability::Off(why) => {
                ui.label(RichText::new(why).color(theme::palette().muted));
                let r = ui.add_enabled(false, egui::TextEdit::multiline(&mut String::new()).desired_rows(1).desired_width(f32::INFINITY).hint_text("Write a message…"));
                rects.push(("composer-off".into(), r.rect));
            }
            Availability::On => ask = field(ui, st, chat, rects),
        }
        ui.add_space(4.0);
    });
    ask
}

/// The field, its buttons and its preview of a box that is on.
fn field(ui: &mut Ui, st: &mut ChatState, chat: &ChatRef, rects: &mut Vec<(String, Rect)>) -> bool {
    let pal = theme::palette();
    let (send_key, preview_was_on) = (st.composer.settings.send_key, st.composer.preview_on(chat));
    let id = egui::Id::unique(("chat-composer-field", &chat.account, &chat.room));
    let focused = ui.memory(|m| m.has_focus(id));
    let draft = st.composer.draft(chat);
    // the key that sends is taken out of the events before the field sees them (CHAT-508); it sends only from the
    // field that has the focus, and only when there is something to send
    let key_sent = focused && ui.input_mut(|i| take_send_key(&mut i.events, send_key, &mut draft.composing));
    let rows = draft.text.split('\n').count().clamp(1, LINES);
    let row_height = ui.text_style_height(&egui::TextStyle::Body);
    egui::ScrollArea::vertical().id_salt(("chat-composer-scroll", &chat.account, &chat.room)).max_height(row_height * LINES as f32 + 8.0).auto_shrink([false, true]).show(ui, |ui| {
        let r = ui.add(egui::TextEdit::multiline(&mut draft.text).id(id).desired_rows(rows).desired_width(f32::INFINITY).hint_text("Write a message…"));
        rects.push(("composer".into(), r.rect));
    });
    let blank = draft.text.trim().is_empty();
    let mut ask = key_sent && !blank;
    let mut preview_on = preview_was_on;
    ui.horizontal(|ui| {
        let send = ui.add_enabled(!blank, egui::Button::new("Send"));
        rects.push(("composer-send".into(), send.rect));
        ask |= send.clicked();
        let toggle = crate::clickable::pointer(ui.checkbox(&mut preview_on, "Preview"));
        rects.push(("composer-preview-toggle".into(), toggle.rect));
        let hint = send_key.hint(cfg!(target_os = "macos"));
        let h = ui.label(RichText::new(hint).size(12.0).color(pal.faint));
        rects.push(("composer-hint".into(), h.rect));
    });
    let draft = st.composer.draft(chat);
    draft.preview = Some(preview_on);
    if preview_on {
        match preview::preview(&draft.text) {
            Preview::Blank => {}
            Preview::TooLong => drop(ui.label(RichText::new("Preview off for long text").size(12.0).color(pal.faint))),
            Preview::Html(html) => {
                let frame = egui::Frame::new().fill(pal.faint_bg).corner_radius(egui::CornerRadius::same(4)).inner_margin(egui::Margin::symmetric(8, 4));
                let r = frame.show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    egui::ScrollArea::vertical().id_salt(("chat-composer-preview", &chat.account, &chat.room)).max_height(PREVIEW_HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
                        // the same drawing as a received message (CHAT-506); a link is not opened from here
                        drop(item_ui::html_view(ui, &html, 14.0, pal.text));
                    });
                });
                rects.push(("composer-preview".into(), r.response.rect));
            }
        }
    }
    ask
}
