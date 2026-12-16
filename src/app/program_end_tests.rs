//! The end of the program without a process (DATA-038, DATA-028, DATA-029, DATA-030, #1456): the window's `logic` does the work when the system asks, with a
//! `State` of the test's own (never the process's), so no test sets a flag that another reads. The real signals are in `session_end_process_tests.rs`.
//! No test depends on elapsed time: a deadline of zero is spent at once; a lock that is held is held for the whole test.

use super::idle_tests::W;
use super::program_end::Leave;
use super::*;
use crate::session_end::State;
use std::sync::{Arc, Mutex};

/// A wait that only the request ends: the length of the guard against a hang.
const GUARD: Duration = Duration::from_secs(120);
const EDIT: &str = "typed when the session ended";

/// A window with the system's request (a state of its own) and a folder for the recovery.
fn window(tag: &str) -> (W, &'static State, test_dir::TestDir) {
    let mut w = W::new(tag);
    let state: &'static State = Box::leak(Box::new(State::new()));
    w.app.program_end.source = state;
    let recovery = test_dir::TestDir::new(&format!("program-end-recovery-{tag}"));
    w.app.recovery.root = recovery.to_path_buf();
    (w, state, recovery)
}

/// `logic` as eframe calls it.
fn logic(w: &mut W) {
    eframe::App::logic(&mut w.app, w.hl.ctx(), &mut eframe::Frame::_new_kittest());
}

/// How many files below `dir` hold `needle`.
fn count_holding(dir: &Path, needle: &str) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    rd.map(|e| e.unwrap().path()).map(|p| if p.is_dir() { count_holding(&p, needle) } else { usize::from(std::fs::read_to_string(&p).is_ok_and(|t| t.contains(needle))) }).sum()
}

/// A note, a drawing and a text file with edits that are not saved; their paths.
fn typed(w: &mut W) -> (PathBuf, PathBuf, PathBuf) {
    let (note, _) = w.type_into_start_note(&format!("\n{EDIT}\n"));
    let (drawing, text) = super::tree_wake_tests::dirty_drawing_and_text(w);
    (note, drawing, text)
}

/// Record the names of the steps of the end, in order.
fn record_steps(w: &mut W) -> Arc<Mutex<Vec<String>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let keep = seen.clone();
    w.app.program_end.gate = Some(Box::new(move |what| keep.lock().unwrap().push(what.to_string())));
    seen
}

// spec: DATA-038
#[test]
fn data_038_a_window_that_was_not_asked_to_end_does_nothing_in_logic() {
    let (mut w, state, recovery) = window("none");
    let (note, ..) = typed(&mut w);
    logic(&mut w);
    assert!(w.app.notes[&note].dirty, "nothing was saved");
    assert!(!w.app.program_end.ended_by_system());
    assert!(!state.wait_finished(Duration::ZERO));
    assert_eq!(count_holding(&recovery, EDIT), 0);
}

// spec: DATA-038, DATA-028
#[test]
fn data_028_the_request_saves_a_note_a_drawing_and_a_text_file_in_logic_and_says_it_is_done() {
    let (mut w, state, recovery) = window("saves");
    let (note, drawing, text) = typed(&mut w);
    state.request();
    logic(&mut w);
    assert!(crate::note_props::unstamped(&w.on_disk(&note)).contains(EDIT), "the note is saved");
    assert!(std::fs::read_to_string(w.dir.join(&text)).unwrap().contains("// edit"), "the text file is saved");
    assert_ne!(std::fs::read_to_string(w.dir.join(&drawing)).unwrap().len(), 0);
    assert!(w.app.dirty_buffers().is_empty(), "no buffer is left dirty");
    assert_eq!(count_holding(&recovery, EDIT), 0, "a clean end writes nothing to the recovery folder");
    assert!(state.wait_finished(Duration::ZERO), "the work said it is done");
    assert!(w.app.program_end.ended_by_system());
    assert!(w.app.sync.exit_hold.is_some(), "the vault's files are held until the process ends, so no merge begins");
}

// spec: DATA-028
#[test]
fn data_028_the_steps_run_in_the_order_of_what_a_loss_would_cost_and_the_end_of_a_session_starts_no_restart_and_no_history() {
    let (mut w, state, _recovery) = window("order");
    typed(&mut w);
    let seen = record_steps(&mut w);
    state.request();
    logic(&mut w);
    let steps = seen.lock().unwrap().clone();
    let at = |name: &str| steps.iter().position(|s| s == name).unwrap_or_else(|| panic!("{name} is not in {steps:?}"));
    assert!(at("the held chat messages") < at("the open files"), "text that was sent is handed over before the files are saved");
    assert!(at("the open files") < at("the rescue of unsaved text") && at("the rescue of unsaved text") < at("the settings of the vault"));
    assert!(at("the unsent post") < at("the unsent forge texts") && at("the unsent forge texts") < at("the settings of the vault"), "a text that was typed goes before what may wait for the lock (FRG-187)");
    assert!(at("the settings of the vault") < at("the configuration") && at("the configuration") < at("the wait for the chat queue"));
    assert!(at("the configuration") < at("the group lists in closed notes") && at("the group lists in closed notes") < at("the hold of the vault's files"), "what the person typed goes first (PPL-057)");
    assert!(at("the wait for the chat queue") < at("the hold of the vault's files"));
    assert_eq!(steps.last().map(String::as_str), Some("the hold of the vault's files"), "nothing saves after the hold");
    assert!(!steps.iter().any(|s| s == "the restart of an update" || s == "the history snapshot"), "no program is started and no git runs at a logout: {steps:?}");
}

// spec: DATA-028
#[test]
fn data_028_a_closed_window_restarts_an_update_and_makes_the_history_snapshot_and_a_session_end_does_neither() {
    let (mut w, _state, _recovery) = window("closed-steps");
    let seen = record_steps(&mut w);
    eframe::App::on_exit(&mut w.app);
    let steps = seen.lock().unwrap().clone();
    assert!(steps.iter().any(|s| s == "the restart of an update") && steps.iter().any(|s| s == "the history snapshot"), "{steps:?}");
}

// spec: DATA-028
#[test]
fn data_028_with_no_time_left_the_text_is_still_saved_and_rescued_and_only_what_may_be_missing_is_left_out() {
    let (mut w, state, recovery) = window("no-time");
    let (note, ..) = typed(&mut w);
    w.app.program_end.deadline = Duration::ZERO;
    let seen = record_steps(&mut w);
    state.request();
    logic(&mut w);
    let steps = seen.lock().unwrap().clone();
    assert!(steps.iter().any(|s| s == "the rescue of unsaved text") && steps.iter().any(|s| s == "the configuration"), "{steps:?}");
    assert!(!steps.iter().any(|s| s == "the kept GnuPG home"), "the extras are left out: {steps:?}");
    assert!(state.wait_finished(Duration::ZERO));
    // the lock was free: the text is saved in the vault, and nothing is in the recovery folder
    assert!(crate::note_props::unstamped(&w.on_disk(&note)).contains(EDIT), "the note is saved");
    assert_eq!(count_holding(&recovery, EDIT), 0);
}

// spec: DATA-028, DATA-011
#[test]
fn data_028_with_the_vault_s_files_held_the_whole_time_nothing_changes_in_the_vault_and_each_text_is_in_the_recovery_folder_once() {
    let (mut w, state, recovery) = window("held");
    let (note, drawing, text) = typed(&mut w);
    let before = (w.on_disk(&note), w.on_disk(&drawing), w.on_disk(&text));
    w.app.program_end.deadline = Duration::ZERO;
    let held = w.app.sync.tree.try_hold().expect("the tree is free");
    state.request();
    logic(&mut w);
    assert_eq!((w.on_disk(&note), w.on_disk(&drawing), w.on_disk(&text)), before, "nothing is written into the vault while a merge holds it");
    let day = recovery.join(crate::today::today_string());
    assert_eq!(count_holding(&day, EDIT), 1, "the note is in the recovery folder once");
    assert!(day.join(&drawing).exists() && std::fs::read_to_string(day.join(&text)).unwrap().contains("// edit"));
    assert!(state.wait_finished(Duration::ZERO), "the work ends all the same");
    // the window then asks to close: on_exit finds the work done and writes no second copy
    eframe::App::on_exit(&mut w.app);
    logic(&mut w);
    assert_eq!(count_holding(&day, EDIT), 1, "still once");
    drop(held);
}

// spec: DATA-028, CFG-094
#[test]
fn data_028_a_changed_vault_setting_with_the_lock_held_is_kept_for_the_next_start_and_the_wait_ends_within_the_budget() {
    let (mut w, state, recovery) = window("settings");
    // (the kept file goes beside the recovery folder: a folder of this test's own)
    w.app.recovery.root = recovery.join("recovery");
    w.app.vdata.settings.bibliography = "mine.bib".into();
    w.app.program_end.deadline = Duration::ZERO;
    // a wait of the guard's length: only the budget of the end can cut it short
    w.app.tree_wait = GUARD;
    w.app.sync.tree_wait = Some(GUARD);
    let _held = w.app.sync.tree.try_hold().expect("the tree is free");
    state.request();
    logic(&mut w);
    assert!(w.app.sync.tree_wait.is_some_and(|t| t.is_zero()) && w.app.tree_wait.is_zero(), "the waits were cut to the budget");
    assert_eq!(std::fs::read_dir(recovery.join("pending-settings")).unwrap().count(), 1, "the changed setting is kept on this device");
    assert!(state.wait_finished(Duration::ZERO));
}

// spec: DATA-028
#[test]
fn data_028_a_step_that_panics_does_not_stop_the_rescue_or_the_steps_after_it() {
    let (mut w, state, recovery) = window("panic");
    let (note, ..) = typed(&mut w);
    w.app.program_end.deadline = Duration::ZERO;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let keep = seen.clone();
    w.app.program_end.gate = Some(Box::new(move |what| {
        keep.lock().unwrap().push(what.to_string());
        assert_ne!(what, "the open files", "a step that fails");
    }));
    let _held = w.app.sync.tree.try_hold().expect("the tree is free");
    state.request();
    logic(&mut w);
    let steps = seen.lock().unwrap().clone();
    assert!(steps.iter().any(|s| s == "the hold of the vault's files"), "the steps after it ran: {steps:?}");
    assert_eq!(count_holding(&recovery, EDIT), 1, "the text of {note:?} is rescued although the saving failed");
    assert!(state.wait_finished(Duration::ZERO));
}

// spec: DATA-038, DATA-028
#[test]
fn data_038_after_the_end_of_a_session_the_window_draws_nothing_and_saves_nothing_and_the_work_is_not_done_again() {
    let (mut w, state, recovery) = window("after");
    let (note, ..) = typed(&mut w);
    state.request();
    logic(&mut w);
    let on_disk = w.on_disk(&note);
    let doc = w.app.notes.get_mut(&note).unwrap();
    doc.text.push_str("\nlater\n");
    doc.dirty = true;
    doc.last_edit = crate::scheduler::now() - Duration::from_secs(60);
    for _ in 0..3 {
        let out = w.hl.frame(&mut w.app, vec![]);
        assert!(out.shapes.is_empty(), "the window draws nothing after the end");
    }
    assert_eq!(w.on_disk(&note), on_disk, "and saves nothing");
    let steps = record_steps(&mut w);
    logic(&mut w);
    eframe::App::on_exit(&mut w.app);
    assert!(steps.lock().unwrap().is_empty(), "no step runs a second time");
    assert_eq!(count_holding(&recovery, "later"), 0);
}

// spec: DATA-028, CHAT-509
#[test]
fn data_028_held_chat_messages_are_sent_now_without_a_question() {
    let (mut w, state, _recovery) = window("chat");
    let chat = crate::chat::ChatRef { account: "gone".into(), room: "!room".into() };
    let held = crate::chat::composer::hold::Held { chat, message: crate::chat::Outgoing { body: "hello".into(), html: None }, text: "hello".into(), edit: None, reply: None, thread: None, encrypted: false, due: f64::INFINITY };
    w.app.chat.hold.push(held);
    state.request();
    logic(&mut w);
    assert!(w.app.chat.hold.is_empty(), "the hold was ended: the message was handed over (here: the account is gone, so it is back in the box)");
    assert_ne!(w.app.chat.quit, crate::chat::composer::hold::Quit::Asking, "no question was put");
    assert!(state.wait_finished(Duration::ZERO));
}

/// A held chat message of an account that is gone (it comes back to the box when it is handed over).
fn hold_a_message(w: &mut W) {
    let chat = crate::chat::ChatRef { account: "gone".into(), room: "!room".into() };
    let held = crate::chat::composer::hold::Held { chat, message: crate::chat::Outgoing { body: "hello".into(), html: None }, text: "hello".into(), edit: None, reply: None, thread: None, encrypted: false, due: f64::INFINITY };
    w.app.chat.hold.push(held);
}

// spec: DATA-028, CHAT-509
#[test]
fn data_028_held_chat_messages_are_handed_over_even_with_no_time_left_and_before_the_files_are_saved() {
    let (mut w, state, _recovery) = window("chat-no-time");
    hold_a_message(&mut w);
    w.app.program_end.deadline = Duration::ZERO;
    // the lock is held the whole time: the files cannot be saved, the messages go all the same
    let _held = w.app.sync.tree.try_hold().expect("the tree is free");
    state.request();
    logic(&mut w);
    assert!(w.app.chat.hold.is_empty(), "the hold was ended, whatever time was left");
    assert!(state.wait_finished(Duration::ZERO));
}

// spec: DATA-030, CHAT-509
#[test]
fn data_030_a_close_that_nobody_asked_about_hands_over_held_chat_messages_and_a_normal_close_changes_nothing() {
    let (mut w, _state, _recovery) = window("chat-closed");
    eframe::App::on_exit(&mut w.app);
    assert_eq!(w.app.chat.quit, crate::chat::composer::hold::Quit::No, "nothing was held: nothing was handed over");
    // (a window of its own: the first keeps the hold of the vault's files, as a program that ends does)
    let (mut w, _state, _recovery) = window("chat-error-end");
    hold_a_message(&mut w);
    // an error ended the window, or the system ended the session on macOS: no question was asked
    eframe::App::on_exit(&mut w.app);
    assert!(w.app.chat.hold.is_empty(), "the held message was handed over");
}

// spec: DATA-028, VAULT-063
#[test]
fn data_028_a_shared_drawing_that_waits_for_its_question_stays_unsaved_and_goes_to_the_recovery_folder() {
    let (mut w, state, recovery) = window("shared");
    let (_note, drawing, _text) = typed(&mut w);
    // two notes link the drawing: the save asks first (VAULT-063)
    for n in ["A.md", "B.md"] {
        crate::fsutil::write_atomic(&w.dir.join(n), b"![[D.excalidraw]]\n").unwrap();
    }
    w.app.rescan();
    w.quiet();
    state.request();
    logic(&mut w);
    assert!(w.app.shared_edit.asking.is_some(), "the question is open and nobody answers it");
    let day = recovery.join(crate::today::today_string());
    assert!(day.join(&drawing).exists(), "the drawing is in the recovery folder");
    assert!(w.app.dirty_buffers().contains(&drawing), "the buffer is still unsaved in the window");
}

// spec: DATA-038, SYNC-013
#[test]
fn data_038_a_wait_for_the_lock_ends_at_once_when_the_system_has_asked_and_a_free_lock_is_taken() {
    let (mut w, state, _recovery) = window("wait");
    let (note, ..) = typed(&mut w);
    // a wait of the guard's length (a hang without the fix) that only the request can end
    w.app.sync.tree_wait = Some(GUARD);
    let held = w.app.sync.tree.try_hold().expect("the tree is free");
    state.request();
    w.app.flush_all();
    assert!(w.app.notes[&note].dirty, "nothing was saved while the lock was held");
    drop(held);
    let lock = w.app.sync.tree.clone();
    assert!(lock.hold_for_until(Duration::ZERO, || true).is_some(), "a lock that is free is taken, whatever give_up says");
    let _g = lock.try_hold().unwrap();
    assert!(lock.hold_for_until(GUARD, || true).is_none());
    assert!(lock.hold_for_until(Duration::ZERO, || false).is_none());
}

// spec: DATA-030
#[test]
fn data_030_a_close_that_the_systems_request_overtook_waits_for_the_lock_no_longer_than_the_deadline() {
    let (mut w, state, _recovery) = window("overtaken");
    typed(&mut w);
    w.app.program_end.deadline = Duration::ZERO;
    let _held = w.app.sync.tree.try_hold().expect("the tree is free");
    // the window's own wait is an hour; the request came while on_exit was to wait: from the request on the deadline counts
    w.app.sync.tree_wait = Some(Duration::from_secs(3600));
    w.app.tree_wait = Duration::from_secs(3600);
    state.request();
    eframe::App::on_exit(&mut w.app);
    assert!(w.app.sync.tree_wait.is_some_and(|t| t <= Duration::from_secs(1)), "the wait was cut to the deadline: {:?}", w.app.sync.tree_wait);
}

// spec: DATA-030
#[test]
fn data_030_the_work_of_the_end_takes_no_context_and_calls_no_display() {
    // the end is called by `on_exit` after the window system is gone (an error ended the loop, a compositor went away): it works from `&mut ShaleApp`
    // alone. A guard on the source: the steps after `session_end_tick` name no egui context and send no viewport command.
    let source = include_str!("program_end.rs");
    let code = source.split("\n#[cfg(test)]").next().unwrap();
    let steps = &code[code.find("pub(crate) fn end_program").expect("end_program")..];
    for display in ["ctx", "egui", "viewport", "frame"] {
        let lines: Vec<&str> = steps.lines().filter(|l| !l.trim_start().starts_with("//") && l.contains(display)).collect();
        assert!(lines.is_empty(), "{display}: {lines:?}");
    }
}

// spec: DATA-029
#[cfg(target_os = "linux")]
#[test]
fn data_029_a_lost_display_is_a_request_and_the_program_ends_itself_after_the_work_and_does_not_close_the_window() {
    use std::sync::atomic::{AtomicI32, Ordering};
    static ENDED: AtomicI32 = AtomicI32::new(-1);
    fn note_end(code: i32) {
        ENDED.store(code, Ordering::SeqCst);
    }
    let (mut w, state, _recovery) = window("x11-lost");
    let (note, ..) = typed(&mut w);
    w.app.program_end.end_process = note_end;
    assert!(!state.display_lost());
    state.lose_display();
    assert!(state.requested() && state.display_lost());
    logic(&mut w);
    assert!(crate::note_props::unstamped(&w.on_disk(&note)).contains(EDIT), "the work was done first");
    assert_eq!(ENDED.load(Ordering::SeqCst), 0, "then the program ended itself");
}

// spec: DATA-029
#[cfg(target_os = "linux")]
#[test]
fn data_029_on_exit_with_a_lost_display_does_the_work_of_a_session_end_and_ends_the_process_before_the_painter_is_destroyed() {
    use std::sync::atomic::{AtomicI32, Ordering};
    static ENDED: AtomicI32 = AtomicI32::new(-1);
    fn note_end(code: i32) {
        ENDED.store(code, Ordering::SeqCst);
    }
    let (mut w, state, _recovery) = window("x11-exiting");
    let (note, ..) = typed(&mut w);
    w.app.program_end.end_process = note_end;
    let seen = record_steps(&mut w);
    state.lose_display();
    // what `Watched` does when the display is gone: eframe's `exiting`, which calls `on_exit`
    eframe::App::on_exit(&mut w.app);
    assert!(crate::note_props::unstamped(&w.on_disk(&note)).contains(EDIT));
    assert_eq!(ENDED.load(Ordering::SeqCst), 0);
    assert!(w.app.program_end.ended_by_system());
    assert!(!seen.lock().unwrap().iter().any(|s| s == "the history snapshot"), "no git on a dead display");
}

// spec: DATA-030
#[test]
fn data_030_the_close_of_the_window_is_the_same_function_with_the_waits_it_always_had() {
    let (mut w, _state, _recovery) = window("closed");
    let (note, ..) = typed(&mut w);
    w.app.end_program(Leave::Closed);
    assert!(crate::note_props::unstamped(&w.on_disk(&note)).contains(EDIT), "on_exit saves");
    assert!(!w.app.program_end.ended_by_system(), "a close leaves the window alive for what follows");
}

thread_local! {
    /// The rounds the wait for the chat queue made on this thread (a count of work, never a time).
    static ROUNDS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The wait's pause in a test: the held clock moves by it, and the round is counted.
fn count_round(by: Duration) {
    ROUNDS.with(|r| r.set(r.get() + 1));
    crate::scheduler::advance(by);
}

/// A window whose chat account takes a message and never says that it is in the send queue; one message is held.
fn never_confirming(tag: &str) -> (W, test_dir::TestDir, crate::ui_test_support::HeldClock) {
    let clock = crate::ui_test_support::HeldClock::new();
    let (mut w, _state, recovery) = window(tag);
    let script = crate::chat::state::testing::Script::default();
    let account = crate::chat::state::testing::entry("a");
    let chat = crate::chat::ChatRef { account: account.id.clone(), room: "!a".into() };
    w.app.chat.attach(account, Ok(Box::new(script.clone())));
    let room = crate::chat::RoomSummary { encryption: crate::chat::Encryption::Encrypted, ..crate::chat::rooms::room("!a", "Room A", crate::chat::RoomKind::Room, 5) };
    script.push(crate::chat::ChatUpdate::Rooms(vec![crate::chat::RoomDiff::Upsert(room)]));
    w.app.chat.poll();
    let held = crate::chat::composer::hold::Held { chat, message: crate::chat::Outgoing { body: "hello".into(), html: None }, text: "hello".into(), edit: None, reply: None, thread: None, encrypted: true, due: f64::INFINITY };
    w.app.chat.hold.push(held);
    w.app.program_end.pause = count_round;
    ROUNDS.with(|r| r.set(0));
    (w, recovery, clock)
}

// spec: CHAT-509, DATA-028, CHAT-565
#[test]
fn chat_509_a_close_whose_question_time_ran_out_does_not_wait_for_the_chat_queue_a_second_time() {
    let (mut w, _recovery, _clock) = never_confirming("chat-wait-spent");
    w.app.chat.answer_quit(crate::chat::state::QuitAnswer::SendNow);
    assert_eq!(w.app.chat.in_flight, 1, "handed over, never confirmed");
    // the 10 seconds of the question are used up
    crate::scheduler::advance(Duration::from_secs_f64(crate::chat::composer::hold::LEAVE_AFTER));
    eframe::App::on_exit(&mut w.app);
    assert_eq!(ROUNDS.with(std::cell::Cell::get), 0, "no round of waiting: the time was spent by the question");
    assert_eq!(w.app.chat.in_flight, 1, "the message is not confirmed, and the end went on");
}

// spec: CHAT-509, DATA-028, CHAT-565
#[test]
fn chat_509_a_close_whose_question_time_is_partly_used_waits_for_the_rest_only() {
    let (mut w, _recovery, _clock) = never_confirming("chat-wait-rest");
    w.app.chat.answer_quit(crate::chat::state::QuitAnswer::SendNow);
    crate::scheduler::advance(Duration::from_secs(6));
    eframe::App::on_exit(&mut w.app);
    let rounds = ROUNDS.with(std::cell::Cell::get);
    // 4 seconds are left, in rounds of 20 ms: 200 rounds (a whole second more would be 250)
    assert!((1..=200).contains(&rounds), "{rounds} rounds");
}

// spec: CHAT-509, DATA-028
#[test]
fn chat_509_a_close_without_a_question_keeps_the_whole_wait() {
    let (mut w, _recovery, _clock) = never_confirming("chat-wait-whole");
    eframe::App::on_exit(&mut w.app);
    let rounds = ROUNDS.with(std::cell::Cell::get);
    assert!(rounds > 250 && rounds <= 500, "the 10 seconds from the end, in rounds of 20 ms: {rounds}");
}

/// A window whose box holds a post typed this very moment (the 1.5 s of the rest have not passed, so nothing was written yet) and a keeper that writes below `store`.
fn with_unsent_post(w: &mut W, dir: &Path) -> PathBuf {
    w.app.social.keep = crate::social::draft_keep::Keeper::at(dir.to_path_buf());
    let mut c = crate::social::compose::Compose::new(1, "mastodon:ada@demo.social", "home");
    c.text = EDIT.into();
    w.app.social.compose = Some(c);
    dir.join("draft.json")
}

// spec: SOC-085, DATA-028
#[test]
fn soc_085_the_end_of_a_session_keeps_the_post_that_is_being_written_without_the_lock_of_the_vault_and_with_no_time_left() {
    let (mut w, state, _recovery) = window("post-session");
    let store = test_dir::TestDir::new("program-end-post-session");
    let file = with_unsent_post(&mut w, &store.join("post-draft"));
    assert!(!file.exists(), "nothing written yet");
    // a merge holds the vault's files and there is no time at all: the post is in no vault, so it needs neither
    w.app.program_end.deadline = Duration::ZERO;
    let held = w.app.sync.tree.try_hold().expect("the tree is free");
    let seen = record_steps(&mut w);
    state.request();
    logic(&mut w);
    assert!(std::fs::read_to_string(&file).unwrap().contains(EDIT), "the post is kept");
    assert!(seen.lock().unwrap().iter().any(|s| s == "the unsent post"));
    assert_eq!(w.app.social.compose.as_ref().map(|c| c.text.as_str()), Some(EDIT), "the box is as it was");
    assert!(state.wait_finished(Duration::ZERO));
    drop(held);
}

// spec: SOC-085, DATA-028
#[test]
fn soc_085_the_close_of_the_window_keeps_the_post_that_is_being_written_and_a_post_that_cannot_be_kept_goes_to_the_recovery_folder() {
    let (mut w, _state, _recovery) = window("post-close");
    let store = test_dir::TestDir::new("program-end-post-close");
    let file = with_unsent_post(&mut w, &store.join("post-draft"));
    eframe::App::on_exit(&mut w.app);
    assert!(std::fs::read_to_string(&file).unwrap().contains(EDIT), "kept at a close too");
    // a folder that cannot be made: the text is not lost
    let (mut w, _state, recovery) = window("post-close-failing");
    std::fs::write(store.join("blocked"), b"in the way").unwrap();
    let file = with_unsent_post(&mut w, &store.join("blocked").join("post-draft"));
    eframe::App::on_exit(&mut w.app);
    assert!(!file.exists());
    assert_eq!(count_holding(&recovery, EDIT), 1, "the text is in the recovery folder");
}

// spec: SOC-085, DATA-028, #1511
#[test]
fn soc_085_the_end_writes_a_parked_post_that_was_not_written_yet_and_a_parked_post_that_cannot_be_kept_goes_to_the_recovery_folder() {
    let store = test_dir::TestDir::new("program-end-parked");
    // the place is in the way when the box is parked and free again at the end: the end writes what was not written
    std::fs::write(store.join("blocked"), b"in the way").unwrap();
    let (mut w, _state, _recovery) = window("parked-late");
    let file = with_unsent_post(&mut w, &store.join("blocked").join("post-draft"));
    // the tab of the box is not in the list: the box is parked
    w.app.social.park_lost(&[], &[], crate::scheduler::now());
    assert!(w.app.social.compose.is_none() && w.app.social.kept.is_some(), "parked");
    assert!(!file.exists(), "it could not be written");
    std::fs::remove_file(store.join("blocked")).unwrap();
    eframe::App::on_exit(&mut w.app);
    // to see it fail: in `keep_flush` leave a parked box alone (`Some(_) => Ok(())` for every kept post)
    assert!(std::fs::read_to_string(&file).unwrap().contains(EDIT), "the end wrote the parked post");
    // a place that stays in the way: the text of the parked box (not of `compose`, which is empty) is in the recovery folder
    let (mut w, _state, recovery) = window("parked-failing");
    std::fs::write(store.join("blocked-for-good"), b"in the way").unwrap();
    let file = with_unsent_post(&mut w, &store.join("blocked-for-good").join("post-draft"));
    w.app.social.park_lost(&[], &[], crate::scheduler::now());
    eframe::App::on_exit(&mut w.app);
    // to see it fail: in `unsent_text` read `compose` only
    assert!(!file.exists());
    assert_eq!(count_holding(&recovery, EDIT), 1, "the text is in the recovery folder");
}

// spec: SOC-085, DATA-028, #1511
#[test]
fn soc_085_the_text_of_a_box_goes_to_the_recovery_folder_when_the_kept_file_is_of_a_newer_shale_and_that_file_is_not_touched() {
    let store = test_dir::TestDir::new("program-end-newer");
    let dir = store.join("post-draft");
    std::fs::create_dir_all(&dir).unwrap();
    let newer = r#"{"version": 99, "account": "mastodon:ada@demo.social", "server": "https://demo.social", "handle": "ada@demo.social", "network": "mastodon", "text": "from a newer Shale", "extra": true}"#;
    std::fs::write(dir.join("draft.json"), newer).unwrap();
    let (mut w, _state, recovery) = window("newer-file");
    w.app.social.keep = crate::social::draft_keep::Keeper::at(dir.clone());
    assert!(w.app.social.keep.load().0.is_some());
    let mut c = crate::social::compose::Compose::new(1, "mastodon:ada@demo.social", "home");
    c.text = EDIT.into();
    w.app.social.compose = Some(c);
    eframe::App::on_exit(&mut w.app);
    // to see it fail: make `Keeper::flush` return Ok when `writable` is false
    assert_eq!(count_holding(&recovery, EDIT), 1, "the text is in the recovery folder");
    assert_eq!(std::fs::read_to_string(dir.join("draft.json")).unwrap(), newer, "the kept file has the same bytes");
}

/// A window with a comment for an issue typed this very moment (the rest after the last key has not passed, so nothing was written yet) and a file of drafts in `dir`; the file.
fn with_unsent_comment(w: &mut W, dir: &Path) -> PathBuf {
    let file = dir.join("drafts.json");
    w.app.forge.composer = crate::forge::composer::Composer::new(crate::forge::drafts::Store::at(file.clone()));
    type_comment(w, 7, EDIT);
    file
}

/// Types `body` into the comment box of issue `number`.
fn type_comment(w: &mut W, number: u64, body: &str) {
    let template = crate::forge::Act::Comment { repo: "ada/shale".into(), kind: crate::forge::ItemKind::Issue, number, body: String::new() };
    let key = w.app.forge.composer.open("acc", template).expect("room for a box");
    let entry = w.app.forge.composer.entry_mut(&key).expect("the box");
    entry.fields.body = body.into();
    entry.edited();
}

// spec: FRG-187, DATA-028
#[test]
fn frg_187_the_end_of_a_session_keeps_an_unsent_forge_text_without_the_lock_of_the_vault_and_with_no_time_left() {
    let (mut w, state, recovery) = window("forge-session");
    let store = test_dir::TestDir::new("program-end-forge-session");
    let file = with_unsent_comment(&mut w, &store.join("forge-drafts"));
    assert!(!file.exists(), "nothing written yet");
    w.app.program_end.deadline = Duration::ZERO;
    let held = w.app.sync.tree.try_hold().expect("the tree is free");
    state.request();
    logic(&mut w);
    // to see it fail: take the step "the unsent forge texts" out of `end_saves`
    assert!(std::fs::read_to_string(&file).unwrap().contains(EDIT), "the draft is kept");
    assert_eq!(count_holding(&recovery, EDIT), 0, "a text that was kept is not in the recovery folder too");
    assert!(state.wait_finished(Duration::ZERO));
    drop(held);
}

// spec: FRG-187, DATA-028
#[test]
fn frg_187_the_close_of_the_window_keeps_an_unsent_forge_text() {
    let (mut w, _state, recovery) = window("forge-close");
    let store = test_dir::TestDir::new("program-end-forge-close");
    let file = with_unsent_comment(&mut w, &store.join("forge-drafts"));
    eframe::App::on_exit(&mut w.app);
    assert!(std::fs::read_to_string(&file).unwrap().contains(EDIT));
    assert_eq!(count_holding(&recovery, EDIT), 0);
}

// spec: FRG-187, DATA-028
#[test]
fn frg_187_forge_texts_that_cannot_be_kept_go_to_the_recovery_folder_each_in_its_own_file_for_both_ways_of_leaving() {
    for close in [true, false] {
        let (mut w, state, recovery) = window(if close { "forge-blocked-close" } else { "forge-blocked-session" });
        let store = test_dir::TestDir::new("program-end-forge-blocked");
        let file = with_unsent_comment(&mut w, &store.join("forge-drafts"));
        type_comment(&mut w, 8, "another text");
        type_comment(&mut w, 9, "   ");
        // the folder cannot be made any more (a box that is opened when its draft cannot be read takes no text, so it is blocked after the typing)
        std::fs::write(store.join("forge-drafts"), b"in the way").unwrap();
        if close {
            eframe::App::on_exit(&mut w.app);
        } else {
            state.request();
            logic(&mut w);
        }
        assert!(!file.exists());
        // to see it fail: leave the texts of `unsaved` out of `keep_forge_drafts_at_exit`
        assert_eq!((count_holding(&recovery, EDIT), count_holding(&recovery, "another text")), (1, 1), "close: {close}");
        assert_eq!(count_holding(&recovery, "Comment on issue 7 of ada/shale"), 1, "the file says what the text was for");
        assert_eq!(count_holding(&recovery, "Comment on issue 9"), 0, "an empty box is no text");
    }
}
