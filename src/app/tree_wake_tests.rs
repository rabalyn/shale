//! A save held back by a running sync is made when the sync lets the tree go, not when the backoff of the scheduler next looks
//! (SYNC-013, PERF-027, #1364). Every test holds the tree, types an edit and lets the window run for 30 idle virtual seconds, so
//! that its retry is at the cap of 5 s; then the tree is let go. No test waits for a clock: the threads are ordered by channels (DEV-130).
//! While the tree is held the edit is only in memory, as it was before the wake existed: the wake changes how soon it is saved after
//! the release, never what is kept while it is held.

use super::idle_tests::W;
use super::*;
use crate::git::TreeGuard;
use crate::scheduler;
use eframe::egui;

const EDIT: &str = "an edit that waits for the sync";

/// A window that its jobs can wake: the app knows the context, as the real one does from its start.
fn window(tag: &str) -> W {
    let mut w = W::new(tag);
    w.app.ctx = Some(w.hl.ctx().clone());
    w
}

/// A window with an edit in the start note, the tree held and the retry of the autosave grown to its cap.
fn held_for_long(tag: &str) -> (W, PathBuf, TreeGuard) {
    let mut w = window(tag);
    let (rel, _) = w.type_into_start_note(&format!("\n{EDIT}\n"));
    let held = w.app.sync.tree.try_hold().expect("the tree is free");
    let asked = w.run(Duration::from_secs(30));
    assert!(w.app.notes[&rel].dirty, "a sync holds the tree: nothing is saved into the middle of it");
    assert!(asked.next.is_some_and(|d| d >= Duration::from_secs(1)), "the retry has backed off: {:?}", asked.next);
    assert!(w.app.sync.tree.wakes_on_release(), "the release will wake the window");
    (w, rel, held)
}

fn saved(w: &W, rel: &Path) -> bool {
    crate::note_props::unstamped(&w.on_disk(rel)).contains(EDIT)
}

/// A drawing and a text file in the vault with an edit each that is not saved; their rel paths.
pub(super) fn dirty_drawing_and_text(w: &mut W) -> (PathBuf, PathBuf) {
    let mut scene = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
    scene.elements.truncate(2);
    crate::fsutil::write_atomic(&w.dir.join("D.excalidraw"), scene.to_json().as_bytes()).unwrap();
    crate::fsutil::write_atomic(&w.dir.join("script.rs"), b"fn f1() {}\n").unwrap();
    w.app.rescan();
    w.quiet();
    let (drawing, text) = (PathBuf::from("D.excalidraw"), PathBuf::from("script.rs"));
    w.app.open(&drawing, false);
    w.app.open(&text, true);
    w.hl.frames(&mut w.app, 3);
    let d = w.app.drawings.get_mut(&drawing).unwrap();
    d.scene.elements.truncate(1);
    d.dirty = true;
    d.last_edit = scheduler::now();
    let t = w.app.text_tabs.get_mut(&text).and_then(|t| t.doc.as_mut()).expect("the text file is edited");
    t.text.push_str("// edit\n");
    t.dirty = true;
    t.last_edit = scheduler::now();
    (drawing, text)
}

// spec: PERF-027, SYNC-013
#[test]
fn perf_027_the_release_of_the_tree_wakes_the_window_and_the_first_frame_saves_without_a_wait() {
    let (mut w, rel, held) = held_for_long("wake");
    w.hl.take_wakes();
    drop(held);
    // fails without the wake: the frame below saves in any case, so what is checked is that the window was asked for it
    assert!(w.hl.take_wakes() > 0, "the release asked the window for a frame");
    w.hl.frames(&mut w.app, 1);
    assert!(!w.app.notes[&rel].dirty && saved(&w, &rel), "saved by the first frame, no virtual second has passed");
}

// spec: PERF-027, SYNC-013
#[test]
fn perf_027_a_tree_freed_in_the_middle_of_a_job_saves_while_the_job_goes_on() {
    let mut w = window("wake-job");
    let (rel, _) = w.type_into_start_note(&format!("\n{EDIT}\n"));
    let lock = w.app.sync.tree.clone();
    let ((held_tx, held_rx), (free_tx, free_rx), (freed_tx, freed_rx), (end_tx, end_rx)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>(), std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
    // the job: merges (holds the tree), lets it go and goes on pushing
    let job = std::thread::spawn(move || {
        let tree = lock.hold();
        held_tx.send(()).unwrap();
        free_rx.recv().ok();
        drop(tree);
        freed_tx.send(()).unwrap();
        end_rx.recv().ok();
    });
    held_rx.recv().unwrap();
    w.run(Duration::from_secs(30));
    assert!(w.app.notes[&rel].dirty && w.app.sync.tree.wakes_on_release());
    w.hl.take_wakes();
    free_tx.send(()).unwrap();
    freed_rx.recv().unwrap();
    assert!(w.hl.take_wakes() > 0, "the job's release woke the window, the job is not over");
    w.hl.frames(&mut w.app, 1);
    assert!(!w.app.notes[&rel].dirty && saved(&w, &rel), "saved while the job still runs");
    end_tx.send(()).unwrap();
    job.join().unwrap();
}

// spec: PERF-027, SYNC-013, DATA-011
#[test]
fn perf_027_closing_during_the_backoff_with_the_tree_free_again_writes_the_note() {
    let (mut w, rel, held) = held_for_long("exit-free");
    drop(held);
    eframe::App::on_exit(&mut w.app);
    assert!(saved(&w, &rel), "written at the exit, with no frame in between");
}

// spec: PERF-027, SYNC-013, DATA-011
#[test]
fn perf_027_closing_while_the_tree_is_still_held_leaves_the_vault_alone_and_rescues_a_note_a_drawing_and_a_text_file() {
    let (mut w, rel, held) = held_for_long("exit-held");
    let (drawing, text) = dirty_drawing_and_text(&mut w);
    let (note_before, drawing_before, text_before) = (w.on_disk(&rel), w.on_disk(&drawing), w.on_disk(&text));
    let recovery = test_dir::TestDir::new("tree-wake-recovery");
    w.app.recovery.root = recovery.to_path_buf();
    // no wait for a merge that does not end in this test
    w.app.sync.tree_wait = Some(Duration::ZERO);
    eframe::App::on_exit(&mut w.app);
    assert_eq!((w.on_disk(&rel), w.on_disk(&drawing), w.on_disk(&text)), (note_before, drawing_before, text_before), "nothing is written into the vault under a merge");
    let day = recovery.join(crate::today::today_string());
    assert!(std::fs::read_to_string(day.join(&rel)).unwrap().contains(EDIT), "the note is in the recovery folder");
    assert!(day.join(&drawing).exists(), "the drawing is in the recovery folder");
    assert!(std::fs::read_to_string(day.join(&text)).unwrap().contains("// edit"), "the text file is in the recovery folder");
    drop(held);
}

fn other_vault(tag: &str) -> test_dir::TestDir {
    let other = test_dir::TestDir::new(tag);
    crate::fsutil::write_atomic(&other.join("Other.md"), b"other\n").unwrap();
    other
}

// spec: PERF-027, SYNC-013, DATA-009, DEV-055
#[test]
fn perf_027_switching_the_vault_during_the_backoff_with_the_tree_free_again_saves_the_note_first() {
    let other_path = {
        // The window runs its final frames in W::drop, while the second vault still exists.
        let other = other_vault("tree-wake-other-a");
        let (mut w, rel, held) = held_for_long("switch-free");
        drop(held);
        w.app.open_vault(&other);
        assert!(saved(&w, &rel), "the note of the vault that was left is saved");
        assert_eq!(w.app.vault.as_ref().map(|v| v.root.as_path()), Some(other.path()), "and the switch went on");
        other.to_path_buf()
    };
    assert!(!other_path.try_exists().unwrap(), "the second vault is gone after the window settles");
}

// spec: PERF-027, SYNC-013, DATA-009
#[test]
fn perf_027_switching_the_vault_while_the_tree_is_still_held_is_refused_and_the_buffers_stay_dirty() {
    let (mut w, rel, held) = held_for_long("switch-held");
    let (drawing, _text) = dirty_drawing_and_text(&mut w);
    let root = w.app.vault.as_ref().unwrap().root.clone();
    let note_before = w.on_disk(&rel);
    w.app.sync.tree_wait = Some(Duration::ZERO);
    let other = other_vault("tree-wake-other-b");
    w.app.open_vault(&other);
    assert_eq!(w.app.vault.as_ref().map(|v| v.root.clone()), Some(root), "the switch is refused");
    assert!(w.app.notes[&rel].dirty && w.app.drawings[&drawing].dirty, "the buffers stay dirty");
    assert_eq!(w.on_disk(&rel), note_before);
    drop(held);
}

// spec: PERF-027, SYNC-013
#[test]
fn perf_027_a_window_that_lost_the_focus_during_the_backoff_saves_at_the_release_without_the_focus_coming_back() {
    let (mut w, rel, held) = held_for_long("focus");
    w.hl.frame(&mut w.app, vec![egui::Event::WindowFocused(false)]);
    w.hl.frames(&mut w.app, 1);
    assert!(w.app.notes[&rel].dirty);
    w.hl.take_wakes();
    drop(held);
    assert!(w.hl.take_wakes() > 0, "the release asked the window for a frame, focused or not");
    w.hl.frames(&mut w.app, 1);
    assert!(!w.app.notes[&rel].dirty && saved(&w, &rel));
}

// spec: PERF-027, SYNC-013, DATA-009
#[test]
fn perf_027_after_the_release_and_one_frame_the_file_holds_the_edit_for_a_crash() {
    let (mut w, rel, held) = held_for_long("crash");
    // (while the tree is held the edit is only in memory, as it was before the wake: a crash then loses it)
    assert!(!saved(&w, &rel));
    w.hl.take_wakes();
    drop(held);
    assert!(w.hl.take_wakes() > 0);
    w.hl.frames(&mut w.app, 1);
    // read from the disk, with no on_exit: what a crash would leave
    assert!(saved(&w, &rel), "on disk after the first frame");
}

// spec: PERF-027, SYNC-013
#[test]
fn perf_027_a_tree_held_for_ten_minutes_stays_dirty_without_a_message_loop_and_one_release_saves_every_note() {
    let (mut w, rel, held) = held_for_long("ten-minutes");
    let asked = w.run(Duration::from_secs(600));
    assert!(w.app.notes[&rel].dirty);
    assert!(asked.frames <= 150, "{} frames in ten minutes; causes {:?}; waits {:?}", asked.frames, asked.causes, asked.waits);
    assert!(!w.app.toasts.iter().any(|(t, _)| t.contains("still changing")), "no message at every try: {:?}", w.app.toasts);
    // a second note is edited while the first one waits
    crate::fsutil::write_atomic(&w.dir.join("Plain.md"), b"Plain text.\n").unwrap();
    w.app.rescan();
    w.quiet();
    let second = PathBuf::from("Plain.md");
    w.app.open(&second, true);
    w.hl.frames(&mut w.app, 2);
    let doc = w.app.notes.get_mut(&second).unwrap();
    doc.text.push_str("second edit\n");
    doc.dirty = true;
    doc.last_edit = scheduler::now();
    let text = doc.text.clone();
    w.app.vault.as_mut().unwrap().set_note_text(&second, &text);
    w.run(Duration::from_secs(10));
    assert!(w.app.notes[&rel].dirty && w.app.notes[&second].dirty);
    w.hl.take_wakes();
    drop(held);
    assert!(w.hl.take_wakes() > 0);
    w.hl.frames(&mut w.app, 1);
    assert!(!w.app.notes[&rel].dirty && !w.app.notes[&second].dirty, "one release saved both");
    assert!(w.on_disk(&second).contains("second edit"));
}

// spec: PERF-027, SYNC-013
#[test]
fn perf_027_a_window_with_nothing_to_save_is_not_woken_by_a_sync() {
    let mut w = window("no-wake");
    assert!(w.app.autosave_due().is_none());
    // the look at the chat notes for text below deleted messages is over: it wants the tree as well, once after a change (OWN-016)
    crate::ui_test_support::poll_until("the chat notes were looked at", || {
        w.hl.frames(&mut w.app, 1);
        w.app.chat.archive.questions_key.is_some()
    });
    let held = w.app.sync.tree.try_hold().expect("the tree is free");
    w.hl.frames(&mut w.app, 2);
    // (the lock is asked, not the count of wakes: an event of the folder's watcher may wake the window at any time)
    assert!(!w.app.sync.tree.wakes_on_release(), "no wake is kept when no buffer waits");
    drop(held);
}

// spec: PERF-027, SYNC-013, OWN-016, OWN-029
#[test]
fn perf_027_the_look_at_the_chat_notes_runs_off_the_window_and_its_take_in_waits_for_the_tree_and_is_made_at_the_release() {
    let mut w = window("questions");
    // a wait for the tree inside a frame would end at once and say that the sync is still changing files
    w.app.sync.tree_wait = Some(Duration::ZERO);
    let held = w.app.sync.tree.try_hold().expect("the tree is free");
    w.app.chat.archive.questions_show = true;
    w.app.toasts.clear();
    // the look itself needs no lock: it runs on a thread of its own and its result waits for the tree
    crate::ui_test_support::poll_until("the look is done and its result waits", || {
        w.hl.frames(&mut w.app, 1);
        w.app.chat.archive.look_done.is_some()
    });
    assert!(w.app.chat.archive.questions_show, "a sync holds the tree: the result is not taken in");
    assert!(!w.app.toasts.iter().any(|(t, _)| t.contains("still changing")), "the frame did not wait for the tree: {:?}", w.app.toasts);
    assert!(w.app.sync.tree.wakes_on_release(), "the release will wake the window");
    w.hl.take_wakes();
    drop(held);
    assert!(w.hl.take_wakes() > 0, "the release asked the window for a frame");
    w.hl.frames(&mut w.app, 1);
    assert!(!w.app.chat.archive.questions_show, "taken in by the first frame after the release");
    assert!(w.app.chat.archive.look_done.is_none() && w.app.chat.archive.look.is_none());
}
