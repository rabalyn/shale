//! Messages that wait for their account, and the question before an act deletes them, drawn headless (CHAT-575, #1495). The source is a script.

use super::*;
use crate::chat::accounts_ui::{self, Action};
use crate::chat::state::waiting::{Act, Removal};
use crate::chat::undelivered::Entry;

/// A message of an account that is not in the settings.
fn waiting_entry(user: &str, room: &str, text: &str) -> Entry {
    serde_json::from_value(serde_json::json!({ "account": format!("matrix:{user}"), "room": room, "text": text, "user": user, "room_name": format!("Room {room}") })).unwrap()
}

fn add(h: &mut H, text: &str) {
    h.st.undelivered.keep_restored(waiting_entry("@gone:x", "!r", text), None, false);
}

fn ids(h: &H) -> Vec<u64> {
    h.st.waiting_entries().iter().map(|(id, _)| *id).collect()
}

fn texts(h: &H) -> Vec<String> {
    h.st.waiting_entries().iter().map(|(_, e)| e.text.clone()).collect()
}

fn esc() -> Event {
    Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

// spec: CHAT-575
#[test]
fn chat_575_the_chat_view_says_that_messages_wait_and_the_window_lists_copies_and_deletes_exactly_one() {
    let (mut h, _s) = H::scripted("chat-575-view");
    h.frame(vec![]);
    assert!(!h.has_part("wait for an account") && h.rect("waiting-show").is_none());
    add(&mut h, "first words");
    add(&mut h, "second words");
    h.frame(vec![]);
    // Take out `waiting_ui::line(ui, st, &mut waiting)` in `view::show` and the line is not drawn.
    assert!(h.has("2 messages wait for an account that is not in the settings.") && h.rect("waiting-show").is_some(), "{:?}", h.text);
    h.click("waiting-show");
    assert!(h.st.waiting.open);
    assert!(h.has("Messages that wait for their account") && h.has("They go back to their boxes when the account is there again. Nothing is sent by itself."), "{:?}", h.text);
    assert!(h.has("@gone:x") && h.has("Room: Room !r") && h.has("first words") && h.has("second words"), "{:?}", h.text);
    // Copy copies the whole text of that one message
    let ids0 = ids(&h);
    h.click(&format!("waiting-copy:{}", ids0[1]));
    assert_eq!(h.copied.as_deref(), Some("second words"));
    // Delete… asks once, in the window
    h.click(&format!("waiting-delete:{}", ids0[0]));
    assert_eq!(h.st.waiting.delete, Some(ids0[0]));
    assert!(h.has("Delete this message?") && h.rect("waiting-delete-yes").is_some());
    // the list changes meanwhile: that message goes elsewhere and another one comes; the question is over and the click on Delete would not hit the other one
    h.st.undelivered.delete_waiting(ids0[0]);
    add(&mut h, "third words");
    h.frame(vec![]);
    // Name the entry by its place in the list instead of by `Restored::id` (or leave out the `waiting.delete = None` for an id that is gone in `window`) and "second words" or "third words" is asked about.
    assert_eq!(h.st.waiting.delete, None);
    assert!(!h.has("Delete this message?"));
    assert_eq!(texts(&h), ["second words", "third words"]);
    let third = ids(&h)[1];
    h.click(&format!("waiting-delete:{third}"));
    h.click("waiting-delete-yes");
    assert_eq!(texts(&h), ["second words"], "exactly the one that was asked about");
    h.frame(vec![]);
    assert!(h.has("1 message waits for an account that is not in the settings."), "{:?}", h.text);
    // Esc cancels a question first, then closes the window
    let only = ids(&h)[0];
    h.click(&format!("waiting-delete:{only}"));
    h.frame(vec![esc()]);
    assert!(h.st.waiting.open && h.st.waiting.delete.is_none());
    h.frame(vec![esc()]);
    assert!(!h.st.waiting.open);
    // Close does the same
    h.click("waiting-show");
    h.click("waiting-close");
    assert!(!h.st.waiting.open);
}

// spec: CHAT-575
#[test]
fn chat_575_the_line_is_there_without_any_account_and_in_the_sidebar_pane_too() {
    let mut h = H::with("chat-575-none", vec![], None, Duration::ZERO);
    h.frame(vec![]);
    assert!(h.has("No Matrix account yet.") && !h.has_part("wait for an account"));
    add(&mut h, "no account at all");
    h.frame(vec![]);
    assert!(h.has("1 message waits for an account that is not in the settings.") && h.rect("waiting-show").is_some() && h.has("No Matrix account yet."), "{:?}", h.text);
    // the sidebar's pane, where it would say that there is no account
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut st = ChatState::new();
    st.set_ctx(&ctx);
    let (mut pane, mut t) = (ChatPane::default(), 0.0);
    let (_, text) = pane_frame(&ctx, &mut t, &mut pane, &mut st, &[], vec![]);
    assert!(text.iter().any(|s| s.starts_with("No chat account yet")) && !text.iter().any(|s| s.contains("wait for an account")));
    st.undelivered.keep_restored(waiting_entry("@gone:x", "!r", "in the pane"), None, false);
    let (_, text) = pane_frame(&ctx, &mut t, &mut pane, &mut st, &[], vec![]);
    // Take out the `waiting_ui::line` call of `ChatPane::show` and the pane says nothing.
    assert!(text.iter().any(|s| s == "1 message waits for an account that is not in the settings.") && pane.rects.iter().any(|r| r.0 == "waiting-show"), "{text:?}");
    // Settings → Add-ons → Matrix, under the accounts
    let mut archive = accounts_ui::ArchiveSettings {
        folder: String::new(),
        attachments: false,
        max_file_mb: 10,
        hold_hours: 0,
        purge_synced: false,
        purge_waiting: 0,
        purge_status: None,
        purge_report: vec![],
        questions: 0,
        earlier: None,
        earlier_again: false,
    };
    let mut rects = vec![];
    let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 900.0))), time: Some(1.0), ..Default::default() };
    let mut out = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            accounts_ui::show(ui, &[], &mut st, &mut archive, &mut rects);
        });
    });
    out.textures_delta.clear();
    let mut text = vec![];
    for s in &out.shapes {
        collect_text(&s.shape, &mut text);
    }
    assert!(text.iter().any(|s| s == "1 message waits for an account that is not in the settings.") && rects.iter().any(|r| r.0 == "waiting-show"), "{text:?}");
}

// spec: CHAT-575, CHAT-509
#[test]
fn chat_575_the_question_before_an_act_names_the_numbers_and_cancel_esc_and_enter_change_nothing() {
    let (mut h, _s) = written("chat-575-ask", Encryption::Encrypted, "kept text");
    h.st.composer.settings.undo_seconds = 5;
    h.settle_box();
    h.click("composer-send");
    h.settle_box();
    assert_eq!(h.st.hold.len(), 1);
    let id = h.entries[0].id.clone();
    let mut list = h.entries.clone();
    assert!(!accounts_ui::act(&mut list, &mut h.st, Action::SignOut(id.clone()), false));
    // (a dialog is laid out unseen in its first frame, as every egui window is)
    h.frame(vec![]);
    h.frame(vec![]);
    // Take out `end_dialog` from `waiting_ui::dialogs` and no question is drawn.
    assert!(h.has("Delete unsent messages?") && h.has("1 message of @ada:x was not sent. It is deleted when you sign out."), "{:?}", h.text);
    assert!(h.rect("end-confirm").is_some() && h.rect("end-cancel").is_some() && h.has("Sign out and delete"));
    // Enter is nothing, Esc is Cancel, and nothing was done
    h.frame(vec![Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    assert!(h.st.waiting.removal.is_some() && h.ended.is_empty());
    h.frame(vec![esc()]);
    assert!(h.st.waiting.removal.is_none() && h.ended.is_empty() && h.st.hold.len() == 1, "Esc is Cancel");
    // Cancel
    assert!(!accounts_ui::act(&mut list, &mut h.st, Action::SignOut(id.clone()), false));
    h.frame(vec![]);
    h.frame(vec![]);
    h.click("end-cancel");
    assert!(h.st.waiting.removal.is_none() && h.ended.is_empty() && h.st.hold.len() == 1 && list.len() == 1);
    // the button confirms: the window gets the act to do
    assert!(!accounts_ui::act(&mut list, &mut h.st, Action::SignOut(id.clone()), false));
    h.frame(vec![]);
    h.frame(vec![]);
    h.click("end-confirm");
    assert_eq!(h.ended, [Removal { account: id.clone(), act: Act::SignOut }]);
    assert!(h.st.waiting.removal.is_none());
    // the act that was confirmed does not ask again, and the held message is back in its box
    accounts_ui::act(&mut list, &mut h.st, accounts_ui::action_of(&h.ended[0]), true);
    let chat = h.chat.clone().unwrap();
    assert!(h.st.hold.is_empty() && h.st.composer.text(&chat) == "kept text");
}

// spec: CHAT-575
#[test]
fn chat_575_the_box_of_an_account_that_is_being_signed_out_is_drawn_off_with_the_reason_and_is_back_after_a_failure() {
    let (mut h, _s) = written("chat-575-busy-box", Encryption::Encrypted, "text in the box");
    h.frame(vec![]);
    assert!(h.rect("composer-off").is_none() && h.rect("composer-send").is_some());
    let id = h.entries[0].id.clone();
    let _cmd = h.st.signin.end(&id, false);
    h.frame(vec![]);
    // Take out the `busy` test in `composer::box_gate` and the box is drawn on while the sign-out runs.
    assert!(h.rect("composer-off").is_some() && h.rect("composer-send").is_none(), "{:?}", h.text);
    assert!(h.has("This account is being signed out or signed in again: nothing is sent. Your text stays in the box."), "{:?}", h.text);
    let chat = h.chat.clone().unwrap();
    assert_eq!(h.st.composer.text(&chat), "text in the box", "the text is not touched, and the off box has no field to type in");
    // the sign-out failed: the box works again
    h.st.signin.handle(crate::chat::backend::AccountEvent::Failed { command: crate::chat::backend::AccountCommand::SignOut, message: "no".into() });
    h.frame(vec![]);
    h.settle_box();
    assert!(h.rect("composer-off").is_none() && h.rect("composer-send").is_some());
}
