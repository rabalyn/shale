//! Messages that wait for their account, and the question before an act deletes them (CHAT-575, #1495).
//!
//! * [`line`]: "2 messages wait for an account that is not in the settings." with **Show…**, at the top of the chat view (with or without accounts), in the sidebar's chat
//!   pane when it has no account, and under the accounts in Settings → Add-ons → Matrix.
//! * The window "Messages that wait for their account": per message its user, its room, whether it may have been sent and its text, with **Copy** and **Delete…**
//!   (which asks once, in the window). A message is named by its id, never by its place, so a list that changed meanwhile never makes a click delete another one.
//! * [`end_dialog`]: "Delete unsent messages?", asked before Remove, Sign out and Forget locally when they would delete something. Nothing is the default on Enter, Esc is Cancel.
//!
//! Texts are drawn cut at [`DRAW_CHARS`]; **Copy** copies the whole text. No text is ever logged.

use super::state::waiting::{Act, Counts, Removal};
use super::state::ChatState;
use crate::theme;
use eframe::egui::{self, Key, Modifiers, Rect, RichText, Ui};

/// The longest text that is drawn of one message (the text can be 1.5 MB).
pub const DRAW_CHARS: usize = 20_000;

/// "2 messages wait for an account that is not in the settings."
pub fn count_text(n: usize) -> String {
    if n == 1 {
        "1 message waits for an account that is not in the settings.".into()
    } else {
        format!("{n} messages wait for an account that is not in the settings.")
    }
}

/// The line that says that messages wait, with the button that shows them. Nothing when none waits.
pub fn line(ui: &mut Ui, st: &mut ChatState, rects: &mut Vec<(String, Rect)>) {
    let n = st.waiting_entries().len();
    if n == 0 {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(count_text(n));
        let show = crate::clickable::pointer(ui.button("Show…"));
        rects.push(("waiting-show".into(), show.rect));
        if show.clicked() {
            st.waiting.open = true;
        }
    });
}

/// The windows of the frame: the waiting messages, and the question of an act. The act that the person confirmed, when they did.
pub fn dialogs(ctx: &egui::Context, st: &mut ChatState) -> Option<Removal> {
    let confirmed = end_dialog(ctx, st);
    window(ctx, st);
    confirmed
}

/// What the window draws of one waiting message.
struct Row {
    id: u64,
    user: Option<String>,
    room: String,
    may_have_been_sent: bool,
    text: String,
}

/// What a frame of the window found the person asking for.
#[derive(Default)]
struct Asked {
    delete: Option<u64>,
    cancel_delete: bool,
    close: bool,
}

fn rows(st: &ChatState) -> Vec<Row> {
    st.waiting_entries().into_iter().map(|(id, e)| Row { id, user: e.user.clone(), room: e.room_name.clone().unwrap_or_else(|| e.room.clone()), may_have_been_sent: e.may_have_been_sent, text: e.text.clone() }).collect()
}

/// The window "Messages that wait for their account" (CHAT-575).
fn window(ctx: &egui::Context, st: &mut ChatState) {
    if !st.waiting.open {
        return;
    }
    let rows = rows(st);
    // (a deletion that was asked for a message that is gone is over: the next one must not be taken for it)
    if st.waiting.delete.is_some_and(|d| !rows.iter().any(|r| r.id == d)) {
        st.waiting.delete = None;
    }
    let mut asked = Asked::default();
    egui::Window::new("Messages that wait for their account").collapsible(false).resizable(true).default_width(520.0).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
        ui.label("They go back to their boxes when the account is there again. Nothing is sent by itself.");
        if rows.is_empty() {
            theme::hint(ui, "No message waits any more.");
        }
        egui::ScrollArea::vertical().id_salt("waiting-messages").max_height(420.0).auto_shrink([true, true]).show(ui, |ui| {
            for r in &rows {
                row(ui, st, r, &mut asked);
            }
        });
        let close = ui.button("Close");
        st.rects.push(("waiting-close".into(), close.rect));
        asked.close |= close.clicked();
    });
    let esc = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    if esc && st.waiting.delete.is_some() {
        asked.cancel_delete = true;
    } else {
        asked.close |= esc;
    }
    if asked.cancel_delete {
        st.waiting.delete = None;
    }
    if let Some(id) = asked.delete {
        st.delete_waiting(id);
    }
    if asked.close {
        st.waiting.open = false;
        st.waiting.delete = None;
    }
}

/// One waiting message in the window.
fn row(ui: &mut Ui, st: &mut ChatState, r: &Row, asked: &mut Asked) {
    ui.group(|ui| {
        ui.label(RichText::new(r.user.as_deref().unwrap_or("an account that is not known")).strong());
        ui.label(format!("Room: {}", r.room));
        if r.may_have_been_sent {
            theme::hint(ui, "It may have been sent: look in the room first.");
        }
        let shown: String = r.text.chars().take(DRAW_CHARS).collect();
        ui.add(egui::Label::new(shown).wrap());
        if r.text.chars().nth(DRAW_CHARS).is_some() {
            theme::hint(ui, "The text is longer than what is shown here. Copy copies all of it.");
        }
        if st.waiting.delete == Some(r.id) {
            ui.horizontal(|ui| {
                ui.label("Delete this message?");
                let yes = ui.button("Delete");
                st.rects.push(("waiting-delete-yes".into(), yes.rect));
                if yes.clicked() {
                    asked.delete = Some(r.id);
                }
                let no = ui.button("Cancel");
                st.rects.push(("waiting-delete-no".into(), no.rect));
                asked.cancel_delete |= no.clicked();
            });
            return;
        }
        ui.horizontal(|ui| {
            let copy = ui.button("Copy");
            st.rects.push((format!("waiting-copy:{}", r.id), copy.rect));
            if copy.clicked() {
                ui.ctx().copy_text(r.text.clone());
            }
            let delete = ui.button("Delete…");
            st.rects.push((format!("waiting-delete:{}", r.id), delete.rect));
            if delete.clicked() {
                st.waiting.delete = Some(r.id);
            }
        });
    });
}

/// The words of the question: what goes, and when.
fn end_lines(act: Act, user: &str, c: &Counts) -> Vec<String> {
    let when = match act {
        Act::SignOut => "sign out",
        Act::Remove => "remove the account",
        Act::Forget => "forget the account here",
    };
    let (n, boxes, files) = (c.messages, c.boxes, c.files.len());
    let mut lines = vec![];
    if n > 0 {
        lines.push(format!("{n} {} of {user} {} not sent. {} deleted when you {when}.", if n == 1 { "message" } else { "messages" }, if n == 1 { "was" } else { "were" }, if n == 1 { "It is" } else { "They are" }));
    } else {
        lines.push(format!("This is deleted when you {when}:"));
    }
    if boxes > 0 {
        lines.push(format!("Text that you typed in {boxes} {} of this account is deleted too.", if boxes == 1 { "box" } else { "boxes" }));
    }
    if files > 0 {
        lines.push(format!("{files} {} that {} not sent yet will not be sent: {}.", if files == 1 { "file" } else { "files" }, if files == 1 { "was" } else { "were" }, c.files.join(", ")));
    }
    lines
}

fn end_button(act: Act) -> &'static str {
    match act {
        Act::SignOut => "Sign out and delete",
        Act::Remove => "Remove and delete",
        Act::Forget => "Forget and delete",
    }
}

/// The question "Delete unsent messages?" (CHAT-575): the numbers are counted again every frame. When nothing is left to delete (the messages were confirmed meanwhile) the
/// question is over and nothing was done: a second click on the button asks nothing. The act that was confirmed.
pub fn end_dialog(ctx: &egui::Context, st: &mut ChatState) -> Option<Removal> {
    let removal = st.waiting.removal.clone()?;
    let counts = st.end_counts(&removal.account);
    if counts.is_empty() {
        st.waiting.removal = None;
        return None;
    }
    let user = st.account(&removal.account).map_or_else(|| removal.account.clone(), |a| a.entry.user_id.clone());
    let (mut confirmed, mut cancelled) = (false, false);
    egui::Window::new("Delete unsent messages?").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
        ui.set_max_width(420.0);
        for l in end_lines(removal.act, &user, &counts) {
            ui.add(egui::Label::new(l).wrap());
        }
        ui.horizontal(|ui| {
            let yes = ui.button(end_button(removal.act));
            st.rects.push(("end-confirm".into(), yes.rect));
            confirmed = yes.clicked();
            let no = ui.button("Cancel");
            st.rects.push(("end-cancel".into(), no.rect));
            cancelled = no.clicked();
        });
    });
    cancelled |= ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    if confirmed {
        st.waiting.removal = None;
        return Some(removal);
    }
    if cancelled {
        st.waiting.removal = None;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-575
    #[test]
    fn chat_575_the_question_names_the_numbers_the_user_and_the_act() {
        let counts = Counts { messages: 3, boxes: 2, files: vec!["a.pdf".into()] };
        assert_eq!(
            end_lines(Act::SignOut, "@ada:example.org", &counts),
            ["3 messages of @ada:example.org were not sent. They are deleted when you sign out.", "Text that you typed in 2 boxes of this account is deleted too.", "1 file that was not sent yet will not be sent: a.pdf."]
        );
        assert_eq!(end_lines(Act::Remove, "@ada:example.org", &Counts { messages: 1, ..Default::default() }), ["1 message of @ada:example.org was not sent. It is deleted when you remove the account."]);
        assert_eq!(end_lines(Act::Forget, "@ada:example.org", &Counts { boxes: 1, ..Default::default() })[0], "This is deleted when you forget the account here:");
        assert_eq!((end_button(Act::SignOut), end_button(Act::Remove), end_button(Act::Forget)), ("Sign out and delete", "Remove and delete", "Forget and delete"));
        assert_eq!(count_text(2), "2 messages wait for an account that is not in the settings.");
        assert_eq!(count_text(1), "1 message waits for an account that is not in the settings.");
    }
}
