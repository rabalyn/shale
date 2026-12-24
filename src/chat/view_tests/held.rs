//! The question about messages that waited more than a day, drawn headless (CHAT-583). The source is a script.

use super::*;

fn held(room: &str, count: u32) -> ChatUpdate {
    ChatUpdate::Held { room: room.into(), count, set: u64::from(count) }
}

fn esc() -> Event {
    Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

fn answers(s: &Script) -> Vec<ChatCommand> {
    s.commands().into_iter().filter(|c| matches!(c, ChatCommand::Held { .. })).collect()
}

// spec: CHAT-583
#[test]
fn chat_583_the_window_asks_per_room_and_sends_or_deletes_only_on_the_click() {
    let (mut h, s) = H::scripted("chat-583-window");
    h.frame(vec![]);
    assert!(!h.has_part("waits for your answer") && h.rect("held-show").is_none());
    s.push(held("!a", 2));
    s.push(held("!b", 1));
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has("3 messages wait for your answer.") && h.has("Messages that have waited"), "{:?}", h.text);
    assert!(h.has("2 messages in !a have waited more than a day.") && h.has("1 message in !b has waited more than a day."), "{:?}", h.text);
    assert!(answers(&s).is_empty(), "nothing is answered by itself");
    h.click("held-send:!a");
    assert_eq!(answers(&s), [ChatCommand::Held { room: "!a".into(), send: true, set: 2 }]);
    h.frame(vec![]);
    assert!(!h.has_part("in !a") && h.has("1 message waits for your answer."), "{:?}", h.text);
    // Delete… asks once; Esc takes the question back and deletes nothing
    h.click("held-delete:!b");
    assert!(h.has("Delete them?"));
    h.frame(vec![esc()]);
    assert_eq!((h.st.held.open, h.st.held.delete.is_some(), answers(&s).len()), (true, false, 1));
    h.frame(vec![]);
    h.click("held-delete:!b");
    h.click("held-delete-yes:!b");
    assert_eq!(answers(&s)[1], ChatCommand::Held { room: "!b".into(), send: false, set: 1 });
    h.frame(vec![]);
    assert!(!h.st.held.open && !h.has_part("for your answer"), "{:?}", h.text);
}

// spec: CHAT-583
#[test]
fn chat_583_later_keeps_everything_held_and_a_new_notice_or_the_line_asks_again() {
    let (mut h, s) = H::scripted("chat-583-later");
    s.push(held("!a", 1));
    h.frame(vec![]);
    h.frame(vec![]);
    h.click("held-later");
    h.frame(vec![]);
    assert!(!h.st.held.open && h.has("1 message waits for your answer.") && !h.has("Messages that have waited"), "{:?}", h.text);
    h.click("held-show");
    assert!(h.st.held.open);
    h.frame(vec![esc()]);
    assert!(!h.st.held.open && answers(&s).is_empty());
    // a new message in the room brings the question back
    s.push(held("!a", 2));
    h.frame(vec![]);
    assert!(h.st.held.open);
    // Show room closes the window, leaves all held and says which room
    h.click("held-room:!a");
    assert_eq!(h.shown.iter().map(|c| c.room.as_str()).collect::<Vec<_>>(), ["!a"]);
    assert!(!h.st.held.open && answers(&s).is_empty());
    // the source says that nothing is held any more
    s.push(held("!a", 0));
    h.frame(vec![]);
    assert!(!h.has_part("for your answer"), "{:?}", h.text);
}

// spec: CHAT-583
#[test]
fn chat_583_a_confirmation_does_not_outlive_the_count_it_was_asked_about() {
    let (mut h, s) = H::scripted("chat-583-stale");
    s.push(held("!a", 1));
    h.frame(vec![]);
    h.frame(vec![]);
    h.click("held-delete:!a");
    assert!(h.has("Delete them?"));
    s.push(held("!a", 2));
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(!h.has("Delete them?") && h.has("2 messages in !a have waited more than a day."), "{:?}", h.text);
    assert!(answers(&s).is_empty());
}
