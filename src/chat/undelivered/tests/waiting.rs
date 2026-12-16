//! The tests of messages that wait for their account and of the acts that end an account (CHAT-575, #1495). Each says which line to take out so that it fails.

use super::*;
use crate::chat::accounts_ui::{self, Action};
use crate::chat::backend::{AccountCmd, AccountCommand, AccountEvent, AccountRow};
use crate::chat::composer::edit::EditOf;
use crate::chat::composer::BoxRef;
use crate::chat::state::testing::FakeBackend;
use crate::chat::state::waiting::{Act, Counts, Removal};
use crate::chat::{ChatAccountEntry, ChatRef};
use std::sync::Arc;

fn chat_b(room: &str) -> ChatRef {
    ChatRef { account: entry("b").id, room: room.into() }
}

fn a_probe(dir: &TestDir) -> Probe {
    Probe { file: dir.path().join(FILE_NAME), given: Arc::default(), updates: Arc::default() }
}

/// The account `b` with its rooms `!a` and `!b`, next to `a`.
fn add_b(st: &mut ChatState, dir: &TestDir) -> Probe {
    let b = a_probe(dir);
    st.attach(entry("b"), Ok(Box::new(b.clone())));
    b.push(ChatUpdate::Rooms(vec![the_room("!a", Encryption::Encrypted), the_room("!b", Encryption::Encrypted)]));
    st.poll();
    b
}

/// The account `a` is back with a source of its own and its rooms.
fn bring_back_a(st: &mut ChatState, dir: &TestDir, list: &[ChatAccountEntry]) -> Probe {
    st.sync_accounts(list);
    let back = a_probe(dir);
    st.attach(entry("a"), Ok(Box::new(back.clone())));
    back.push(ChatUpdate::Rooms(vec![the_room("!a", Encryption::Encrypted), the_room("!b", Encryption::Encrypted)]));
    st.poll();
    back
}

fn texts_in_file(dir: &TestDir) -> Vec<String> {
    kept(dir).unwrap().into_iter().map(|e| e.text).collect()
}

fn row_of(n: &str) -> AccountRow {
    AccountRow { id: entry(n).id, user_id: entry(n).user_id, device_id: "D".into(), homeserver: "https://x".into(), oauth: true }
}

fn count_said(st: &ChatState, part: &str) -> usize {
    st.messages.iter().filter(|m| m.contains(part)).count()
}

// spec: CHAT-575, CHAT-509, CHAT-565
#[test]
fn chat_575_an_account_that_drops_out_keeps_its_held_messages_in_the_file_at_once_and_never_hands_them_over() {
    let dir = TestDir::new("chat-575-held");
    let (mut st, probe_a) = start(&dir);
    let probe_b = add_b(&mut st, &dir);
    // a: a room message, a reply, a message of a thread's box and an edit of another thread's box; b: two messages
    send(&mut st, "!a", "a room message");
    st.composer.begin_reply(&chat_of("!b"), ReplyOf { event: "$e:x".into(), sender: "Bob".into(), preview: "hi".into() });
    send(&mut st, "!b", "a reply");
    let thread = BoxRef::thread(&chat_of("!b"), "$root:x");
    st.composer.draft(&thread).text = "in a thread".into();
    assert!(st.send_message(thread.clone()));
    let edit_box = BoxRef::thread(&chat_of("!b"), "$other:x");
    st.composer.begin_edit(&edit_box, EditOf { event: "$old:x".into(), original: "old words".into() });
    st.composer.draft(&edit_box).text = "new words".into();
    assert!(st.send_message(edit_box.clone()));
    st.composer.draft(&chat_b("!a")).text = "b one".into();
    assert!(st.send_message(&chat_b("!a")));
    st.composer.draft(&chat_b("!b")).text = "b two".into();
    assert!(st.send_message(&chat_b("!b")));
    assert_eq!(st.hold.len(), 6);
    assert!(file_bytes(&dir).is_none(), "an ordinary send writes nothing");
    // the settings lose the account a (edited, rolled back, synced...)
    st.sync_accounts(&[entry("b")]);
    // Take out the call of `drop_out` in `sync_accounts` (or the `|| !self.restored.is_empty()` of `Undelivered::needs_file`) and nothing is written at once.
    let bytes = file_bytes(&dir).expect("written at once, there was no file before");
    assert!(has(&bytes, "a room message") && has(&bytes, "a reply") && has(&bytes, "in a thread") && has(&bytes, "new words"));
    assert!(!has(&bytes, "b one") && !has(&bytes, "b two"), "the other account's messages are still only held");
    let list = kept(&dir).unwrap();
    assert_eq!(list.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["a room message", "a reply", "in a thread", "new words"], "in order");
    assert!(list.iter().all(|e| e.withheld && !e.may_have_been_sent && e.account == entry("a").id && e.user.as_deref() == Some("@a:x")), "{list:?}");
    assert_eq!(list[0].room_name.as_deref(), Some("Room !a"));
    assert_eq!(st.hold.iter().map(|h| h.text.as_str()).collect::<Vec<_>>(), ["b one", "b two"], "the others stay held, in order");
    assert_eq!(count_said(&st, "not in the settings any more"), 1, "one notice: {:?}", st.messages);
    assert!(said(&st, "4 messages for @a:x were not sent: this account is not in the settings any more. They are kept and go back to their boxes"), "{:?}", st.messages);
    // Take out `self.hold.take_account(id)` of `drop_out` and the timer hands them over once the clock is past their time: the probe of a is not empty.
    st.clock = 1000.0;
    st.tick_hold();
    assert!(probe_a.given().is_empty());
    assert_eq!(probe_b.given(), ["b one", "b two"]);
    // the account is back: the messages are in their boxes, the room's, the reply's with its strip, the thread's, the edit's, and nothing is sent
    let back = bring_back_a(&mut st, &dir, &[entry("a"), entry("b")]);
    assert_eq!((st.composer.text(&chat_of("!a")), st.composer.text(&chat_of("!b")), st.composer.text(thread.clone()), st.composer.text(edit_box.clone())), ("a room message", "a reply", "in a thread", "new words"));
    assert_eq!(st.composer.replying(&chat_of("!b")).map(|r| r.event.as_str()), Some("$e:x"));
    assert_eq!(st.composer.editing(edit_box.clone()).map(|e| e.event.as_str()), Some("$old:x"));
    assert!(said(&st, "was not sent because the account was not in the settings") && !said(&st, "may have been sent"), "{:?}", st.messages);
    st.clock = 2000.0;
    st.tick_hold();
    assert!(back.given().is_empty() && st.hold.is_empty(), "never sent by itself");
}

// spec: CHAT-575, CHAT-565
#[test]
fn chat_575_a_message_handed_over_and_not_confirmed_is_kept_as_may_have_been_sent_when_its_account_drops_out() {
    let dir = TestDir::new("chat-575-handed");
    let (mut st, probe) = start(&dir);
    send(&mut st, "!a", "handed over");
    st.clock = 100.0;
    st.tick_hold();
    assert_eq!(probe.given(), ["handed over"]);
    assert!(file_bytes(&dir).is_none(), "a hand over alone writes nothing");
    st.sync_accounts(&[]);
    // Take out the `mine` part of `Undelivered::account_gone` (the entries of `sent`) and the message is in no file.
    let list = kept(&dir).unwrap();
    assert_eq!((list.len(), list[0].text.as_str(), list[0].may_have_been_sent, list[0].withheld), (1, "handed over", true, true), "{list:?}");
    assert!(st.undelivered.sent.is_empty(), "it is not counted as in flight for a source that is gone");
    let back = bring_back_a(&mut st, &dir, &[entry("a")]);
    assert_eq!(st.composer.text(&chat_of("!a")), "handed over");
    assert!(said(&st, "was not sent because the account was not in the settings") && said(&st, "may have been sent after all: look in the room first"), "{:?}", st.messages);
    assert!(back.given().is_empty());
}

// spec: CHAT-575, CHAT-565
#[test]
fn chat_575_nothing_is_written_for_an_ordinary_send_or_a_drop_out_with_nothing_waiting() {
    let dir = TestDir::new("chat-575-nothing");
    let (mut st, probe) = start(&dir);
    send(&mut st, "!a", "undone");
    st.undo_held(0);
    send(&mut st, "!b", "sent");
    st.clock = 100.0;
    st.tick_hold();
    probe.push(ChatUpdate::Queued { room: "!b".into() });
    st.poll();
    assert!(files_in(&dir).is_empty(), "held, undone, handed over and confirmed: no file");
    // a drop-out with nothing that waits (the one message was confirmed, the other was undone): nothing is written, nothing is said
    st.sync_accounts(&[]);
    // Make `needs_file` true whenever an account drops out (let `needs_file` be true without a restored entry) and this is a file.
    assert!(files_in(&dir).is_empty() && st.messages.is_empty(), "{:?}", st.messages);
    assert!(st.waiting_entries().is_empty());
}

// spec: CHAT-575, CHAT-502
#[test]
fn chat_575_typed_text_survives_a_drop_out_in_memory_and_is_never_in_the_file() {
    let dir = TestDir::new("chat-575-typed");
    let (mut st, _probe) = start(&dir);
    st.composer.draft(&chat_of("!b")).text = "only typed, in a box".into();
    send(&mut st, "!a", "held and sent");
    st.sync_accounts(&[]);
    let bytes = file_bytes(&dir).expect("the held message is written");
    assert!(has(&bytes, "held and sent") && !has(&bytes, "only typed"), "typed text is not written (CHAT-502)");
    // Put `self.composer.forget_account(id)` back into `sync_accounts` and the typed text is gone here.
    assert_eq!(st.composer.text(&chat_of("!b")), "only typed, in a box", "it stays in memory for this run");
    bring_back_a(&mut st, &dir, &[entry("a")]);
    st.finish_undelivered();
    assert_eq!(st.composer.text(&chat_of("!b")), "only typed, in a box");
    assert!(!has(&file_bytes(&dir).unwrap(), "only typed"), "not at the end either");
}

// spec: CHAT-575, CHAT-565
#[test]
fn chat_575_a_restored_and_placed_text_is_not_doubled_after_a_drop_out_and_a_return() {
    let dir = TestDir::new("chat-575-doubled");
    let (mut first, _p) = start(&dir);
    send(&mut first, "!a", "one");
    end(&mut first);
    first.finish_undelivered();
    let (mut st, _p2) = restart(&dir);
    assert_eq!(st.composer.text(&chat_of("!a")), "one");
    st.messages.clear();
    st.sync_accounts(&[]);
    bring_back_a(&mut st, &dir, &[entry("a")]);
    // Set `placed_at = None` again in `Undelivered::account_gone` (as it was) and the text is put into the box a second time: "one\n\none".
    assert_eq!(st.composer.text(&chat_of("!a")), "one");
    assert_eq!(count_said(&st, "did not leave before Shale closed"), 1, "told once on the return: {:?}", st.messages);
    st.poll();
    assert_eq!(count_said(&st, "did not leave before Shale closed"), 1);
}

// spec: CHAT-575, CHAT-565
#[test]
fn chat_575_a_failed_write_keeps_the_messages_in_memory_and_says_so_once() {
    let dir = TestDir::new("chat-575-failed");
    let newer = br#"{"version":99,"entries":[{"account":"matrix:@zz:x","room":"!a","text":"from the future","may_have_been_sent":true}]}"#;
    crate::fsutil::write_atomic(&dir.path().join(FILE_NAME), newer).unwrap();
    let (mut st, _p) = restart(&dir);
    st.messages.clear();
    send(&mut st, "!a", "kept in memory");
    st.sync_accounts(&[]);
    assert_eq!(file_bytes(&dir).unwrap(), newer, "a file of a newer Shale is not written over");
    // Take out the message of `write_failed` and the person is not told that the message is only kept until Shale is closed.
    assert_eq!(count_said(&st, "kept only until Shale is closed"), 1, "{:?}", st.messages);
    assert!(said(&st, "not written over"), "with the reason: {:?}", st.messages);
    assert!(st.waiting_entries().iter().any(|(_, e)| e.text == "kept in memory"), "it is still there, and shown");
    // not every frame: more polls and a change that fails again say nothing more
    for _ in 0..3 {
        st.poll();
    }
    st.sync_accounts(&[]);
    assert_eq!(count_said(&st, "kept only until Shale is closed"), 1, "{:?}", st.messages);
    // the end tries again, and the file is still not touched
    st.finish_undelivered();
    assert_eq!(file_bytes(&dir).unwrap(), newer);
}

// spec: CHAT-575
#[test]
fn chat_575_the_same_matrix_user_signing_in_again_under_a_new_id_gets_the_messages_and_the_typed_text() {
    let dir = TestDir::new("chat-575-again");
    let (mut st, _p) = start(&dir);
    send(&mut st, "!a", "from the old sign-in");
    st.composer.draft(&chat_of("!b")).text = "typed in the old box".into();
    st.sync_accounts(&[]);
    assert_eq!(kept(&dir).unwrap()[0].account, entry("a").id);
    // the person signed in again: a new id, the same user
    let new = ChatAccountEntry { id: "matrix:fresh".into(), ..entry("a") };
    st.sync_accounts(&[new.clone()]);
    st.poll();
    let at = |room: &str| ChatRef { account: new.id.clone(), room: room.into() };
    // Take out the `listed_user` branch of `home_of` and the message stays waiting, the box of the new account is empty.
    assert_eq!(st.composer.text(&at("!a")), "from the old sign-in");
    // Take out `self.follow_users()` of `sync_accounts` and the typed text stays in the box of the old id.
    assert_eq!(st.composer.text(&at("!b")), "typed in the old box");
    assert_eq!(st.composer.text(&chat_of("!b")), "");
    assert_eq!(kept(&dir).unwrap()[0].account, new.id, "the file follows the new id");
    assert!(st.waiting_entries().is_empty());
}

// spec: CHAT-575
#[test]
fn chat_575_another_user_a_demo_account_or_a_display_name_is_not_the_same_matrix_user() {
    let dir = TestDir::new("chat-575-others");
    let (mut st, _p) = start(&dir);
    send(&mut st, "!a", "of @a:x");
    st.sync_accounts(&[]);
    // another user, a demo account with the same user ID, an empty user ID that matches nothing, and the same display name
    let other = ChatAccountEntry { id: "matrix:other".into(), ..entry("o") };
    let demo = ChatAccountEntry { id: "matrix:demo".into(), demo: true, ..entry("a") };
    let named = ChatAccountEntry { id: "matrix:named".into(), user_id: "@z:x".into(), display_name: "A".into(), ..entry("a") };
    st.sync_accounts(&[other, demo, named]);
    st.poll();
    // Compare names instead of user IDs, or drop the `demo` kind check in `home_of`, and one of these gets the message.
    for id in ["matrix:other", "matrix:demo", "matrix:named"] {
        assert_eq!(st.composer.text(&ChatRef { account: id.into(), room: "!a".into() }), "", "{id}");
    }
    assert_eq!(st.waiting_entries().len(), 1);
    assert_eq!(kept(&dir).unwrap()[0].account, entry("a").id, "still the old id in the file");
    // an entry of an old file that has no user ID matches by its id only
    let dir2 = TestDir::new("chat-575-nouser");
    crate::fsutil::write_atomic(&dir2.path().join(FILE_NAME), br#"{"version":1,"entries":[{"account":"matrix:@old:x","room":"!a","text":"old file"}]}"#).unwrap();
    let mut st2 = ChatState::new().with_undelivered(Undelivered::new(dir2.path().join(FILE_NAME)));
    st2.sync_accounts(&[ChatAccountEntry { id: "matrix:new".into(), user_id: "@old:x".into(), ..Default::default() }]);
    st2.poll();
    assert_eq!(st2.waiting_entries().len(), 1, "an entry without a recorded user never matches another id");
}

// spec: CHAT-575
#[test]
fn chat_575_two_listed_accounts_of_the_user_or_a_listed_id_with_another_user_place_nothing() {
    let dir = TestDir::new("chat-575-clash");
    let (mut st, _p) = start(&dir);
    send(&mut st, "!a", "waits");
    st.sync_accounts(&[]);
    // two accounts of the same user: which one? neither
    let (one, two) = (ChatAccountEntry { id: "matrix:n1".into(), ..entry("a") }, ChatAccountEntry { id: "matrix:n2".into(), ..entry("a") });
    st.sync_accounts(&[one, two]);
    st.poll();
    // Take out the `same.next().is_none()` check of `listed_user` and the first of the two gets it.
    assert_eq!(st.waiting_entries().len(), 1);
    assert_eq!(st.composer.text(&ChatRef { account: "matrix:n1".into(), room: "!a".into() }), "");
    // the old id is listed again, with another user (an edited file may have given the id to someone else)
    let changed = ChatAccountEntry { user_id: "@someone-else:x".into(), ..entry("a") };
    st.sync_accounts(&[changed]);
    st.poll();
    // Take out the user check for the same id in `home_of` and the message goes to the box of the other person.
    assert_eq!(st.composer.text(&chat_of("!a")), "");
    assert_eq!(st.waiting_entries().len(), 1, "it stays waiting, and is shown");
    // the account of the right user is back under that id: now it is placed
    st.sync_accounts(&[entry("a")]);
    st.poll();
    assert_eq!(st.composer.text(&chat_of("!a")), "waits");
}

// spec: CHAT-575
#[test]
fn chat_575_an_old_file_without_user_and_room_name_still_loads_and_learns_them() {
    let dir = TestDir::new("chat-575-oldfile");
    crate::fsutil::write_atomic(&dir.path().join(FILE_NAME), br#"{"version":1,"entries":[{"account":"matrix:@a:x","room":"!a","text":"old format","may_have_been_sent":true}]}"#).unwrap();
    let before = kept(&dir).unwrap();
    assert_eq!((before.len(), before[0].user.clone(), before[0].room_name.clone()), (1, None, None));
    let (st, _p) = restart(&dir);
    assert_eq!(st.composer.text(&chat_of("!a")), "old format");
    // Take out `changed |= name_entry(..)` in `restore_undelivered` and the file is not written with the user and the room's name.
    let after = kept(&dir).unwrap();
    assert_eq!((after[0].user.as_deref(), after[0].room_name.as_deref()), (Some("@a:x"), Some("Room !a")));
    // a file with fields that this version does not know is still read (an older Shale ignores `user`, `room_name`, `withheld`)
    crate::fsutil::write_atomic(&dir.path().join(FILE_NAME), br#"{"version":1,"entries":[{"account":"matrix:@a:x","room":"!a","text":"t","user":"@a:x","room_name":"R","withheld":true,"future":1}]}"#).unwrap();
    assert_eq!(kept(&dir).unwrap().len(), 1);
}

// spec: CHAT-575
#[test]
fn chat_575_the_files_that_were_not_given_are_named_and_not_kept() {
    let dir = TestDir::new("chat-575-files");
    let (mut st, _p) = start(&dir);
    let cand = crate::chat::composer::attach::Candidate { rel: "n.md".into(), name: "n.md".into(), mime: "text/markdown".into(), size: 10, note: true, links_out: 0 };
    st.files.begin(&chat_of("!a"), vec![cand], true, false, 0.0);
    st.sync_accounts(&[]);
    // Take out the `unsent_names` call of `drop_out` and the person is not told which file is lost.
    assert!(said(&st, "The file n.md was not sent because @a:x is not in the settings any more; add it again."), "{:?}", st.messages);
    assert!(st.files.asking.is_empty() && files_in(&dir).is_empty());
}

// spec: CHAT-575
#[test]
fn chat_575_messages_that_wait_at_a_start_are_told_once_per_account_after_the_wait() {
    let (dir, _other) = two_accounts_written("chat-575-start");
    let mut st = ChatState::new().with_undelivered(Undelivered::new(dir.path().join(FILE_NAME)));
    st.sync_accounts(&[]);
    st.poll();
    assert!(st.messages.is_empty(), "nothing right away: {:?}", st.messages);
    st.clock = 19.0;
    st.poll();
    assert!(st.messages.is_empty());
    st.clock = 21.0;
    st.poll();
    // Take out the `told.insert` of `announce_waiting` and every poll says it again.
    st.poll();
    assert_eq!(st.messages.len(), 2, "one per account: {:?}", st.messages);
    assert!(said(&st, "1 message for @a:x waits for an account that is not in the settings. It is kept and goes back to its box when the account is there again. Nothing is sent by itself."), "{:?}", st.messages);
    assert!(said(&st, "@b:x"));
    assert_eq!(st.waiting_entries().len(), 2);
}

/// A window with the accounts `a` and `b`, the file of an earlier run with a message of each, a client that logs the commands, and `list` as the settings.
fn two_with_backend(tag: &str) -> (ChatState, FakeBackend, Vec<ChatAccountEntry>, TestDir, Probe) {
    let (dir, other) = two_accounts_written(tag);
    let (st, _p) = restart(&dir);
    let backend = FakeBackend::default();
    let mut st = st.with_backend(backend.clone());
    st.attach(entry("b"), Ok(Box::new(other.clone())));
    st.poll();
    st.messages.clear();
    (st, backend, vec![entry("a"), entry("b")], dir, other)
}

// spec: CHAT-575, CHAT-509, CHAT-565
#[test]
fn chat_575_a_sign_out_asks_with_the_counts_and_deletes_only_after_the_client_succeeded() {
    let (mut st, backend, mut list, dir, _b) = two_with_backend("chat-575-signout");
    let id = entry("a").id;
    st.composer.settings.undo_seconds = 0;
    send(&mut st, "!b", "handed over");
    st.composer.settings.undo_seconds = 5;
    send(&mut st, "!b", "held one");
    send(&mut st, "!b", "held two");
    let typed_box = BoxRef::thread(&chat_of("!b"), "$t:x");
    st.composer.draft(&typed_box).text = "typed only".into();
    // asks: the one that came back (1), the one handed over (1), two held (2); one box with typed text; the box of the one that came back is not counted again
    assert!(!accounts_ui::act(&mut list, &mut st, Action::SignOut(id.clone()), false));
    // Take out the `begin_end` check in `accounts_ui::act` and the sign-out starts at once: the backend has a command.
    assert!(backend.commands().is_empty(), "nothing is done before the answer");
    assert_eq!(st.waiting.removal, Some(Removal { account: id.clone(), act: Act::SignOut }));
    assert_eq!(st.end_counts(&id), Counts { messages: 4, boxes: 1, files: vec![] });
    // Cancel: nothing changes
    st.waiting.removal = None;
    assert_eq!((st.hold.len(), list.len()), (2, 2));
    assert!(has(&file_bytes(&dir).unwrap(), "of account a"));
    // confirmed: the held ones are back in their boxes (so none goes out while the sign-out runs), the client is asked, nothing is deleted yet
    assert!(!accounts_ui::act(&mut list, &mut st, Action::SignOut(id.clone()), true), "the list changes when the client answers");
    assert_eq!(backend.commands(), [AccountCmd::SignOut { account: id.clone() }]);
    // Take out `st.give_back_held(&id)` in `act` and the two held messages are still held (and go out when their time is up).
    assert!(st.hold.is_empty());
    let text = st.composer.text(&chat_of("!b")).to_string();
    assert!(text.contains("held one") && text.contains("held two") && st.composer.text(&chat_of("!a")) == "of account a", "{text:?}");
    st.clock = 1000.0;
    st.tick_hold();
    // the client could not sign out: the account is still there, the texts are in their boxes and in the file
    assert!(st.signin.handle(AccountEvent::Failed { command: AccountCommand::SignOut, message: "The server could not end this sign-in".into() }).is_empty());
    assert!(has(&file_bytes(&dir).unwrap(), "of account a") && st.composer.text(typed_box.clone()) == "typed only");
    // the second try works: the client says so, and only now is it deleted, with the typed text and the file's entry of this account only
    assert!(!accounts_ui::act(&mut list, &mut st, Action::SignOut(id.clone()), true));
    let change = st.signin.handle(AccountEvent::SignedOut(row_of("a"))).remove(0);
    let (did, _) = accounts_ui::take_change(&mut list, &mut st, change);
    assert!(did && list.len() == 1);
    let bytes = file_bytes(&dir).unwrap();
    assert!(!has(&bytes, "of account a") && has(&bytes, "of account b"), "only this account's entry goes");
    assert_eq!((st.composer.text(&chat_of("!a")), st.composer.text(&chat_of("!b"))), ("", ""));
    st.sync_accounts(&list);
    assert!(st.waiting_entries().is_empty() && !said(&st, "not in the settings any more"), "{:?}", st.messages);
}

// spec: CHAT-575
#[test]
fn chat_575_remove_forget_and_a_sign_out_with_nothing_waiting_ask_nothing_and_remove_deletes_at_once() {
    let backend = FakeBackend::default();
    let mut st = ChatState::new().with_backend(backend.clone());
    let mut list = vec![entry("a"), crate::chat::fake::entry()];
    st.sync_accounts(&list);
    let id = entry("a").id;
    assert!(!accounts_ui::act(&mut list, &mut st, Action::Forget(id.clone()), false));
    assert!(st.waiting.removal.is_none(), "nothing waits: no question");
    assert_eq!(backend.commands(), [AccountCmd::ForgetLocally { account: id }]);
    let demo = crate::chat::fake::entry().id;
    assert!(accounts_ui::act(&mut list, &mut st, Action::Remove(demo), false), "Remove has no client: the list changes at once");
    assert!(st.waiting.removal.is_none() && list.len() == 1);
    // with something typed it asks, and Remove deletes at once after the answer
    st.composer.draft(&chat_of("!a")).text = "typed".into();
    assert!(!accounts_ui::act(&mut list, &mut st, Action::Remove(entry("a").id), false));
    assert_eq!(st.end_counts(&entry("a").id), Counts { messages: 0, boxes: 1, files: vec![] });
    assert!(accounts_ui::act(&mut list, &mut st, Action::Remove(entry("a").id), true));
    assert!(list.is_empty() && st.composer.text(&chat_of("!a")).is_empty() && st.waiting.removal.is_none());
}

// spec: CHAT-575, CHAT-565
#[test]
fn chat_575_removing_the_last_listed_account_keeps_the_messages_of_an_account_that_only_dropped_out() {
    let (mut st, _backend, _list, dir, _b) = two_with_backend("chat-575-last");
    // the settings lost a (a rolled back copy): its message waits; the person then removes b, the last one listed
    st.sync_accounts(&[entry("b")]);
    let mut list = vec![entry("b")];
    assert!(!accounts_ui::act(&mut list, &mut st, Action::Remove(entry("b").id), false), "b has a message: it asks");
    assert!(accounts_ui::act(&mut list, &mut st, Action::Remove(entry("b").id), true));
    // Take out `&& self.undelivered_list(true, false).is_empty()` in `account_removed` and `clear_all` deletes a's message with the file.
    let bytes = file_bytes(&dir).expect("the file stays");
    assert!(has(&bytes, "of account a") && !has(&bytes, "of account b"), "only b's entry went");
    assert_eq!(st.waiting_entries().len(), 1);
    // when nothing else is left, removing the last one clears the whole file as before
    st.account_removed(&entry("a").id, true);
    assert!(file_bytes(&dir).is_none());
}

// spec: CHAT-575, CHAT-565
#[test]
fn chat_575_sign_in_again_keeps_everything_and_after_a_failed_forget_a_real_sign_out_deletes() {
    let dir = TestDir::new("chat-575-signin-again");
    let (st, _p) = start(&dir);
    let mut st = st.with_backend(FakeBackend::default());
    send(&mut st, "!a", "kept by sign in again");
    st.composer.draft(&chat_of("!b")).text = "typed in a box".into();
    let mut list = vec![entry("a")];
    // "Sign in again": the old session is forgotten, which the client answers with `Forgotten`; that is no act of the person
    accounts_ui::act(&mut list, &mut st, Action::SignInAgain(entry("a").id), false);
    let change = st.signin.handle(AccountEvent::Forgotten(row_of("a"))).remove(0);
    // Take out `self.again.insert(..)` in `SignInState::start_again` and `take_change` deletes the message here.
    let (did, _) = accounts_ui::take_change(&mut list, &mut st, change);
    assert!(did && list.is_empty());
    st.sync_accounts(&list);
    assert!(has(&file_bytes(&dir).unwrap(), "kept by sign in again"), "the message waits in the file");
    // the sign-in brings the same user under a new id: the message and the typed text are in the boxes of the new account
    let fresh = AccountRow { id: "matrix:fresh".into(), ..row_of("a") };
    for change in st.signin.handle(AccountEvent::SignedIn { account: fresh.clone(), restored: false }) {
        accounts_ui::take_change(&mut list, &mut st, change);
    }
    st.sync_accounts(&list);
    st.poll();
    let at = |room: &str| ChatRef { account: fresh.id.clone(), room: room.into() };
    assert_eq!((st.composer.text(&at("!a")), st.composer.text(&at("!b"))), ("kept by sign in again", "typed in a box"));
    // "Sign in again" once more: the forget fails and the sign-in is cancelled; the person then clicks Sign out of that account, and that deletes
    accounts_ui::act(&mut list, &mut st, Action::SignInAgain(fresh.id.clone()), false);
    st.signin.handle(AccountEvent::Failed { command: AccountCommand::ForgetLocally, message: "no".into() });
    st.signin.handle(AccountEvent::Failed { command: AccountCommand::SignIn, message: "The sign-in was cancelled.".into() });
    assert!(!accounts_ui::act(&mut list, &mut st, Action::SignOut(fresh.id.clone()), false), "it asks: a message waits in its box");
    assert!(!accounts_ui::act(&mut list, &mut st, Action::SignOut(fresh.id.clone()), true));
    let change = st.signin.handle(AccountEvent::SignedOut(fresh.clone())).remove(0);
    // Take out `self.again.clear()` of the failed forget (or `self.again.remove(account)` in `end`) and this sign-out would delete nothing.
    accounts_ui::take_change(&mut list, &mut st, change);
    assert!(list.is_empty() && file_bytes(&dir).is_none(), "deleted, and the file is gone");
}

// spec: CHAT-575
#[test]
fn chat_575_a_box_of_an_account_that_is_being_signed_out_sends_nothing_and_keeps_its_text() {
    let dir = TestDir::new("chat-575-busy");
    let (st, probe) = start(&dir);
    let mut st = st.with_backend(FakeBackend::default());
    let (id, mut list) = (entry("a").id, vec![entry("a")]);
    // nothing waits, so the sign-out starts at once and the account is busy until the client answers
    assert!(!accounts_ui::act(&mut list, &mut st, Action::SignOut(id.clone()), false));
    assert!(st.signin.busy(&id) && st.waiting.removal.is_none());
    st.composer.draft(&chat_of("!a")).text = "typed while signing out".into();
    // Take out the `busy` test in `composer::box_gate` and the text is taken out of the box, held, and later deleted by the sign-out without being counted.
    assert!(!st.send_message(&chat_of("!a")));
    assert_eq!(st.composer.text(&chat_of("!a")), "typed while signing out", "the text stays in the box");
    assert!(st.hold.is_empty() && probe.given().is_empty() && files_in(&dir).is_empty());
    assert_eq!(count_said(&st, "is being signed out"), 1, "said, once per try: {:?}", st.messages);
    // the box path of files asks the same gate
    assert!(!st.send_box(&chat_of("!a")));
    assert_eq!(st.composer.text(&chat_of("!a")), "typed while signing out");
    // the client could not sign out: `ending` is clear, and the same send works
    assert!(st.signin.handle(AccountEvent::Failed { command: AccountCommand::SignOut, message: "no".into() }).is_empty());
    assert!(!st.signin.busy(&id));
    // Keep `ending` set after a failure and this send is still refused.
    assert!(st.send_message(&chat_of("!a")));
    assert_eq!(st.hold.len(), 1);
    assert_eq!(st.composer.text(&chat_of("!a")), "");
}

// spec: CHAT-575
#[test]
fn chat_575_a_message_whose_write_failed_at_the_drop_out_is_written_when_the_account_returns_and_at_the_end() {
    let dir = TestDir::new("chat-575-late");
    let (sub, probe) = (dir.path().join("sub"), a_probe(&dir));
    let place = sub.join(FILE_NAME);
    let mut st = ChatState::new().with_undelivered(Undelivered::new(place.clone()));
    st.attach(entry("a"), Ok(Box::new(probe.clone())));
    probe.push(ChatUpdate::Rooms(vec![the_room("!a", Encryption::Encrypted)]));
    st.poll();
    // a FILE where the folder of the file should be: the write fails (also for root), and works when it is removed
    std::fs::write(&sub, b"in the way").unwrap();
    send(&mut st, "!a", "kept late");
    st.sync_accounts(&[]);
    assert!(said(&st, "kept only until Shale is closed") && !place.exists(), "told, and not written: {:?}", st.messages);
    std::fs::remove_file(&sub).unwrap();
    bring_back_a(&mut st, &dir, &[entry("a")]);
    assert!(said(&st, "was not sent because the account was not in the settings"), "the notice cleared `withheld`: {:?}", st.messages);
    // Use `|| self.withheld() > 0` instead of `|| !self.restored.is_empty()` in `Undelivered::needs_file` and nothing asks for a file any more: it is lost at the end.
    st.finish_undelivered();
    assert!(has(&std::fs::read(&place).expect("the file"), "kept late"), "the box still holds it, so the file keeps it");
    // the box is emptied before the end: no file is left, and asking again creates none and fails with none
    st.composer.draft(&chat_of("!a")).text.clear();
    st.finish_undelivered();
    assert!(!place.exists());
    // the folder that the write made is empty now: asking again with nothing to keep creates nothing, and does not fail
    std::fs::remove_dir(&sub).unwrap();
    st.finish_undelivered();
    assert!(!place.exists() && !sub.exists(), "writing an empty list creates neither the file nor its folder");
}
