//! The question about the text below deleted messages (OWN-016) is asked by a scan of the notes that the window makes a second after the vault changed. The scan
//! reads what is there and writes nothing: the folder of the purge queue has the ID of the vault, and an ID is written into the vault (`.shale/history-id`), so only
//! an answer that is carried out makes one (#1508). The second is the window's own timer; a test ages it and counts the scans, it never waits.

use super::idle_tests::W;
use crate::chat::archive::questions::{Answer, Reply};
use crate::chat::archive::render::anchor;
use crate::chat::archive::save::tests::{consenting, demo_events};
use crate::chat::archive::{auto, follow};
use crate::chat::fake::DEV;
use std::path::Path;
use std::time::Duration;

/// The window has looked at the vault for more than the second that the scan waits for, and runs the frames until the scan (on a thread, OWN-029) is done and taken in.
fn after_the_second(w: &mut W) {
    w.hl.frames(&mut w.app, 2);
    let st = &mut w.app.chat.archive;
    let (key, since) = st.questions_seen.expect("the window looked at the vault");
    st.questions_seen = Some((key, since.checked_sub(Duration::from_secs(2)).expect("a clock that has run for two seconds")));
    w.app.chat.archive.questions_key = None;
    crate::ui_test_support::poll_until("the scan was taken in", || {
        w.hl.frames(&mut w.app, 1);
        let st = &w.app.chat.archive;
        st.questions_key.is_some() && st.look.is_none() && st.look_done.is_none()
    });
}

/// A window that keeps no file history and a vault that has no ID: with the history on (the default) the window's own job that saves a version of the changed
/// notes writes the ID (`history::locate`, SYNC-031), and the first frames of a window do that.
fn without_history(w: &mut W) {
    w.app.cfg.history.enabled = false;
    let _ = std::fs::remove_file(w.dir.join(".shale").join("history-id"));
    w.quiet();
}

fn id_of(w: &W) -> Option<String> {
    crate::git::history::vault_id(&w.dir)
}

/// The demo room archived, the first message with a line of the person's below it and deleted, as a note that came from another device: the vault has no ID.
fn deleted_message_below_a_line(w: &mut W) -> (std::path::PathBuf, String) {
    let (entry, events) = (consenting(), demo_events("Standup", "Back from lunch"));
    let v = w.app.vault.as_mut().unwrap();
    let written = auto::sync_room(v, &auto::Room { entry: &entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), since: 0 }, &events).unwrap();
    let note = written[0].path.clone();
    let id = anchor(&events[0].event_id);
    let with = std::fs::read_to_string(v.root.join(&note)).unwrap().replacen(&format!(" ^{id}"), &format!("\n\nMY LINE ^{id}"), 1);
    v.edit_note(crate::git::TreeGuard::shared_test(), &note, |_| Some(with.clone())).unwrap();
    assert_eq!(follow::redact_block(v, &note, &events[0].event_id).unwrap(), follow::Redacted::Changed);
    // the deletion came with a sync: this device queued nothing, and has no ID
    let _ = std::fs::remove_file(w.dir.join(".shale").join("history-id"));
    (note, id)
}

// spec: OWN-016, SYNC-075
#[test]
fn own_016_a_scan_of_the_notes_writes_no_id_into_a_vault_that_has_none() {
    let mut w = W::new("questions-no-id");
    without_history(&mut w);
    assert_eq!(id_of(&w), None, "the vault starts without an ID");
    after_the_second(&mut w);
    // the scan ran (the key of what it looked at is set), and made no ID
    // the break: ask for `io.purge_store()` instead of `crate::git::purge::existing_store(&io.vault.root)` for the result of a look in `questions_write`
    assert!(w.app.chat.archive.questions_key.is_some(), "the scan ran");
    assert_eq!(id_of(&w), None, "no ID was made for a vault that has nothing queued");
    assert!(!w.dir.join(".shale").join("history-id").exists());
}

// spec: OWN-016
#[test]
fn own_016_a_question_is_asked_without_an_id_and_the_answer_keep_makes_the_id_and_the_record() {
    let mut w = W::new("questions-keep");
    without_history(&mut w);
    let (note, id) = deleted_message_below_a_line(&mut w);
    assert_eq!(id_of(&w), None);
    after_the_second(&mut w);
    // the block below the deleted message is found and shown, and the scan made no ID
    // the break: ask for `io.purge_store()` instead of `crate::git::purge::existing_store(&io.vault.root)` for the result of a look in `questions_write`
    let st = &w.app.chat.archive;
    assert!(st.questions_open, "the question is shown");
    assert_eq!(st.questions.iter().map(|q| (q.note.clone(), q.anchor.clone(), q.blocks.clone())).collect::<Vec<_>>(), vec![(note.clone(), id.clone(), vec!["MY LINE".to_string()])]);
    assert_eq!(id_of(&w), None, "shown, and still no ID");
    // Keep: the answer is carried out, which makes the ID and the record
    let question = w.app.chat.archive.questions[0].clone();
    w.app.chat.archive.answers.push(Answer { question, reply: Reply::Keep });
    w.hl.frames(&mut w.app, 2);
    let made = id_of(&w).expect("the answer made the ID");
    let queue = crate::git::purge::existing_store(&w.dir).expect("the queue folder is there now");
    assert!(queue.to_string_lossy().contains(&made));
    let records = crate::chat::archive::questions::read(&queue).unwrap();
    assert_eq!(records.len(), 1, "{records:?}");
    assert!(w.app.chat.archive.answers.is_empty(), "the answer was carried out");
    // and the question is not asked again
    after_the_second(&mut w);
    assert!(!w.app.chat.archive.questions_open && w.app.chat.archive.questions.is_empty(), "{:?}", w.app.chat.archive.questions);
    assert_eq!(id_of(&w), Some(made), "the ID stays");
}
