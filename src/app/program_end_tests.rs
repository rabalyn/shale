//! The end of the program without a process (DATA-026, DATA-028, DATA-029, DATA-030, #1456): the window's `logic` does the work when the system asks, with a
//! `State` of the test's own (never the process's), so no test sets a flag that another reads. The real signals are in `session_end_process_tests.rs`.
//! No test depends on elapsed time: a deadline of zero is spent at once; a lock that is held is held for the whole test.

use super::idle_tests::W;
use super::program_end::Leave;
use super::*;
use crate::session_end::State;
use std::sync::{Arc, Mutex};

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

// spec: DATA-026
#[test]
fn data_026_a_window_that_was_not_asked_to_end_does_nothing_in_logic() {
    let (mut w, state, recovery) = window("none");
    let (note, ..) = typed(&mut w);
    logic(&mut w);
    assert!(w.app.notes[&note].dirty, "nothing was saved");
    assert!(!w.app.program_end.ended_by_system());
    assert!(!state.wait_finished(Duration::ZERO));
    assert_eq!(count_holding(&recovery, EDIT), 0);
}

// spec: DATA-026, DATA-028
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
fn data_028_the_steps_run_in_the_order_of_what_a_loss_would_cost_and_the_end_of_a_session_starts_no_restart() {
    let (mut w, state, _recovery) = window("order");
    typed(&mut w);
    let seen = record_steps(&mut w);
    state.request();
    logic(&mut w);
    let steps = seen.lock().unwrap().clone();
    let at = |name: &str| steps.iter().position(|s| s == name).unwrap_or_else(|| panic!("{name} is not in {steps:?}"));
    assert!(at("the open files") < at("the rescue of unsaved text") && at("the rescue of unsaved text") < at("the settings of the vault"));
    assert!(at("the settings of the vault") < at("the configuration") && at("the configuration") < at("the history snapshot"));
    assert!(at("the history snapshot") < at("the held chat messages") && at("the held chat messages") < at("the hold of the vault's files"));
    assert_eq!(steps.last().map(String::as_str), Some("the hold of the vault's files"), "nothing saves after the hold");
    assert!(!steps.iter().any(|s| s == "the restart of an update"), "no program is started at a logout: {steps:?}");
}

// spec: DATA-028
#[test]
fn data_028_a_closed_window_restarts_an_update_and_a_session_end_does_not() {
    let (mut w, _state, _recovery) = window("closed-steps");
    let seen = record_steps(&mut w);
    eframe::App::on_exit(&mut w.app);
    let steps = seen.lock().unwrap().clone();
    assert!(steps.iter().any(|s| s == "the restart of an update") && !steps.iter().any(|s| s == "the held chat messages"), "{steps:?}");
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
    assert!(!steps.iter().any(|s| s == "the history snapshot" || s == "the held chat messages"), "the extras are left out: {steps:?}");
    assert!(state.wait_finished(Duration::ZERO));
    // the lock was free: the text is saved in the vault, and nothing is in the recovery folder
    assert!(crate::note_props::unstamped(&w.on_disk(&note)).contains(EDIT) || count_holding(&recovery, EDIT) >= 1, "the text is kept in one of the two places");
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

// spec: DATA-026, DATA-028
#[test]
fn data_026_after_the_end_of_a_session_the_window_draws_nothing_and_saves_nothing_and_the_work_is_not_done_again() {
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

// spec: DATA-026, SYNC-013
#[test]
fn data_026_a_wait_for_the_lock_ends_at_once_when_the_system_has_asked_and_a_free_lock_is_taken() {
    let (mut w, state, _recovery) = window("wait");
    let (note, ..) = typed(&mut w);
    // a wait of an hour that only the request can end
    w.app.sync.tree_wait = Some(Duration::from_secs(3600));
    let held = w.app.sync.tree.try_hold().expect("the tree is free");
    state.request();
    w.app.flush_all();
    assert!(w.app.notes[&note].dirty, "nothing was saved while the lock was held");
    drop(held);
    let lock = w.app.sync.tree.clone();
    assert!(lock.hold_for_until(Duration::ZERO, || true).is_some(), "a lock that is free is taken, whatever give_up says");
    let _g = lock.try_hold().unwrap();
    assert!(lock.hold_for_until(Duration::from_secs(3600), || true).is_none());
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
fn data_029_a_window_run_without_a_display_of_x11_attaches_nothing() {
    struct NoDisplay;
    impl winit::raw_window_handle::HasDisplayHandle for NoDisplay {
        fn display_handle(&self) -> Result<winit::raw_window_handle::DisplayHandle<'_>, winit::raw_window_handle::HandleError> {
            Err(winit::raw_window_handle::HandleError::Unavailable)
        }
    }
    assert!(!crate::session_end::x11::attach(&NoDisplay), "no handle: nothing is installed, and nothing fails");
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
