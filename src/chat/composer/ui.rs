//! The input box as it is drawn under a room's timeline (CHAT-502, CHAT-507, CHAT-508): the formatting bar (CHAT-522),
//! the field that grows to six lines with its `:shortcode:` list (CHAT-520), the Send button, the emoji picker
//! (CHAT-519), the Preview toggle with the preview of what will be sent, and the hint that names the key that sends. The text and the toggle are the room's [`Draft`](super::Draft); what is asked (to send) is returned,
//! and the window does it after the frame.

use super::bar::{self, Button};
use super::emoji;
use super::preview::{self, Preview};
use super::{availability, take_send_key, Availability};
use crate::chat::item_ui;
use crate::chat::state::ChatState;
use crate::chat::ChatRef;
use crate::markdown::{byte_to_char, char_to_byte};
use crate::theme;
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{self, Rect, RichText, Ui};
use std::ops::Range;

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

/// A selection as it fits `text`: inside it and on the edges of characters.
fn clamp(text: &str, sel: &Range<usize>) -> Range<usize> {
    let edge = |mut at: usize| {
        at = at.min(text.len());
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    edge(sel.start)..edge(sel.end).max(edge(sel.start))
}

/// Put the selection of the field `id` on `sel` (bytes of `text`).
fn select(ctx: &egui::Context, id: egui::Id, text: &str, sel: Range<usize>) {
    let mut st = TextEditState::load(ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(byte_to_char(text, sel.start)), CCursor::new(byte_to_char(text, sel.end)))));
    st.store(ctx, id);
}

/// Press the buttons of the bar on `text` at the selection `sel` (CHAT-522): the selection after them, `None` when
/// no button changed anything.
fn press(text: &mut String, sel: &Range<usize>, buttons: &[Button]) -> Option<Range<usize>> {
    let mut now = None;
    for b in buttons {
        if let Some((out, after)) = bar::apply(*b, text, now.clone().unwrap_or_else(|| clamp(text, sel))) {
            *text = out;
            now = Some(after);
        }
    }
    now
}

/// The tooltip of a button of the bar: its name and the key the keymap gives it.
fn tip(st: &ChatState, b: Button) -> String {
    match st.composer.shortcuts.iter().find(|(x, _)| *x == b) {
        Some((_, keys)) => format!("{} ({keys})", b.name()),
        None => b.name().to_string(),
    }
}

/// The field, its buttons and its preview of a box that is on.
fn field(ui: &mut Ui, st: &mut ChatState, chat: &ChatRef, rects: &mut Vec<(String, Rect)>) -> bool {
    let pal = theme::palette();
    let ctx = ui.ctx().clone();
    let (send_key, preview_was_on) = (st.composer.settings.send_key, st.composer.preview_on(chat));
    let id = egui::Id::unique(("chat-composer-field", &chat.account, &chat.room));
    let focused = ui.memory(|m| m.has_focus(id));
    st.composer.focused = focused;
    // the formatting bar (CHAT-522) and the keys of its buttons: pressed on the text before the field is drawn
    let mut pressed: Vec<Button> = std::mem::take(&mut st.composer.pending);
    ui.horizontal(|ui| {
        for b in Button::ALL {
            let text = match b {
                Button::Bold => RichText::new(b.label()).strong(),
                Button::Italic => RichText::new(b.label()).italics(),
                _ => RichText::new(b.label()),
            };
            let r = ui.add(egui::Button::new(text).small()).on_hover_text(tip(st, b));
            rects.push((b.key().into(), r.rect));
            if r.clicked() {
                pressed.push(b);
            }
        }
    });
    let draws = emoji::draws_in(&ctx);
    let composer = &mut st.composer;
    let draft = composer.drafts.entry(chat.clone()).or_default();
    let barred = press(&mut draft.text, &draft.sel, &pressed);
    // the `:shortcode:` list takes Up, Down, Tab, Enter and Esc before anything else, so Enter does not send while it is open (CHAT-520)
    composer.completion.take_keys(ui, id.with("emoji-list"));
    // the key that sends is taken out of the events before the field sees them (CHAT-508); it sends only from the
    // field that has the focus, and only when there is something to send
    let key_sent = focused && ui.input_mut(|i| take_send_key(&mut i.events, send_key, &mut draft.composing));
    // Tab and Esc are the list's while it is open or about to open, else they keep moving the keyboard (CHAT-520)
    let completing = composer.completion.is_open() || emoji::query(&draft.text, clamp(&draft.text, &draft.sel).end).is_some();
    if completing && !composer.completion.is_open() {
        ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab));
    }
    let filter = egui::EventFilter { tab: completing, horizontal_arrows: true, vertical_arrows: true, escape: completing };
    let rows = draft.text.split('\n').count().clamp(1, LINES);
    let row_height = ui.text_style_height(&egui::TextStyle::Body);
    let out = egui::ScrollArea::vertical()
        .id_salt(("chat-composer-scroll", &chat.account, &chat.room))
        .max_height(row_height * LINES as f32 + 8.0)
        .auto_shrink([false, true])
        .show(ui, |ui| egui::TextEdit::multiline(&mut draft.text).id(id).event_filter(filter).desired_rows(rows).desired_width(f32::INFINITY).hint_text("Write a message…").show(ui))
        .inner;
    rects.push(("composer".into(), out.response.rect));
    if out.response.has_focus() {
        if let Some(r) = out.cursor_range {
            let (a, b) = (char_to_byte(&draft.text, r.primary.index.0), char_to_byte(&draft.text, r.secondary.index.0));
            draft.sel = a.min(b)..a.max(b);
        }
    }
    // a click on a button took the keyboard from the field when it was released: the field gets it back, with the
    // selection the button left (CHAT-522)
    if let Some(sel) = barred {
        select(&ctx, id, &draft.text, sel.clone());
        draft.sel = sel;
        ctx.memory_mut(|m| m.request_focus(id));
    }
    // a `:name:` that was just closed becomes its emoji (CHAT-520)
    if out.response.changed() {
        if let Some(cursor) = out.cursor_range.filter(|r| r.is_empty()) {
            let at = char_to_byte(&draft.text, cursor.primary.index.0);
            if let Some(at) = emoji::replace_closed(&mut draft.text, at) {
                select(&ctx, id, &draft.text, at..at);
            }
        }
    }
    composer.completion.after(ui, id, &mut draft.text, &emoji::Shortcodes(&draws), &out, true);
    let blank = draft.text.trim().is_empty();
    let mut ask = key_sent && !blank;
    let mut preview_on = preview_was_on;
    ui.horizontal(|ui| {
        let send = ui.add_enabled(!blank, egui::Button::new("Send"));
        rects.push(("composer-send".into(), send.rect));
        ask |= send.clicked();
        // the emoji picker (CHAT-519): a click puts the emoji at the cursor, and the popup stays open
        let button = ui.button("😀").on_hover_text("Emoji");
        rects.push(("composer-emoji".into(), button.rect));
        if let Some(e) = composer.picker.show(&button, &draws, rects) {
            let at = clamp(&draft.text, &draft.sel);
            draft.text.replace_range(at.clone(), e.as_str());
            draft.sel = at.start + e.as_str().len()..at.start + e.as_str().len();
            select(&ctx, id, &draft.text, draft.sel.clone());
        }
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
