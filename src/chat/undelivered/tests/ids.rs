//! The wait for the add-on's answer about the ID of a message or a file (EXT-414, CHAT-565, #1545), with a source that takes IDs and answers as the test says.

use super::*;
use crate::chat::composer::BoxRef;
use crate::chat::state::unconfirmed::{CHECKING, LIMIT};
use crate::chat::StoredAnswer;

/// What the source was given, each with its ID.
type Given = Vec<(ChatCommand, Option<String>)>;

/// The questions it was asked: what to ask about, what to forget.
type Questions = Vec<(Vec<String>, Vec<String>)>;

/// A source that takes IDs: what it was given (with the ID), the questions it was asked, and the updates to give back.
#[derive(Clone, Default)]
struct IdProbe {
    sent: Arc<Mutex<Given>>,
    asked: Arc<Mutex<Questions>>,
    updates: Arc<Mutex<Vec<ChatUpdate>>>,
}

impl ChatSource for IdProbe {
    fn command(&mut self, cmd: ChatCommand) {
        match cmd {
            ChatCommand::StoredIds { ask, forget } => self.asked.lock().unwrap().push((ask, forget)),
            other => self.sent.lock().unwrap().push((other, None)),
        }
    }
    fn command_with_id(&mut self, cmd: ChatCommand, send_id: String) {
        self.sent.lock().unwrap().push((cmd, Some(send_id)));
    }
    fn takes_ids(&self) -> bool {
        true
    }
    fn poll(&mut self) -> Vec<ChatUpdate> {
        std::mem::take(&mut *self.updates.lock().unwrap())
    }
}

impl IdProbe {
    fn push(&self, u: ChatUpdate) {
        self.updates.lock().unwrap().push(u);
    }
    fn ids(&self) -> Vec<String> {
        self.sent.lock().unwrap().iter().filter_map(|(_, id)| id.clone()).collect()
    }
    fn bodies(&self) -> Vec<String> {
        self.sent.lock().unwrap().iter().filter_map(|(c, _)| if let ChatCommand::Send { message, .. } = c { Some(message.body.clone()) } else { None }).collect()
    }
    fn asked(&self) -> Questions {
        self.asked.lock().unwrap().clone()
    }
}

fn start_ids(dir: &TestDir) -> (ChatState, IdProbe) {
    let probe = IdProbe::default();
    let mut st = ChatState::new().with_undelivered(Undelivered::new(dir.path().join(FILE_NAME)));
    st.attach(entry("a"), Ok(Box::new(probe.clone())));
    probe.push(ChatUpdate::Rooms(vec![the_room("!a", Encryption::Encrypted), the_room("!b", Encryption::Encrypted)]));
    st.poll();
    (st, probe)
}

fn the_box() -> BoxRef {
    BoxRef::from(&chat_of("!a"))
}

/// The add-on stopped: the connection is over and nothing the source still holds.
fn over(st: &mut ChatState, probe: &IdProbe) {
    probe.push(ChatUpdate::ConnectionOver { held_messages: 0, held_files: 0 });
    st.poll();
}

fn answer(st: &mut ChatState, probe: &IdProbe, ask: &[String], answer: StoredAnswer) {
    probe.push(ChatUpdate::StoredIds { ask: ask.to_vec(), answer });
    st.poll();
}

fn late(id: Option<&str>, update: ChatUpdate) -> ChatUpdate {
    let inner = match id {
        Some(id) => ChatUpdate::Identified { send_id: id.into(), update: Box::new(update) },
        None => update,
    };
    ChatUpdate::Earlier(Box::new(inner))
}

fn queued() -> ChatUpdate {
    ChatUpdate::Queued { room: "!a".into() }
}

/// What a message that waits looks like to the person: the line is at its box and nothing was said.
fn waits(st: &ChatState) -> bool {
    st.checking_lines(&the_box()) == [CHECKING.to_string()] && st.messages.is_empty()
}

// spec: EXT-414
#[test]
fn ext_414_a_message_is_given_with_a_random_id_made_by_shale_that_is_in_its_entry_and_not_in_its_text() {
    // To fail: derive the ID from the text, or give the source the command without the ID (`send_with_id`).
    let dir = TestDir::new("ext-414-id");
    let (mut st, probe) = start_ids(&dir);
    hand_over(&mut st, "!a", "same words");
    hand_over(&mut st, "!a", "same words");
    let ids = probe.ids();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1], "two messages of the same text have their own IDs");
    assert!(ids.iter().all(|i| i.len() == 32 && i.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))), "{ids:?}");
    assert!(probe.bodies().iter().all(|t| t == "same words"), "the ID is not in the text");
    let kept: Vec<Option<String>> = st.undelivered.sent.iter().map(|e| e.send_id.clone()).collect();
    assert_eq!(kept, [Some(ids[0].clone()), Some(ids[1].clone())]);
}

// spec: EXT-414
#[test]
fn ext_414_a_source_that_takes_no_ids_gets_none_is_never_asked_and_nothing_waits() {
    // To fail: give an ID to a source whose `takes_ids` is false (`new_send_id`).
    let dir = TestDir::new("ext-414-old");
    let (mut st, probe) = start(&dir);
    hand_over(&mut st, "!a", "x");
    probe.push(ChatUpdate::ConnectionOver { held_messages: 0, held_files: 0 });
    st.poll();
    st.clock += 1000.0;
    st.tick_unconfirmed();
    assert!(st.undelivered.sent[0].send_id.is_none() && st.checking_lines(&the_box()).is_empty() && st.unconfirmed_wake_in().is_none());
    assert!(st.messages.is_empty(), "as after #1541: nothing is said while the add-on is not asked");
}

// spec: EXT-414, CHAT-565
#[test]
fn ext_414_after_a_stop_the_entry_waits_with_its_line_from_the_first_frame_and_stored_is_silent_and_gone_from_the_file() {
    // To fail: leave `unconfirmed_start` out of the `ConnectionOver` branch of `outcome`, or `take_id` out of `settled`, or let `settled` say something.
    let dir = TestDir::new("ext-414-stored");
    let (mut st, probe) = start_ids(&dir);
    hand_over(&mut st, "!a", "x");
    st.keep_undelivered();
    over(&mut st, &probe);
    let id = probe.ids().remove(0);
    assert!(waits(&st), "the line stands at the box in the frame of the stop, and nothing was said");
    assert!(file_bytes(&dir).is_some_and(|b| has(&b, &id) && has(&b, "\"may_have_been_sent\": true")), "the entry stays in the file while it waits");
    assert_eq!((st.composer.text(the_box()), st.in_flight()), ("", 0), "the text is not put back: it may be stored, and the close does not wait for it");
    st.tick_unconfirmed();
    assert_eq!(probe.asked(), [(vec![id.clone()], vec![])]);
    answer(&mut st, &probe, std::slice::from_ref(&id), StoredAnswer::Stored(vec![id.clone()]));
    assert!(st.checking_lines(&the_box()).is_empty() && st.messages.is_empty(), "stored: the line just goes");
    assert!(file_bytes(&dir).is_none(), "the entry left the file");
    answer(&mut st, &probe, std::slice::from_ref(&id), StoredAnswer::Stored(vec![id.clone()]));
    st.tick_unconfirmed();
    assert_eq!(probe.asked()[1], (vec![], vec![id]), "the ID is forgotten after the write, and an answer that comes twice changes nothing");
}

// spec: EXT-414
#[test]
fn ext_414_not_stored_before_the_limit_is_not_final_and_at_the_limit_the_words_of_1541_come_and_the_line_goes() {
    // To fail: make `answered` expire a wait for `Stored(vec![])` before the limit, or leave out the last question at the limit.
    let dir = TestDir::new("ext-414-limit");
    let (mut st, probe) = start_ids(&dir);
    hand_over(&mut st, "!a", "x");
    over(&mut st, &probe);
    let (id, t0) = (probe.ids().remove(0), st.clock);
    st.tick_unconfirmed();
    answer(&mut st, &probe, std::slice::from_ref(&id), StoredAnswer::Stored(vec![]));
    st.clock = t0 + LIMIT - 1.0;
    st.tick_unconfirmed();
    assert!(waits(&st) && probe.asked().len() == 1, "not known before the limit: nothing is said, and nothing more is asked yet");
    st.clock = t0 + LIMIT;
    st.tick_unconfirmed();
    assert_eq!(probe.asked().len(), 2, "asked once more at the limit: a late store is possible");
    answer(&mut st, &probe, std::slice::from_ref(&id), StoredAnswer::Stored(vec![]));
    assert!(st.checking_lines(&the_box()).is_empty());
    assert_eq!((st.composer.text(the_box()), st.doubt_mark(&the_box())), ("x", true), "the text is back in the free box, marked");
    assert!(said(&st, "may have been sent after all") && !said(&st, "was not sent"), "{:?}", st.messages);
    assert!(st.unconfirmed_wake_in().is_none(), "nothing waits: the frame loop sleeps");
}

// spec: EXT-414
#[test]
fn ext_414_a_late_store_found_at_the_limit_is_still_silent() {
    // To fail: expire at the limit without asking the last question.
    let dir = TestDir::new("ext-414-late-store");
    let (mut st, probe) = start_ids(&dir);
    hand_over(&mut st, "!a", "x");
    over(&mut st, &probe);
    let (id, t0) = (probe.ids().remove(0), st.clock);
    st.clock = t0 + LIMIT;
    st.tick_unconfirmed();
    answer(&mut st, &probe, std::slice::from_ref(&id), StoredAnswer::Stored(vec![id.clone()]));
    assert!(st.messages.is_empty() && st.composer.text(the_box()).is_empty() && st.undelivered.sent.is_empty());
}

// spec: EXT-414
#[test]
fn ext_414_never_and_an_account_that_does_not_come_back_take_the_path_of_1541() {
    // To fail: treat `Never` like `NotNow`, or let a closed account sleep past the limit in `next`.
    let dir = TestDir::new("ext-414-never");
    let (mut st, probe) = start_ids(&dir);
    hand_over(&mut st, "!a", "x");
    over(&mut st, &probe);
    st.tick_unconfirmed();
    answer(&mut st, &probe, std::slice::from_ref(&probe.ids()[0]), StoredAnswer::Never);
    assert!(said(&st, "may have been sent after all") && st.checking_lines(&the_box()).is_empty(), "the connection has no `chat-stored`: today's path at once");
    let dir = TestDir::new("ext-414-gone");
    let (mut st, probe) = start_ids(&dir);
    hand_over(&mut st, "!a", "y");
    over(&mut st, &probe);
    let t0 = st.clock;
    st.accounts[0].problem = Some("no connection".into());
    st.clock = t0 + LIMIT;
    st.tick_unconfirmed();
    assert!(probe.asked().is_empty(), "an account with no connection is not asked");
    assert!(said(&st, "may have been sent after all") && st.composer.text(the_box()) == "y");
}

// spec: EXT-414
#[test]
fn ext_414_two_messages_with_the_same_text_only_the_one_with_the_stored_id_leaves() {
    // To fail: match the entry by room and text in `take_id`.
    let dir = TestDir::new("ext-414-same-text");
    let (mut st, probe) = start_ids(&dir);
    hand_over(&mut st, "!a", "same");
    hand_over(&mut st, "!a", "same");
    over(&mut st, &probe);
    let ids = probe.ids();
    st.tick_unconfirmed();
    let (mut asked, mut both) = (probe.asked()[0].0.clone(), ids.clone());
    asked.sort();
    both.sort();
    assert_eq!(asked, both, "both are asked about, in one question");
    answer(&mut st, &probe, &ids, StoredAnswer::Stored(vec![ids[1].clone()]));
    assert_eq!(st.undelivered.sent.iter().map(|e| e.send_id.clone()).collect::<Vec<_>>(), [Some(ids[0].clone())]);
    assert!(waits(&st), "the other one still waits");
}

// spec: EXT-414, EXT-308
#[test]
fn ext_414_a_late_notice_with_an_id_takes_exactly_its_entry_and_one_without_takes_none() {
    // To fail: count a late notice by room (`queued`), or ignore the ID of an `Earlier` one.
    let dir = TestDir::new("ext-414-late");
    let (mut st, probe) = start_ids(&dir);
    hand_over(&mut st, "!a", "same");
    hand_over(&mut st, "!a", "same");
    over(&mut st, &probe);
    let ids = probe.ids();
    probe.push(late(None, queued()));
    st.poll();
    assert_eq!(st.undelivered.sent.len(), 2, "a late notice without an ID takes none");
    probe.push(late(Some(&ids[0]), queued()));
    st.poll();
    assert_eq!((st.undelivered.sent.iter().map(|e| e.send_id.clone()).collect::<Vec<_>>(), st.in_flight()), (vec![Some(ids[1].clone())], 0), "exactly its own, and no count is touched");
    probe.push(late(Some(&"f".repeat(32)), queued()));
    st.poll();
    assert_eq!(st.undelivered.sent.len(), 1, "an ID that is none of ours confirms nothing");
}

// spec: EXT-414
#[test]
fn ext_414_a_late_refusal_with_the_id_ends_the_wait_and_gives_the_text_back_as_not_sent() {
    // To fail: leave the `remove` of the wait out of the refusal branch of `outcome_by_id`.
    let dir = TestDir::new("ext-414-refused");
    let (mut st, probe) = start_ids(&dir);
    hand_over(&mut st, "!a", "x");
    over(&mut st, &probe);
    let id = probe.ids().remove(0);
    probe.push(late(Some(&id), ChatUpdate::NotSent { room: "!a".into(), message: Outgoing { body: "x".into(), html: None }, why: "The room is gone".into() }));
    st.poll();
    assert!(st.checking_lines(&the_box()).is_empty() && st.undelivered.sent.is_empty());
    assert_eq!((st.composer.text(the_box()), st.doubt_mark(&the_box())), ("x", false), "it is certain that it was not sent: the text is back, no mark");
}

// spec: EXT-414
#[test]
fn ext_414_a_write_that_fails_forgets_nothing() {
    // To fail: call `mark_forget` before the write in `settled`, or ignore the error of `try_flush`.
    let dir = TestDir::new("ext-414-write");
    let (mut st, probe) = start_ids(&dir);
    hand_over(&mut st, "!a", "x");
    st.keep_undelivered();
    over(&mut st, &probe);
    let id = probe.ids().remove(0);
    // the file cannot be changed any more: a folder stands in its place
    let place = dir.path().join(FILE_NAME);
    std::fs::remove_file(&place).unwrap();
    std::fs::create_dir(&place).unwrap();
    st.tick_unconfirmed();
    answer(&mut st, &probe, std::slice::from_ref(&id), StoredAnswer::Stored(vec![id.clone()]));
    st.tick_unconfirmed();
    assert!(probe.asked().iter().all(|(_, forget)| forget.is_empty()), "{:?}", probe.asked());
}

// spec: EXT-414
#[test]
fn ext_414_a_new_message_meanwhile_neither_removes_nor_confirms_the_waiting_entry() {
    // To fail: confirm by room when an ID comes (`queued`), or let `send_message` clear the waits of its box.
    let dir = TestDir::new("ext-414-meanwhile");
    let (mut st, probe) = start_ids(&dir);
    hand_over(&mut st, "!a", "first");
    over(&mut st, &probe);
    hand_over(&mut st, "!a", "second");
    let ids = probe.ids();
    probe.push(ChatUpdate::Identified { send_id: ids[1].clone(), update: Box::new(queued()) });
    st.poll();
    assert_eq!(st.undelivered.sent.iter().map(|e| e.send_id.clone()).collect::<Vec<_>>(), [Some(ids[0].clone())], "only the second was confirmed, by its own ID");
    assert!(waits(&st) && st.in_flight() == 0);
}

// spec: EXT-414, CHAT-565
#[test]
fn ext_414_closing_while_waiting_keeps_the_entry_and_the_next_start_asks_and_stored_leaves_silently() {
    // To fail: let `close` wait for the answer, or drop the entry of the file when it waits.
    let dir = TestDir::new("ext-414-close");
    let (mut st, probe) = start_ids(&dir);
    hand_over(&mut st, "!a", "x");
    st.keep_undelivered();
    over(&mut st, &probe);
    let id = probe.ids().remove(0);
    assert!(st.all_handed_over(), "the end does not wait for it");
    st.finish_undelivered();
    let entries = kept(&dir).unwrap();
    assert_eq!((entries.len(), entries[0].send_id.clone(), entries[0].may_have_been_sent), (1, Some(id.clone()), true));
    // the next start: the entry waits unplaced, with its line, and the same question is asked
    let (mut again, probe) = start_ids(&dir);
    again.poll();
    assert!(waits(&again) && again.composer.text(the_box()).is_empty(), "{:?}", again.messages);
    again.tick_unconfirmed();
    assert_eq!(probe.asked()[0].0, std::slice::from_ref(&id));
    answer(&mut again, &probe, std::slice::from_ref(&id), StoredAnswer::Stored(vec![id.clone()]));
    assert!(again.messages.is_empty() && again.checking_lines(&the_box()).is_empty() && file_bytes(&dir).is_none());
}

// spec: EXT-414, CHAT-565
#[test]
fn ext_414_at_the_next_start_an_unknown_id_is_told_after_the_limit_and_an_entry_without_an_id_at_once() {
    // To fail: place an entry that has an ID before its answer (`register_restored_waits` after the placing), or wait for an entry without an ID.
    let dir = TestDir::new("ext-414-next-unknown");
    let (mut st, probe) = start_ids(&dir);
    hand_over(&mut st, "!a", "with id");
    st.keep_undelivered();
    over(&mut st, &probe);
    st.finish_undelivered();
    let id = kept(&dir).unwrap()[0].send_id.clone().expect("the entry has its ID");
    let (mut again, probe) = start_ids(&dir);
    let t0 = again.clock;
    again.tick_unconfirmed();
    answer(&mut again, &probe, std::slice::from_ref(&id), StoredAnswer::Stored(vec![]));
    assert!(waits(&again), "not known: it waits on");
    again.clock = t0 + LIMIT;
    again.tick_unconfirmed();
    answer(&mut again, &probe, std::slice::from_ref(&id), StoredAnswer::Stored(vec![]));
    assert!(again.composer.text(the_box()) == "with id" && again.doubt_mark(&the_box()) && said(&again, "did not leave before Shale closed"), "{:?}", again.messages);
    // an entry with no ID: at once, as today
    let dir = TestDir::new("ext-414-next-no-id");
    let (mut st, _probe) = start(&dir);
    hand_over(&mut st, "!a", "no id");
    end(&mut st);
    st.finish_undelivered();
    let (again, _probe) = restart(&dir);
    assert_eq!(again.composer.text(the_box()), "no id");
}

// spec: EXT-414
#[test]
fn ext_414_a_file_that_may_have_been_sent_is_told_once_with_its_name_and_room_at_the_limit() {
    // To fail: leave `unconfirmed_files_over` out of the `ConnectionOver` branch, or `file_done` out of `doubt`.
    let dir = TestDir::new("ext-414-file");
    let (mut st, probe) = start_ids(&dir);
    let id = "a".repeat(32);
    st.unconfirmed.gave_file(&id, &chat_of("!a"), "photo.png");
    over(&mut st, &probe);
    assert_eq!(st.checking_lines(&the_box()), ["Checking whether the file photo.png was sent…".to_string()], "the line names the file");
    st.clock += LIMIT;
    st.tick_unconfirmed();
    answer(&mut st, &probe, std::slice::from_ref(&id), StoredAnswer::Stored(vec![]));
    let told = st.messages.iter().filter(|m| m.contains("photo.png") && m.contains("may have been sent")).count();
    assert_eq!(told, 1, "{:?}", st.messages);
    assert!(st.checking_lines(&the_box()).is_empty());
    over(&mut st, &probe);
    assert_eq!(st.messages.len(), 1, "a second end of a connection says nothing more");
}

/// The source of account `a` is replaced by another one that lists the same rooms.
fn replaced(st: &mut ChatState) -> IdProbe {
    let next = IdProbe::default();
    st.attach(entry("a"), Ok(Box::new(next.clone())));
    next.push(ChatUpdate::Rooms(vec![the_room("!a", Encryption::Encrypted), the_room("!b", Encryption::Encrypted)]));
    st.poll();
    next
}

// spec: EXT-414
#[test]
fn ext_414_a_replaced_source_is_asked_again_when_the_old_one_never_answered() {
    // To fail: leave `unconfirmed.source_replaced` out of `attach`.
    let dir = TestDir::new("ext-414-replaced");
    let (mut st, probe) = start_ids(&dir);
    hand_over(&mut st, "!a", "x");
    over(&mut st, &probe);
    let id = probe.ids().remove(0);
    st.tick_unconfirmed();
    assert_eq!(probe.asked().len(), 1);
    let next = replaced(&mut st);
    st.tick_unconfirmed();
    assert_eq!(next.asked(), [(vec![id], vec![])]);
}

// spec: EXT-414
#[test]
fn ext_414_a_file_given_to_a_replaced_source_waits_too() {
    // To fail: leave `unconfirmed_files_over` out of `attach`.
    let dir = TestDir::new("ext-414-replaced-file");
    let (mut st, _probe) = start_ids(&dir);
    st.unconfirmed.gave_file(&"a".repeat(32), &chat_of("!a"), "photo.png");
    replaced(&mut st);
    assert_eq!(st.checking_lines(&the_box()), ["Checking whether the file photo.png was sent…".to_string()]);
}

fn file_queued() -> ChatUpdate {
    ChatUpdate::FileQueued { room: "!a".into(), name: "photo.png".into() }
}

// spec: EXT-414
#[test]
fn ext_414_a_file_confirmed_without_an_id_is_not_checked_after_a_stop() {
    // To fail: leave `bare_file_outcome` out of `outcome`.
    let dir = TestDir::new("ext-414-bare-file");
    let (mut st, probe) = start_ids(&dir);
    st.unconfirmed.gave_file(&"a".repeat(32), &chat_of("!a"), "photo.png");
    probe.push(file_queued());
    st.poll();
    over(&mut st, &probe);
    assert!(st.checking_lines(&the_box()).is_empty() && st.messages.is_empty(), "{:?}", st.messages);
}

// spec: EXT-414
#[test]
fn ext_414_an_earlier_refusal_without_an_id_does_not_settle_a_file_of_the_new_connection() {
    // To fail: let an `earlier` notice take one of the files that do not wait (`bare_file_outcome`).
    let dir = TestDir::new("ext-414-bare-earlier");
    let (mut st, probe) = start_ids(&dir);
    st.unconfirmed.gave_file(&"a".repeat(32), &chat_of("!a"), "photo.png");
    probe.push(late(None, ChatUpdate::FileNotSent { room: "!a".into(), name: "photo.png".into(), why: "too big".into() }));
    st.poll();
    over(&mut st, &probe);
    assert_eq!(st.checking_lines(&the_box()), ["Checking whether the file photo.png was sent…".to_string()], "the file given after is still checked");
}

// spec: EXT-414
#[test]
fn ext_414_a_late_confirmation_with_the_id_of_a_waiting_file_ends_its_wait() {
    // To fail: leave `unconfirmed.waits(id)` out of `known` in `outcome_by_id`.
    let dir = TestDir::new("ext-414-file-late");
    let (mut st, probe) = start_ids(&dir);
    let id = "a".repeat(32);
    st.unconfirmed.gave_file(&id, &chat_of("!a"), "photo.png");
    over(&mut st, &probe);
    probe.push(late(Some(&id), file_queued()));
    st.poll();
    assert!(st.checking_lines(&the_box()).is_empty() && st.messages.is_empty(), "{:?}", st.messages);
}

// spec: EXT-414
#[test]
fn ext_414_a_late_outcome_without_an_id_that_moves_the_entry_ends_its_wait() {
    // To fail: leave the `remove` of the entries that left out of `outcome`.
    let dir = TestDir::new("ext-414-bare-message");
    let (mut st, probe) = start_ids(&dir);
    hand_over(&mut st, "!a", "x");
    over(&mut st, &probe);
    probe.push(late(None, ChatUpdate::NotSent { room: "!a".into(), message: Outgoing { body: "x".into(), html: None }, why: "The room is gone".into() }));
    st.poll();
    assert_eq!(st.composer.text(the_box()), "x");
    assert!(st.checking_lines(&the_box()).is_empty() && !st.unconfirmed.waits(&probe.ids()[0]), "nothing waits for a text that is back");
}

// spec: EXT-414
#[test]
fn ext_414_a_store_found_after_the_text_came_back_is_said_so_it_is_not_sent_twice() {
    // To fail: leave `stored_after_all` out of `settled`.
    for typed in ["", "something else"] {
        let dir = TestDir::new("ext-414-after-all");
        let (mut st, probe) = start_ids(&dir);
        hand_over(&mut st, "!a", "x");
        over(&mut st, &probe);
        if !typed.is_empty() {
            st.composer.draft(&chat_of("!a")).text = typed.into();
        }
        st.tick_unconfirmed();
        answer(&mut st, &probe, std::slice::from_ref(&probe.ids()[0]), StoredAnswer::Never);
        let before = st.composer.text(the_box()).to_string();
        probe.push(late(Some(&probe.ids()[0]), queued()));
        st.poll();
        let part = if typed.is_empty() { "do not send it again" } else { "not offered above the box any more" };
        assert!(said(&st, "was stored after all") && said(&st, part), "{:?}", st.messages);
        assert_eq!(st.composer.text(the_box()), before, "the box is not touched");
    }
}
