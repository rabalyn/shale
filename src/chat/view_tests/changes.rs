//! An edit or a deletion of an own message that the SDK's send queue has not got through or gave up on, drawn headless (#863,
//! CHAT-533, CHAT-534): the line at the message, with the reason in words, Retry and Discard. The source is a script.

use super::*;

/// The item `$mine:x` as the SDK shows it while a change of it is pending: an edit has the new text, a deletion is a
/// deleted message.
fn changed(kind: ChangeKind, state: SendState) -> TimelineItem {
    let TimelineItem::Event(e) = text_event("$mine:x", 70, "my **new** words") else { unreachable!() };
    let content = if kind == ChangeKind::Delete { Content::Redacted } else { e.content.clone() };
    TimelineItem::Event(Box::new(EventItem { own: true, content, change: Some(Change { kind, state }), ..*e }))
}

/// Tell the window that the message `$mine:x` is this item now (what the SDK's timeline does when the queue's state changes).
fn show(h: &mut H, s: &Script, item: TimelineItem) {
    let id = TimelineId::room("!a");
    let at = h.st.timeline(&h.entries[0].id, &id).unwrap().items.iter().position(|i| matches!(i, TimelineItem::Event(e) if e.event_id == "$mine:x")).unwrap();
    s.push(ChatUpdate::Timeline { id, diffs: vec![TimelineDiff::Set { index: at, item }] });
    h.frame(vec![]);
    h.frame(vec![]);
}

fn failed(why: &str) -> SendState {
    SendState::Failed { why: why.into(), identities: Vec::new() }
}

fn changes(s: &Script) -> Vec<ChatCommand> {
    s.commands().into_iter().filter(|c| matches!(c, ChatCommand::RetryChange { .. } | ChatCommand::DiscardChange { .. })).collect()
}

// spec: CHAT-533, CHAT-510
#[test]
fn chat_533_an_edit_that_the_queue_gave_up_on_shows_its_reason_with_retry_and_discard_and_discard_brings_the_text_back_to_the_box() {
    let (mut h, s) = with_own_messages("chat-533-wedged", "");
    let chat = h.chat.clone().unwrap();
    // while the queue is at it: a line, no buttons, and no second edit or a deletion from the menu
    show(&mut h, &s, changed(ChangeKind::Edit, SendState::Sending));
    assert!(h.has("Saving your edit…") && h.rect("change-retry:$mine:x").is_none(), "{:?}", h.text);
    show(&mut h, &s, changed(ChangeKind::Edit, SendState::Waiting));
    assert!(h.has("Waiting for the connection to save your edit…"), "{:?}", h.text);
    open_menu(&mut h, "$mine:x", "menu-save");
    assert!(h.rect("menu-edit:$mine:x").is_none() && h.rect("menu-delete:$mine:x").is_none(), "{:?}", h.text);
    h.frame(vec![key(egui::Key::Escape)]);
    // given up on: the reason in words (never the text) and the two buttons, as a new message that failed has them
    show(&mut h, &s, changed(ChangeKind::Edit, failed("You may not write in this room.")));
    assert!(h.has("Edit not saved: You may not write in this room."), "{:?}", h.text);
    assert!(h.rect("change-retry:$mine:x").is_some() && h.rect("change-discard:$mine:x").is_some(), "{:?}", h.text);
    assert!(!h.text.iter().any(|t| t.contains("Edit not saved") && t.contains("new")), "the reason holds no text");
    // Retry asks the queue to try again, in the timeline that shows the message
    h.click("change-retry:$mine:x");
    assert_eq!(changes(&s), [ChatCommand::RetryChange { timeline: TimelineId::room("!a"), item: "$mine:x".into(), kind: ChangeKind::Edit }]);
    assert!(h.st.composer.editing(&chat).is_none(), "Retry does not touch the box");
    // Discard drops the edit, and the text that was typed is not lost: it is in the box, in edit mode, and the person is told
    h.click("change-discard:$mine:x");
    assert_eq!(changes(&s)[1], ChatCommand::DiscardChange { timeline: TimelineId::room("!a"), item: "$mine:x".into(), kind: ChangeKind::Edit });
    assert_eq!(h.st.composer.editing(&chat).map(|e| e.event.as_str()), Some("$mine:x"));
    assert_eq!(h.st.composer.text(&chat), "my **new** words");
    assert!(h.st.messages.iter().any(|m| m.contains("The edit was discarded") && m.contains("back in the box")), "{:?}", h.st.messages);
    // the SDK then shows the earlier text, without a line
    let TimelineItem::Event(before) = text_event("$mine:x", 70, "my **old** words") else { unreachable!() };
    show(&mut h, &s, TimelineItem::Event(Box::new(EventItem { own: true, ..*before })));
    assert!(!h.has("Edit not saved: You may not write in this room.") && h.rect("change-retry:$mine:x").is_none(), "{:?}", h.text);
}

// spec: CHAT-534, CHAT-510
#[test]
fn chat_534_a_deletion_that_the_queue_gave_up_on_shows_its_reason_with_retry_and_discard_and_discard_keeps_the_message() {
    let (mut h, s) = with_own_messages("chat-534-wedged", "");
    let chat = h.chat.clone().unwrap();
    show(&mut h, &s, changed(ChangeKind::Delete, SendState::Sending));
    assert!(h.has("Deleting…") && h.rect("change-retry:$mine:x").is_none(), "{:?}", h.text);
    show(&mut h, &s, changed(ChangeKind::Delete, SendState::Waiting));
    assert!(h.has("Waiting for the connection to delete…"), "{:?}", h.text);
    show(&mut h, &s, changed(ChangeKind::Delete, failed("The server could not be reached.")));
    assert!(h.has("Not deleted: The server could not be reached."), "{:?}", h.text);
    h.click("change-retry:$mine:x");
    h.click("change-discard:$mine:x");
    assert_eq!(
        changes(&s),
        [ChatCommand::RetryChange { timeline: TimelineId::room("!a"), item: "$mine:x".into(), kind: ChangeKind::Delete }, ChatCommand::DiscardChange { timeline: TimelineId::room("!a"), item: "$mine:x".into(), kind: ChangeKind::Delete },]
    );
    // nothing was typed, so nothing goes to the box
    assert!(h.st.composer.editing(&chat).is_none() && h.st.composer.text(&chat).is_empty());
    // the message is back as it was
    let TimelineItem::Event(before) = text_event("$mine:x", 70, "my **old** words") else { unreachable!() };
    show(&mut h, &s, TimelineItem::Event(Box::new(EventItem { own: true, ..*before })));
    assert!(h.rect("change-retry:$mine:x").is_none() && !h.has("Not deleted: The server could not be reached."), "{:?}", h.text);
    open_menu(&mut h, "$mine:x", "menu-save");
    assert!(h.rect("menu-delete:$mine:x").is_some(), "the menu offers Delete again: {:?}", h.text);
}

// spec: CHAT-533, CHAT-534
#[test]
fn chat_533_after_a_restart_the_timeline_comes_with_the_failed_change_on_its_item_and_offers_retry_and_discard() {
    // (the SDK builds its timeline from the stored send queue, which keeps the error of a request that was wedged: the items of the
    // first diff already carry it, and `chat_map.rs::chat_533_the_pending_edit_and_deletion_of_an_item_come_from_the_sdks_states`
    // checks that they come out of the SDK's states)
    let (mut h, s) = with_own_messages("chat-533-restart", "");
    let id = TimelineId::room("!a");
    let TimelineItem::Event(other) = text_event("$other:x", 71, "somebody else") else { unreachable!() };
    s.push(ChatUpdate::Timeline { id, diffs: vec![TimelineDiff::Reset(vec![changed(ChangeKind::Edit, failed("The server could not be reached.")), TimelineItem::Event(other)])] });
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has("Edit not saved: The server could not be reached."), "{:?}", h.text);
    assert!(h.rect("change-retry:$mine:x").is_some() && h.rect("change-discard:$mine:x").is_some(), "{:?}", h.text);
}
