//! The tests of the file of chat messages that could not leave (CHAT-565, SEC-102, #1477). No real keyring, no real data folder, no clock.

use super::*;
use crate::chat::composer::reply::ReplyOf;
use crate::chat::rooms::room;
use crate::chat::state::testing::entry;
use crate::chat::state::{ChatState, QuitAnswer};
use crate::chat::{ChatCommand, ChatSource, ChatUpdate, Encryption, Outgoing, RoomDiff, RoomKind, RoomSummary};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use test_dir::TestDir;

/// A key store of the test's own: what the keyring would hold, and what it was asked.
#[derive(Clone, Default)]
struct FakeKeys {
    stored: Arc<Mutex<Option<String>>>,
    /// the keyring refuses to keep a new key (no keyring, or the unlock was cancelled)
    refuse: Arc<AtomicBool>,
    made: Arc<AtomicUsize>,
    forgotten: Arc<AtomicBool>,
    /// the keyring refuses everything (a prompt dismissed, locked, a timeout): no key, no probe, no new key
    refuse_all: Arc<AtomicBool>,
    /// how many of the next `find` calls get no answer
    fail_finds: Arc<AtomicUsize>,
    finds: Arc<AtomicUsize>,
    make_calls: Arc<AtomicUsize>,
}

impl Keys for FakeKeys {
    fn find(&self) -> Option<Secret> {
        self.finds.fetch_add(1, Ordering::SeqCst);
        if self.refuse_all.load(Ordering::SeqCst) || self.fail_finds.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok() {
            return None;
        }
        self.stored.lock().unwrap().as_deref().map(Secret::new)
    }
    fn answers(&self) -> bool {
        !self.refuse_all.load(Ordering::SeqCst)
    }
    fn make(&self) -> Option<Secret> {
        self.make_calls.fetch_add(1, Ordering::SeqCst);
        if self.refuse.load(Ordering::SeqCst) || self.refuse_all.load(Ordering::SeqCst) {
            return None;
        }
        self.made.fetch_add(1, Ordering::SeqCst);
        let key = crypt::new_key().unwrap();
        *self.stored.lock().unwrap() = Some(key.as_str().to_string());
        Some(Secret::new(&key))
    }
    fn forget(&self) {
        *self.stored.lock().unwrap() = None;
        self.forgotten.store(true, Ordering::SeqCst);
    }
}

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
fn start(dir: &TestDir, keys: &FakeKeys) -> (ChatState, Probe) {
    start_with(dir, keys, Encryption::Encrypted)
}

/// The same, with the rooms as encrypted as `encryption` says.
fn start_with(dir: &TestDir, keys: &FakeKeys, encryption: Encryption) -> (ChatState, Probe) {
    let file = dir.path().join(FILE_NAME);
    let probe = Probe { file: file.clone(), given: Arc::default(), updates: Arc::default() };
    let mut st = ChatState::new().with_undelivered(Undelivered::new(file, Arc::new(keys.clone())));
    st.attach(entry("a"), Ok(Box::new(probe.clone())));
    probe.push(ChatUpdate::Rooms(vec![the_room("!a", encryption), the_room("!b", encryption)]));
    st.poll();
    (st, probe)
}

/// The same, after the reading of the file of the last run is in.
fn restart(dir: &TestDir, keys: &FakeKeys) -> (ChatState, Probe) {
    let (mut st, probe) = start(dir, keys);
    st.undelivered.settle();
    st.poll();
    (st, probe)
}

/// The person writes `text` in the box of `room` and sends it: it is held, and the key is asked for.
fn send(st: &mut ChatState, room: &str, text: &str) {
    st.composer.draft(&chat_of(room)).text = text.into();
    assert!(st.send_message(&chat_of(room)), "the message was taken out of the box");
}

/// The end: the key has had its time, then what the end of the program does (the file first, then the hand over).
fn end(st: &mut ChatState) {
    st.undelivered.settle();
    st.answer_quit(QuitAnswer::SendNow);
    st.poll();
}

/// What the file of `dir` holds, read the way the next start reads it.
fn kept(dir: &TestDir, keys: &FakeKeys) -> Result<Vec<Entry>, String> {
    let mut u = Undelivered::new(dir.path().join(FILE_NAME), Arc::new(keys.clone()));
    u.settle();
    u.take_loaded().unwrap_or(Ok(vec![]))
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

// spec: SEC-102
#[test]
fn sec_102_the_file_round_trips_and_a_fresh_nonce_makes_every_write_different() {
    let key = crypt::key_bytes(&crypt::new_key().unwrap()).unwrap();
    let plain = b"{\"entries\":[]} some text";
    let (a, b) = (crypt::seal(&key, plain).unwrap(), crypt::seal(&key, plain).unwrap());
    assert_ne!(a, b, "a fresh random nonce for each write");
    assert_eq!(&crypt::open(&key, &a).unwrap()[..], plain);
    assert!(!has(&a, "some text"), "the text is not in the file");
    assert_eq!(&a[..4], b"SHLU");
    assert_eq!(crypt::key_bytes("xyz"), None);
    assert_eq!(crypt::new_key().unwrap().len(), crypt::KEY_BYTES * 2);
}

// spec: SEC-102
#[test]
fn sec_102_a_changed_byte_anywhere_a_wrong_key_and_a_cut_file_are_all_refused() {
    let key = crypt::key_bytes(&crypt::new_key().unwrap()).unwrap();
    let other = crypt::key_bytes(&crypt::new_key().unwrap()).unwrap();
    let sealed = crypt::seal(&key, b"hello, a message").unwrap();
    for i in 0..sealed.len() {
        let mut bad = sealed.clone();
        bad[i] ^= 1;
        assert!(crypt::open(&key, &bad).is_err(), "a changed byte {i} is refused");
    }
    assert!(crypt::open(&other, &sealed).is_err(), "another key");
    for n in 0..sealed.len() {
        assert!(crypt::open(&key, &sealed[..n]).is_err(), "a file cut to {n} bytes");
    }
    assert!(crypt::open(&key, &[]).is_err());
}

// spec: CHAT-565, SEC-102
#[test]
fn chat_565_the_file_is_written_before_the_hand_over_holds_every_message_and_has_no_plain_text() {
    let (dir, keys) = (TestDir::new("chat-565-file"), FakeKeys::default());
    let (mut st, probe) = start(&dir, &keys);
    send(&mut st, "!a", "the secret words of the first");
    send(&mut st, "!b", "and of the second");
    assert!(file_bytes(&dir).is_none(), "nothing is written while the messages are only held");
    end(&mut st);
    assert_eq!(probe.given(), ["the secret words of the first", "and of the second"]);
    assert!(probe.given.lock().unwrap().iter().all(|(_, file)| *file), "the file was on disk when each message was handed over");
    let bytes = file_bytes(&dir).expect("the file");
    for needle in ["secret words", "second", "!a", "!b", "matrix:@a:x", "Room"] {
        assert!(!has(&bytes, needle), "{needle} is not in the file in plain");
    }
    assert_eq!(keys.made.load(Ordering::SeqCst), 1, "one key, made once");
}

// spec: CHAT-565
#[test]
fn chat_565_the_end_with_a_source_that_never_confirms_confirms_some_and_confirms_all() {
    // never: both stay, marked as maybe sent
    let (dir, keys) = (TestDir::new("chat-565-never"), FakeKeys::default());
    let (mut st, _probe) = start(&dir, &keys);
    send(&mut st, "!a", "one");
    send(&mut st, "!b", "two");
    end(&mut st);
    st.finish_undelivered();
    let (mut again, probe) = restart(&dir, &keys);
    assert_eq!((again.composer.text(&chat_of("!a")), again.composer.text(&chat_of("!b"))), ("one", "two"));
    assert!(said(&again, "Room !a") && said(&again, "may have been sent after all: look in the room first"), "{:?}", again.messages);
    assert!(probe.given().is_empty(), "never sent by itself");
    again.tick_hold();
    assert!(probe.given().is_empty());
    // some: the room that was confirmed has nothing in the file
    let (dir, keys) = (TestDir::new("chat-565-some"), FakeKeys::default());
    let (mut st, probe) = start(&dir, &keys);
    send(&mut st, "!a", "one");
    send(&mut st, "!b", "two");
    st.undelivered.settle();
    st.answer_quit(QuitAnswer::SendNow);
    probe.push(ChatUpdate::Queued { room: "!a".into() });
    st.poll();
    st.finish_undelivered();
    let (again, _) = restart(&dir, &keys);
    assert_eq!((again.composer.text(&chat_of("!a")), again.composer.text(&chat_of("!b"))), ("", "two"));
    // all: the file is gone
    let (dir, keys) = (TestDir::new("chat-565-all"), FakeKeys::default());
    let (mut st, probe) = start(&dir, &keys);
    send(&mut st, "!a", "one");
    send(&mut st, "!b", "two");
    st.undelivered.settle();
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
    let (dir, keys) = (TestDir::new("chat-565-room"), FakeKeys::default());
    let (mut st, probe) = start(&dir, &keys);
    send(&mut st, "!a", "first");
    send(&mut st, "!a", "second");
    st.undelivered.settle();
    st.answer_quit(QuitAnswer::SendNow);
    probe.push(ChatUpdate::Queued { room: "!a".into() });
    st.poll();
    assert!(file_bytes(&dir).is_some(), "one confirmation of two: it is not known which, so neither leaves the file");
    // the second is refused (its text comes back): the one confirmation was the first's, which leaves; the refused stays, as not sent
    probe.push(ChatUpdate::NotSent { room: "!a".into(), message: Outgoing { body: "second".into(), html: None }, why: "The room is gone.".into() });
    st.poll();
    st.finish_undelivered();
    let (again, _) = restart(&dir, &keys);
    assert_eq!(again.composer.text(&chat_of("!a")), "second");
    assert!(said(&again, "was not sent again") && !said(&again, "may have been sent"), "{:?}", again.messages);
}

// spec: CHAT-565
#[test]
fn chat_565_with_no_key_nothing_is_written_and_the_message_is_tried_as_before() {
    let (dir, keys) = (TestDir::new("chat-565-nokey"), FakeKeys::default());
    keys.refuse.store(true, Ordering::SeqCst);
    let (mut st, probe) = start(&dir, &keys);
    send(&mut st, "!a", "no key for this");
    end(&mut st);
    st.finish_undelivered();
    assert_eq!(probe.given(), ["no key for this"], "handed over as before");
    assert!(files_in(&dir).is_empty(), "nothing at all was written: {:?}", files_in(&dir));
}

// spec: CHAT-565
#[test]
fn chat_565_what_is_only_typed_is_never_kept_and_a_window_without_a_place_keeps_nothing() {
    let (dir, keys) = (TestDir::new("chat-565-typed"), FakeKeys::default());
    let (mut st, _probe) = start(&dir, &keys);
    st.composer.draft(&chat_of("!a")).text = "only typed, never sent".into();
    end(&mut st);
    st.finish_undelivered();
    assert!(files_in(&dir).is_empty() && keys.made.load(Ordering::SeqCst) == 0, "no key is made for text that was not sent");
    let mut none = ChatState::new();
    none.attach(entry("a"), Ok(Box::new(Probe { file: dir.path().join("x"), given: Arc::default(), updates: Arc::default() })));
    none.keep_undelivered();
    none.finish_undelivered();
    assert!(files_in(&dir).is_empty());
}

// spec: CHAT-565
#[test]
fn chat_565_after_discard_nothing_is_kept() {
    let (dir, keys) = (TestDir::new("chat-565-discard"), FakeKeys::default());
    let (mut st, probe) = start(&dir, &keys);
    send(&mut st, "!a", "discarded");
    st.undelivered.settle();
    st.answer_quit(QuitAnswer::Discard);
    st.poll();
    st.finish_undelivered();
    assert!(probe.given().is_empty() && files_in(&dir).is_empty());
}

// spec: CHAT-565
#[test]
fn chat_565_a_message_comes_back_once_into_its_own_box_also_after_a_second_start() {
    let (dir, keys) = (TestDir::new("chat-565-once"), FakeKeys::default());
    let (mut st, _probe) = start(&dir, &keys);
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
    let (mut second, probe) = restart(&dir, &keys);
    assert_eq!(second.composer.text(&chat_of("!a")), "room message");
    assert_eq!((second.composer.text(&chat_of("!b")), second.composer.text(thread.clone())), ("reply text", "in the thread"));
    assert_eq!(second.composer.replying(&chat_of("!b")).map(|r| r.event.as_str()), Some("$e:x"), "the strip of the reply is back");
    second.finish_undelivered();
    // start 3: not twice. The person changes one letter in one box, sends from another, and empties the thread's box.
    let (mut third, probe3) = restart(&dir, &keys);
    assert_eq!((third.composer.text(&chat_of("!a")), third.composer.text(&chat_of("!b")), third.composer.text(thread.clone())), ("room message", "reply text", "in the thread"), "once, not twice");
    third.composer.draft(&chat_of("!a")).text = "room messagE".into();
    third.composer.draft(&thread).text.clear();
    third.clock = 100.0;
    assert!(third.send_message(&chat_of("!b")));
    third.clock = 200.0;
    third.tick_hold();
    third.poll();
    // (the message that was sent from its box is not in the file in this run already, a crash now does not bring it back)
    let in_file = kept(&dir, &keys).unwrap();
    assert!(in_file.iter().all(|e| e.room != "!b" || e.may_have_been_sent), "{in_file:?}");
    probe3.push(ChatUpdate::Queued { room: "!b".into() });
    third.poll();
    third.finish_undelivered();
    let texts: Vec<String> = kept(&dir, &keys).unwrap().into_iter().map(|e| e.text).collect();
    assert_eq!(texts, ["room message"], "an edited one stays with its first text; the sent one and the emptied one are gone");
    let (fourth, _) = restart(&dir, &keys);
    assert_eq!((fourth.composer.text(&chat_of("!a")), fourth.composer.text(&chat_of("!b")), fourth.composer.text(thread)), ("room message", "", ""));
    assert!(probe.given().is_empty() && probe3.given() == ["reply text"], "only what the person sent went out");
}

// spec: CHAT-565
#[test]
fn chat_565_an_undone_message_and_a_refused_one_that_came_back_to_its_box_are_still_kept() {
    let (dir, keys) = (TestDir::new("chat-565-undo"), FakeKeys::default());
    let (mut st, _probe) = start(&dir, &keys);
    send(&mut st, "!a", "keep me");
    end(&mut st);
    st.finish_undelivered();
    let (mut second, probe) = restart(&dir, &keys);
    // sent from the box and undone: the text is back, the file still has it
    assert!(second.send_message(&chat_of("!a")));
    second.undo_held(0);
    assert_eq!(second.composer.text(&chat_of("!a")), "keep me");
    second.finish_undelivered();
    assert_eq!(kept(&dir, &keys).unwrap().len(), 1);
    // sent from the box, handed over, refused: back in the box, and kept
    second.clock = 100.0;
    assert!(second.send_message(&chat_of("!a")));
    second.clock = 200.0;
    second.tick_hold();
    probe.push(ChatUpdate::NotSent { room: "!a".into(), message: Outgoing { body: "keep me".into(), html: None }, why: "The room is gone.".into() });
    second.poll();
    assert_eq!(second.composer.text(&chat_of("!a")), "keep me");
    second.finish_undelivered();
    let list = kept(&dir, &keys).unwrap();
    assert_eq!((list.len(), list[0].text.as_str(), list[0].may_have_been_sent), (1, "keep me", false), "{list:?}");
}

// spec: CHAT-565
#[test]
fn chat_565_a_message_that_is_restored_and_sent_again_is_listed_once() {
    let (dir, keys) = (TestDir::new("chat-565-twice"), FakeKeys::default());
    let (mut st, _probe) = start(&dir, &keys);
    send(&mut st, "!a", "one");
    end(&mut st);
    st.finish_undelivered();
    let (mut second, _p) = restart(&dir, &keys);
    second.composer.draft(&chat_of("!a")).text.push_str("\nand more");
    assert!(second.send_message(&chat_of("!a")));
    second.undelivered.settle();
    second.keep_undelivered();
    let list = kept(&dir, &keys).unwrap();
    assert_eq!(list.len(), 1, "{list:?}");
    assert!(list[0].text.contains("and more"));
}

// spec: CHAT-565
#[test]
fn chat_565_a_key_that_is_missing_at_the_start_leaves_the_file_alone_and_it_comes_back_with_the_key() {
    let (dir, keys) = (TestDir::new("chat-565-waiting"), FakeKeys::default());
    let (mut st, _probe) = start(&dir, &keys);
    send(&mut st, "!a", "waits for the key");
    end(&mut st);
    let before = file_bytes(&dir).unwrap();
    let key = keys.stored.lock().unwrap().clone();
    *keys.stored.lock().unwrap() = None;
    // start 2 without the key: one notice, nothing set aside, nothing restored
    let (mut second, probe) = restart(&dir, &keys);
    second.poll();
    assert_eq!(second.messages.iter().filter(|m| m.contains("still kept")).count(), 1, "{:?}", second.messages);
    assert_eq!(second.composer.text(&chat_of("!a")), "");
    // the end: nothing writes or removes it, also not with nothing to keep, nor when everything is removed
    second.finish_undelivered();
    second.keep_undelivered();
    assert_eq!(file_bytes(&dir).unwrap(), before, "the file is byte for byte the same");
    assert_eq!(files_in(&dir), [FILE_NAME]);
    assert!(probe.given().is_empty());
    // start 3, the key is back: restored
    *keys.stored.lock().unwrap() = key;
    let (third, _) = restart(&dir, &keys);
    assert_eq!(third.composer.text(&chat_of("!a")), "waits for the key");
}

// spec: CHAT-565
#[test]
fn chat_565_a_key_that_comes_back_when_a_message_is_held_reads_the_waiting_file_and_makes_no_new_key() {
    let (dir, keys) = (TestDir::new("chat-565-late"), FakeKeys::default());
    let (mut st, _probe) = start(&dir, &keys);
    send(&mut st, "!a", "first run");
    end(&mut st);
    let key = keys.stored.lock().unwrap().clone();
    *keys.stored.lock().unwrap() = None;
    let (mut second, _p) = restart(&dir, &keys);
    // the keyring answers again: a message is held, and the worker finds the key and reads the file
    *keys.stored.lock().unwrap() = key;
    send(&mut second, "!b", "second run");
    second.undelivered.settle();
    second.poll();
    assert_eq!(second.composer.text(&chat_of("!a")), "first run");
    assert_eq!(keys.made.load(Ordering::SeqCst), 1, "no new key was made");
    assert_eq!(files_in(&dir), [FILE_NAME]);
}

// spec: CHAT-565
#[test]
fn chat_565_a_key_that_is_still_missing_when_a_message_is_held_is_gone_so_the_file_is_set_aside_and_a_new_key_is_made() {
    let (dir, keys) = (TestDir::new("chat-565-gone"), FakeKeys::default());
    let (mut st, _probe) = start(&dir, &keys);
    send(&mut st, "!a", "first run");
    end(&mut st);
    keys.forget();
    let (mut second, _p) = restart(&dir, &keys);
    assert_eq!(files_in(&dir), [FILE_NAME], "not set aside at the start");
    send(&mut second, "!b", "second run");
    second.undelivered.settle();
    second.poll();
    assert!(said(&second, "could not be restored") && said(&second, "not in the system keyring"), "{:?}", second.messages);
    assert_eq!(keys.made.load(Ordering::SeqCst), 2, "a new key, made only after the file was set aside");
    let files = files_in(&dir);
    assert!(files.len() == 1 && files[0].starts_with(&format!("{FILE_NAME}.broken-")), "{files:?}");
    // the new key keeps what is sent now
    end(&mut second);
    assert_eq!(kept(&dir, &keys).unwrap().len(), 1);
}

// spec: CHAT-565
#[test]
fn chat_565_the_messages_of_an_account_that_is_not_in_the_settings_stay_in_the_file() {
    let (dir, keys) = (TestDir::new("chat-565-unknown"), FakeKeys::default());
    let (mut st, _probe) = start(&dir, &keys);
    send(&mut st, "!a", "of an account");
    end(&mut st);
    st.finish_undelivered();
    // a start whose settings could not be read: no account
    let mut none = ChatState::new().with_undelivered(Undelivered::new(dir.path().join(FILE_NAME), Arc::new(keys.clone())));
    none.undelivered.settle();
    none.poll();
    none.sync_accounts(&[]);
    none.poll();
    assert!(none.messages.is_empty(), "no notice: {:?}", none.messages);
    none.finish_undelivered();
    let (again, _) = restart(&dir, &keys);
    assert_eq!(again.composer.text(&chat_of("!a")), "of an account");
}

// spec: CHAT-565
#[test]
fn chat_565_a_confirmation_that_never_comes_does_not_hold_back_the_later_messages_of_a_new_source() {
    let (dir, keys) = (TestDir::new("chat-565-frozen"), FakeKeys::default());
    let (mut st, _probe) = start(&dir, &keys);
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
    st.undelivered.settle();
    st.answer_quit(QuitAnswer::SendNow);
    st.finish_undelivered();
    let texts: Vec<String> = kept(&dir, &keys).unwrap().into_iter().map(|e| e.text).collect();
    assert_eq!(texts, ["m1"], "only the first, whose confirmation was lost, is kept");
}

// spec: CHAT-565
#[test]
fn chat_565_the_writer_keeps_the_newest_messages_that_the_reader_accepts() {
    let (dir, keys) = (TestDir::new("chat-565-limits"), FakeKeys::default());
    let mut u = Undelivered::new(dir.path().join(FILE_NAME), Arc::new(keys.clone()));
    u.want_key();
    u.settle();
    let entry_of = |text: String| Entry { account: "acct".into(), room: "!r".into(), thread: None, text, edit: None, reply: None, encrypted: true, may_have_been_sent: true, body: String::new(), frozen: false };
    let many: Vec<Entry> = (0..600).map(|i| entry_of(format!("m{i}"))).collect();
    u.write(&many).unwrap();
    let list = kept(&dir, &keys).unwrap();
    assert_eq!((list.len(), list[0].text.as_str(), list[499].text.as_str()), (500, "m100", "m599"));
    let big: Vec<Entry> = (0..3).map(|i| entry_of(format!("{i}{}", "x".repeat(1_572_864)))).collect();
    u.write(&big).unwrap();
    let list = kept(&dir, &keys).unwrap();
    assert_eq!(list.len(), 2, "the oldest does not fit");
    assert!(list[0].text.starts_with('1') && list[1].text.starts_with('2'));
}

// spec: CHAT-565, CHAT-514
#[test]
fn chat_565_a_message_of_a_room_that_is_not_encrypted_any_more_comes_back_as_a_draft_with_the_warning() {
    let (dir, keys) = (TestDir::new("chat-565-plain"), FakeKeys::default());
    let (mut st, _probe) = start(&dir, &keys);
    send(&mut st, "!a", "was encrypted");
    end(&mut st);
    st.finish_undelivered();
    let (mut again, probe2) = start_with(&dir, &keys, Encryption::Plain);
    again.undelivered.settle();
    again.poll();
    assert_eq!(again.composer.text(&chat_of("!a")), "was encrypted");
    assert!(said(&again, "not encrypted any more"), "{:?}", again.messages);
    assert!(again.hold.is_empty() && probe2.given().is_empty(), "it does not go out by itself");
}

// spec: CHAT-565
#[test]
fn chat_565_a_damaged_file_a_wrong_key_a_cut_file_and_a_file_that_is_too_big_are_told_and_set_aside_once() {
    fn written(tag: &str) -> (TestDir, FakeKeys) {
        let (dir, keys) = (TestDir::new(tag), FakeKeys::default());
        let (mut st, _p) = start(&dir, &keys);
        send(&mut st, "!a", "will be damaged");
        end(&mut st);
        (dir, keys)
    }
    type Damage = fn(&TestDir, &FakeKeys);
    let damages: [(&str, Damage); 4] = [
        ("flipped", |d, _| {
            let mut b = file_bytes(d).unwrap();
            let last = b.len() - 1;
            b[last] ^= 1;
            crate::fsutil::write_atomic(&d.path().join(FILE_NAME), &b).unwrap();
        }),
        ("cut", |d, _| {
            let b = file_bytes(d).unwrap();
            crate::fsutil::write_atomic(&d.path().join(FILE_NAME), &b[..b.len() / 2]).unwrap();
        }),
        ("other-key", |_, k| *k.stored.lock().unwrap() = Some(crypt::new_key().unwrap().as_str().to_string())),
        ("too-big", |d, _| crate::fsutil::write_atomic(&d.path().join(FILE_NAME), &vec![7u8; crate::limits::MAX_CHAT_UNDELIVERED_BYTES + 1]).unwrap()),
    ];
    for (name, damage) in damages {
        let (dir, keys) = written(&format!("chat-565-bad-{name}"));
        damage(&dir, &keys);
        let (st, probe) = restart(&dir, &keys);
        assert!(said(&st, "could not be restored"), "{name}: {:?}", st.messages);
        assert_eq!(st.composer.text(&chat_of("!a")), "", "{name}");
        assert!(probe.given().is_empty());
        let files = files_in(&dir);
        assert!(files.len() == 1 && files[0].starts_with(&format!("{FILE_NAME}.broken-")), "{name}: the file was set aside once: {files:?}");
        // the next start finds nothing: no loop
        let (again, _) = restart(&dir, &keys);
        assert!(again.messages.is_empty() && files_in(&dir) == files, "{name}: {:?}", again.messages);
    }
}

// spec: CHAT-565
#[test]
fn chat_565_removing_an_account_deletes_its_messages_and_the_last_one_takes_the_file_and_the_key() {
    let (dir, keys) = (TestDir::new("chat-565-removed"), FakeKeys::default());
    let (mut st, _probe) = start(&dir, &keys);
    let other = Probe { file: dir.path().join(FILE_NAME), given: Arc::default(), updates: Arc::default() };
    st.attach(entry("b"), Ok(Box::new(other.clone())));
    other.push(ChatUpdate::Rooms(vec![the_room("!a", Encryption::Encrypted)]));
    st.poll();
    send(&mut st, "!a", "of account a");
    st.composer.draft(&crate::chat::ChatRef { account: entry("b").id, room: "!a".into() }).text = "of account b".into();
    assert!(st.send_message(&crate::chat::ChatRef { account: entry("b").id, room: "!a".into() }));
    end(&mut st);
    st.finish_undelivered();
    let (mut again, _) = restart(&dir, &keys);
    again.attach(entry("b"), Ok(Box::new(other.clone())));
    again.poll();
    // a is removed: only b's message stays in the file
    again.sync_accounts(&[entry("b")]);
    let b = crate::chat::ChatRef { account: entry("b").id, room: "!a".into() };
    assert_eq!(again.composer.text(&b), "of account b");
    assert!(file_bytes(&dir).is_some() && !keys.forgotten.load(Ordering::SeqCst));
    // the last account goes: no file, and the key is forgotten
    again.sync_accounts(&[]);
    assert!(file_bytes(&dir).is_none());
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !keys.forgotten.load(Ordering::SeqCst) && std::time::Instant::now() < until {
        std::thread::yield_now();
    }
    assert!(keys.forgotten.load(Ordering::SeqCst), "the key is removed from the keyring");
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
fn chat_565_a_keyring_that_refuses_is_no_proof_that_the_key_is_gone_and_asks_again_only_at_the_next_held_message() {
    let (dir, keys) = (TestDir::new("chat-565-refusing"), FakeKeys::default());
    let (mut st, _probe) = start(&dir, &keys);
    send(&mut st, "!a", "first run");
    end(&mut st);
    let before = file_bytes(&dir).unwrap();
    keys.refuse_all.store(true, Ordering::SeqCst);
    let (mut second, _p) = restart(&dir, &keys);
    let base = keys.finds.load(Ordering::SeqCst);
    // a message is held: the worker asks, the keyring does not answer, nothing is touched and nothing is made
    send(&mut second, "!b", "second run");
    second.undelivered.settle();
    second.poll();
    assert_eq!(file_bytes(&dir).unwrap(), before, "the file is byte for byte the same");
    assert_eq!((keys.make_calls.load(Ordering::SeqCst), keys.made.load(Ordering::SeqCst)), (1, 1), "no key was made (the one of the first run)");
    assert_eq!(files_in(&dir), [FILE_NAME]);
    let asked = keys.finds.load(Ordering::SeqCst);
    assert_eq!(asked, base + 1);
    // many frames: the keyring is not asked again by itself
    for _ in 0..50 {
        second.poll();
    }
    assert_eq!(keys.finds.load(Ordering::SeqCst), asked, "not asked again in every frame");
    // the next held message asks once more
    send(&mut second, "!b", "third message");
    second.undelivered.settle();
    assert_eq!(keys.finds.load(Ordering::SeqCst), asked + 1);
    assert_eq!(file_bytes(&dir).unwrap(), before);
    // and the end writes nothing over it
    second.keep_undelivered();
    second.finish_undelivered();
    assert_eq!(file_bytes(&dir).unwrap(), before);
}

// spec: CHAT-565
#[test]
fn chat_565_a_first_refusal_followed_by_the_key_after_the_probe_reads_the_file_and_sets_nothing_aside() {
    let (dir, keys) = (TestDir::new("chat-565-probe"), FakeKeys::default());
    let (mut st, _probe) = start(&dir, &keys);
    send(&mut st, "!a", "first run");
    end(&mut st);
    keys.fail_finds.store(1, Ordering::SeqCst);
    let (mut second, _p) = restart(&dir, &keys);
    // (the start got no key; now the first look of the worker is refused too, the probe works, the second look finds it)
    keys.fail_finds.store(1, Ordering::SeqCst);
    send(&mut second, "!b", "second run");
    second.undelivered.settle();
    second.poll();
    assert_eq!(second.composer.text(&chat_of("!a")), "first run");
    assert_eq!(files_in(&dir), [FILE_NAME], "nothing was set aside");
    assert_eq!(keys.made.load(Ordering::SeqCst), 1, "no new key");
}

// spec: CHAT-565
#[test]
fn chat_565_a_change_in_the_run_keeps_a_restored_message_whose_box_was_just_emptied_and_the_end_lets_it_go() {
    let (dir, keys) = (TestDir::new("chat-565-flush"), FakeKeys::default());
    let (mut st, _probe) = start(&dir, &keys);
    send(&mut st, "!a", "restored one");
    end(&mut st);
    st.finish_undelivered();
    let (mut second, probe) = restart(&dir, &keys);
    assert_eq!(second.composer.text(&chat_of("!a")), "restored one");
    second.composer.draft(&chat_of("!a")).text.clear();
    // a message of another room is sent and confirmed: the file is written again
    send(&mut second, "!b", "other room");
    second.clock = 100.0;
    second.tick_hold();
    probe.push(ChatUpdate::Queued { room: "!b".into() });
    second.poll();
    let texts: Vec<String> = kept(&dir, &keys).unwrap().into_iter().map(|e| e.text).collect();
    assert_eq!(texts, ["restored one"], "still in the file: a crash now loses nothing");
    second.finish_undelivered();
    assert!(kept(&dir, &keys).unwrap().is_empty(), "at the end the empty box lets it go");
}

// spec: CHAT-565
#[test]
fn chat_565_only_the_shale_with_the_instance_lock_keeps_messages() {
    assert!(keeps(true, true));
    assert!(!keeps(true, false), "a second Shale keeps nothing");
    assert!(!keeps(false, true), "a window that is not real keeps nothing");
    assert!(!keeps(false, false));
}
