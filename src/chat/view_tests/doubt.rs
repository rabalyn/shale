//! A message that the add-on did not answer for, and what its box says about it, drawn headless (CHAT-565, EXT-325, #1541). The source is a script.

use super::files::attaching;
use super::*;
use crate::chat::composer::BoxRef;

/// The window with room "!a" (encrypted, syncing) and an empty box, and the box of that room.
fn window(tag: &str) -> (H, Script, BoxRef) {
    let (mut h, s) = attaching(tag, Encryption::Encrypted, &[], "");
    h.frame(vec![]);
    let b = BoxRef::from(&h.chat.clone().unwrap());
    (h, s, b)
}

/// The person writes `text` in the box and sends it; the hold is 0 seconds in this window, so the next frame hands it over.
fn send(h: &mut H, b: &BoxRef, text: &str) {
    h.st.composer.draft(b).text = text.into();
    assert!(h.st.send_message(b.clone()));
    h.frame(vec![]);
}

fn unanswered(body: &str) -> ChatUpdate {
    ChatUpdate::Unanswered(Box::new(ChatUpdate::NotSent { room: "!a".into(), message: Outgoing { body: body.into(), html: None }, why: "the add-on stopped before it answered".into() }))
}

// spec: CHAT-565, EXT-325, #1541
#[test]
fn chat_565_the_text_of_a_message_in_doubt_is_back_in_a_free_box_with_a_mark_that_ends_when_the_text_is_cleared_and_new_text_has_none() {
    let (mut h, s, b) = window("chat-565-mark");
    send(&mut h, &b, "hello");
    assert_eq!(h.st.in_flight(), 1);
    s.push(unanswered("hello"));
    h.frame(vec![]);
    // To fail: leave `Fate::Unanswered` out of `ChatState::message_failed`'s hold on the entry (it is forgotten), or take `doubt::strips` out of `composer::ui::show`.
    assert_eq!((h.st.composer.text(b.clone()), h.st.in_flight()), ("hello", 0));
    assert!(h.rect("doubt-mark").is_some() && h.has_part("may have been sent already"), "{:?}", h.text);
    assert!(h.st.messages.iter().any(|m| m.contains("may have been sent after all") && !m.contains("was not sent")), "{:?}", h.st.messages);
    // clearing the text ends it, from the file's list too
    h.st.composer.draft(&b).text.clear();
    h.frame(vec![]);
    // To fail: take the call of `end_marks` out of `restore_undelivered`.
    assert!(h.rect("doubt-mark").is_none() && h.st.undelivered.restored.is_empty());
    h.st.composer.draft(&b).text = "something new".into();
    h.frame(vec![]);
    assert!(h.rect("doubt-mark").is_none(), "text typed afterwards has no mark");
}

// spec: CHAT-565, EXT-325, #1541
#[test]
fn chat_565_a_send_removes_the_mark_but_the_undo_window_does_not_and_a_certain_refusal_has_none() {
    let (mut h, s, b) = window("chat-565-send");
    h.st.composer.settings.undo_seconds = 5;
    send(&mut h, &b, "hello");
    h.st.hold.send_all_now();
    h.frame(vec![]);
    s.push(unanswered("hello"));
    h.frame(vec![]);
    assert!(h.rect("doubt-mark").is_some());
    // the person sends it again: it is held for 5 s, the box is empty and the mark stays with the entry
    assert!(h.st.send_message(b.clone()));
    h.frame(vec![]);
    // To fail: drop `!held.contains(..)` from `end_marks`.
    assert_eq!((h.st.composer.text(b.clone()), h.st.undelivered.restored.len()), ("", 1), "held: the entry waits for the end of the hold");
    h.st.undo_held(0);
    h.frame(vec![]);
    assert!(h.rect("doubt-mark").is_some() && h.st.composer.text(b.clone()) == "hello", "Undo brings text and mark back");
    // sent for good: the entry is replaced by the hand over
    assert!(h.st.send_message(b.clone()));
    h.st.hold.send_all_now();
    h.frame(vec![]);
    assert!(h.st.undelivered.restored.is_empty() && h.rect("doubt-mark").is_none());
    // a refusal is certain: no mark, no entry, and the words say so
    s.push(ChatUpdate::NotSent { room: "!a".into(), message: Outgoing { body: "hello".into(), html: None }, why: "The room is gone".into() });
    h.frame(vec![]);
    assert!(h.st.composer.text(b.clone()) == "hello" && h.rect("doubt-mark").is_none() && !h.st.doubt_mark(&b));
    assert!(h.st.messages.iter().any(|m| m.contains("The room is gone. Your message is back in the box.")), "a reason gets its full stop: {:?}", h.st.messages);
}

// spec: CHAT-565, EXT-325, #1541
#[test]
fn chat_565_a_box_that_holds_other_text_is_not_touched_and_the_message_is_offered_with_three_buttons_and_never_put_in_by_itself() {
    let (mut h, s, b) = window("chat-565-offer");
    send(&mut h, &b, "hello");
    h.st.composer.draft(&b).text = "typed meanwhile".into();
    s.push(unanswered("hello"));
    h.frame(vec![]);
    // To fail: let `restore_undelivered` place an entry that may have been sent without asking `Composer::is_free`.
    assert_eq!(h.st.composer.text(b.clone()), "typed meanwhile", "not changed by a byte");
    let offered = h.st.offered_in(&b);
    assert_eq!(offered.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(), ["hello"]);
    let id = offered[0].0;
    assert!(h.rect(&format!("doubt-offer:{id}")).is_some() && h.rect(&format!("doubt-put:{id}")).is_some() && h.rect(&format!("doubt-copy:{id}")).is_some() && h.rect(&format!("doubt-delete:{id}")).is_some());
    assert!(h.rect("doubt-mark").is_none(), "nothing is placed in the box: no mark");
    // the box becomes free by a send: the offered message is NOT placed by itself
    assert!(h.st.send_message(b.clone()));
    h.frame(vec![]);
    h.frame(vec![]);
    // To fail: let `restore_undelivered` place an offered entry (drop `!r.offered`).
    assert_eq!((h.st.composer.text(b.clone()), h.st.offered_in(&b).len()), ("", 1));
    // Copy copies it
    h.click(&format!("doubt-copy:{id}"));
    assert_eq!(h.copied.as_deref(), Some("hello"));
    // Put in the box is the person's own act: it goes in, marked
    h.st.composer.draft(&b).text = "again typed".into();
    h.settle_box();
    h.click(&format!("doubt-put:{id}"));
    assert_eq!(h.st.composer.text(b.clone()), "hello\n\nagain typed");
    h.frame(vec![]);
    assert!(h.rect("doubt-mark").is_some() && h.st.offered_in(&b).is_empty());
}

// spec: CHAT-565, EXT-325, #1541
#[test]
fn chat_565_an_edit_or_a_reply_under_way_makes_the_box_busy_and_delete_asks_once() {
    let (mut h, s, b) = window("chat-565-busy");
    send(&mut h, &b, "hello");
    h.st.composer.begin_reply(&b, crate::chat::composer::reply::ReplyOf { event: "$e:x".into(), sender: "Ben".into(), preview: "hi".into() });
    s.push(unanswered("hello"));
    h.frame(vec![]);
    assert_eq!((h.st.composer.text(b.clone()), h.st.offered_in(&b).len()), ("", 1), "a reply under way: nothing is put in");
    let id = h.st.offered_in(&b)[0].0;
    h.settle_box();
    h.click(&format!("doubt-delete:{id}"));
    assert!(h.rect(&format!("doubt-delete-yes:{id}")).is_some() && h.st.offered_in(&b).len() == 1, "asked first");
    h.click(&format!("doubt-delete-no:{id}"));
    assert_eq!(h.st.offered_in(&b).len(), 1);
    h.click(&format!("doubt-delete:{id}"));
    h.click(&format!("doubt-delete-yes:{id}"));
    assert!(h.st.offered_in(&b).is_empty() && h.st.undelivered.restored.is_empty(), "gone, also from the file's list");
    // an edit under way
    send(&mut h, &b, "second");
    h.st.composer.begin_edit(&b, crate::chat::composer::edit::EditOf { event: "$m:x".into(), original: "mine".into() });
    s.push(unanswered("second"));
    h.frame(vec![]);
    assert_eq!((h.st.composer.text(b.clone()), h.st.offered_in(&b).len()), ("mine", 1));
}

// spec: CHAT-565, EXT-325, #1541
#[test]
fn chat_565_two_messages_in_doubt_for_one_box_the_first_goes_in_and_the_second_is_offered_and_a_thread_box_has_its_own_mark() {
    let (mut h, s, b) = window("chat-565-two");
    send(&mut h, &b, "one");
    send(&mut h, &b, "two");
    s.push(unanswered("one"));
    s.push(unanswered("two"));
    h.frame(vec![]);
    assert_eq!((h.st.composer.text(b.clone()), h.st.offered_in(&b).iter().map(|(_, t)| t.clone()).collect::<Vec<_>>()), ("one", vec!["two".to_string()]));
    // a thread's box: its own text, its own mark
    let thread = BoxRef::thread(&h.chat.clone().unwrap(), "$root:x");
    send(&mut h, &thread, "in the thread");
    s.push(ChatUpdate::Unanswered(Box::new(ChatUpdate::NotSentIn { timeline: TimelineId::thread("!a", "$root:x"), reply: None, message: Outgoing { body: "in the thread".into(), html: None }, why: "x".into() })));
    h.frame(vec![]);
    assert_eq!((h.st.composer.text(thread.clone()), h.st.doubt_mark(&thread)), ("in the thread", true));
    assert_eq!(h.st.composer.text(b.clone()), "one", "the room's box is not touched");
}

fn offered_id(h: &H, b: &BoxRef) -> u64 {
    h.st.offered_in(b).first().expect("an offered message").0
}

// spec: CHAT-565, EXT-325, #1541
#[test]
fn chat_565_put_in_the_box_does_not_change_what_a_message_is_a_plain_one_may_join_typed_text_but_not_an_edit_or_a_reply_under_way() {
    // To fail: let `Composer::can_take` answer true for every box.
    let (mut h, s, b) = window("chat-565-put-plain");
    send(&mut h, &b, "hello");
    h.st.composer.begin_edit(&b, crate::chat::composer::edit::EditOf { event: "$m:x".into(), original: "mine".into() });
    s.push(unanswered("hello"));
    h.frame(vec![]);
    let id = offered_id(&h, &b);
    assert!(!h.st.can_put_offered(id) && h.has("Send or clear what is in the box first."), "an edit is under way: its text must not become another message's: {:?}", h.text);
    h.st.put_offered_in_box(id);
    assert_eq!((h.st.composer.text(b.clone()), h.st.offered_in(&b).len()), ("mine", 1), "the act checks the same rule as the button");
    h.st.composer.cancel_edit(&b);
    h.frame(vec![]);
    assert!(h.st.can_put_offered(id), "a plain message may go in once the edit is over");
    // a reply under way: a plain message may not go under another reply's strip
    h.st.composer.begin_reply(&b, crate::chat::composer::reply::ReplyOf { event: "$e:x".into(), sender: "Ben".into(), preview: "hi".into() });
    h.frame(vec![]);
    assert!(!h.st.can_put_offered(id));
    h.st.composer.cancel_reply(&b);
    h.st.composer.draft(&b).text = "typed".into();
    h.frame(vec![]);
    assert!(h.st.can_put_offered(id), "typed text only: a plain message goes in front of it");
}

// spec: CHAT-565, EXT-325, #1541
#[test]
fn chat_565_an_offered_reply_or_edit_goes_only_into_a_free_box_and_keeps_what_it_is() {
    // To fail: let `Composer::can_take` ignore the `edit` and `reply` of the entry.
    let (mut h, s, b) = window("chat-565-put-reply");
    h.st.composer.begin_reply(&b, crate::chat::composer::reply::ReplyOf { event: "$e:x".into(), sender: "Ben".into(), preview: "hi".into() });
    send(&mut h, &b, "answer");
    h.st.composer.draft(&b).text = "typed".into();
    s.push(ChatUpdate::Unanswered(Box::new(ChatUpdate::NotSentIn { timeline: TimelineId::room("!a"), reply: Some("$e:x".into()), message: Outgoing { body: "answer".into(), html: None }, why: "x".into() })));
    h.frame(vec![]);
    let id = offered_id(&h, &b);
    assert!(!h.st.can_put_offered(id), "typed text is in the box: a reply would join it as a new message");
    h.st.composer.draft(&b).text.clear();
    h.frame(vec![]);
    assert!(h.st.can_put_offered(id));
    h.settle_box();
    h.click(&format!("doubt-put:{id}"));
    assert_eq!((h.st.composer.text(b.clone()), h.st.composer.replying(&b).map(|r| r.event.clone())), ("answer", Some("$e:x".to_string())));
    // an edit
    h.st.composer.draft(&b).text.clear();
    h.st.composer.cancel_reply(&b);
    h.frame(vec![]);
    h.st.composer.begin_edit(&b, crate::chat::composer::edit::EditOf { event: "$m:x".into(), original: "old".into() });
    send(&mut h, &b, "new");
    h.st.composer.draft(&b).text = "typed".into();
    s.push(ChatUpdate::Unanswered(Box::new(ChatUpdate::EditNotSent { timeline: TimelineId::room("!a"), item: "$m:x".into(), message: Outgoing { body: "new".into(), html: None }, why: "x".into() })));
    h.frame(vec![]);
    let id = h.st.offered_in(&b).last().expect("offered").0;
    assert!(!h.st.can_put_offered(id));
    h.st.composer.draft(&b).text.clear();
    h.frame(vec![]);
    h.settle_box();
    h.click(&format!("doubt-put:{id}"));
    assert_eq!((h.st.composer.text(b.clone()), h.st.composer.editing(&b).map(|e| e.event.clone())), ("new", Some("$m:x".to_string())), "it is an edit again");
}

// spec: CHAT-565, EXT-325, #1541
#[test]
fn chat_565_the_mark_is_not_shown_over_the_text_of_an_edit_and_is_back_when_the_edit_ends() {
    // To fail: let `ChatState::doubt_mark` use `Composer::holds_text` (it counts parked text).
    let (mut h, s, b) = window("chat-565-mark-edit");
    send(&mut h, &b, "hello");
    s.push(unanswered("hello"));
    h.frame(vec![]);
    assert!(h.rect("doubt-mark").is_some());
    h.st.composer.begin_edit(&b, crate::chat::composer::edit::EditOf { event: "$m:x".into(), original: "mine".into() });
    h.frame(vec![]);
    assert!(h.rect("doubt-mark").is_none(), "the box shows the text of the edit");
    assert_eq!(h.st.undelivered.restored.len(), 1, "the entry stays: the parked text counts as held");
    h.st.composer.cancel_edit(&b);
    h.frame(vec![]);
    assert!(h.rect("doubt-mark").is_some() && h.st.composer.text(b.clone()) == "hello");
}

// spec: CHAT-565, EXT-325, #1541
#[test]
fn chat_565_new_text_typed_in_the_undo_window_has_no_mark_and_undo_brings_text_and_mark_back() {
    // To fail: drop the `!held.iter().any(|h| r.entry.went_with(h))` of `ChatState::doubt_mark`.
    let (mut h, s, b) = window("chat-565-undo-new");
    send(&mut h, &b, "hello");
    s.push(unanswered("hello"));
    h.frame(vec![]);
    assert!(h.rect("doubt-mark").is_some());
    h.st.composer.settings.undo_seconds = 5;
    assert!(h.st.send_message(b.clone()));
    h.st.composer.draft(&b).text = "new text".into();
    h.frame(vec![]);
    assert!(h.rect("doubt-mark").is_none(), "the box shows new text: the mark is about the text that is held");
    assert_eq!(h.st.undelivered.restored.len(), 1, "the entry stays while the message that takes it along is held");
    h.st.undo_held(0);
    h.frame(vec![]);
    assert_eq!(h.st.composer.text(b.clone()), "hello\n\nnew text");
    assert!(h.rect("doubt-mark").is_some(), "Undo brings the mark back");
}

// spec: CHAT-565, EXT-325, #1541
#[test]
fn chat_565_an_edit_that_is_sent_does_not_take_a_parked_marked_message_along_also_when_its_text_contains_it() {
    // To fail: let `Entry::went_with` ignore the edit of the sent message (take every placed entry of the box).
    let (mut h, s, b) = window("chat-565-edit-parked");
    send(&mut h, &b, "hello");
    s.push(unanswered("hello"));
    h.frame(vec![]);
    h.st.composer.begin_edit(&b, crate::chat::composer::edit::EditOf { event: "$m:x".into(), original: "mine".into() });
    // the text of the edit contains the words of the parked message
    send(&mut h, &b, "mine and hello");
    assert_eq!(h.st.undelivered.restored.len(), 1, "the parked message was not sent: its entry stays");
    assert_eq!(h.st.composer.text(b.clone()), "hello", "the parked text is back in the box");
    assert!(h.rect("doubt-mark").is_some(), "with its mark");
}

// spec: EXT-414, CHAT-565
#[test]
fn ext_414_the_line_stands_at_the_box_while_the_answer_is_awaited_blocks_nothing_and_goes_when_the_wait_ends() {
    use crate::chat::state::unconfirmed::{Kind, Wait, CHECKING};
    let (mut h, _s, b) = window("ext-414-line");
    let wait = |kind| Wait::new(&b.chat.account, &b.chat.room, None, kind, h.st.clock);
    let (message, file) = (wait(Kind::Message), wait(Kind::File("photo.png".into())));
    h.st.unconfirmed.start(&"a".repeat(32), message);
    h.st.unconfirmed.start(&"b".repeat(32), file);
    h.frame(vec![]);
    // To fail: take the loop over `checking_lines` out of `doubt::strips`, or make the line depend on the box being empty.
    assert!(h.rect("doubt-checking").is_some() && h.has(CHECKING) && h.has_part("Checking whether the file photo.png was sent"), "{:?}", h.text);
    // it blocks neither typing nor sending, and the waiting entry is not touched by a new message
    h.st.composer.draft(&b).text = "typed meanwhile".into();
    assert!(h.st.send_message(b.clone()));
    h.frame(vec![]);
    assert!(h.has(CHECKING));
    assert!(h.st.unconfirmed.remove(&"a".repeat(32)).is_some() && h.st.unconfirmed.remove(&"b".repeat(32)).is_some());
    h.frame(vec![]);
    assert!(h.rect("doubt-checking").is_none() && !h.has(CHECKING), "{:?}", h.text);
}
