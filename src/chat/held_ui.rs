//! The question about messages that waited more than a day (CHAT-583).
//!
//! * [`line`]: "3 messages wait for your answer." with **Show…**, at the top of the chat view and of the sidebar's chat pane.
//! * The window "Messages that have waited": per room its number, with **Send**, **Delete…** (which asks once, in the window) and **Show room**; **Later** closes
//!   the window and leaves everything held. Nothing is the default on Enter, Esc is **Later** (or takes back the question of a Delete).

use super::state::held::Question;
use super::state::ChatState;
use super::ChatRef;
use eframe::egui::{self, Key, Modifiers, Rect, Ui};

/// "3 messages wait for your answer."
pub fn count_text(n: u32) -> String {
    if n == 1 {
        "1 message waits for your answer.".into()
    } else {
        format!("{n} messages wait for your answer.")
    }
}

/// What the window says of one room.
fn room_text(name: &str, n: u32) -> String {
    if n == 1 {
        format!("1 message in {name} has waited more than a day.")
    } else {
        format!("{n} messages in {name} have waited more than a day.")
    }
}

/// The line that says that messages are held, with the button that shows them. Nothing when none is.
pub fn line(ui: &mut Ui, st: &mut ChatState, rects: &mut Vec<(String, Rect)>) {
    let n: u32 = st.held_rooms().iter().map(|(_, q)| q.count).sum();
    if n == 0 {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(count_text(n));
        let show = crate::clickable::pointer(ui.button("Show…"));
        rects.push(("held-show".into(), show.rect));
        if show.clicked() {
            st.held.open = true;
        }
    });
}

/// What a frame of the window found the person asking for.
enum Asked {
    Answer(ChatRef, bool, u64),
    AskDelete(ChatRef, u64),
    KeepAfterAll,
    Show(ChatRef),
    Later,
}

/// The window of the frame. The room that the person wants to look at, when they asked.
pub fn dialogs(ctx: &egui::Context, st: &mut ChatState) -> Option<ChatRef> {
    let rooms = st.held_rooms();
    if rooms.is_empty() {
        st.held = Default::default();
    }
    if !st.held.open {
        return None;
    }
    let mut asked = None;
    egui::Window::new("Messages that have waited").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
        ui.set_max_width(420.0);
        ui.label("Nothing of these rooms is sent until you answer.");
        for (chat, question) in &rooms {
            row(ui, st, chat, *question, &mut asked);
        }
        let later = ui.button("Later");
        st.rects.push(("held-later".into(), later.rect));
        if later.clicked() {
            asked = Some(Asked::Later);
        }
    });
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        asked = Some(if st.held.delete.is_some() { Asked::KeepAfterAll } else { Asked::Later });
    }
    match asked? {
        Asked::Answer(chat, send, set) => st.answer_held(&chat, send, set),
        Asked::AskDelete(chat, set) => st.held.delete = Some((chat, set)),
        Asked::KeepAfterAll => st.held.delete = None,
        Asked::Show(chat) => {
            st.held = Default::default();
            return Some(chat);
        }
        Asked::Later => st.held = Default::default(),
    }
    None
}

/// One room of the window.
fn row(ui: &mut Ui, st: &mut ChatState, chat: &ChatRef, question: Question, asked: &mut Option<Asked>) {
    let name = st.account(&chat.account).and_then(|a| a.rooms.get(&chat.room)).map_or_else(|| chat.room.clone(), |r| r.name.clone());
    let user = st.account(&chat.account).map(|a| a.entry.user_id.clone()).unwrap_or_default();
    ui.group(|ui| {
        ui.add(egui::Label::new(room_text(&name, question.count)).wrap());
        crate::theme::hint(ui, &user);
        let mut button = |ui: &mut Ui, label: &str, key: &str| {
            let r = ui.button(label);
            st.rects.push((format!("{key}:{}", chat.room), r.rect));
            r.clicked()
        };
        // a confirmation is only for the set it was opened for: when the count changes, the row asks again
        if let Some(seen) = st.held.delete.as_ref().filter(|(c, set)| c == chat && *set == question.set).map(|(_, set)| *set) {
            ui.horizontal(|ui| {
                ui.label("Delete them?");
                if button(ui, "Delete", "held-delete-yes") {
                    *asked = Some(Asked::Answer(chat.clone(), false, seen));
                }
                if button(ui, "Cancel", "held-delete-no") {
                    *asked = Some(Asked::KeepAfterAll);
                }
            });
            return;
        }
        ui.horizontal(|ui| {
            if button(ui, "Send", "held-send") {
                *asked = Some(Asked::Answer(chat.clone(), true, question.set));
            }
            if button(ui, "Delete…", "held-delete") {
                *asked = Some(Asked::AskDelete(chat.clone(), question.set));
            }
            if button(ui, "Show room", "held-room") {
                *asked = Some(Asked::Show(chat.clone()));
            }
        });
    });
}
