//! The look at the notes for text below deleted messages runs off the window's thread (OWN-029, OWN-016, #1419): what the window's thread does, what the result is taken in
//! against, and what a panic or a changed vault does with it. No test waits for a clock: the lock on the vault's files is held and let go by the test (DEV-130). A window of
//! the question is never opened here (the questions are answered Keep first, or the result is looked at without a frame), because these tests draw no frames.

use super::chat_archive_tests::{setup, Setup};
use super::*;
use crate::chat::archive::questions::{self, Question};
use crate::chat::archive::state::{Look, LookKey};
use crate::chat::fake;
use std::time::Instant;

/// A note of the room's archive in the vault of the window with a line of the person's below a message that was deleted: its path and the block id of the message.
fn ask(s: &mut Setup) -> (PathBuf, String) {
    use crate::chat::archive::auto::{sync_room, Room};
    use crate::chat::archive::follow::redact_block;
    use crate::chat::archive::render::anchor;
    use crate::chat::archive::save::tests::{consenting, demo_events};
    let entry = consenting();
    let events = demo_events("Standup", "Back from lunch");
    let vault = s.app.vault.as_mut().unwrap();
    let written = sync_room(vault, &Room { entry: &entry, room_id: fake::DEV, room_name: "Development", folder: Path::new("addons/Chat"), since: 0 }, &events).unwrap();
    let note = written[0].path.clone();
    let id = anchor(&events[0].event_id);
    let with = std::fs::read_to_string(vault.root.join(&note)).unwrap().replacen(&format!(" ^{id}"), &format!("\n\nMY LINE ^{id}"), 1);
    vault.edit_note(crate::git::TreeGuard::shared_test(), &note, |_| Some(with.clone())).unwrap();
    assert_eq!(redact_block(vault, &note, &events[0].event_id).unwrap(), crate::chat::archive::follow::Redacted::Changed);
    (note, id)
}

/// The folder where this device keeps the answers about deleted messages.
fn store(s: &Setup) -> PathBuf {
    crate::git::purge::store_dir_held(crate::git::TreeGuard::shared_test(), &s.app.vault.as_ref().unwrap().root).expect("the store of the vault")
}

/// The state of the notes as the window works it out now.
fn key(s: &Setup) -> LookKey {
    s.app.questions_key_now()
}

// spec: OWN-029, OWN-016
#[test]
fn own_029_the_look_runs_on_a_thread_of_its_own_and_the_window_copies_no_text_of_a_closed_note() {
    let mut s = setup("look-thread");
    let (note, id) = ask(&mut s);
    // the person answered Keep before: the window of the question is not opened by this test
    questions::keep(&store(&s), &note, &id, 5).unwrap();
    let copies = questions::copied();
    s.tick_until("the notes were looked at", |a| a.chat.archive.questions_total == 1 && a.chat.archive.questions_key.is_some());
    // the break: copy the text of every note in `questions::handles` (a `NoteText::Open(..)` for a closed note) and the window's thread copies them again
    assert_eq!(questions::copied(), copies, "no text of a closed note was copied on the window's thread");
    assert!(!s.app.chat.archive.questions_open, "kept: not asked again by itself");
    assert_eq!(s.app.chat.archive.questions_key, Some(key(&s)));
}

// spec: OWN-029
#[test]
fn own_029_an_answer_keep_given_while_the_look_waited_for_the_lock_counts() {
    let mut s = setup("look-keep");
    let (note, id) = ask(&mut s);
    let held = s.app.sync.tree.try_hold().expect("the tree is free");
    s.tick_until("the look is done and its result waits", |a| a.chat.archive.look_done.is_some());
    assert_eq!(s.app.chat.archive.questions_total, 0, "taken in only under the lock");
    assert!(s.app.sync.tree.wakes_on_release(), "the release will wake the window");
    // Keep is answered meanwhile (the person did it in another window, or an answer that waited was written)
    questions::keep(&store(&s), &note, &id, 5).unwrap();
    drop(held);
    s.app.chat_tick(&s.ctx);
    // the break: take `mark_kept` out of `take_in_look` (the `kept` of the look, which is never set) and the window asks again about what was kept
    assert_eq!(s.app.chat.archive.questions_total, 1);
    assert!(!s.app.chat.archive.questions_open, "the Keep is read when the result is taken in");
    assert!(s.app.chat.archive.look_done.is_none());
}

// spec: OWN-029
#[test]
fn own_029_a_result_of_another_state_or_another_vault_is_dropped_and_not_taken_in() {
    let mut s = setup("look-stale");
    // (no question of its own: only a stale result could make the total differ from 0, however busy the machine is)
    let now = key(&s);
    for stale in [(now.0, now.1 + 1, now.2), (now.0 + 1, now.1, now.2), (now.0, now.1, now.2 + 1)] {
        let found = vec![Question { note: PathBuf::from("Old.md"), anchor: "m-1".into(), blocks: vec!["x".into()], kept: false }];
        s.app.chat.archive.look_done = Some((stale, found));
        s.app.chat_tick(&s.ctx);
        // the break: take the `*k != key` drop out of `questions_look` and a result of the old vault is shown in the new one (or blocks the next look for ever)
        assert!(s.app.chat.archive.look_done.is_none(), "{stale:?} is not {now:?}");
        assert_eq!(s.app.chat.archive.questions_total, 0, "nothing of it was taken in");
        assert!(!s.app.chat.archive.questions_open);
    }
}

// spec: OWN-029
#[test]
fn own_029_a_look_that_panicked_is_logged_counts_as_looked_at_and_ends_the_request_of_the_settings() {
    let mut s = setup("look-panic");
    let at = key(&s);
    let rx = crate::jobs::spawn(|| -> Vec<Question> { panic!("the look of the test dies") }, || {});
    s.app.chat.archive.look = Some(Look { key: at, rx });
    s.app.chat.archive.questions_show = true;
    crate::ui_test_support::poll_until("the panic was taken in", || {
        s.app.chat.archive.poll_look();
        s.app.chat.archive.look.is_none()
    });
    // the break: take the `questions_key = Some(key)` / `questions_show = false` out of `poll_look` and the look is made again every frame, or the button stays on for ever
    assert_eq!(s.app.chat.archive.questions_key, Some(at));
    assert!(!s.app.chat.archive.questions_show && s.app.chat.archive.look_done.is_none());
}

// spec: OWN-029
#[test]
fn own_029_a_failed_answer_is_tried_again_once_for_each_change_and_not_in_every_frame_of_a_look() {
    let mut s = setup("look-answers");
    let (note, id) = ask(&mut s);
    let q = Question { note, anchor: id, blocks: vec!["MY LINE".into()], kept: false };
    let at = key(&s);
    // an answer that failed a moment ago, for the state of now: not tried again, although a look that runs makes `questions_key` differ from the state in every frame
    s.app.chat.archive.answers.push(questions::Answer { question: q, reply: questions::Reply::Keep });
    s.app.chat.archive.answers_retry = Some(Instant::now());
    s.app.chat.archive.answers_key = Some(at);
    s.app.chat.archive.questions_key = None;
    s.app.chat_tick(&s.ctx);
    // the break: use `questions_key != Some(key)` in `questions_write` for the retry again and the answer is tried (and the record made) in this frame
    assert_eq!(s.app.chat.archive.answers.len(), 1, "waits");
    assert!(questions::read(&store(&s)).unwrap().iter().all(|r| !r.kept));
    // the notes changed: it is tried again
    s.app.chat.archive.answers_key = Some((at.0, at.1 + 1, at.2));
    s.app.chat_tick(&s.ctx);
    assert!(s.app.chat.archive.answers.is_empty(), "done");
    assert!(questions::read(&store(&s)).unwrap().iter().any(|r| r.kept));
}
