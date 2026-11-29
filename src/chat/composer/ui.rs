//! The input box as it is drawn under a room's timeline (CHAT-502, CHAT-507, CHAT-508, CHAT-509, CHAT-514 to CHAT-516):
//! the lines of the messages that are held with Undo and Send now, the line about the room's encryption, the hints about
//! devices, the field that grows to six lines, the Send button, the Preview toggle with the preview of what will be
//! sent, and the hint that names the key that sends. The text and the toggle are the room's
//! [`Draft`](super::Draft); what is asked (to send) is returned, and the window does it after the frame.

use super::hold::seconds_left;
use super::preview::{self, Preview};
use super::{availability, device_hints, encryption_line, server_of, take_send_key, Availability};
use crate::chat::item_ui;
use crate::chat::state::ChatState;
use crate::chat::{ChatRef, Encryption, IdentityAction};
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
        availability(a, room)
    };
    let mut ask = false;
    egui::Panel::bottom("chat-composer").resizable(false).show(ui, |ui| {
        ui.add_space(4.0);
        held_lines(ui, st, chat, rects);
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

/// The messages that wait for their time (CHAT-509): one line each, "Sending in 4 s…" with Undo and Send now, and the
/// room's name when it is not the open one. Undo puts the text back in the box where it was; Send now ends the hold early.
fn held_lines(ui: &mut Ui, st: &mut ChatState, chat: &ChatRef, rects: &mut Vec<(String, Rect)>) {
    if st.hold.is_empty() {
        return;
    }
    let pal = theme::palette();
    let now = st.clock;
    let lines: Vec<(usize, String)> = st
        .hold
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let here = &h.chat == chat;
            let room = st.account(&h.chat.account).and_then(|a| a.rooms.get(&h.chat.room)).map_or(h.chat.room.clone(), |r| r.name.clone());
            let n = seconds_left(h, now);
            (i, if here { format!("Sending in {n} s…") } else { format!("Sending in {n} s… (to {room})") })
        })
        .collect();
    let (mut undo, mut now_index) = (None, None);
    for (i, text) in lines {
        ui.horizontal(|ui| {
            let l = ui.label(RichText::new(text).size(12.5).color(pal.muted));
            rects.push((format!("hold:{i}"), l.rect));
            let u = crate::clickable::pointer(ui.small_button("Undo"));
            rects.push((format!("hold-undo:{i}"), u.rect));
            if u.clicked() {
                undo = Some(i);
            }
            let s = crate::clickable::pointer(ui.small_button("Send now"));
            rects.push((format!("hold-now:{i}"), s.rect));
            if s.clicked() {
                now_index = Some(i);
            }
        });
    }
    // (the hold runs on, drawn or not: the window's tick hands the messages over)
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
    if let Some(i) = undo {
        st.undo_held(i);
    } else if let Some(i) = now_index {
        st.hold.send_now(i);
        st.tick_hold();
    }
}

/// The field, its buttons and its preview of a box that is on.
fn field(ui: &mut Ui, st: &mut ChatState, chat: &ChatRef, rects: &mut Vec<(String, Rect)>) -> bool {
    let pal = theme::palette();
    let (send_key, preview_was_on, exclude_insecure) = (st.composer.settings.send_key, st.composer.preview_on(chat), st.composer.settings.exclude_insecure);
    let (encryption, trust) = st.account(&chat.account).map(|a| (a.rooms.get(&chat.room).map_or(Encryption::Unknown, |r| r.encryption), a.info.trust)).unwrap_or_default();
    // what the person should know before sending (CHAT-514 to CHAT-516)
    if let Some(line) = encryption_line(encryption) {
        let l = if encryption == Encryption::Plain {
            ui.label(RichText::new(line).color(pal.warn)).on_hover_text(format!("The room is on {}.", server_of(&chat.room)))
        } else {
            ui.label(RichText::new(format!("🔒 {line}")).size(12.0).color(pal.faint)).on_hover_text("End-to-end encrypted")
        };
        rects.push((if encryption == Encryption::Plain { "composer-unencrypted" } else { "composer-encrypted" }.into(), l.rect));
    }
    for (i, hint) in device_hints(trust, exclude_insecure).into_iter().enumerate() {
        let h = ui.label(RichText::new(hint).size(12.0).color(pal.faint));
        rects.push((format!("composer-device-hint:{i}"), h.rect));
    }
    let id = egui::Id::unique(("chat-composer-field", &chat.account, &chat.room));
    let focused = ui.memory(|m| m.has_focus(id));
    let draft = st.composer.draft(chat);
    // the key that sends is taken out of the events before the field sees them (CHAT-508); it sends only from the
    // field that has the focus, and only when there is something to send
    let key_sent = focused && ui.input_mut(|i| take_send_key(&mut i.events, send_key, &mut draft.composing));
    let rows = draft.text.split('\n').count().clamp(1, LINES);
    let row_height = ui.text_style_height(&egui::TextStyle::Body);
    let mut typed = false;
    egui::ScrollArea::vertical().id_salt(("chat-composer-scroll", &chat.account, &chat.room)).max_height(row_height * LINES as f32 + 8.0).auto_shrink([false, true]).show(ui, |ui| {
        let r = ui.add(egui::TextEdit::multiline(&mut draft.text).id(id).desired_rows(rows).desired_width(f32::INFINITY).hint_text("Write a message…"));
        typed = r.changed();
        rects.push(("composer".into(), r.rect));
    });
    let blank = draft.text.trim().is_empty();
    let text = draft.text.clone();
    // typing notices (CHAT-518): the focused box and its text; none is drawn here when the setting is off
    let focused_now = ui.memory(|m| m.has_focus(id));
    st.typing_drawn = true;
    st.typing_tick(focused_now.then_some((chat, text.as_str(), typed)));
    let mut ask = key_sent && !blank;
    let mut preview_on = preview_was_on;
    ui.horizontal(|ui| {
        // a room that is not encrypted: the button carries the open lock (CHAT-514)
        let label = if encryption == Encryption::Plain { "🔓 Send" } else { "Send" };
        let mut send = ui.add_enabled(!blank, egui::Button::new(label));
        if encryption == Encryption::Plain {
            send = send.on_hover_text("This room is not encrypted.");
        }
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

/// The question that closing the window asks while messages are held (CHAT-509): "N messages are waiting to be sent:
/// Send now, Discard, Cancel".
pub fn quit_dialog(ctx: &egui::Context, st: &mut ChatState) {
    use super::hold::{quit_question, Quit};
    use crate::chat::state::QuitAnswer;
    if st.quit != Quit::Asking {
        return;
    }
    let mut answer = None;
    egui::Window::new("Messages are waiting").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
        ui.label(quit_question(st.hold.len()));
        ui.horizontal(|ui| {
            for (name, label, a) in [("quit-send", "Send now", QuitAnswer::SendNow), ("quit-discard", "Discard", QuitAnswer::Discard), ("quit-cancel", "Cancel", QuitAnswer::Cancel)] {
                let b = ui.button(label);
                st.rects.push((name.into(), b.rect));
                if b.clicked() {
                    answer = Some(a);
                }
            }
        });
    });
    if let Some(a) = answer {
        st.answer_quit(a);
    }
}

/// The question that Withdraw verification and Pin the new identity ask first (CHAT-516, d): it names the person, says
/// what will happen, and nothing is done until the person confirms. Drawn every frame by the window.
pub fn identity_dialog(ctx: &egui::Context, st: &mut ChatState) {
    let Some((account, user, action)) = st.identity_ask.clone() else { return };
    let (title, text, button) = match action {
        IdentityAction::Withdraw => (
            "Withdraw verification?",
            format!(
                "You verified {user}. Withdrawing the verification means Shale no longer treats them as verified: messages can go to their new device or identity again, and other clients show them as not verified. Nothing is sent to them."
            ),
            "Withdraw verification",
        ),
        IdentityAction::Pin => (
            "Trust the new identity?",
            format!("{user} has changed their identity (their keys). Trusting it means Shale accepts the new identity as it is now, without you verifying it again. Only do this if you know why it changed."),
            "Trust the new identity",
        ),
    };
    let mut decided = None;
    egui::Window::new(title).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
        ui.set_max_width(420.0);
        ui.label(text);
        ui.horizontal(|ui| {
            let b = ui.button(button);
            st.rects.push(("identity-confirm".into(), b.rect));
            if b.clicked() {
                decided = Some(true);
            }
            let c = ui.button("Cancel");
            st.rects.push(("identity-cancel".into(), c.rect));
            if c.clicked() {
                decided = Some(false);
            }
        });
    });
    match decided {
        Some(true) => {
            st.identity_ask = None;
            st.resolve_identity(&account, &user, action);
        }
        Some(false) => st.identity_ask = None,
        None => {}
    }
}
