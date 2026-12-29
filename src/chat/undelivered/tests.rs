//! The tests of the file of chat messages that could not leave (CHAT-565, SEC-102, #1477). No real data folder, no clock.
#![cfg(test)]

use super::*;
use crate::chat::composer::reply::ReplyOf;
use crate::chat::rooms::room;
use crate::chat::state::testing::entry;
use crate::chat::state::{ChatState, QuitAnswer};
use crate::chat::{ChatCommand, ChatSource, ChatUpdate, Encryption, Outgoing, RoomDiff, RoomKind, RoomSummary};
use std::sync::{Arc, Mutex};
use test_dir::TestDir;

mod ids;
mod waiting;

/// A source the test drives: the messages it was given (each with whether the file was on disk at that moment), and the updates to give back.
#[derive(Clone)]
struct Probe {
    file: PathBuf,
    given: Arc<Mutex<Vec<(String, bool)>>>,
    updates: Arc<Mutex<Vec<ChatUpdate>>>,
}

impl ChatSource for Probe {
    fn command(&mut self, cmd: ChatCommand) {
        if let ChatCommand::Send { message, .. } | ChatCommand::SendThread { message, .. } | ChatCommand::Reply { message, .. } = cmd {
            self.given.lock().unwrap().push((message.body, self.file.exists()));
        }
    }
    fn poll(&mut self) -> Vec<ChatUpdate> {
        std::mem::take(&mut *self.updates.lock().unwrap())
    }
}

impl Probe {
    fn push(&self, u: ChatUpdate) {
        self.updates.lock().unwrap().push(u);
    }
    fn given(&self) -> Vec<String> {
        self.given.lock().unwrap().iter().map(|(t, _)| t.clone()).collect()
    }
}

fn the_room(id: &str, encryption: Encryption) -> RoomDiff {
    RoomDiff::Upsert(RoomSummary { encryption, ..room(id, &format!("Room {id}"), RoomKind::Room, 5) })
}

fn chat_of(room: &str) -> crate::chat::ChatRef {
    crate::chat::ChatRef { account: entry("a").id, room: room.into() }
}

/// A chat window that keeps its file in `dir`, with the account `a` and its rooms `!a` and `!b` (encrypted).
fn start(dir: &TestDir) -> (ChatState, Probe) {
    start_with(dir, Encryption::Encrypted)
}

/// The same, with the rooms as encrypted as `encryption` says.
fn start_with(dir: &TestDir, encryption: Encryption) -> (ChatState, Probe) {
    let file = dir.path().join(FILE_NAME);
    let probe = Probe { file: file.clone(), given: Arc::default(), updates: Arc::default() };
    let mut st = ChatState::new().with_undelivered(Undelivered::new(file));
    st.attach(entry("a"), Ok(Box::new(probe.clone())));
    probe.push(ChatUpdate::Rooms(vec![the_room("!a", encryption), the_room("!b", encryption)]));
    st.poll();
    (st, probe)
}

/// The same, after the reading of the file of the last run is in.
fn restart(dir: &TestDir) -> (ChatState, Probe) {
    let (mut st, probe) = start(dir);
    st.poll();
    (st, probe)
}

/// The person writes `text` in the box of `room` and sends it: it is held.
fn send(st: &mut ChatState, room: &str, text: &str) {
    st.composer.draft(&chat_of(room)).text = text.into();
    assert!(st.send_message(&chat_of(room)), "the message was taken out of the box");
}

/// The end: what the end of the program does (the file first, then the hand over).
fn end(st: &mut ChatState) {
    st.answer_quit(QuitAnswer::SendNow);
    st.poll();
}

/// What the file of `dir` holds, read the way the next start reads it.
fn kept(dir: &TestDir) -> Result<Vec<Entry>, String> {
    let mut u = Undelivered::new(dir.path().join(FILE_NAME));
    Ok(u.take_loaded().0.unwrap_or_default())
}

fn file_bytes(dir: &TestDir) -> Option<Vec<u8>> {
    std::fs::read(dir.path().join(FILE_NAME)).ok()
}

fn files_in(dir: &TestDir) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

fn has(bytes: &[u8], needle: &str) -> bool {
    bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
}

fn said(st: &ChatState, part: &str) -> bool {
    st.messages.iter().any(|m| m.contains(part))
}

// spec: CHAT-565, SEC-102
#[test]
fn chat_565_the_file_is_written_before_the_hand_over_and_holds_every_message_in_plain_json_for_the_owner_only() {
    let dir = TestDir::new("chat-565-file");
    let (mut st, probe) = start(&dir);
    send(&mut st, "!a", "the secret words of the first");
    send(&mut st, "!b", "and of the second");
    assert!(file_bytes(&dir).is_none(), "nothing is written while the messages are only held");
    end(&mut st);
    assert_eq!(probe.given(), ["the secret words of the first", "and of the second"]);
    assert!(probe.given.lock().unwrap().iter().all(|(_, file)| *file), "the file was on disk when each message was handed over");
    // the plain file of the owner's decision: JSON, readable by the user only
    let bytes = file_bytes(&dir).expect("the file");
    assert!(has(&bytes, "the secret words of the first") && has(&bytes, "\"version\": 1"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(dir.path().join(FILE_NAME)).unwrap().permissions().mode() & 0o777, 0o600);
    }
}

// spec: CHAT-565
#[test]
fn chat_565_the_end_with_a_source_that_never_confirms_confirms_some_and_confirms_all() {
    // never: both stay, marked as maybe sent
    let dir = TestDir::new("chat-565-never");
    let (mut st, _probe) = start(&dir);
    send(&mut st, "!a", "one");
    send(&mut st, "!b", "two");
    end(&mut st);
    st.finish_undelivered();
    let (mut again, probe) = restart(&dir);
    assert_eq!((again.composer.text(&chat_of("!a")), again.composer.text(&chat_of("!b"))), ("one", "two"));
    assert!(said(&again, "Room !a") && said(&again, "may have been sent after all: look in the room first"), "{:?}", again.messages);
    assert!(probe.given().is_empty(), "never sent by itself");
    again.tick_hold();
    assert!(probe.given().is_empty());
    // some: the room that was confirmed has nothing in the file
    let dir = TestDir::new("chat-565-some");
    let (mut st, probe) = start(&dir);
    send(&mut st, "!a", "one");
    send(&mut st, "!b", "two");
    st.answer_quit(QuitAnswer::SendNow);
    probe.push(ChatUpdate::Queued { room: "!a".into() });
    st.poll();
    st.finish_undelivered();
    let (again, _) = restart(&dir);
    assert_eq!((again.composer.text(&chat_of("!a")), again.composer.text(&chat_of("!b"))), ("", "two"));
    // all: the file is gone
    let dir = TestDir::new("chat-565-all");
    let (mut st, probe) = start(&dir);
    send(&mut st, "!a", "one");
    send(&mut st, "!b", "two");
    st.answer_quit(QuitAnswer::SendNow);
    assert!(file_bytes(&dir).is_some());
    probe.push(ChatUpdate::Queued { room: "!a".into() });
    probe.push(ChatUpdate::Queued { room: "!b".into() });
    st.poll();
    assert!(file_bytes(&dir).is_none(), "every message confirmed: the file is deleted");
    assert!(st.all_handed_over());
}

// spec: CHAT-565
#[test]
fn chat_565_a_room_with_several_messages_keeps_them_until_every_one_is_confirmed_and_a_refusal_is_kept_as_not_sent() {
    let dir = TestDir::new("chat-565-room");
    let (mut st, probe) = start(&dir);
    send(&mut st, "!a", "first");
    send(&mut st, "!a", "second");
    st.answer_quit(QuitAnswer::SendNow);
    probe.push(ChatUpdate::Queued { room: "!a".into() });
    st.poll();
    assert!(file_bytes(&dir).is_some(), "one confirmation of two: it is not known which, so neither leaves the file");
    // the second is refused (its text comes back): the one confirmation was the first's, which leaves; the refused stays, as not sent
    probe.push(ChatUpdate::NotSent { room: "!a".into(), message: Outgoing { body: "second".into(), html: None }, why: "The room is gone.".into() });
    st.poll();
    st.finish_undelivered();
    let (again, _) = restart(&dir);
    assert_eq!(again.composer.text(&chat_of("!a")), "second");
    assert!(said(&again, "was not sent again") && !said(&again, "may have been sent"), "{:?}", again.messages);
}

// spec: CHAT-565
#[test]
fn chat_565_what_is_only_typed_is_never_kept_and_a_window_without_a_place_keeps_nothing() {
    let dir = TestDir::new("chat-565-typed");
    let (mut st, _probe) = start(&dir);
    st.composer.draft(&chat_of("!a")).text = "only typed, never sent".into();
    end(&mut st);
    st.finish_undelivered();
    assert!(files_in(&dir).is_empty(), "nothing is written for text that was not sent");
    let mut none = ChatState::new();
    none.attach(entry("a"), Ok(Box::new(Probe { file: dir.path().join("x"), given: Arc::default(), updates: Arc::default() })));
    none.keep_undelivered();
    none.finish_undelivered();
    assert!(files_in(&dir).is_empty());
}

// spec: CHAT-565
#[test]
fn chat_565_after_discard_nothing_is_kept() {
    let dir = TestDir::new("chat-565-discard");
    let (mut st, probe) = start(&dir);
    send(&mut st, "!a", "discarded");
    st.answer_quit(QuitAnswer::Discard);
    st.poll();
    st.finish_undelivered();
    assert!(probe.given().is_empty() && files_in(&dir).is_empty());
}

// spec: CHAT-565
#[test]
fn chat_565_a_message_comes_back_once_into_its_own_box_also_after_a_second_start() {
    let dir = TestDir::new("chat-565-once");
    let (mut st, _probe) = start(&dir);
    send(&mut st, "!a", "room message");
    // a reply in the box of !b, and a message in the box of a thread of !b
    st.composer.begin_reply(&chat_of("!b"), ReplyOf { event: "$e:x".into(), sender: "Bob".into(), preview: "hi".into() });
    send(&mut st, "!b", "reply text");
    let thread = crate::chat::composer::BoxRef::thread(&chat_of("!b"), "$root:x");
    st.composer.draft(&thread).text = "in the thread".into();
    assert!(st.send_message(thread.clone()));
    end(&mut st);
    st.finish_undelivered();
    // start 2: back in the right boxes, once; the person leaves them alone, and they are kept for the next time
    let (mut second, probe) = restart(&dir);
    assert_eq!(second.composer.text(&chat_of("!a")), "room message");
    assert_eq!((second.composer.text(&chat_of("!b")), second.composer.text(thread.clone())), ("reply text", "in the thread"));
    assert_eq!(second.composer.replying(&chat_of("!b")).map(|r| r.event.as_str()), Some("$e:x"), "the strip of the reply is back");
    second.finish_undelivered();
    // start 3: not twice. The person changes one letter in one box, sends from another, and empties the thread's box.
    let (mut third, probe3) = restart(&dir);
    assert_eq!((third.composer.text(&chat_of("!a")), third.composer.text(&chat_of("!b")), third.composer.text(thread.clone())), ("room message", "reply text", "in the thread"), "once, not twice");
    third.composer.draft(&chat_of("!a")).text = "room messagE".into();
    third.composer.draft(&thread).text.clear();
    third.clock = 100.0;
    assert!(third.send_message(&chat_of("!b")));
    third.clock = 200.0;
    third.tick_hold();
    third.poll();
    // (the message that was sent from its box is not in the file in this run already, a crash now does not bring it back)
    let in_file = kept(&dir).unwrap();
    assert!(in_file.iter().all(|e| e.room != "!b" || e.may_have_been_sent), "{in_file:?}");
    probe3.push(ChatUpdate::Queued { room: "!b".into() });
    third.poll();
    third.finish_undelivered();
    let texts: Vec<String> = kept(&dir).unwrap().into_iter().map(|e| e.text).collect();
    assert_eq!(texts, ["room message"], "an edited one stays with its first text; the sent one and the emptied one are gone");
    let (fourth, _) = restart(&dir);
    assert_eq!((fourth.composer.text(&chat_of("!a")), fourth.composer.text(&chat_of("!b")), fourth.composer.text(thread)), ("room message", "", ""));
    assert!(probe.given().is_empty() && probe3.given() == ["reply text"], "only what the person sent went out");
}

// spec: CHAT-565
#[test]
fn chat_565_an_undone_message_and_a_refused_one_that_came_back_to_its_box_are_still_kept() {
    let dir = TestDir::new("chat-565-undo");
    let (mut st, _probe) = start(&dir);
    send(&mut st, "!a", "keep me");
    end(&mut st);
    st.finish_undelivered();
    let (mut second, probe) = restart(&dir);
    // sent from the box and undone: the text is back, the file still has it
    assert!(second.send_message(&chat_of("!a")));
    second.undo_held(0);
    assert_eq!(second.composer.text(&chat_of("!a")), "keep me");
    second.finish_undelivered();
    assert_eq!(kept(&dir).unwrap().len(), 1);
    // sent from the box, handed over, refused: back in the box, and kept
    second.clock = 100.0;
    assert!(second.send_message(&chat_of("!a")));
    second.clock = 200.0;
    second.tick_hold();
    probe.push(ChatUpdate::NotSent { room: "!a".into(), message: Outgoing { body: "keep me".into(), html: None }, why: "The room is gone.".into() });
    second.poll();
    assert_eq!(second.composer.text(&chat_of("!a")), "keep me");
    second.finish_undelivered();
    let list = kept(&dir).unwrap();
    assert_eq!((list.len(), list[0].text.as_str(), list[0].may_have_been_sent), (1, "keep me", false), "{list:?}");
}

// spec: CHAT-565
#[test]
fn chat_565_a_message_that_is_restored_and_sent_again_is_listed_once() {
    let dir = TestDir::new("chat-565-twice");
    let (mut st, _probe) = start(&dir);
    send(&mut st, "!a", "one");
    end(&mut st);
    st.finish_undelivered();
    let (mut second, _p) = restart(&dir);
    second.composer.draft(&chat_of("!a")).text.push_str("\nand more");
    assert!(second.send_message(&chat_of("!a")));
    second.keep_undelivered();
    let list = kept(&dir).unwrap();
    assert_eq!(list.len(), 1, "{list:?}");
    assert!(list[0].text.contains("and more"));
}

// spec: CHAT-565
#[test]
fn chat_565_the_messages_of_an_account_that_is_not_in_the_settings_stay_in_the_file() {
    let dir = TestDir::new("chat-565-unknown");
    let (mut st, _probe) = start(&dir);
    send(&mut st, "!a", "of an account");
    end(&mut st);
    st.finish_undelivered();
    // a start whose settings could not be read: no account
    let mut none = ChatState::new().with_undelivered(Undelivered::new(dir.path().join(FILE_NAME)));
    none.poll();
    none.sync_accounts(&[]);
    none.poll();
    assert!(none.messages.is_empty(), "no notice: {:?}", none.messages);
    none.finish_undelivered();
    let (again, _) = restart(&dir);
    assert_eq!(again.composer.text(&chat_of("!a")), "of an account");
}

// spec: CHAT-565
#[test]
fn chat_565_a_confirmation_that_never_comes_does_not_hold_back_the_later_messages_of_a_new_source() {
    let dir = TestDir::new("chat-565-frozen");
    let (mut st, _probe) = start(&dir);
    send(&mut st, "!a", "m1");
    st.clock = 100.0;
    st.tick_hold();
    // the add-on was restarted: a new source, whose confirmations are about the messages it was given
    let fresh = Probe { file: dir.path().join(FILE_NAME), given: Arc::default(), updates: Arc::default() };
    st.attach(entry("a"), Ok(Box::new(fresh.clone())));
    fresh.push(ChatUpdate::Rooms(vec![the_room("!a", Encryption::Encrypted)]));
    st.poll();
    send(&mut st, "!a", "m2");
    send(&mut st, "!a", "m3");
    st.clock = 200.0;
    st.tick_hold();
    fresh.push(ChatUpdate::Queued { room: "!a".into() });
    fresh.push(ChatUpdate::Queued { room: "!a".into() });
    st.poll();
    st.answer_quit(QuitAnswer::SendNow);
    st.finish_undelivered();
    let texts: Vec<String> = kept(&dir).unwrap().into_iter().map(|e| e.text).collect();
    assert_eq!(texts, ["m1"], "only the first, whose confirmation was lost, is kept");
}

/// The window with one message `m1` that its first source never confirmed, a new source (the add-on was restarted) and a message `m2` handed to the new one.
fn swapped_with_a_new_message(dir: &TestDir) -> (ChatState, Probe) {
    let (mut st, _old) = start(dir);
    send(&mut st, "!a", "m1");
    st.clock = 100.0;
    st.tick_hold();
    let fresh = Probe { file: dir.path().join(FILE_NAME), given: Arc::default(), updates: Arc::default() };
    st.attach(entry("a"), Ok(Box::new(fresh.clone())));
    fresh.push(ChatUpdate::Rooms(vec![the_room("!a", Encryption::Encrypted)]));
    st.poll();
    send(&mut st, "!a", "m2");
    st.clock = 200.0;
    st.tick_hold();
    (st, fresh)
}

fn earlier(u: ChatUpdate) -> ChatUpdate {
    ChatUpdate::Earlier(Box::new(u))
}

fn not_sent(body: &str) -> ChatUpdate {
    ChatUpdate::NotSent { room: "!a".into(), message: Outgoing { body: body.into(), html: None }, why: "The room is gone.".into() }
}

// spec: CHAT-565, #1532
#[test]
fn chat_565_a_late_confirmation_of_an_earlier_connection_takes_no_entry_out_of_the_file() {
    let dir = TestDir::new("chat-565-late-queued");
    let (mut st, fresh) = swapped_with_a_new_message(&dir);
    fresh.push(earlier(ChatUpdate::Queued { room: "!a".into() }));
    st.poll();
    st.answer_quit(QuitAnswer::SendNow);
    st.finish_undelivered();
    // (let `ChatState::outcome` call `undelivered.queued` for an `Earlier` notice: the entry of `m2` is taken out of the file, never confirmed)
    let texts: Vec<String> = kept(&dir).unwrap().into_iter().map(|e| e.text).collect();
    assert_eq!(texts, ["m1", "m2"], "both stay: neither is confirmed");
}

// spec: CHAT-565, #1532
#[test]
fn chat_565_a_late_refusal_matches_only_an_entry_that_was_given_to_an_earlier_connection() {
    let dir = TestDir::new("chat-565-late-refused");
    let (mut st, fresh) = swapped_with_a_new_message(&dir);
    // the text of `m2` is the new connection's: a late refusal that names it has no frozen entry to match, so no text goes into a box
    fresh.push(earlier(not_sent("m2")));
    st.poll();
    // (let `Undelivered::refused_earlier` match an entry that is not `frozen`: the text of `m2` is in the box and its entry is not confirmable)
    assert_eq!(st.composer.text(&chat_of("!a")), "");
    assert!(said(&st, "The room is gone.") && !said(&st, "back in the box"), "{:?}", st.messages);
    // the text of `m1` was given to the earlier connection: it is back in its box
    fresh.push(earlier(not_sent("m1")));
    st.poll();
    assert_eq!(st.composer.text(&chat_of("!a")), "m1");
    assert!(said(&st, "back in the box"), "{:?}", st.messages);
    // the new message is still waited for and is confirmed by its own notice
    assert_eq!(st.in_flight(), 1);
    fresh.push(ChatUpdate::Queued { room: "!a".into() });
    st.poll();
    assert_eq!(st.in_flight(), 0);
}

// spec: CHAT-565, EXT-308, #1532
#[test]
fn chat_565_after_the_add_on_restarted_the_confirmation_of_the_next_message_is_not_taken_for_the_one_that_died_with_it() {
    let dir = TestDir::new("chat-565-restart");
    let (mut st, probe) = start(&dir);
    send(&mut st, "!a", "x");
    st.clock = 100.0;
    st.tick_hold();
    // the connection ends (the add-on stopped): `x` was given to it and never confirmed
    probe.push(ChatUpdate::ConnectionOver { held_messages: 0, held_files: 0 });
    st.poll();
    assert_eq!(st.in_flight(), 0);
    send(&mut st, "!a", "y");
    st.clock = 200.0;
    st.tick_hold();
    probe.push(ChatUpdate::Queued { room: "!a".into() });
    st.poll();
    st.answer_quit(QuitAnswer::SendNow);
    st.finish_undelivered();
    // (take out the `connection_over` of `ChatState::outcome`: `Queued` takes the oldest entry, `x`, and `y` stays in the file instead)
    let texts: Vec<String> = kept(&dir).unwrap().into_iter().map(|e| e.text).collect();
    assert_eq!(texts, ["x"], "x may have been sent and stays; y was confirmed by its own connection and leaves");
}

// spec: CHAT-565, EXT-308, #1532
#[test]
fn chat_565_a_message_the_source_still_holds_when_the_connection_ends_is_released_by_the_next_connection() {
    let dir = TestDir::new("chat-565-held");
    let (mut st, probe) = start(&dir);
    send(&mut st, "!a", "x");
    send(&mut st, "!a", "held");
    st.clock = 100.0;
    st.tick_hold();
    assert_eq!(st.in_flight(), 2);
    // `held` is still in the source (it will go out after the next open); `x` was given to the connection that is over
    probe.push(ChatUpdate::ConnectionOver { held_messages: 1, held_files: 0 });
    st.poll();
    assert_eq!(st.in_flight(), 1, "only what the source still holds is waited for");
    probe.push(ChatUpdate::Queued { room: "!a".into() });
    st.poll();
    assert_eq!(st.in_flight(), 0);
    st.answer_quit(QuitAnswer::SendNow);
    st.finish_undelivered();
    // (freeze the held entry too: `held` stays in the file)
    let texts: Vec<String> = kept(&dir).unwrap().into_iter().map(|e| e.text).collect();
    assert_eq!(texts, ["x"], "in doubt, the entry stays: only the one the next connection confirmed leaves");
}

// spec: CHAT-565, EXT-308, #1532
#[test]
fn chat_565_a_late_confirmation_while_the_connection_is_over_leaves_the_held_message_in_the_file_until_its_own() {
    let dir = TestDir::new("chat-565-over-late");
    let (mut st, probe) = start(&dir);
    probe.push(ChatUpdate::ConnectionOver { held_messages: 0, held_files: 0 });
    st.poll();
    // `x` is given to the source, which holds it for the next connection; the process that died tells a late `Queued`, which the source delivers as `Earlier`
    send(&mut st, "!a", "x");
    st.clock = 100.0;
    st.tick_hold();
    probe.push(ChatUpdate::Earlier(Box::new(ChatUpdate::Queued { room: "!a".into() })));
    st.poll();
    // (let `ChatState::outcome` count an `Earlier` notice: `x` leaves the file and the count falls, though no connection has it)
    assert_eq!(st.in_flight(), 1);
    st.answer_quit(QuitAnswer::SendNow);
    assert!(kept(&dir).unwrap().iter().any(|e| e.text == "x"), "still in the file");
    probe.push(ChatUpdate::Queued { room: "!a".into() });
    st.poll();
    st.finish_undelivered();
    assert_eq!(st.in_flight(), 0);
    assert!(kept(&dir).unwrap().is_empty(), "the new connection's own confirmation released it");
}

fn unanswered(room: &str, body: &str) -> ChatUpdate {
    ChatUpdate::Unanswered(Box::new(ChatUpdate::NotSent { room: room.into(), message: Outgoing { body: body.into(), html: None }, why: "the add-on stopped before it answered".into() }))
}

fn hand_over(st: &mut ChatState, room: &str, text: &str) {
    send(st, room, text);
    st.clock += 100.0;
    st.tick_hold();
}

// spec: CHAT-565, EXT-325, #1541
#[test]
fn chat_565_a_message_the_add_on_did_not_answer_for_goes_to_the_file_at_once_keeps_may_have_been_sent_and_goes_when_it_is_sent_again_and_confirmed() {
    let dir = TestDir::new("chat-565-unanswered");
    let (mut st, probe) = start(&dir);
    let b = crate::chat::composer::BoxRef::from(&chat_of("!a"));
    hand_over(&mut st, "!a", "x");
    assert!(file_bytes(&dir).is_none(), "a plain send writes nothing");
    probe.push(unanswered("!a", "x"));
    st.poll();
    // To fail: let `Undelivered::refuse_at` forget the entry when no file is on disk (the `Fate::Refused` branch for `Fate::Unanswered`), or set `may_have_been_sent` to false.
    let bytes = file_bytes(&dir).expect("the file is written at once, also when none was there before");
    assert!(has(&bytes, "\"may_have_been_sent\": true") && has(&bytes, "\"x\""), "{}", String::from_utf8_lossy(&bytes));
    assert_eq!((st.composer.text(b.clone()), st.doubt_mark(&b), st.in_flight()), ("x", true, 0), "the text is in its free box, marked, and the count went down as for a refusal");
    assert!(!said(&st, "was not sent") && said(&st, "may have been sent after all"), "{:?}", st.messages);
    // the person sends the box again: the entry of the doubt is replaced by the one of the new hand over, and its confirmation ends it
    assert!(st.send_message(b.clone()));
    st.clock += 100.0;
    st.tick_hold();
    probe.push(ChatUpdate::Queued { room: "!a".into() });
    st.poll();
    assert!(file_bytes(&dir).is_none(), "sent again and confirmed: nothing is kept");
}

// spec: CHAT-565, EXT-325, #1541
#[test]
fn chat_565_an_offered_message_stays_in_the_file_when_a_longer_text_that_contains_it_is_sent() {
    let dir = TestDir::new("chat-565-offered-again");
    let (mut st, probe) = start(&dir);
    let b = crate::chat::composer::BoxRef::from(&chat_of("!a"));
    hand_over(&mut st, "!a", "ok");
    st.composer.draft(&b).text = "typed meanwhile".into();
    probe.push(unanswered("!a", "ok"));
    st.poll();
    assert_eq!(st.offered_in(&b).len(), 1, "the box was busy: the message is offered");
    // the person sends a longer text that contains the words of the offered message; it never went out
    st.composer.draft(&b).text = "ok then".into();
    assert!(st.send_message(b.clone()));
    end(&mut st);
    // To fail: drop the `r.placed_at.is_some() &&` of `again` in `undelivered_list`.
    let texts: Vec<String> = kept(&dir).unwrap().into_iter().map(|e| e.text).collect();
    assert_eq!(texts, ["ok", "ok then"], "before the confirmation");
    probe.push(ChatUpdate::Queued { room: "!a".into() });
    st.poll();
    st.finish_undelivered();
    let texts: Vec<String> = kept(&dir).unwrap().into_iter().map(|e| e.text).collect();
    assert_eq!(texts, ["ok"], "the new message was confirmed; the offered one never went out and stays");
}

// spec: CHAT-565, EXT-325, #1541
#[test]
fn chat_565_an_edit_that_is_sent_leaves_a_parked_marked_message_in_the_file_and_an_edit_in_doubt_sent_again_takes_its_own_entry() {
    let dir = TestDir::new("chat-565-edit-entries");
    let (mut st, probe) = start(&dir);
    let b = crate::chat::composer::BoxRef::from(&chat_of("!a"));
    hand_over(&mut st, "!a", "x");
    probe.push(unanswered("!a", "x"));
    st.poll();
    assert!(st.doubt_mark(&b));
    // an edit of another message is sent while `x` is parked; its text contains `x`
    st.composer.begin_edit(&b, crate::chat::composer::edit::EditOf { event: "$m:x".into(), original: "mine".into() });
    st.composer.draft(&b).text = "mine x".into();
    assert!(st.send_message(b.clone()));
    end(&mut st);
    // To fail: let `Entry::went_with` take every placed entry of the box for a sent edit (in `handed` and in `again`).
    let texts: Vec<String> = kept(&dir).unwrap().into_iter().map(|e| e.text).collect();
    assert_eq!(texts, ["x", "mine x"], "the parked message was never sent again");
    assert!(st.doubt_mark(&b) && st.composer.text(b.clone()) == "x");
}

// spec: CHAT-565, EXT-325, #1541
#[test]
fn chat_565_an_edit_in_doubt_that_is_sent_again_takes_its_own_entry() {
    let dir = TestDir::new("chat-565-edit-again");
    let (mut st, probe) = start(&dir);
    let b = crate::chat::composer::BoxRef::from(&chat_of("!a"));
    st.composer.begin_edit(&b, crate::chat::composer::edit::EditOf { event: "$m:x".into(), original: "mine".into() });
    st.composer.draft(&b).text = "mine edited".into();
    assert!(st.send_message(b.clone()));
    st.clock += 100.0;
    st.tick_hold();
    probe.push(ChatUpdate::Unanswered(Box::new(ChatUpdate::EditNotSent { timeline: crate::chat::TimelineId::room("!a"), item: "$m:x".into(), message: Outgoing { body: "mine edited".into(), html: None }, why: "x".into() })));
    st.poll();
    assert!(st.composer.editing(b.clone()).is_some() && st.doubt_mark(&b), "back in edit mode, marked");
    assert_eq!(st.undelivered.restored.len(), 1);
    assert!(st.send_message(b.clone()));
    st.clock += 100.0;
    st.tick_hold();
    // To fail: let `Entry::went_with` never take an entry that is an edit (`sent.edit` of the same event).
    assert!(st.undelivered.restored.is_empty(), "sent again: its own entry is replaced by the new hand over");
}

// spec: CHAT-565, EXT-325, #1541
#[test]
fn chat_565_an_unanswered_message_at_the_end_stays_in_the_file_as_may_have_been_sent_and_is_back_marked_at_the_next_start() {
    let dir = TestDir::new("chat-565-unanswered-end");
    let (mut st, probe) = start(&dir);
    send(&mut st, "!a", "x");
    end(&mut st);
    probe.push(unanswered("!a", "x"));
    st.poll();
    st.finish_undelivered();
    let list = kept(&dir).unwrap();
    // To fail: set `may_have_been_sent` to false for an unanswered entry at the end.
    assert!(list.len() == 1 && list[0].may_have_been_sent && list[0].text == "x", "{list:?}");
    let (again, _) = restart(&dir);
    let b = crate::chat::composer::BoxRef::from(&chat_of("!a"));
    assert_eq!((again.composer.text(b.clone()), again.doubt_mark(&b)), ("x", true));
    assert!(said(&again, "may have been sent after all: look in the room first"), "{:?}", again.messages);
}

// spec: CHAT-565, EXT-325, #1541
#[test]
fn chat_565_a_late_unanswered_failure_returns_only_the_frozen_entry_not_a_second_message_with_the_same_text() {
    let dir = TestDir::new("chat-565-unanswered-same");
    let (mut st, probe) = start(&dir);
    hand_over(&mut st, "!a", "same");
    probe.push(ChatUpdate::ConnectionOver { held_messages: 0, held_files: 0 });
    st.poll();
    hand_over(&mut st, "!a", "same");
    assert_eq!(st.in_flight(), 1);
    probe.push(ChatUpdate::Earlier(Box::new(unanswered("!a", "same"))));
    st.poll();
    // To fail: let `refused_earlier` look at an entry that is not `frozen`: the new message is taken for the old one and its count goes.
    assert_eq!(st.in_flight(), 1, "the new message is still waited for");
    let b = crate::chat::composer::BoxRef::from(&chat_of("!a"));
    assert_eq!((st.composer.text(b.clone()), st.doubt_mark(&b)), ("same", true), "one text, marked");
    probe.push(ChatUpdate::Queued { room: "!a".into() });
    st.poll();
    assert_eq!(st.in_flight(), 0);
}

// spec: CHAT-565
#[test]
fn chat_565_the_writer_keeps_the_newest_messages_that_the_reader_accepts() {
    let dir = TestDir::new("chat-565-limits");
    let mut u = Undelivered::new(dir.path().join(FILE_NAME));
    let entry_of = |text: String| Entry {
        account: "acct".into(),
        room: "!r".into(),
        thread: None,
        text,
        edit: None,
        reply: None,
        encrypted: true,
        may_have_been_sent: true,
        user: None,
        room_name: None,
        withheld: false,
        send_id: None,
        body: String::new(),
        frozen: false,
    };
    let many: Vec<Entry> = (0..600).map(|i| entry_of(format!("m{i}"))).collect();
    u.write(&many).unwrap();
    let list = kept(&dir).unwrap();
    assert_eq!((list.len(), list[0].text.as_str(), list[499].text.as_str()), (500, "m100", "m599"));
    let big: Vec<Entry> = (0..3).map(|i| entry_of(format!("{i}{}", "x".repeat(1_572_864)))).collect();
    u.write(&big).unwrap();
    let list = kept(&dir).unwrap();
    assert_eq!(list.len(), 2, "the oldest does not fit");
    assert!(list[0].text.starts_with('1') && list[1].text.starts_with('2'));
}

// spec: CHAT-565, CHAT-514
#[test]
fn chat_565_a_message_of_a_room_that_is_not_encrypted_any_more_comes_back_as_a_draft_with_the_warning() {
    let dir = TestDir::new("chat-565-plain");
    let (mut st, _probe) = start(&dir);
    send(&mut st, "!a", "was encrypted");
    end(&mut st);
    st.finish_undelivered();
    let (mut again, probe2) = start_with(&dir, Encryption::Plain);
    again.poll();
    assert_eq!(again.composer.text(&chat_of("!a")), "was encrypted");
    assert!(said(&again, "not encrypted any more"), "{:?}", again.messages);
    assert!(again.hold.is_empty() && probe2.given().is_empty(), "it does not go out by itself");
}

// spec: CHAT-565
#[test]
fn chat_565_a_damaged_file_a_cut_file_a_bad_entry_and_a_file_that_is_too_big_are_told_and_set_aside_once() {
    fn written(tag: &str) -> TestDir {
        let dir = TestDir::new(tag);
        let (mut st, _p) = start(&dir);
        send(&mut st, "!a", "will be damaged");
        end(&mut st);
        dir
    }
    type Damage = fn(&TestDir);
    let damages: [(&str, Damage); 5] = [
        ("not-json", |d| crate::fsutil::write_atomic(&d.path().join(FILE_NAME), b"{ not json").unwrap()),
        ("cut", |d| {
            let b = file_bytes(d).unwrap();
            crate::fsutil::write_atomic(&d.path().join(FILE_NAME), &b[..b.len() / 2]).unwrap();
        }),
        ("bad-entry", |d| crate::fsutil::write_atomic(&d.path().join(FILE_NAME), br#"{"version":1,"entries":[{"account":"a","room":"!r","text":"  "}]}"#).unwrap()),
        ("wrong-type", |d| crate::fsutil::write_atomic(&d.path().join(FILE_NAME), br#"{"version":1,"entries":"no"}"#).unwrap()),
        ("too-big", |d| crate::fsutil::write_atomic(&d.path().join(FILE_NAME), &vec![b' '; crate::limits::MAX_CHAT_UNDELIVERED_BYTES + 1]).unwrap()),
    ];
    for (name, damage) in damages {
        let dir = written(&format!("chat-565-bad-{name}"));
        damage(&dir);
        let (st, probe) = restart(&dir);
        assert!(said(&st, "could not be restored"), "{name}: {:?}", st.messages);
        assert_eq!(st.composer.text(&chat_of("!a")), "", "{name}");
        assert!(probe.given().is_empty());
        let files = files_in(&dir);
        assert!(files.len() == 1 && files[0].starts_with(&format!("{FILE_NAME}.broken-")), "{name}: the file was set aside once: {files:?}");
        // the next start finds nothing: no loop
        let (again, _) = restart(&dir);
        assert!(again.messages.is_empty() && files_in(&dir) == files, "{name}: {:?}", again.messages);
    }
}

// spec: CHAT-565
#[test]
fn chat_565_a_file_of_a_newer_version_and_one_that_cannot_be_read_are_never_written_over() {
    let dir = TestDir::new("chat-565-newer");
    let newer = br#"{"version":99,"entries":[{"account":"matrix:@a:x","room":"!a","text":"from the future","may_have_been_sent":true,"extra":1}]}"#;
    crate::fsutil::write_atomic(&dir.path().join(FILE_NAME), newer).unwrap();
    let (mut st, probe) = restart(&dir);
    assert_eq!(st.composer.text(&chat_of("!a")), "from the future", "used as far as it is understood");
    assert!(said(&st, "newer Shale"), "{:?}", st.messages);
    send(&mut st, "!b", "a new one");
    end(&mut st);
    st.finish_undelivered();
    assert_eq!(probe.given(), ["a new one"], "handed over all the same");
    assert_eq!(file_bytes(&dir).unwrap(), newer, "byte for byte the same");
    // a file that cannot be read (here a folder is in its place) is left as it is, and the messages go all the same
    let dir = TestDir::new("chat-565-unreadable");
    std::fs::create_dir(dir.path().join(FILE_NAME)).unwrap();
    let (mut st, probe) = restart(&dir);
    assert!(said(&st, "could not be read"), "{:?}", st.messages);
    send(&mut st, "!a", "goes out");
    end(&mut st);
    st.finish_undelivered();
    assert_eq!(probe.given(), ["goes out"]);
    assert!(dir.path().join(FILE_NAME).is_dir());
}

// spec: CHAT-565
#[test]
fn chat_565_a_write_that_fails_is_told_and_the_messages_are_handed_over_all_the_same() {
    let dir = TestDir::new("chat-565-failing");
    let (mut st, probe) = start(&dir);
    // (the place of the file became a folder: the write is refused, as a full disk would refuse it)
    std::fs::create_dir(dir.path().join(FILE_NAME)).unwrap();
    send(&mut st, "!a", "still goes out");
    end(&mut st);
    st.finish_undelivered();
    assert_eq!(probe.given(), ["still goes out"]);
    assert!(dir.path().join(FILE_NAME).is_dir(), "nothing was replaced");
}

// spec: CHAT-565, SEC-102
#[test]
fn chat_565_a_run_without_a_working_keyring_keeps_and_restores_the_message() {
    crate::secrets::pretend_no_keyring(true);
    let dir = TestDir::new("chat-565-nokeyring");
    let (mut st, _probe) = start(&dir);
    send(&mut st, "!a", "no keyring needed");
    end(&mut st);
    st.finish_undelivered();
    let (again, probe) = restart(&dir);
    crate::secrets::pretend_no_keyring(false);
    assert_eq!(again.composer.text(&chat_of("!a")), "no keyring needed");
    assert!(probe.given().is_empty());
}

/// The file of an earlier run holds a message of account `a` ("of account a") and one of account `b` ("of account b").
fn two_accounts_written(tag: &str) -> (TestDir, Probe) {
    let dir = TestDir::new(tag);
    let (mut st, _probe) = start(&dir);
    let other = Probe { file: dir.path().join(FILE_NAME), given: Arc::default(), updates: Arc::default() };
    st.attach(entry("b"), Ok(Box::new(other.clone())));
    other.push(ChatUpdate::Rooms(vec![the_room("!a", Encryption::Encrypted)]));
    st.poll();
    send(&mut st, "!a", "of account a");
    let b = crate::chat::ChatRef { account: entry("b").id, room: "!a".into() };
    st.composer.draft(&b).text = "of account b".into();
    assert!(st.send_message(&b));
    end(&mut st);
    st.finish_undelivered();
    (dir, other)
}

// spec: CHAT-565
#[test]
fn chat_565_the_persons_act_deletes_the_messages_of_the_account_and_removing_the_last_one_takes_the_file() {
    let (dir, other) = two_accounts_written("chat-565-removed");
    let (mut again, _) = restart(&dir);
    again.attach(entry("b"), Ok(Box::new(other.clone())));
    again.poll();
    // a signed out, or removed, or forgotten: only b's message stays in the file (the notices of the restore are out of the way)
    again.messages.clear();
    again.account_removed(&entry("a").id, false);
    let bytes = file_bytes(&dir).unwrap();
    assert!(has(&bytes, "of account b") && !has(&bytes, "of account a"), "the bytes of the file: only b's message is left");
    assert!(again.messages.is_empty(), "nothing is said when it worked: {:?}", again.messages);
    // the last account goes (the chat data is cleared): no file
    again.account_removed(&entry("b").id, true);
    assert!(file_bytes(&dir).is_none());
}

// spec: CHAT-565
#[test]
fn chat_565_a_replaced_list_of_accounts_an_empty_one_and_a_session_ended_by_the_server_delete_nothing() {
    let (dir, other) = two_accounts_written("chat-565-replaced");
    let (mut again, _) = restart(&dir);
    again.attach(entry("b"), Ok(Box::new(other.clone())));
    again.poll();
    // the settings file was replaced: a is not in the list, then no account is
    again.sync_accounts(&[entry("b")]);
    let bytes = file_bytes(&dir).unwrap();
    assert!(has(&bytes, "of account a") && has(&bytes, "of account b"), "nothing was deleted");
    again.sync_accounts(&[]);
    again.poll();
    again.finish_undelivered();
    let bytes = file_bytes(&dir).unwrap();
    assert!(has(&bytes, "of account a") && has(&bytes, "of account b"), "an empty list deletes nothing, and the end writes both again");
    // the accounts are back: the messages go to their boxes, with the notice again (the one of the start is out of the way)
    again.messages.clear();
    again.sync_accounts(&[entry("a"), entry("b")]);
    again.poll();
    assert_eq!(again.composer.text(&chat_of("!a")), "of account a");
    assert!(said(&again, "did not leave before Shale closed"), "{:?}", again.messages);
    // a session that the server ended is no act of the person: it makes no change of the list at all
    let mut signin = crate::chat::signin_ui::SignInState::default();
    let out = signin.handle(crate::chat::backend::AccountEvent::SessionEnded { account: entry("a").id, message: "ended".into() });
    assert!(out.is_empty(), "{out:?}");
}

// spec: CHAT-565
#[test]
fn chat_565_a_removal_before_the_first_poll_keeps_the_other_accounts_and_does_not_bring_the_removed_one_back() {
    let (dir, other) = two_accounts_written("chat-565-early");
    let mut st = ChatState::new().with_undelivered(Undelivered::new(dir.path().join(FILE_NAME)));
    let probe = Probe { file: dir.path().join(FILE_NAME), given: Arc::default(), updates: Arc::default() };
    st.attach(entry("a"), Ok(Box::new(probe)));
    st.attach(entry("b"), Ok(Box::new(other)));
    // (the file was read; the first poll has not run)
    st.account_removed(&entry("a").id, false);
    let bytes = file_bytes(&dir).unwrap();
    assert!(has(&bytes, "of account b") && !has(&bytes, "of account a"));
    let (again, _) = restart(&dir);
    assert_eq!(again.composer.text(&chat_of("!a")), "", "the removed account's message did not come back");
}

// spec: CHAT-565
#[test]
fn chat_565_a_file_that_stays_after_a_sign_out_is_said_in_the_window_with_its_path() {
    let path_part = |dir: &TestDir| dir.path().join(FILE_NAME).display().to_string();
    // a file of a newer Shale is left as it is
    let dir = TestDir::new("chat-565-say-newer");
    let newer = br#"{"version":99,"entries":[{"account":"matrix:@a:x","room":"!a","text":"from the future"}]}"#;
    crate::fsutil::write_atomic(&dir.path().join(FILE_NAME), newer).unwrap();
    let (mut st, _p) = restart(&dir);
    st.messages.clear();
    st.account_removed(&entry("a").id, false);
    assert!(said(&st, &path_part(&dir)) && said(&st, "still in the file"), "{:?}", st.messages);
    assert_eq!(file_bytes(&dir).unwrap(), newer);
    // a file that cannot be removed (a folder is in its place)
    let dir = TestDir::new("chat-565-say-folder");
    std::fs::create_dir(dir.path().join(FILE_NAME)).unwrap();
    let (mut st, _p) = restart(&dir);
    st.messages.clear();
    st.account_removed(&entry("a").id, true);
    assert!(said(&st, &path_part(&dir)) && said(&st, "could not be removed"), "{:?}", st.messages);
}

// spec: CHAT-565, SEC-102
#[test]
fn chat_565_clearing_the_chat_data_removes_the_copies_that_were_set_aside_and_nothing_else() {
    let dir = TestDir::new("chat-565-copies");
    crate::fsutil::write_atomic(&dir.path().join(FILE_NAME), b"{ not json").unwrap();
    let (mut st, _p) = restart(&dir);
    let copy = files_in(&dir).into_iter().find(|f| f.starts_with(&format!("{FILE_NAME}.broken-"))).expect("the copy that was set aside");
    for neighbour in [format!("{FILE_NAME}.broken-notes.txt"), format!("{FILE_NAME}.bak"), "chat-undelivered.json.broken-".to_string(), format!("x{FILE_NAME}.broken-2026-01-01-000000")] {
        crate::fsutil::write_atomic(&dir.path().join(&neighbour), b"mine").unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.path().join(format!("{FILE_NAME}.bak")), dir.path().join(format!("{FILE_NAME}.broken-2026-01-01-000000"))).unwrap();
    // one of several accounts goes: the copy stays and the window names it
    st.messages.clear();
    st.account_removed(&entry("zz").id, false);
    assert!(said(&st, &copy), "{:?}", st.messages);
    assert!(files_in(&dir).contains(&copy));
    // the chat data is cleared: the copy goes, the neighbours with similar names and a link stay
    st.account_removed(&entry("a").id, true);
    let left = files_in(&dir);
    assert!(!left.contains(&copy), "{left:?}");
    for kept in [format!("{FILE_NAME}.broken-notes.txt"), format!("{FILE_NAME}.bak"), "chat-undelivered.json.broken-".to_string(), format!("x{FILE_NAME}.broken-2026-01-01-000000")] {
        assert!(left.contains(&kept), "{kept} stays: {left:?}");
    }
    #[cfg(unix)]
    assert!(left.contains(&format!("{FILE_NAME}.broken-2026-01-01-000000")), "a link is not followed or removed");
}

// spec: CHAT-565, USE-031
#[test]
fn chat_565_the_data_usage_lists_the_file() {
    let dir = TestDir::new("chat-565-usage");
    let places = crate::data_usage::Places::in_folder(dir.path());
    let line = |p: &crate::data_usage::Places| crate::data_usage::scan::outside(p).into_iter().find(|l| l.label == crate::data_usage::scan::CHAT_HELD_LABEL).expect("the line");
    assert_eq!((line(&places).files, line(&places).bytes), (0, 0));
    crate::fsutil::write_atomic(&places.chat_held, b"12345").unwrap();
    assert_eq!((line(&places).files, line(&places).bytes), (1, 5));
}

// spec: CHAT-565
#[test]
fn chat_565_a_restored_message_that_may_have_been_sent_goes_when_its_box_is_emptied_in_the_run_and_the_file_with_it() {
    let dir = TestDir::new("chat-565-flush");
    let (mut st, _probe) = start(&dir);
    send(&mut st, "!a", "restored one");
    end(&mut st);
    st.finish_undelivered();
    let (mut second, probe) = restart(&dir);
    assert_eq!(second.composer.text(&chat_of("!a")), "restored one");
    second.composer.draft(&chat_of("!a")).text.clear();
    // a message of another room is sent and confirmed: the file is written again
    send(&mut second, "!b", "other room");
    second.clock = 100.0;
    second.tick_hold();
    probe.push(ChatUpdate::Queued { room: "!b".into() });
    second.poll();
    let texts: Vec<String> = kept(&dir).unwrap().into_iter().map(|e| e.text).collect();
    // (#1541: the mark of a message that may have been sent ends when the person has cleared the text, so the entry goes at once, from the file too; before, it stayed until the end)
    assert!(texts.is_empty(), "{texts:?}");
    second.finish_undelivered();
    assert!(kept(&dir).unwrap().is_empty(), "and nothing comes back at the end");
}

// spec: CHAT-565
#[test]
fn chat_565_only_the_shale_with_the_instance_lock_keeps_messages() {
    assert!(keeps(true, true));
    assert!(!keeps(true, false), "a second Shale keeps nothing");
    assert!(!keeps(false, true), "a window that is not real keeps nothing");
    assert!(!keeps(false, false));
}
