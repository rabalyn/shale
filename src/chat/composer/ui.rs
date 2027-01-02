//! The input box as it is drawn under a room's timeline (CHAT-502, CHAT-507, CHAT-508, CHAT-509, CHAT-514 to CHAT-516): the lines of the
//! messages that are held with Undo and Send now, the line about the room's encryption, the hints about devices, the
//! formatting bar (CHAT-522),
//! the field that grows to six lines with its `:shortcode:` list (CHAT-520), the Send button, the emoji picker
//! (CHAT-519), the Preview toggle with the preview of what will be sent, and the hint that names the key that sends. The text and the toggle are the room's [`Draft`](super::Draft); what is asked (to send) is returned,
//! and the window does it after the frame.

use super::attach::Offer;
use super::bar::{self, Button};
use super::emoji;
use super::hold::seconds_left;
use super::links;
use super::preview::{self, Preview};
use super::private;
use super::{box_gate, device_hints, encryption_line, server_of, take_send_key, Availability};
use super::{BoxRef, Draft};
use crate::chat::item_ui;
use crate::chat::state::ChatState;
use crate::chat::{ChatRef, Encryption, IdentityAction};
use crate::markdown::{byte_to_char, char_to_byte};
use crate::tag_assist::Source;
use crate::theme;
use crate::vault::Vault;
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
pub fn show(ui: &mut Ui, st: &mut ChatState, b: &BoxRef, vault: Option<&Vault>, rects: &mut Vec<(String, Rect)>) -> bool {
    let Some((_, avail)) = box_gate(st, b) else { return false };
    let mut ask = false;
    egui::Panel::bottom(egui::Id::unique(("chat-composer", &b.thread))).resizable(false).show(ui, |ui| {
        ui.add_space(4.0);
        held_lines(ui, st, b, rects);
        super::doubt::strips(ui, st, b, rects);
        match avail {
            Availability::Off(why) => {
                ui.label(RichText::new(why).color(theme::palette().muted));
                let r = ui.add_enabled(false, egui::TextEdit::multiline(&mut String::new()).desired_rows(1).desired_width(f32::INFINITY).hint_text("Write a message…"));
                rects.push(("composer-off".into(), r.rect));
            }
            Availability::On => ask = field(ui, st, b, vault, rects),
        }
        ui.add_space(4.0);
    });
    ask
}

/// The messages that wait for their time (CHAT-509): one line each, "Sending in 4 s…" with Undo and Send now, and the
/// room's name when it is not the open one. Undo puts the text back in the box where it was; Send now ends the hold early.
fn held_lines(ui: &mut Ui, st: &mut ChatState, b: &BoxRef, rects: &mut Vec<(String, Rect)>) {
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
            let here = h.boxref() == *b;
            let room = st.account(&h.chat.account).and_then(|a| a.rooms.get(&h.chat.room)).map_or(h.chat.room.clone(), |r| r.name.clone());
            let n = seconds_left(h, now);
            let verb = if h.edit.is_some() { "Saving" } else { "Sending" };
            let place = if h.thread.is_some() { format!("{room}, in a thread") } else { room };
            (i, if here { format!("{verb} in {n} s…") } else { format!("{verb} in {n} s… (to {place})") })
        })
        .collect();
    let (mut undo, mut now_index) = (None, None);
    for (i, text) in lines {
        ui.horizontal_wrapped(|ui| {
            let l = ui.label(RichText::new(text).color(pal.muted));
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

/// The multi-line field in its scroll area (CHAT-502, CHAT-547): as wide as the panel, its text wraps at that width, and the
/// box is as high as the rows it has as laid out, up to `LINES`, then it scrolls. `rects` gets the box and the field.
fn text_field(ui: &mut Ui, text: &mut String, id: egui::Id, filter: egui::EventFilter, b: &BoxRef, rects: &mut Vec<(String, Rect)>) -> egui::text_edit::TextEditOutput {
    let width = ui.available_width();
    let rows = text.split('\n').count().clamp(1, LINES);
    let row_height = ui.text_style_height(&egui::TextStyle::Body);
    let scrolled = egui::ScrollArea::vertical()
        .id_salt(("chat-composer-scroll", &b.chat.account, &b.chat.room, &b.thread))
        .max_width(width)
        .max_height(row_height * LINES as f32 + 8.0)
        .auto_shrink([false, true])
        .show(ui, |ui| egui::TextEdit::multiline(text).id(id).event_filter(filter).desired_rows(rows).desired_width(width).hint_text("Write a message…").show(ui));
    // (the height of the box is the scroll area's: the field inside it is as tall as all its rows, however many)
    rects.push(("composer-box".into(), scrolled.inner_rect));
    scrolled.inner
}

/// The chips of a box (CHAT-524) for the text as it is now: it may have changed in this frame (a key, the bar, a completion,
/// the emoji picker), so its links are resolved first and the chips never go for a frame; the panel under the timeline keeps
/// its height (CHAT-546).
fn chips_now(ui: &mut Ui, st: &mut ChatState, b: &BoxRef, vault: Option<&Vault>, rects: &mut Vec<(String, Rect)>) {
    st.composer.refresh_links(&|text| super::attach::resolve_or_refuse(vault, text));
    super::confirm_ui::chips(ui, st, b, rects);
}

/// The buttons of the formatting bar (CHAT-522): the clicked ones. The box with the keyboard shows the Alt
/// key badge of a button that has one (KEY-016).
fn format_buttons(ui: &mut Ui, st: &ChatState, focused: bool, rects: &mut Vec<(String, Rect)>) -> Vec<Button> {
    let mut clicked = Vec::new();
    ui.horizontal_wrapped(|ui| {
        for b in Button::ALL {
            let text = match b {
                Button::Bold => RichText::new(b.label()).strong(),
                Button::Italic => RichText::new(b.label()).italics(),
                _ => RichText::new(b.label()),
            };
            let r = ui.add(egui::Button::new(text).small()).on_hover_text(tip(st, b));
            if let Some(a) = b.action().filter(|_| focused) {
                st.composer.badges.paint_text(ui, r.rect, a);
            }
            rects.push((b.key().into(), r.rect));
            if r.clicked() {
                clicked.push(b);
            }
        }
    });
    clicked
}

/// The field, its buttons and its preview of a box that is on.
fn field(ui: &mut Ui, st: &mut ChatState, b: &BoxRef, vault: Option<&Vault>, rects: &mut Vec<(String, Rect)>) -> bool {
    let chat = &b.chat;
    let pal = theme::palette();
    let ctx = ui.ctx().clone();
    let (send_key, preview_was_on, exclude_insecure) = (st.composer.settings.send_key, st.composer.preview_on(b), st.composer.settings.exclude_insecure);
    let (encryption, trust) = st.account(&chat.account).map(|a| (a.rooms.get(&chat.room).map_or(Encryption::Unknown, |r| r.encryption), a.info.trust)).unwrap_or_default();
    // what the person should know before sending (CHAT-514 to CHAT-516)
    if let Some(line) = encryption_line(encryption) {
        let l = if encryption == Encryption::Plain {
            ui.label(RichText::new(line).color(pal.warn)).on_hover_text(format!("The room is on {}.", server_of(&chat.room)))
        } else {
            ui.label(RichText::new(format!("🔒 {line}")).color(pal.faint)).on_hover_text("End-to-end encrypted")
        };
        rects.push((if encryption == Encryption::Plain { "composer-unencrypted" } else { "composer-encrypted" }.into(), l.rect));
    }
    for (i, hint) in device_hints(trust, exclude_insecure).into_iter().enumerate() {
        let h = ui.label(RichText::new(hint).color(pal.faint));
        rects.push((format!("composer-device-hint:{i}"), h.rect));
    }
    let id = egui::Id::unique(("chat-composer-field", &chat.account, &chat.room, &b.thread));
    // the strip of a reply (CHAT-535): the cross drops it
    if super::reply::strip(ui, st, b, rects) {
        st.composer.cancel_reply(b);
    }
    // the strip of an edit (CHAT-533): Cancel gives the parked text back
    if super::edit::strip(ui, st, b, rects) {
        st.composer.cancel_edit(b);
    }
    let editing = st.composer.editing(b).is_some();
    let focused = ui.memory(|m| m.has_focus(id));
    // (two boxes can be on the screen, the room's and a thread's: the keys of the bar go to the one that has the keyboard)
    st.composer.note_keyboard(b, focused);
    // the formatting bar (CHAT-522) and the keys of its buttons: pressed on the text before the field is drawn
    let mut pressed: Vec<Button> = if focused { std::mem::take(&mut st.composer.pending) } else { vec![] };
    pressed.extend(format_buttons(ui, st, focused, rects));
    let draws = emoji::draws_in(&ctx);
    let composer = &mut st.composer;
    let draft = composer.drafts.entry(b.clone()).or_default();
    let barred = press(&mut draft.text, &draft.sel, &pressed);
    let offer = take_paste(&ctx, id, chat, draft, b.thread.is_none(), focused, &mut st.messages);
    // the `:shortcode:` list takes Up, Down, Tab, Enter and Esc before anything else, so Enter does not send while it is open (CHAT-520)
    draft.completion.take_keys(ui, id.with("emoji-list"));
    // so does the `[[` list (CHAT-540), whose entries depend on what the box takes: files (CHAT-524), or notes only where no file is sent (CHAT-523)
    let names = links::Names { vault, offer };
    draft.link_list.take_keys(ui, id.with("link-list"));
    // the key that sends is taken out of the events before the field sees them (CHAT-508); it sends only from the
    // field that has the focus, and only when there is something to send
    let key_sent = focused && ui.input_mut(|i| take_send_key(&mut i.events, send_key, &mut draft.composing));
    // Tab and Esc are the list's while it is open or about to open, else they keep moving the keyboard (CHAT-520)
    let at = clamp(&draft.text, &draft.sel).end;
    let completing = draft.completion.is_open() || draft.link_list.is_open() || emoji::query(&draft.text, at).is_some() || names.query(&draft.text, at).is_some();
    if completing && !draft.completion.is_open() && !draft.link_list.is_open() {
        ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab));
    }
    let filter = egui::EventFilter { tab: completing, horizontal_arrows: true, vertical_arrows: true, escape: completing };
    let out = text_field(ui, &mut draft.text, id, filter, b, rects);
    rects.push(("composer".into(), out.response.rect));
    // an edit began: the keyboard is the field's
    if std::mem::take(&mut draft.focus) {
        ctx.memory_mut(|m| m.request_focus(id));
    }
    let typed = out.response.changed();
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
    draft.completion.after(ui, id, &mut draft.text, &emoji::Shortcodes(&draws), &out, true);
    draft.link_list.after(ui, id, &mut draft.text, &names, &out, true);
    let blank = draft.text.trim().is_empty();
    // what stays with the writer, for the text as it is **now** (a key, the bar, a completion changed it in this frame): its links are resolved first, as the
    // chips' are, so the text that would be sent is the one that is checked. A doubt sends nothing: not the button, not the key (CHAT-570)
    st.composer.refresh_links(&|text| super::attach::resolve_or_refuse(vault, text));
    let held = st.composer.held_back(b);
    let doubt = held.as_ref().err().copied();
    let kept = held.unwrap_or(0);
    let composer = &mut st.composer;
    let draft = composer.drafts.entry(b.clone()).or_default();
    let mut ask = key_sent && !blank && doubt.is_none();
    let mut preview_on = preview_was_on;
    ui.horizontal_wrapped(|ui| {
        // a room that is not encrypted: the button carries the open lock (CHAT-514)
        let label = match (encryption == Encryption::Plain, editing) {
            (true, true) => "🔓 Save",
            (false, true) => "Save",
            (true, false) => "🔓 Send",
            (false, false) => "Send",
        };
        let mut send = ui.add_enabled(!blank && doubt.is_none(), egui::Button::new(label));
        if let Some(d) = &doubt {
            send = send.on_disabled_hover_text(d.words());
        }
        if encryption == Encryption::Plain {
            send = send.on_hover_text("This room is not encrypted.");
        }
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
        let h = ui.label(RichText::new(hint).color(pal.faint));
        rects.push(("composer-hint".into(), h.rect));
    });
    private_line(ui, doubt.as_ref(), kept, rects);
    chips_now(ui, st, b, vault, rects);
    // typing notices (CHAT-518): the focused box and its text; none is issued here when the setting is off
    let text = st.composer.draft(b).text.clone();
    let focused_now = ctx.memory(|m| m.has_focus(id));
    st.typing_drawn = true;
    st.typing_tick(focused_now.then_some((chat, text.as_str(), typed)));
    let draft = st.composer.draft(b);
    draft.preview = Some(preview_on);
    if preview_on {
        preview_box(ui, &draft.text, doubt.is_some(), b, rects);
    }
    ask
}

/// What the box takes: files (CHAT-524), or notes only where no file is sent (CHAT-523). Pasted files and pictures of the focused box are
/// copied into the vault and linked in its text (MEDIA-033); after that the cursor stands behind the links.
fn take_paste(ctx: &egui::Context, id: egui::Id, chat: &ChatRef, draft: &mut Draft, in_room: bool, focused: bool, messages: &mut Vec<String>) -> Offer {
    let offer = if in_room && draft.reply.is_none() && draft.editing.is_none() { Offer::Files } else { Offer::Notes };
    if focused {
        paste(ctx, chat, matches!(offer, Offer::Files), messages);
    }
    if std::mem::take(&mut draft.select) {
        select(ctx, id, &draft.text, draft.sel.clone());
    }
    offer
}

/// Take what a paste offers to the focused box of `chat`; `takes_files` is false for the boxes that send no file.
fn paste(ctx: &egui::Context, chat: &ChatRef, takes_files: bool, messages: &mut Vec<String>) {
    use crate::media::clipboard::{claim, submit, Claim};
    use crate::media::paste_in::{Item, Request, To};
    let Some(claim) = claim(ctx, crate::media::clipboard_image) else { return };
    if !takes_files {
        messages.push("No file can be sent from this box: paste it into the room's own box".into());
        return;
    }
    let to = To::Chat { account: chat.account.clone(), room: chat.room.clone() };
    match claim {
        Claim::Files(files) => submit(ctx, Request { item: Item::Files(files), to }),
        Claim::Pictures(pictures) => {
            for picture in pictures {
                match picture {
                    Ok(img) => submit(ctx, Request { item: Item::Picture(img), to: to.clone() }),
                    Err(e) => messages.push(format!("Could not paste the picture: {e}")),
                }
            }
        }
    }
}

/// Under the buttons, before the chips: why nothing is sent, or how many private parts stay (CHAT-570).
fn private_line(ui: &mut Ui, doubt: Option<&private::Doubt>, kept: usize, rects: &mut Vec<(String, Rect)>) {
    let pal = theme::palette();
    if let Some(d) = doubt {
        let l = ui.label(RichText::new(d.words()).color(pal.warn));
        rects.push(("composer-private-doubt".into(), l.rect));
    } else if let Some(line) = private::kept_line(kept) {
        let l = ui.label(RichText::new(line).color(pal.faint));
        rects.push(("composer-private".into(), l.rect));
    }
}

/// The preview of the text as it would be sent (CHAT-506). A text that is in doubt after its files came out has none: nothing is sent (CHAT-570).
fn preview_box(ui: &mut Ui, text: &str, doubt: bool, b: &BoxRef, rects: &mut Vec<(String, Rect)>) {
    let pal = theme::palette();
    let shown = if doubt { Preview::Doubt } else { preview::preview(text) };
    match shown {
        Preview::Blank | Preview::Doubt => {}
        Preview::TooLong => drop(ui.label(RichText::new("Preview off for long text").color(pal.faint))),
        Preview::Html(html) => {
            let frame = egui::Frame::new().fill(pal.faint_bg).corner_radius(egui::CornerRadius::same(4)).inner_margin(egui::Margin::symmetric(8, 4));
            let r = frame.show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                egui::ScrollArea::vertical().id_salt(("chat-composer-preview", &b.chat.account, &b.chat.room, &b.thread)).max_height(PREVIEW_HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
                    // the same drawing as a received message (CHAT-506); a link is not opened from here
                    drop(item_ui::html_view(ui, &html, 14.0, pal.text));
                });
            });
            rects.push(("composer-preview".into(), r.response.rect));
        }
    }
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
        ui.label(quit_question(st.hold.len() + st.files.unqueued()));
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
