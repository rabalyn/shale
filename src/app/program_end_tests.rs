//! The end of the program without a process (DATA-038, DATA-028, DATA-029, DATA-030, #1456): the window's `logic` does the work when the system asks, with a
//! `State` of the test's own (never the process's), so no test sets a flag that another reads. The real signals are in `session_end_process_tests.rs`.
//! No test depends on elapsed time: a deadline of zero is spent at once; a lock that is held is held for the whole test.

use super::dialog_text_tests::{capture_modal, dialogs_with_secrets, dialogs_with_text, event_modal, formula_modal, SECRET, USER_NAME};
use super::idle_tests::W;
use super::program_end::Leave;
use super::*;
use crate::session_end::State;
use std::sync::{Arc, Mutex};

/// A wait that only the request ends: the length of the guard against a hang.
const GUARD: Duration = Duration::from_secs(120);
pub(super) const EDIT: &str = "typed when the session ended";

/// A window with the system's request (a state of its own) and a folder for the recovery. The window owns the folder: it settles when it is dropped, which
/// can write the recovery files once more, so the folder goes after it.
pub(super) fn window(tag: &str) -> (W, &'static State, PathBuf) {
    let mut w = W::with_held_timers(tag);
    let state: &'static State = Box::leak(Box::new(State::new()));
    w.app.program_end.source = state;
    let recovery = test_dir::TestDir::new(&format!("program-end-recovery-{tag}"));
    w.app.recovery.root = recovery.to_path_buf();
    let root = recovery.to_path_buf();
    w.kept.push(recovery);
    (w, state, root)
}

/// `logic` as eframe calls it.
fn logic(w: &mut W) {
    eframe::App::logic(&mut w.app, w.hl.ctx(), &mut eframe::Frame::_new_kittest());
}

/// How many files below `dir` hold `needle`.
pub(super) fn count_holding(dir: &Path, needle: &str) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    rd.map(|e| e.unwrap().path()).map(|p| if p.is_dir() { count_holding(&p, needle) } else { usize::from(std::fs::read_to_string(&p).is_ok_and(|t| t.contains(needle))) }).sum()
}

/// A note, a drawing and a text file with edits that are not saved; their paths.
pub(super) fn typed(w: &mut W) -> (PathBuf, PathBuf, PathBuf) {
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

// spec: DATA-033, DATA-028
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
    // break: in `end_saves` move the step "the text of the open dialog" before "the rescue of unsaved text", or after "the configuration"
    assert!(at("the rescue of unsaved text") < at("the text of the open dialog") && at("the text of the open dialog") < at("the mail draft"), "{steps:?}");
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

// spec: DEV-041, DATA-038
#[test]
fn data_038_a_scan_that_runs_when_the_session_ends_is_not_waited_for() {
    let (mut w, state, _recovery) = window("scan-at-end");
    w.app.rescan.due_now();
    w.hl.frames(&mut w.app, 1);
    assert!(w.app.rescan.in_flight(), "a scan runs, and only a later frame takes its result in");
    state.request();
    logic(&mut w);
    // no frame takes it in from here on: a wait for it (the end of each of these tests) would never be over
    assert_eq!(w.app.busy_jobs(), Vec::<&str>::new());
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
pub(super) fn hold_a_message(w: &mut W) {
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
    let _ = w.app.flush_all();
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
    // (the file has no test module: what is only for tests in it is a field and a gate, which name nothing of the display either)
    let source = include_str!("program_end.rs");
    let steps = &source[source.find("pub(crate) fn end_program").expect("end_program")..];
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
fn never_confirming(tag: &str) -> (W, PathBuf, crate::ui_test_support::HeldClock) {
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
    assert_eq!(w.app.chat.in_flight(), 1, "handed over, never confirmed");
    // the 10 seconds of the question are used up
    crate::scheduler::advance(Duration::from_secs_f64(crate::chat::composer::hold::LEAVE_AFTER));
    eframe::App::on_exit(&mut w.app);
    assert_eq!(ROUNDS.with(std::cell::Cell::get), 0, "no round of waiting: the time was spent by the question");
    assert_eq!(w.app.chat.in_flight(), 1, "the message is not confirmed, and the end went on");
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

/// An account `name` whose source is a script that never confirms; its room "!a" takes encrypted messages.
fn attach_with_room(w: &mut W, name: &str) -> crate::chat::state::testing::Script {
    let script = crate::chat::state::testing::Script::default();
    w.app.chat.attach(crate::chat::state::testing::entry(name), Ok(Box::new(script.clone())));
    give_room(w, &script);
    script
}

/// The room "!a" of an account, as its source reports it.
fn give_room(w: &mut W, script: &crate::chat::state::testing::Script) {
    let room = crate::chat::RoomSummary { encryption: crate::chat::Encryption::Encrypted, ..crate::chat::rooms::room("!a", "Room A", crate::chat::RoomKind::Room, 5) };
    script.push(crate::chat::ChatUpdate::Rooms(vec![crate::chat::RoomDiff::Upsert(room)]));
    w.app.chat.poll();
}

/// A message of account `name` in the hold (it waits for "Send now").
fn hold_for(w: &mut W, name: &str, body: &str) {
    hold_in(w, name, body, None);
}

/// [`hold_for`] from the box of the thread `thread` of the room, or of the room itself.
fn hold_in(w: &mut W, name: &str, body: &str, thread: Option<&str>) {
    let chat = crate::chat::ChatRef { account: crate::chat::state::testing::entry(name).id, room: "!a".into() };
    let thread = thread.map(str::to_string);
    let held = crate::chat::composer::hold::Held { chat, message: crate::chat::Outgoing { body: body.into(), html: None }, text: body.into(), edit: None, reply: None, thread, encrypted: true, due: f64::INFINITY };
    w.app.chat.hold.push(held);
}

/// The window after "Send now": every named account has been handed one message ("from <name>") and never confirms it, and the plain file of the kept messages is in the
/// recovery folder. The rounds of the wait are counted from zero.
fn handed_over(tag: &str, names: &[&str]) -> (W, PathBuf, crate::ui_test_support::HeldClock, Vec<crate::chat::state::testing::Script>) {
    let clock = crate::ui_test_support::HeldClock::new();
    let (mut w, _state, recovery) = window(tag);
    w.app.chat.undelivered = crate::chat::undelivered::Undelivered::new(recovery.join("chat-undelivered.json"));
    let scripts: Vec<_> = names.iter().map(|n| attach_with_room(&mut w, n)).collect();
    for n in names {
        hold_for(&mut w, n, &format!("from {n}"));
    }
    w.app.program_end.pause = count_round;
    ROUNDS.with(|r| r.set(0));
    w.app.chat.answer_quit(crate::chat::state::QuitAnswer::SendNow);
    assert_eq!(w.app.chat.in_flight(), names.len(), "each account was handed one message");
    (w, recovery, clock, scripts)
}

fn rounds() -> u32 {
    ROUNDS.with(std::cell::Cell::get)
}

/// The rounds of a wait that goes on for the whole 10 seconds of the question (a round is 20 ms).
fn is_whole_wait(rounds: u32) -> bool {
    rounds > 250 && rounds <= 500
}

// spec: CHAT-509, CHAT-575, DATA-028
#[test]
fn chat_509_an_account_that_drops_out_with_an_unconfirmed_message_is_not_waited_for_and_its_message_stays_in_the_file() {
    let (mut w, recovery, _clock, _scripts) = handed_over("chat-wait-dropout", &["a"]);
    let file = recovery.join("chat-undelivered.json");
    // the account is not in the settings any more: its confirmation can never come
    w.app.chat.sync_accounts(&[]);
    assert_eq!(w.app.chat.in_flight(), 0);
    assert_eq!(w.app.chat.undelivered.withheld(), 1, "the message is kept, waiting for its account");
    assert!(std::fs::read_to_string(&file).unwrap().contains("from a"), "and it is in the file");
    // (take out the `accounts.retain` of `sync_accounts` or move `in_flight` back to `ChatState`: the count stays 1 and the close waits the 10 seconds)
    eframe::App::on_exit(&mut w.app);
    assert_eq!(rounds(), 0, "no round of waiting for a confirmation that cannot come");
    assert!(std::fs::read_to_string(&file).unwrap().contains("from a"), "the end kept it");
}

// spec: CHAT-509, CHAT-575, DATA-028
#[test]
fn chat_509_when_one_account_drops_out_the_close_still_waits_for_the_other_and_ends_when_it_confirms() {
    let (mut w, _recovery, _clock, scripts) = handed_over("chat-wait-other-confirms", &["a", "b"]);
    w.app.chat.sync_accounts(&[crate::chat::state::testing::entry("b")]);
    assert_eq!(w.app.chat.in_flight(), 1, "b's message is still waited for");
    assert!(!w.app.chat.may_close());
    // (take out the `in_flight` of the account in `sum`, e.g. return 0: the close would not wait for b at all)
    scripts[1].push(crate::chat::ChatUpdate::Queued { room: "!a".into() });
    eframe::App::on_exit(&mut w.app);
    assert!(rounds() <= 1, "it ends as soon as b confirms: {} rounds", rounds());
    assert_eq!(w.app.chat.in_flight(), 0);
}

// spec: CHAT-509, CHAT-575, DATA-028
#[test]
fn chat_509_when_one_account_drops_out_and_the_other_never_confirms_the_close_waits_the_whole_time() {
    let (mut w, _recovery, _clock, _scripts) = handed_over("chat-wait-other-never", &["a", "b"]);
    w.app.chat.sync_accounts(&[crate::chat::state::testing::entry("b")]);
    eframe::App::on_exit(&mut w.app);
    assert!(is_whole_wait(rounds()), "{} rounds: a wait that b can still end is not shortened", rounds());
    assert_eq!(w.app.chat.in_flight(), 1);
}

// spec: CHAT-509, CHAT-565, DATA-028
#[test]
fn chat_509_a_replaced_source_is_not_waited_for_but_a_message_given_to_the_new_one_is() {
    let (mut w, _recovery, _clock, _scripts) = handed_over("chat-wait-replaced", &["a"]);
    // the same id gets a new source (the client was built again): the old one's confirmation never comes
    let fresh = crate::chat::state::testing::Script::default();
    w.app.chat.attach(crate::chat::state::testing::entry("a"), Ok(Box::new(fresh.clone())));
    give_room(&mut w, &fresh);
    assert_eq!(w.app.chat.in_flight(), 0, "the new source starts at 0 (take out `in_flight: 0` for a copy of the old count in `attach`)");
    assert!(w.app.chat.all_handed_over());
    // a message through the new source is waited for
    hold_for(&mut w, "a", "second");
    w.app.chat.answer_quit(crate::chat::state::QuitAnswer::SendNow);
    assert_eq!(w.app.chat.in_flight(), 1);
    eframe::App::on_exit(&mut w.app);
    assert!(is_whole_wait(rounds()), "{} rounds", rounds());
}

/// The thread of the room whose box sends the new messages after a drop-out and a return.
const THREAD: &str = "$thread";

/// Account "a" had one message that its first source never confirmed; then its source was replaced (`drop_out`: it dropped out of the settings and came back), and a new message
/// was handed to the new source. The new source is returned.
fn old_source_gone_new_message_handed_over(tag: &str, drop_out: bool) -> (W, PathBuf, crate::ui_test_support::HeldClock, crate::chat::state::testing::Script) {
    let (mut w, recovery, clock, _old) = handed_over(tag, &["a"]);
    if drop_out {
        w.app.chat.sync_accounts(&[]);
    }
    let fresh = crate::chat::state::testing::Script::default();
    w.app.chat.attach(crate::chat::state::testing::entry("a"), Ok(Box::new(fresh.clone())));
    give_room(&mut w, &fresh);
    // after a return the message the account had not confirmed is back in the box of the room (CHAT-575), and a message sent from that box takes it out of the
    // file (CHAT-565): the new one is sent from the box of a thread, so that the old one stays where the late notice could touch it
    hold_in(&mut w, "a", "second", drop_out.then_some(THREAD));
    w.app.chat.answer_quit(crate::chat::state::QuitAnswer::SendNow);
    assert_eq!(w.app.chat.in_flight(), 1, "only the new message is waited for");
    (w, recovery, clock, fresh)
}

/// The notice of an earlier connection, as the source delivers it (`ChatUpdate::Earlier`, #1532).
fn earlier(u: crate::chat::ChatUpdate) -> crate::chat::ChatUpdate {
    crate::chat::ChatUpdate::Earlier(Box::new(u))
}

fn queued() -> crate::chat::ChatUpdate {
    crate::chat::ChatUpdate::Queued { room: "!a".into() }
}

fn refused(body: &str) -> crate::chat::ChatUpdate {
    crate::chat::ChatUpdate::NotSent { room: "!a".into(), message: crate::chat::Outgoing { body: body.into(), html: None }, why: "The room is gone.".into() }
}

/// The plain file of the kept messages, or nothing when it is not there.
fn kept_file(recovery: &Path) -> String {
    std::fs::read_to_string(recovery.join("chat-undelivered.json")).unwrap_or_default()
}

fn box_of_a() -> crate::chat::ChatRef {
    crate::chat::ChatRef { account: crate::chat::state::testing::entry("a").id, room: "!a".into() }
}

// spec: EXT-308, CHAT-509, CHAT-565, DATA-028, #1532
#[test]
fn chat_509_a_late_confirmation_of_a_replaced_source_before_the_own_one_confirms_nothing() {
    let (mut w, recovery, _clock, fresh) = old_source_gone_new_message_handed_over("chat-wait-late-replaced", false);
    // the late notice of the old connection comes first (the inbox is by account id): the source delivers it as `Earlier`
    fresh.push(earlier(queued()));
    w.app.chat.poll();
    // (take out the `!earlier &&` of the count in `ChatState::outcome`, or the `ChatUpdate::Earlier` arm of `poll`: the notice lowers the new count to 0 and the window may close)
    assert_eq!(w.app.chat.in_flight(), 1);
    assert!(!w.app.chat.may_close());
    // (and make `ChatState::outcome` call `undelivered.queued` for it: the entry of the new message leaves the file, unconfirmed)
    assert!(kept_file(&recovery).contains("second"), "the entry of the new message is in the file until its own confirmation");
    assert!(kept_file(&recovery).contains("from a"), "and the one of the old connection stays: it may have been sent");
    fresh.push(queued());
    w.app.chat.poll();
    assert_eq!(w.app.chat.in_flight(), 0);
    assert!(w.app.chat.may_close());
    assert!(!kept_file(&recovery).contains("second"), "its own confirmation took it out");
    assert!(kept_file(&recovery).contains("from a"), "the old one stays");
}

// spec: CHAT-509, CHAT-565, DATA-028, EXT-308, #1532
#[test]
fn chat_509_a_late_confirmation_after_a_drop_out_and_a_return_confirms_nothing_of_the_new_message() {
    let (mut w, recovery, _clock, fresh) = old_source_gone_new_message_handed_over("chat-wait-late-dropout", true);
    fresh.push(earlier(queued()));
    w.app.chat.poll();
    // (take out the `!earlier &&` of the count in `ChatState::outcome`: the notice lowers the new count to 0)
    assert_eq!(w.app.chat.in_flight(), 1);
    assert!(!w.app.chat.may_close());
    assert!(kept_file(&recovery).contains("second") && kept_file(&recovery).contains("from a"), "{}", kept_file(&recovery));
    fresh.push(queued());
    w.app.chat.poll();
    assert_eq!(w.app.chat.in_flight(), 0);
    assert!(w.app.chat.may_close());
    assert!(kept_file(&recovery).contains("from a"), "what the old connection did not confirm waits for its account's return and is not dropped");
}

// spec: CHAT-509, CHAT-565, DATA-028, EXT-308, #1532
#[test]
fn chat_509_a_late_confirmation_between_two_own_ones_and_after_them_confirms_no_new_message() {
    for drop_out in [false, true] {
        let (mut w, recovery, _clock, _old) = handed_over(if drop_out { "chat-late-between-dropout" } else { "chat-late-between" }, &["a"]);
        if drop_out {
            w.app.chat.sync_accounts(&[]);
        }
        let fresh = crate::chat::state::testing::Script::default();
        w.app.chat.attach(crate::chat::state::testing::entry("a"), Ok(Box::new(fresh.clone())));
        give_room(&mut w, &fresh);
        // (from the box of a thread after a return, as in `old_source_gone_new_message_handed_over`)
        let thread = drop_out.then_some(THREAD);
        hold_in(&mut w, "a", "second", thread);
        hold_in(&mut w, "a", "third", thread);
        w.app.chat.answer_quit(crate::chat::state::QuitAnswer::SendNow);
        assert_eq!(w.app.chat.in_flight(), 2);
        let file = || kept_file(&recovery);
        fresh.push(queued());
        w.app.chat.poll();
        assert_eq!(w.app.chat.in_flight(), 1);
        // the late one between the two own confirmations
        fresh.push(earlier(queued()));
        w.app.chat.poll();
        // (take out the `!earlier &&` of the count in `ChatState::outcome`, or make it call `undelivered.queued`: the count is 0 and both entries leave the file, `third` unconfirmed)
        assert_eq!(w.app.chat.in_flight(), 1, "drop_out {drop_out}");
        assert!(!w.app.chat.may_close());
        assert!(file().contains("second") && file().contains("third"), "both new entries are still in the file: the room is confirmed once of twice: {}", file());
        fresh.push(queued());
        w.app.chat.poll();
        assert_eq!(w.app.chat.in_flight(), 0);
        assert!(!file().contains("second") && !file().contains("third"), "both own confirmations came: {}", file());
        // after: a late notice and then a new message is handed over: nothing of the late one is held against it
        fresh.push(earlier(queued()));
        w.app.chat.poll();
        hold_in(&mut w, "a", "fourth", thread);
        w.app.chat.answer_quit(crate::chat::state::QuitAnswer::SendNow);
        w.app.chat.poll();
        assert_eq!(w.app.chat.in_flight(), 1);
        assert!(file().contains("fourth") && file().contains("from a"), "{}", file());
    }
}

// spec: CHAT-509, CHAT-565, DATA-028, EXT-308, #1532
#[test]
fn chat_509_a_late_refusal_of_a_frozen_message_puts_its_text_back_and_leaves_the_new_message_alone() {
    let (mut w, recovery, _clock, fresh) = old_source_gone_new_message_handed_over("chat-wait-late-refused", false);
    fresh.push(earlier(refused("from a")));
    w.app.chat.poll();
    // (let `ChatState::outcome` count it or match the entry of the new connection: the count falls to 0, or the text of "second" is in the box)
    assert_eq!(w.app.chat.in_flight(), 1);
    assert!(!w.app.chat.may_close());
    assert_eq!(w.app.chat.composer.text(&box_of_a()), "from a", "the text of the old message is back in its box, and only that");
    assert!(w.app.chat.messages.iter().any(|m| m.contains("The room is gone.") && m.contains("back in the box")), "{:?}", w.app.chat.messages);
    assert!(kept_file(&recovery).contains("second"), "the entry of the new message is untouched");
    fresh.push(queued());
    w.app.chat.poll();
    assert!(w.app.chat.may_close() && !kept_file(&recovery).contains("second"));
}

// spec: CHAT-509, CHAT-565, DATA-028, EXT-308, #1532
#[test]
fn chat_509_a_late_refusal_with_the_same_text_as_the_new_message_returns_one_text_and_leaves_the_new_entry_counted() {
    let (mut w, recovery, _clock, _old) = handed_over("chat-wait-late-same-text", &["a"]);
    let fresh = crate::chat::state::testing::Script::default();
    w.app.chat.attach(crate::chat::state::testing::entry("a"), Ok(Box::new(fresh.clone())));
    give_room(&mut w, &fresh);
    // the same words as the message of the old connection ("from a")
    hold_for(&mut w, "a", "from a");
    w.app.chat.answer_quit(crate::chat::state::QuitAnswer::SendNow);
    w.app.chat.poll();
    assert_eq!(kept_file(&recovery).matches("from a").count(), 2);
    fresh.push(earlier(refused("from a")));
    w.app.chat.poll();
    // (let `Undelivered::refused_earlier` look at entries that are not `frozen`: the new entry is taken as refused and the new message is not counted any more)
    assert_eq!(w.app.chat.in_flight(), 1);
    assert_eq!(w.app.chat.composer.text(&box_of_a()), "from a", "once");
    fresh.push(queued());
    w.app.chat.poll();
    assert_eq!(w.app.chat.in_flight(), 0, "the new message is confirmed by its own notice");
    assert_eq!(kept_file(&recovery).matches("from a").count(), 1, "only the entry of the old connection stays, as not sent");
    // a second late refusal of the same message finds no frozen entry left that may have been sent: no second text
    fresh.push(earlier(refused("from a")));
    w.app.chat.poll();
    assert_eq!(w.app.chat.composer.text(&box_of_a()), "from a");
}

// spec: CHAT-509, CHAT-565, CHAT-575, DATA-028, EXT-308, #1532
#[test]
fn chat_509_a_late_refusal_after_a_drop_out_and_a_return_does_not_double_the_text_already_in_the_box() {
    let (mut w, recovery, _clock, fresh) = old_source_gone_new_message_handed_over("chat-wait-late-unplaced", true);
    // the account came back: the message it had not confirmed is in its box (CHAT-575), and no entry of it is frozen any more
    let before = w.app.chat.composer.text(&box_of_a()).to_string();
    fresh.push(earlier(refused("from a")));
    w.app.chat.poll();
    // (put the text back into the box without asking `Undelivered::refused_earlier`: it is in the box twice)
    assert_eq!(w.app.chat.composer.text(&box_of_a()), before, "nothing is put into a box when no entry was given to an earlier connection");
    assert_eq!(w.app.chat.in_flight(), 1, "the new message is not touched");
    assert!(w.app.chat.messages.iter().any(|m| m.contains("The room is gone.") && !m.contains("back in the box")), "{:?}", w.app.chat.messages);
    assert!(kept_file(&recovery).contains("second") && kept_file(&recovery).contains("from a"));
}

// spec: CHAT-509, CHAT-565, DATA-028, #1532
#[test]
fn chat_509_an_add_on_that_names_no_connection_confirms_nothing_after_a_swap_and_the_entry_stays() {
    // The source (`ProtocolChatSource::is_late`) wraps a notice with no number into `Earlier` when the account had a source before; here is what the window does with it.
    let (mut w, recovery, _clock, fresh) = old_source_gone_new_message_handed_over("chat-wait-no-number", false);
    fresh.push(earlier(queued()));
    w.app.chat.poll();
    // (take out the `!earlier &&` of the count in `ChatState::outcome`)
    assert_eq!((w.app.chat.in_flight(), w.app.chat.may_close()), (1, false));
    assert!(kept_file(&recovery).contains("second"), "in doubt the entry stays");
    // nothing sends again by itself: the new message was handed over once, the old one never again
    assert_eq!(fresh.commands().iter().filter(|c| matches!(c, crate::chat::ChatCommand::Send { .. })).count(), 1);
}

// spec: CHAT-509, DATA-028
#[test]
fn chat_509_a_confirmation_of_one_account_does_not_lower_the_count_of_another() {
    let (mut w, _recovery, _clock, scripts) = handed_over("chat-wait-stray", &["a", "b"]);
    // a confirms its message and, strangely, one more
    scripts[0].push(crate::chat::ChatUpdate::Queued { room: "!a".into() });
    scripts[0].push(crate::chat::ChatUpdate::Queued { room: "!a".into() });
    w.app.chat.poll();
    assert_eq!(w.app.chat.account(&crate::chat::state::testing::entry("a").id).map(|a| a.in_flight), Some(0));
    assert_eq!(w.app.chat.in_flight(), 1, "b's message is still not confirmed");
    // (make the arms of `poll` lower one count of the state again, e.g. `in_flight` over all accounts: this is 0 and the window may close)
    assert!(!w.app.chat.may_close());
    scripts[1].push(crate::chat::ChatUpdate::Queued { room: "!a".into() });
    w.app.chat.poll();
    assert!(w.app.chat.may_close());
}

// spec: CHAT-509, DATA-028
#[test]
fn chat_509_an_account_that_is_listed_but_has_a_problem_or_is_offline_or_is_being_rebuilt_is_still_waited_for() {
    let (mut w, _recovery, _clock, _scripts) = handed_over("chat-wait-problem", &["a"]);
    let a = w.app.chat.accounts.iter_mut().find(|a| a.entry.id == crate::chat::state::testing::entry("a").id).expect("listed");
    a.problem = Some("The server is not reachable.".into());
    a.info.sync = crate::chat::SyncState::Offline;
    a.rebuilding = Some(0.0);
    // (count only accounts without a `problem` or that sync in `in_flight()`: the count is 0 and the wait is gone)
    assert_eq!(w.app.chat.in_flight(), 1);
    assert!(!w.app.chat.all_handed_over());
    eframe::App::on_exit(&mut w.app);
    assert!(is_whole_wait(rounds()), "{} rounds: the source may still confirm", rounds());
}

/// A window whose box holds a post typed this very moment (the 1.5 s of the rest have not passed, so nothing was written yet) and a keeper that writes below `store`.
pub(super) fn with_unsent_post(w: &mut W, dir: &Path) -> PathBuf {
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

/// The recovery file of the open dialog, as the end of the program wrote it.
fn dialog_file(recovery: &Path) -> PathBuf {
    recovery.join(crate::today::today_string()).join("open-dialog.txt")
}

/// End the program the way `session` says: a session end (with the vault's files held, when `held`) or a close.
fn end_it(w: &mut W, state: &'static State, session: bool, held: bool) {
    if !session {
        eframe::App::on_exit(&mut w.app);
        return;
    }
    w.app.program_end.deadline = Duration::ZERO;
    let lock = held.then(|| w.app.sync.tree.try_hold().expect("the tree is free"));
    state.request();
    logic(w);
    drop(lock);
}

// spec: DATA-033, DATA-028
#[test]
fn data_033_a_close_and_the_end_of_a_session_put_the_text_of_each_open_dialog_into_the_recovery_folder_also_with_the_vault_s_files_held() {
    for (session, held) in [(false, false), (true, false), (true, true)] {
        for (name, modal, word) in dialogs_with_text() {
            let (mut w, state, recovery) = window("dialog-text");
            w.app.modal = Some(modal);
            end_it(&mut w, state, session, held);
            // break: in `end_saves` (program_end.rs) take out the step "the text of the open dialog"
            let text = std::fs::read_to_string(dialog_file(&recovery)).unwrap_or_else(|e| panic!("{name} (session {session}, held {held}): {e}"));
            let vault = w.app.vault.as_ref().unwrap().root.display().to_string();
            assert!(text.contains(word) && text.contains(name) && text.contains("Day: ") && text.contains(&vault), "{name}: {text}");
            assert_eq!(count_holding(&recovery, word), 1, "{name}: once");
            assert!(!crate::recovery::unseen(&recovery).is_empty(), "the next start tells about the folder");
        }
    }
}

// spec: DATA-033, DATA-028
#[test]
fn data_033_a_dialog_that_is_as_it_opened_writes_nothing_at_the_end_of_the_program() {
    for session in [false, true] {
        for modal in [capture_modal(""), event_modal(""), formula_modal(""), Modal::DataUsage] {
            let (mut w, state, recovery) = window("dialog-untouched");
            w.app.modal = Some(modal);
            end_it(&mut w, state, session, false);
            // break: in `dialog_text_of` (dialog_text.rs) drop the guard `if w.changed()` of the capture window
            assert!(!dialog_file(&recovery).exists());
            assert_eq!(count_holding(&recovery, "Day: "), 0);
        }
    }
}

// spec: DATA-033, DATA-028
#[test]
fn data_033_what_is_typed_in_a_dialog_with_a_password_or_a_token_is_written_nowhere_below_the_recovery_folder() {
    for (session, held) in [(false, false), (true, false), (true, true)] {
        for i in 0..4 {
            let (mut w, state, recovery) = window("dialog-secret");
            let (name, modal) = dialogs_with_secrets(&mut w.app).remove(i);
            w.app.modal = Some(modal);
            end_it(&mut w, state, session, held);
            // break: in `dialog_text_of` or in the entry of the dialog (`modal_sources/builtin.rs`) return `DialogText::text(..)` with the fields of the dialog
            for word in [USER_NAME, SECRET] {
                assert_eq!(count_holding(&recovery, word), 0, "{name} (session {session}): {word}");
            }
            assert!(!dialog_file(&recovery).exists(), "{name}: no file of an open dialog");
        }
    }
}

// spec: DATA-033, DATA-028
#[test]
fn data_033_the_answers_of_a_question_of_the_palette_are_in_the_recovery_folder_at_the_end_of_the_program() {
    for session in [false, true] {
        let (mut w, state, recovery) = window("dialog-palette");
        let ctx = eframe::egui::Context::default();
        w.app.new_note_flow(&ctx);
        w.app.palette.open = None;
        let mut flow = crate::palette::Flow::new("shale", "note.new", w.app.palette_context(&ctx));
        flow.answers = vec![crate::palette::Answer::Text("palette-answer-1509".to_string())];
        w.app.run_palette_command(&ctx, flow);
        end_it(&mut w, state, session, false);
        // break: in `dialog_text_of` (dialog_text.rs) give `Modal::Palette` the kind `DialogText::Nothing`
        let text = std::fs::read_to_string(dialog_file(&recovery)).expect("the answer is in the recovery folder");
        assert!(text.contains("palette-answer-1509") && text.contains("Command palette"), "{text}");
    }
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
pub(super) fn with_unsent_comment(w: &mut W, dir: &Path) -> PathBuf {
    let file = dir.join("drafts.json");
    w.app.forge.composer = crate::forge::composer::Composer::new(crate::forge::drafts::Store::at(file.clone()));
    type_comment(w, 7, EDIT);
    file
}

/// Types `body` into the comment box of issue `number`.
pub(super) fn type_comment(w: &mut W, number: u64, body: &str) {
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
    // to see it fail: take the step "the unsent forge texts" out of `keep_texts`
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
        // to see it fail: leave the texts of `unsaved` out of `keep_forge_drafts`
        assert_eq!((count_holding(&recovery, EDIT), count_holding(&recovery, "another text")), (1, 1), "close: {close}");
        assert_eq!(count_holding(&recovery, "Comment on issue 7 of ada/shale"), 1, "the file says what the text was for");
        assert_eq!(count_holding(&recovery, "Comment on issue 9"), 0, "an empty box is no text");
    }
}

/// A window whose graph views are written to its vault (the tests do not write them by themselves), and the file of the main view.
fn graph_window(tag: &str) -> (W, &'static State, PathBuf, PathBuf) {
    let (mut w, state, recovery) = window(tag);
    let root = w.app.vdata.root.clone();
    let (_, problems) = w.app.graphs.open_vault(&root, true, &mut w.app.vdata.settings);
    assert!(problems.is_empty(), "{problems:?}");
    w.app.graphs.set_tree(w.app.sync.tree.clone());
    let file = root.join(".shale").join("graphs").join("main.json");
    (w, state, recovery, file)
}

fn change_graph(w: &mut W, click: crate::graph::GraphClick) {
    assert!(super::graph_event(&mut w.app.graphs, &crate::graph::GraphId::main(), &mut w.app.vdata, false, &mut vec![], click));
}

fn rings() -> crate::graph::GraphClick {
    crate::graph::GraphClick::Layout(crate::graph::Layout::Rings)
}

/// Where the main view goes when it cannot be written.
fn recovered_graph(recovery: &Path) -> PathBuf {
    recovery.join(crate::today::today_string()).join("graphs").join("main.json")
}

// spec: LINK-072, DATA-028
// the break: in `end_saves` leave out the step "the graph views"
#[test]
fn link_072_a_graph_view_changed_just_before_the_end_is_in_its_file() {
    for (how, tag) in [(Leave::Closed, "graph-end-closed"), (Leave::SessionEnd, "graph-end-session")] {
        let (mut w, _state, recovery, file) = graph_window(tag);
        change_graph(&mut w, rings());
        assert!(!file.exists(), "not written yet");
        w.app.end_program(how);
        assert!(std::fs::read_to_string(&file).unwrap().contains("rings"), "{how:?}");
        assert!(!recovered_graph(&recovery).exists(), "{how:?}: written, so not put aside too");
    }
}

// spec: LINK-072, SYNC-146, DATA-038
// the break: in `save_changed_graph_views` answer `(vec![], true)` when `try_hold` gives none (the view is not put into the recovery folder)
#[test]
fn link_072_at_the_end_with_the_vault_s_files_held_the_graph_view_goes_to_the_recovery_folder() {
    for (how, tag) in [(Leave::Closed, "graph-held-closed"), (Leave::SessionEnd, "graph-held-session")] {
        let (mut w, state, recovery, file) = graph_window(tag);
        change_graph(&mut w, rings());
        // the system has asked and no time is left: no step of either way waits for the lock
        w.app.program_end.deadline = Duration::ZERO;
        state.request();
        let held = w.app.sync.tree.try_hold().expect("the lock is free");
        w.app.end_program(how);
        assert!(!file.exists(), "{how:?}: nothing is written into the vault");
        assert!(std::fs::read_to_string(recovered_graph(&recovery)).unwrap().contains("rings"), "{how:?}");
        drop(held);
    }
}

// spec: LINK-072, DATA-032, DATA-035
// the break: in `Graphs::flush_all` leave out `failed.extend(..)` in the `Err(e)` arm (a view whose write failed is lost)
#[test]
fn link_072_a_graph_view_that_cannot_be_written_at_the_end_keeps_the_old_file_and_goes_to_the_recovery_folder() {
    use shale_fsio::fault::{self, Fault, Step};
    for (how, tag) in [(Leave::Closed, "graph-fail-closed"), (Leave::SessionEnd, "graph-fail-session")] {
        let (mut w, _state, recovery, file) = graph_window(tag);
        change_graph(&mut w, rings());
        assert!(w.app.graphs.save_now(&crate::graph::GraphId::main()).is_none());
        let old = std::fs::read(&file).unwrap();
        change_graph(&mut w, crate::graph::GraphClick::Follow(true));
        // armed inside the step, so that no write of an earlier step takes the fault
        let armed = Arc::new(Mutex::new(None));
        let keep = armed.clone();
        w.app.program_end.gate = Some(Box::new(move |what| {
            if what == "the graph views" {
                *keep.lock().unwrap() = Some(fault::arm(Step::Write, 0, Fault::Error));
            }
        }));
        w.app.end_program(how);
        assert!(armed.lock().unwrap().take().is_some(), "{how:?}: the step ran");
        assert_eq!(std::fs::read(&file).unwrap(), old, "{how:?}: the old file is whole");
        assert!(std::fs::read_to_string(recovered_graph(&recovery)).unwrap().contains("\"follow\": true"), "{how:?}");
    }
}

// spec: LINK-072, SYNC-146
// the break: in `save_changed_graph_views` take the lock (`try_hold`) before `has_unsaved` is asked
#[test]
fn link_072_the_end_with_no_changed_graph_view_asks_for_no_lock_and_writes_no_file() {
    let (mut w, _state, recovery, file) = graph_window("graph-end-clean");
    let tree = w.app.sync.tree.clone();
    let takes = Arc::new(Mutex::new(Vec::new()));
    let keep = takes.clone();
    w.app.program_end.gate = Some(Box::new(move |what| {
        // the step, and the one after it
        if what == "the graph views" || what == "the configuration" {
            keep.lock().unwrap().push(tree.takes());
        }
    }));
    w.app.end_program(Leave::Closed);
    let takes = takes.lock().unwrap().clone();
    assert!(takes.len() == 2 && takes[0] == takes[1], "{takes:?}");
    assert!(!file.exists() && !recovered_graph(&recovery).exists());
}
