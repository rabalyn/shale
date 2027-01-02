//! Editing and saving a diagram in the whole window (EXT-349, EXT-353, EXT-355, EXT-356, EXT-360, EXT-366, EXT-367) over the files of boxes of the test helper. Under the checks,
//! `break:` names the line whose removal makes the test fail. Nothing is timed: a save is asked for by the test, or waited for by its effect (DEV-130).

use super::tab::DiagramTab;
use super::ui_tests::{window_over, world, W};
use crate::extension::diagram::testkit::{Fault, SaveOut, Script};
use crate::i18n::{tr, tr_args};
use crate::ui_test_support::HeldClock;
use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2};
use shale_fsio::fault::{self, Fault as Disk, Step};
use shale_source_protocol::{EditOp, DIAGRAM_EDIT, DIAGRAM_SAVE};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use test_dir::TestDir;

/// A guard against a hang, not a time that is measured.
const LONG: std::time::Duration = std::time::Duration::from_secs(120);
pub(super) const PLAN: &[u8] = b"boxes\n# kept comment\na 10 10\nb 200 10\npage p2\nc 10 10\n";
pub(super) const MOVED: &[u8] = b"boxes\n# kept comment\na 15 17\nb 200 10\npage p2\nc 10 10\n";
const THEIRS: &[u8] = b"boxes\na 99 99\nb 200 10\npage p2\nc 10 10\n";

pub(super) fn script(save: SaveOut) -> Script {
    Script { save, ..Script::default() }
}

pub(super) fn tab(w: &W) -> &DiagramTab {
    w.app.diagram_tabs.get(Path::new("Plan.boxes")).expect("the tab")
}

pub(super) fn open(w: &mut W) {
    w.app.open(Path::new("Plan.boxes"), false);
    w.until("the page is shown", |w| w.app.diagram_tabs.get(Path::new("Plan.boxes")).is_some_and(|t| t.shown().is_some() && t.doc.is_some()));
}

pub(super) fn plan_world(tag: &str, save: SaveOut) -> W {
    let mut w = world(tag, &[("Plan.boxes", PLAN)], true, script(save));
    open(&mut w);
    w
}

/// The box `a` moved by 5 and 7.
pub(super) fn move_a(w: &mut W) {
    w.app.diagram_tabs.tab_mut(Path::new("Plan.boxes")).unwrap().apply(vec![EditOp::Move { ids: vec!["a".into()], dx: 5.0, dy: 7.0 }]);
    w.until("the change is applied", |w| w.app.diagram_tabs.get(Path::new("Plan.boxes")).and_then(|t| t.doc.as_ref()).is_some_and(|d| !d.waits()));
}

/// Asks for a save and waits until it is over, written or not.
pub(super) fn save(w: &mut W) {
    ask_save(w);
    w.until("the save is over", |w| !saving(w));
}

pub(super) fn ask_save(w: &mut W) {
    let tree = w.app.hold_sync_tree_following().expect("the tree is free");
    w.app.save_diagram(&tree, Path::new("Plan.boxes"));
}

pub(super) fn saving(w: &W) -> bool {
    w.app.diagram_tabs.saving().next().is_some()
}

pub(super) fn on_disk(w: &W) -> Vec<u8> {
    std::fs::read(w.vault.join("Plan.boxes")).unwrap()
}

/// The names of the files of the vault, but for the app's own folders.
pub(super) fn files(folder: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.')).collect();
    out.sort();
    out
}

pub(super) fn toasts(w: &W) -> String {
    w.app.toasts.iter().map(|t| t.0.as_str()).collect::<Vec<_>>().join("\n")
}

fn key(w: &mut W, key: Key) {
    let e = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::COMMAND };
    w.hl.frame(&mut w.app, vec![e(true)]);
    w.hl.frame(&mut w.app, vec![e(false)]);
}

// spec: EXT-353, EXT-355, EXT-356, EXT-357
#[test]
fn ext_353_a_drag_moves_a_box_undo_and_redo_take_it_back_and_again_and_one_save_writes_only_that() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-drag", SaveOut::Good);
    let (canvas, view) = (tab(&w).canvas, tab(&w).camera.view(tab(&w).canvas));
    let from = view.to_screen(Pos2::new(30.0, 25.0));
    assert!(canvas.contains(from));
    let to = from + eframe::egui::vec2(5.0, 7.0) * view.zoom;
    w.hl.press_and_move(&mut w.app, from, &[from + (to - from) * 0.5, to]);
    w.hl.release(&mut w.app, to);
    w.until("the move is applied", |w| tab(w).doc.as_ref().is_some_and(|d| d.can_undo()));
    assert_eq!(w.seen.edits.load(Ordering::SeqCst), 1, "one op for one drag");
    assert_eq!(tab(&w).camera.view(canvas).offset, view.offset, "the drag of an item does not pan");
    assert!(tab(&w).dirty());
    assert_eq!(on_disk(&w), PLAN, "nothing is written by the edit");
    assert!(w.says(&tr("diagram-unsaved")));
    key(&mut w, Key::Z);
    w.until("undone", |w| tab(w).doc.as_ref().is_some_and(|d| d.can_redo()));
    key(&mut w, Key::Y);
    w.until("done again", |w| tab(w).doc.as_ref().is_some_and(|d| d.can_undo() && !d.waits()));
    assert_eq!(w.seen.saves.load(Ordering::SeqCst), 0, "no file is asked for at a step");
    w.click(&tr("diagram-save-tip"));
    w.until("saved", |w| !tab(w).dirty());
    let written = on_disk(&w);
    let text = String::from_utf8(written).unwrap();
    assert!(text.starts_with("boxes\n# kept comment\na ") && text.ends_with("b 200 10\npage p2\nc 10 10\n"), "only the line of the box changed: {text}");
    assert_ne!(text.as_bytes(), PLAN);
    assert!(!tab(&w).dirty());
    assert_eq!(w.seen.saves.load(Ordering::SeqCst), 2, "the file, and the way back to the original before its first change (EXT-366)");
    assert!(toasts(&w).contains("original"), "a file Shale did not write is kept in the trash before its first change");
}

// spec: EXT-367, DATA-011
#[test]
fn ext_367_edits_that_have_rested_are_saved_by_themselves_and_a_look_alone_writes_nothing() {
    let mut w = plan_world("diagram-edit-auto", SaveOut::Good);
    w.hl.frames(&mut w.app, 5);
    assert_eq!((w.seen.saves.load(Ordering::SeqCst), on_disk(&w).as_slice()), (0, PLAN));
    move_a(&mut w);
    // break: `self.autosave_diagrams(…)` in `autosave`
    w.until("written", |w| on_disk(w) == MOVED && !tab(w).dirty());
}

// spec: EXT-356
#[test]
fn ext_356_a_file_changed_on_disk_meanwhile_keeps_that_version_and_the_edits_become_a_conflict_copy() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-conflict", SaveOut::Good);
    move_a(&mut w);
    crate::fsutil::write_atomic(&w.vault.join("Plan.boxes"), THEIRS).unwrap();
    save(&mut w);
    // break: `doc.base_stamp()` in `write_diagram` taken from the file on disk
    assert_eq!(on_disk(&w), THEIRS);
    let copy = files(&w.vault).into_iter().find(|n| n != "Plan.boxes").expect("a conflict copy");
    assert_eq!(std::fs::read(w.vault.join(&copy)).unwrap(), MOVED, "{copy}");
    assert!(toasts(&w).contains("Plan"), "{}", toasts(&w));
    w.until("the tab shows the other version", |w| w.app.diagram_tabs.get(Path::new("Plan.boxes")).is_some_and(|t| t.shown().is_some() && !t.dirty()));
}

// spec: EXT-367
#[test]
fn ext_367_a_file_deleted_or_renamed_meanwhile_is_not_made_again_and_the_edits_can_go_into_a_new_file() {
    for renamed in [false, true] {
        let _clock = HeldClock::new();
        let mut w = plan_world(&format!("diagram-edit-gone{renamed}"), SaveOut::Good);
        move_a(&mut w);
        let file = w.vault.join("Plan.boxes");
        if renamed {
            std::fs::rename(&file, w.vault.join("Other.boxes")).unwrap();
        } else {
            std::fs::remove_file(&file).unwrap();
        }
        let before = files(&w.vault);
        save(&mut w);
        // break: `!abs.is_file()` in `write_diagram`
        assert_eq!(files(&w.vault), before, "renamed: {renamed}");
        assert!(tab(&w).dirty(), "the edits stay");
        assert!(toasts(&w).contains(&tr("diagram-save-gone")), "{}", toasts(&w));
        w.app.save_diagram_separately(Path::new("Plan.boxes"));
        let new: Vec<String> = files(&w.vault).into_iter().filter(|n| !before.contains(n)).collect();
        assert_eq!(new.len(), 1);
        assert_eq!(std::fs::read(w.vault.join(&new[0])).unwrap(), MOVED);
    }
}

// spec: DATA-050, DATA-009
#[test]
fn data_050_a_diagram_of_a_vault_that_is_gone_stays_in_its_tab_and_no_folder_is_made() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-vault-gone", SaveOut::Good);
    move_a(&mut w);
    let root = w.app.vault.as_ref().unwrap().root.clone();
    std::fs::remove_dir_all(&root).unwrap();
    save(&mut w);
    // break: the `place::check` arm of `write_diagram` (the tab then only says that the file is gone, and no notice is raised)
    assert!(!root.exists());
    assert!(tab(&w).dirty(), "the edits stay");
    assert!(crate::vault::place::was_refused(&root));
    assert!(!toasts(&w).contains("Plan.boxes"), "one notice for all, no message for the file: {}", toasts(&w));
}

// spec: EXT-367, EXT-360
#[test]
fn ext_360_a_helper_that_dies_during_an_edit_or_during_a_save_is_started_again_and_the_edits_are_replayed() {
    for during in [DIAGRAM_EDIT, DIAGRAM_SAVE] {
        let _clock = HeldClock::new();
        let mut w = plan_world(&format!("diagram-edit-die{}", during.replace('/', "-")), SaveOut::Good);
        move_a(&mut w);
        w.plan.push(&[(during, Fault::Die)]);
        // break: `self.replay(session, cancel)` in `ensure_open`
        w.app.diagram_tabs.tab_mut(Path::new("Plan.boxes")).unwrap().apply(vec![EditOp::Move { ids: vec!["b".into()], dx: 1.0, dy: 0.0 }]);
        w.until("applied", |w| tab(w).doc.as_ref().is_some_and(|d| !d.waits()));
        save(&mut w);
        assert_eq!(on_disk(&w), String::from_utf8_lossy(MOVED).replace("b 200 10", "b 201 10").into_bytes(), "{during}");
        assert!(!tab(&w).dirty(), "{during}: {}", toasts(&w));
    }
}

// spec: EXT-367, DATA-011
#[test]
fn ext_367_a_full_disk_leaves_the_file_as_it_was_and_the_edits_in_the_tab_until_a_save_works() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-full", SaveOut::Good);
    move_a(&mut w);
    {
        let _armed = fault::arm(Step::Write, 0, Disk::NoSpace);
        for hit in 1..64 {
            fault::also(Step::Write, hit, Disk::NoSpace);
        }
        save(&mut w);
    }
    // break: the `Err(e)` arm of `write_diagram` clearing the edits
    assert_eq!(on_disk(&w), PLAN);
    assert_eq!(files(&w.vault), ["Plan.boxes"]);
    assert!(tab(&w).dirty());
    assert!(toasts(&w).contains("Plan.boxes"), "{}", toasts(&w));
    assert!(w.says(&tr("diagram-save-separate-tip")));
    save(&mut w);
    assert_eq!(on_disk(&w), MOVED);
}

// spec: EXT-355, EXT-366, EXT-367
#[test]
fn ext_355_a_returned_file_that_is_damaged_empty_too_big_or_has_lost_something_is_never_written() {
    for (name, how) in [
        ("damaged", SaveOut::Damaged),
        ("empty", SaveOut::Empty),
        ("big", SaveOut::TooBig),
        ("page", SaveOut::LostPage),
        ("item", SaveOut::LostItem),
        ("stale", SaveOut::Stale),
        ("comment", SaveOut::LostComment),
        ("edit", SaveOut::EditLosesItem),
    ] {
        let _clock = HeldClock::new();
        let mut w = plan_world(&format!("diagram-edit-bad-{name}"), how);
        move_a(&mut w);
        save(&mut w);
        // break: the checks of `build_once` (the pages, `nothing_lost`, the way back)
        assert_eq!(on_disk(&w), PLAN, "{name}");
        assert_eq!(files(&w.vault), ["Plan.boxes"], "{name}: nothing else is made");
        assert!(tab(&w).dirty(), "{name}");
        assert!(tab(&w).doc.as_ref().is_some_and(|d| d.error.is_some()), "{name}");
        // break: `self.lost(…)` in `built_answered`
        assert!(toasts(&w).contains("Plan.boxes"), "{name}: {}", toasts(&w));
        // only a file that passed the first check may become a separate file
        assert_eq!(w.says(&tr("diagram-save-separate-tip")), how == SaveOut::LostComment, "{name}");
    }
}

// spec: DATA-011, EXT-367
#[test]
fn ext_367_closing_the_tab_saves_first_and_edits_that_cannot_be_saved_stay_and_are_rescued_at_the_end() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-close", SaveOut::Good);
    move_a(&mut w);
    w.seen.hold_save.store(true, Ordering::SeqCst);
    let at = w.app.tabbar.active;
    // break: a wait for the add-on in `save_diagram` (this call would not return)
    w.app.close_tab(at);
    assert_eq!(on_disk(&w), PLAN, "nothing waits for the add-on");
    assert!(tab(&w).dirty(), "the closed tab keeps the edits until they are written");
    assert!(toasts(&w).is_empty(), "{}", toasts(&w));
    w.seen.hold_save.store(false, Ordering::SeqCst);
    // break: the `BufferKind::Diagram` arm of `save_buffer`; the `forget` of a closed tab in `write_diagram`
    w.until("written and gone", |w| on_disk(w) == MOVED && w.app.diagram_tabs.get(Path::new("Plan.boxes")).is_none());

    let mut w = plan_world("diagram-edit-close-bad", SaveOut::Empty);
    move_a(&mut w);
    let recovery = TestDir::new("diagram-edit-recovery");
    w.app.recovery.root = recovery.to_path_buf();
    let at = w.app.tabbar.active;
    w.app.close_tab(at);
    w.until("the save failed", |w| !saving(w));
    // break: the `dirty` case of `diagram_tab_closed`
    assert!(tab(&w).dirty(), "the edits stay after the tab is closed");
    assert!(toasts(&w).contains("Plan.boxes"), "{}", toasts(&w));
    assert!(!w.app.prepare_vault_switch(), "another vault is not opened over them");
    let (placed, unkept) = w.app.rescue_unsaved();
    assert!(unkept.is_empty());
    // break: the `BufferKind::Diagram` arm of `buffers_to_rescue`
    let kept: Vec<Vec<u8>> = placed.iter().map(|p| std::fs::read(p).unwrap()).collect();
    assert!(kept.iter().any(|b| b == PLAN), "the bytes the edits are based on: {placed:?}");
    assert!(kept.iter().any(|b| String::from_utf8_lossy(b).contains("\"dx\":5.0")), "the edits: {placed:?}");
    assert_eq!(on_disk(&w), PLAN);
}

// spec: EXT-356
#[test]
fn ext_356_the_same_file_edited_in_two_windows_keeps_both_edits() {
    let _clock = HeldClock::new();
    let mut a = plan_world("diagram-edit-two-a", SaveOut::Good);
    let mut b = window_over("diagram-edit-two-b", TestDir::new("diagram-edit-two-b-own"), Some(&a.vault), true, Script::default());
    open(&mut b);
    move_a(&mut a);
    b.app.diagram_tabs.tab_mut(Path::new("Plan.boxes")).unwrap().apply(vec![EditOp::Move { ids: vec!["b".into()], dx: 1.0, dy: 0.0 }]);
    b.until("applied", |w| tab(w).doc.as_ref().is_some_and(|d| !d.waits()));
    save(&mut a);
    save(&mut b);
    assert_eq!(on_disk(&a), MOVED, "the first save stays");
    let copy = files(&a.vault).into_iter().find(|n| n != "Plan.boxes").expect("a conflict copy");
    assert!(String::from_utf8(std::fs::read(a.vault.join(copy)).unwrap()).unwrap().contains("b 201 10"));
}

pub(super) fn apply(w: &mut W, id: &str, dx: f64) {
    w.app.diagram_tabs.tab_mut(Path::new("Plan.boxes")).unwrap().apply(vec![EditOp::Move { ids: vec![id.into()], dx, dy: 0.0 }]);
}

fn applied(w: &mut W) {
    w.until("applied", |w| tab(w).doc.as_ref().is_some_and(|d| !d.waits()));
}

// spec: EXT-360, EXT-355
#[test]
fn ext_360_a_session_that_holds_an_edit_the_window_does_not_is_brought_back_before_anything_is_written() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-drift", SaveOut::Good);
    let mut behind = tab(&w).session.as_ref().unwrap().edit("p2", vec![EditOp::Move { ids: vec!["c".into()], dx: 3.0, dy: 0.0 }]);
    behind.wait(&|| false, LONG).expect("made behind the window");
    move_a(&mut w);
    save(&mut w);
    // break: `built.covered == self.log.len()` in `built_answered`
    assert_eq!(on_disk(&w), MOVED, "{}", toasts(&w));
    assert!(!tab(&w).dirty());
}

// spec: EXT-360, EXT-367
#[test]
fn ext_360_an_edit_whose_outcome_is_not_known_is_not_in_the_file_and_the_person_is_told_how_many_were_dropped() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-unknown", SaveOut::Good);
    let pages = w.seen.pages.lock().unwrap().len();
    w.seen.bad_edit_answer.store(true, Ordering::SeqCst);
    apply(&mut w, "b", 1.0);
    apply(&mut w, "b", 1.0);
    applied(&mut w);
    // break: `self.notices.push(Notice::Dropped(…))` in `answered`
    assert!(toasts(&w).contains("2 changes"), "{}", toasts(&w));
    // break: `Some(step.page)` of a refused edit
    w.until("the page is read again", |w| w.seen.pages.lock().unwrap().len() > pages);
    move_a(&mut w);
    save(&mut w);
    // break: `self.step = InStep::Due` in `answered`
    assert_eq!(on_disk(&w), MOVED, "{}", toasts(&w));
}

// spec: EXT-364, EXT-367
#[test]
fn ext_364_a_file_is_not_opened_again_under_edits_and_no_edit_is_taken_while_it_is() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-reopen", SaveOut::Good);
    move_a(&mut w);
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(Ok(crate::vault::FileStamp::of(&w.vault.join("Plan.boxes")))).unwrap();
    let watch = &mut w.app.diagram_tabs.tab_mut(Path::new("Plan.boxes")).unwrap().watch;
    (watch.check, watch.force) = (Some(rx), true);
    w.hl.frames(&mut w.app, 3);
    w.until("nothing is on its way", |w| tab(w).watch.reopen.is_none());
    // break: the `holds_edits` arm of `poll_check`
    assert_eq!(tab(&w).notes.reload_error, None);
    assert_eq!(w.seen.opens().len(), 1);

    let mut w = plan_world("diagram-edit-reopening", SaveOut::Good);
    let source = crate::extension::diagram::Source::Path(w.vault.join("Plan.boxes"));
    let reply = tab(&w).session.as_ref().unwrap().reopen(source);
    w.app.diagram_tabs.tab_mut(Path::new("Plan.boxes")).unwrap().watch.reopen = Some((reply, None));
    apply(&mut w, "a", 5.0);
    // break: `takes_edits` in `apply`
    assert!(!tab(&w).dirty());
}

// spec: EXT-367
#[test]
fn ext_367_the_folders_of_shale_are_read_on_a_job_when_a_diagram_is_opened_or_opened_again() {
    use super::tab::Stage;
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-lookup", SaveOut::Good);
    w.app.diagram_tabs.forget(Path::new("Plan.boxes"));
    w.app.open(Path::new("Plan.boxes"), false);
    w.until("answered", |w| matches!(tab(w).stage, Stage::Reading(_) | Stage::Open));
    // break: `opened_with` calls `finish_open` with what it reads itself
    assert!(matches!(tab(&w).stage, Stage::Reading(_)) && tab(&w).doc.is_none());
    w.until("shown", |w| tab(w).shown().is_some() && tab(w).doc.is_some());

    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(Ok(crate::vault::FileStamp::of(&w.vault.join("Plan.boxes")))).unwrap();
    let watch = &mut w.app.diagram_tabs.tab_mut(Path::new("Plan.boxes")).unwrap().watch;
    (watch.check, watch.force) = (Some(rx), true);
    w.until("answered", |w| tab(w).watch.reading.is_some());
    apply(&mut w, "a", 5.0);
    // break: `reading` in `takes_edits`
    assert!(!tab(&w).dirty());
    w.until("read", |w| tab(w).watch.reading.is_none() && tab(w).watch.reopen.is_none() && tab(w).doc.is_some());
}

// spec: EXT-367
#[test]
fn ext_367_a_diagram_with_edits_that_is_renamed_or_whose_folder_is_renamed_saves_them_at_its_new_path() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-rename", SaveOut::Good);
    w.app.create_folder(Path::new(""), "Old").expect("a folder");
    move_a(&mut w);
    let into = w.app.move_into(Path::new("Plan.boxes"), Path::new("Old"));
    let into = into.expect("the folder is there");
    w.app.rename(Path::new("Old"), "New").expect("the folder is renamed");
    let folder = Path::new("New").join(into.file_name().unwrap());
    w.app.rename(&folder, "Other.boxes").expect("the file is renamed");
    let to = Path::new("New").join("Other.boxes");
    let abs = w.vault.join(&to);
    // break: the diagram tabs of `move_buffers`
    w.until("saved at the new path", |w| std::fs::read(&abs).is_ok_and(|b| b == MOVED) && w.app.diagram_tabs.get(&to).is_some_and(|t| !t.dirty()));
    assert!(!w.vault.join("Plan.boxes").exists() && !w.vault.join("Old").exists() && !w.vault.join(&into).exists());
}

// spec: EXT-367, VAULT-072
#[test]
fn ext_367_a_diagram_whose_edits_cannot_be_saved_is_not_renamed_and_keeps_them() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-rename-refused", SaveOut::Damaged);
    move_a(&mut w);
    let refused = w.app.rename(Path::new("Plan.boxes"), "Other.boxes");
    assert!(!w.vault.join("Other.boxes").exists(), "{refused:?}");
    assert_eq!(on_disk(&w), PLAN);
    assert!(w.app.diagram_tabs.get(Path::new("Plan.boxes")).is_some_and(|t| t.dirty()));
}

// spec: VAULT-072
#[test]
fn vault_072_idle_frames_with_a_diagram_open_do_not_count_as_changes_of_the_index() {
    let mut w = plan_world("diagram-edit-idle", SaveOut::Good);
    w.hl.settle(&mut w.app);
    let before = w.app.vault.changes();
    for _ in 0..10 {
        w.hl.frames(&mut w.app, 1);
    }
    assert_eq!(w.app.vault.changes(), before);
}

// spec: EXT-360
#[test]
fn ext_360_the_add_on_does_not_open_a_session_again_that_holds_edits() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-refuse", SaveOut::Good);
    move_a(&mut w);
    let source = crate::extension::diagram::Source::Path(w.vault.join("Plan.boxes"));
    let mut reply = tab(&w).session.as_ref().unwrap().reopen(source);
    // break: the `!state.log.is_empty()` check of `Worker::reopen`
    assert!(reply.wait(&|| false, LONG).is_err());
}

// spec: EXT-367
#[test]
fn ext_367_a_separate_file_is_only_made_of_a_checked_one_and_says_so() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-unchecked", SaveOut::Good);
    move_a(&mut w);
    w.app.save_diagram_separately(Path::new("Plan.boxes"));
    // break: the `let Some(built)` arm of `save_diagram_separately`
    assert!(toasts(&w).contains(&tr_args("diagram-not-checked", &[("name", "Plan.boxes")])), "{}", toasts(&w));
    assert_eq!(files(&w.vault), ["Plan.boxes"]);
}

// spec: EXT-367, DATA-011
#[test]
fn ext_367_the_end_of_the_program_writes_what_the_add_on_can_still_make() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-end", SaveOut::Good);
    move_a(&mut w);
    // break: `a.settle_diagrams(…)` in `keep_texts`
    assert!(w.app.keep_texts(test_dir::HANG_GUARD).is_empty());
    assert_eq!(on_disk(&w), MOVED);
}

// spec: EXT-367, VAULT-036
#[test]
fn ext_367_leaving_the_vault_waits_for_the_save_without_stopping_the_window() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-leave", SaveOut::Good);
    move_a(&mut w);
    w.seen.hold_save.store(true, Ordering::SeqCst);
    // break: `diagrams_saving` in `leave_blocked` (the leave would wait here and then refuse)
    assert!(!w.app.leave_ready(&crate::app::vault_close::Leave::Start));
    assert!(w.app.pending_leave.is_some());
    w.hl.frames(&mut w.app, 3);
    assert_eq!(on_disk(&w), PLAN);
    w.seen.hold_save.store(false, Ordering::SeqCst);
    w.until("left", |w| w.app.vault.is_none());
    assert_eq!(std::fs::read(w.vault.join("Plan.boxes")).unwrap(), MOVED);
}

/// The bytes of every file in the vault's trash.
fn trashed(folder: &Path) -> Vec<Vec<u8>> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    entries.map(|e| e.unwrap().path()).flat_map(|p| if p.is_dir() { trashed(&p) } else { vec![std::fs::read(p).unwrap()] }).collect()
}

// spec: EXT-357
#[test]
fn ext_357_only_bytes_shale_did_not_write_get_a_copy_in_the_trash_also_after_the_diagram_was_opened_again() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-ours", SaveOut::Good);
    let trash = w.vault.join(".trash");
    move_a(&mut w);
    save(&mut w);
    assert_eq!(trashed(&trash), [PLAN.to_vec()], "the file as another program left it");
    // the tab is gone and the file opened again: what Shale wrote is known from the app data
    w.app.diagram_tabs.forget(Path::new("Plan.boxes"));
    open(&mut w);
    move_a(&mut w);
    save(&mut w);
    // break: `super::written::read(…)` in `start_doc`, and `written::record` in `write_diagram`
    assert_eq!(trashed(&trash), [PLAN.to_vec()], "no copy of Shale's own bytes");
    crate::fsutil::write_atomic(&w.vault.join("Plan.boxes"), THEIRS).unwrap();
    w.app.diagram_tabs.forget(Path::new("Plan.boxes"));
    open(&mut w);
    move_a(&mut w);
    save(&mut w);
    let mut copies = trashed(&trash);
    copies.sort();
    let mut want = vec![PLAN.to_vec(), THEIRS.to_vec()];
    want.sort();
    assert_eq!(copies, want, "another program's bytes are kept");
}

// spec: EXT-357
#[test]
fn ext_357_nothing_is_written_when_the_copy_in_the_trash_cannot_be_made() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-notrash", SaveOut::Good);
    crate::fsutil::write_atomic(&w.vault.join(".trash"), b"a file where the folder would be").unwrap();
    move_a(&mut w);
    save(&mut w);
    // break: `keep` in `write_diagram` is `None`
    assert_eq!(on_disk(&w), PLAN);
    assert!(tab(&w).dirty(), "the edits stay");
}

/// The plan with a box moved whose save failed on a full disk.
fn unsaveable(tag: &str) -> W {
    let mut w = plan_world(tag, SaveOut::Good);
    move_a(&mut w);
    let _armed = fault::arm(Step::Write, 0, Disk::NoSpace);
    for hit in 1..64 {
        fault::also(Step::Write, hit, Disk::NoSpace);
    }
    save(&mut w);
    w
}

pub(super) fn close(w: &mut W) {
    let at = w.app.tabbar.active;
    w.app.close_tab(at);
    w.hl.frames(&mut w.app, 2);
}

// spec: EXT-367
#[test]
fn ext_367_closing_a_diagram_that_could_not_be_saved_asks_and_the_kept_changes_are_offered_and_applied_at_the_next_opening() {
    let _clock = HeldClock::new();
    let mut w = unsaveable("diagram-edit-ask");
    {
        let _armed = fault::arm(Step::Write, 0, Disk::NoSpace);
        for hit in 1..64 {
            fault::also(Step::Write, hit, Disk::NoSpace);
        }
        close(&mut w);
    }
    assert!(w.says(&tr("diagram-ask-title")));
    // break: `stay_with_diagrams` not opening the tab
    w.click(&tr("diagram-ask-stay"));
    w.until("shown again", |w| matches!(w.view(), crate::app::View::Diagram(_)));
    let _armed = fault::arm(Step::Write, 0, Disk::NoSpace);
    for hit in 1..64 {
        fault::also(Step::Write, hit, Disk::NoSpace);
    }
    close(&mut w);
    drop(_armed);
    w.click(&tr("diagram-ask-close"));
    w.until("kept and forgotten", |w| w.app.diagram_tabs.get(Path::new("Plan.boxes")).is_none());
    assert_eq!(on_disk(&w), PLAN);
    open(&mut w);
    assert!(w.says(&tr("diagram-recovered")));
    // break: `recover::find` in `start_doc`
    w.click(&tr("diagram-recovered-apply-tip"));
    w.until("applied and saved", |w| on_disk(w) == MOVED && !tab(w).dirty());
    // break: `mark_done` in `write_diagram`
    w.app.diagram_tabs.forget(Path::new("Plan.boxes"));
    open(&mut w);
    assert!(!w.says(&tr("diagram-recovered")));
}

// spec: EXT-367, EXT-356
#[test]
fn ext_367_kept_changes_of_a_file_that_is_another_by_now_become_a_conflict_copy() {
    let _clock = HeldClock::new();
    let mut w = unsaveable("diagram-edit-ask-conflict");
    let (_, unkept) = w.app.rescue_unsaved();
    assert!(unkept.is_empty());
    w.app.diagram_tabs.forget(Path::new("Plan.boxes"));
    crate::fsutil::write_atomic(&w.vault.join("Plan.boxes"), THEIRS).unwrap();
    open(&mut w);
    w.click(&tr("diagram-recovered-apply-tip"));
    w.until("a copy", |w| files(&w.vault).len() == 2);
    assert_eq!(on_disk(&w), THEIRS);
    let copy = files(&w.vault).into_iter().find(|n| n != "Plan.boxes").unwrap();
    assert_eq!(std::fs::read(w.vault.join(copy)).unwrap(), MOVED);
}

// spec: EXT-367
#[test]
fn ext_367_quitting_with_a_diagram_that_could_not_be_saved_asks_before_the_window_closes() {
    let _clock = HeldClock::new();
    let mut w = unsaveable("diagram-edit-ask-quit");
    // (the next save is refused too, while the recovery folder can be written)
    std::fs::remove_file(w.vault.join("Plan.boxes")).unwrap();
    let mut raw = eframe::egui::RawInput::default();
    raw.viewports.entry(raw.viewport_id).or_default().events.push(eframe::egui::ViewportEvent::Close);
    // break: `self.diagrams_hold_the_close(ctx)` in `close_hold_tick`
    let out = w.hl.ctx().run_logic(&raw, |ctx| eframe::App::logic(&mut w.app, ctx, &mut eframe::Frame::_new_kittest()));
    assert!(out.viewport_commands.into_values().flatten().any(|c| c == eframe::egui::ViewportCommand::CancelClose));
    w.hl.frames(&mut w.app, 2);
    assert!(w.says(&tr("diagram-ask-title")));
}

/// Where the middle of an item of the page shown is on screen.
fn middle(w: &W, id: &str) -> Pos2 {
    let t = tab(w);
    let [x, y, width, height] = t.shown().unwrap().page.items.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("no item {id}")).bounds.map(|v| v as f32);
    t.camera.view(t.canvas).to_screen(Pos2::new(x + width / 2.0, y + height / 2.0))
}

pub(super) fn pick(w: &mut W, id: &str) {
    let at = middle(w, id);
    w.hl.click(&mut w.app, at, PointerButton::Primary);
}

pub(super) fn items(w: &W) -> Vec<String> {
    tab(w).shown().map_or_else(Vec::new, |s| s.page.items.iter().map(|i| i.id.clone()).collect())
}

/// Waits for the n-th edit to be made and its page read again.
fn edited(w: &mut W, n: usize, what: &str, done: impl Fn(&W) -> bool) {
    w.until(what, |w| w.seen.edits.load(Ordering::SeqCst) == n && tab(w).doc.as_ref().is_some_and(|d| !d.waits()) && done(w));
}

fn text_of_file(w: &W) -> String {
    String::from_utf8(on_disk(w)).unwrap()
}

// spec: EXT-343, EXT-353
#[test]
fn ext_353_delete_takes_an_item_away_by_button_or_key_and_undo_brings_the_file_back() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-delete", SaveOut::Good);
    pick(&mut w, "a");
    w.click(&tr("diagram-delete-tip"));
    edited(&mut w, 1, "a is gone", |w| items(w) == ["b"]);
    save(&mut w);
    assert_eq!(text_of_file(&w), "boxes\n# kept comment\nb 200 10\npage p2\nc 10 10\n");
    key(&mut w, Key::Z);
    // (the first save ran the change and its way back once more, in a session of its own: two calls more, EXT-366)
    edited(&mut w, 4, "a is back", |w| items(w) == ["a", "b"]);
    save(&mut w);
    assert_eq!(on_disk(&w), PLAN);
    pick(&mut w, "b");
    let delete = |pressed| Event::Key { key: Key::Delete, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    w.hl.frame(&mut w.app, vec![delete(true)]);
    w.hl.frame(&mut w.app, vec![delete(false)]);
    edited(&mut w, 5, "b is gone", |w| items(w) == ["a"]);
}

// spec: EXT-346, EXT-353
#[test]
fn ext_346_a_drag_of_a_corner_resizes_the_item_with_one_op() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-resize", SaveOut::Good);
    pick(&mut w, "a");
    let view = tab(&w).camera.view(tab(&w).canvas);
    let corner = crate::diagram_canvas::resize_corners(eframe::egui::Rect::from_min_size(Pos2::new(10.0, 10.0), eframe::egui::vec2(40.0, 30.0)), view.zoom)[3].0;
    let from = view.to_screen(corner);
    let to = from + eframe::egui::vec2(10.0, 20.0) * view.zoom;
    w.hl.press_and_move(&mut w.app, from, &[from + (to - from) * 0.5, to]);
    w.hl.release(&mut w.app, to);
    edited(&mut w, 1, "a is bigger", |w| {
        let [x, y, width, height] = tab(w).shown().unwrap().page.items.iter().find(|i| i.id == "a").unwrap().bounds;
        (x, y) == (10.0, 10.0) && (width - 50.0).abs() < 0.01 && (height - 50.0).abs() < 0.01
    });
    assert_eq!(tab(&w).camera.view(tab(&w).canvas).offset, view.offset, "the drag of a corner does not pan");
}

// spec: EXT-343, EXT-346, EXT-353
#[test]
fn ext_343_text_style_a_new_shape_and_a_connector_are_one_op_each_and_saved_together() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-controls", SaveOut::Good);
    pick(&mut w, "a");
    w.click(&tr("diagram-text-tip"));
    w.hl.frames(&mut w.app, 2);
    w.hl.frame(&mut w.app, vec![Event::Text("web".into())]);
    w.click(&tr("diagram-text-apply"));
    edited(&mut w, 1, "the text", |w| !tab(w).shown().unwrap().page.items.iter().find(|i| i.id == "a").unwrap().texts.is_empty());
    w.click(&tr("diagram-style"));
    w.click(&tr_args("diagram-style-value", &[("name", &tr("diagram-style-fill")), ("value", "#dae8fc")]));
    edited(&mut w, 2, "the fill", |_| true);
    w.click(&tr("diagram-insert"));
    w.click(&tr("diagram-shape-rectangle"));
    edited(&mut w, 3, "a third shape", |w| items(w).len() == 3);
    let new = tab(&w).doc.as_ref().unwrap().selected.clone().expect("the new shape is selected");
    assert!(new.starts_with("shale-"), "{new}");
    pick(&mut w, "a");
    w.click(&tr("diagram-connect-tip"));
    assert!(w.says(&tr("diagram-connect-pick")));
    pick(&mut w, "b");
    edited(&mut w, 4, "the connector", |w| items(w).len() == 4);
    assert_eq!(on_disk(&w), PLAN, "nothing is written by the edits");
    save(&mut w);
    let text = text_of_file(&w);
    assert!(text.contains("\na 10 10 text=web fillColor=#dae8fc\n") || text.contains("\na 10 10 text=web fill=#dae8fc\n"), "{text}");
    assert!(text.contains(&format!("\n{new} ")) && text.contains("from=a to=b"), "{text}");
}

// spec: EXT-364, EXT-367
#[test]
fn ext_364_a_text_that_is_being_typed_keeps_the_file_from_being_opened_again() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-typing", SaveOut::Good);
    pick(&mut w, "a");
    w.click(&tr("diagram-text-tip"));
    w.hl.frames(&mut w.app, 2);
    w.hl.frame(&mut w.app, vec![Event::Text("web".into())]);
    std::fs::write(w.vault.join("Plan.boxes"), THEIRS).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(Ok(crate::vault::FileStamp::of(&w.vault.join("Plan.boxes")))).unwrap();
    let watch = &mut w.app.diagram_tabs.tab_mut(Path::new("Plan.boxes")).unwrap().watch;
    (watch.check, watch.force) = (Some(rx), true);
    w.hl.frames(&mut w.app, 3);
    w.until("nothing is on its way", |w| tab(w).watch.reopen.is_none());
    // break: the `typing` arm of `holds_edits`
    assert_eq!(w.seen.opens().len(), 1);
    assert_eq!(tab(&w).doc.as_ref().unwrap().typing.as_ref().map(|t| t.text.as_str()), Some("web"));
}

pub(super) fn typing_of(w: &W) -> Option<&str> {
    tab(w).doc.as_ref().and_then(|d| d.typing.as_ref()).map(|t| t.text.as_str())
}

/// Selects `a`, opens its text field and types `web` into it.
pub(super) fn type_into_a(w: &mut W) {
    pick(w, "a");
    w.click(&tr("diagram-text-tip"));
    w.hl.frames(&mut w.app, 2);
    w.hl.frame(&mut w.app, vec![Event::Text("web".into())]);
    assert_eq!(typing_of(w), Some("web"));
}

// spec: EXT-353
#[test]
fn ext_353_a_change_that_changes_nothing_is_no_step_and_leaves_what_can_be_done_again() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-nothing", SaveOut::Good);
    move_a(&mut w);
    key(&mut w, Key::Z);
    w.until("undone", |w| tab(w).doc.as_ref().is_some_and(|d| d.can_redo()));
    apply(&mut w, "b", 0.0);
    applied(&mut w);
    // break: the `inverse.is_empty()` arm of `answered`
    assert!(tab(&w).doc.as_ref().unwrap().can_redo() && !tab(&w).doc.as_ref().unwrap().can_undo());
    key(&mut w, Key::Y);
    w.until("done again", |w| tab(w).doc.as_ref().is_some_and(|d| d.can_undo() && !d.waits()));
    save(&mut w);
    assert_eq!(on_disk(&w), MOVED, "{}", toasts(&w));
    // break: the `!answer.inverse.is_empty()` arm of `Worker::edit` (the two logs differ in length, and the session is brought back before the file is made)
    assert_eq!(w.seen.opens().len(), 4, "no session is opened once more to bring it back in step");
}

// spec: EXT-367
#[test]
fn ext_367_text_in_the_field_goes_to_its_own_page_when_another_is_shown() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-page", SaveOut::Good);
    type_into_a(&mut w);
    w.app.diagram_tabs.tab_mut(Path::new("Plan.boxes")).unwrap().goto("p2");
    w.until("the second page", |w| items(w) == ["c"]);
    let doc = tab(&w).doc.as_ref().unwrap();
    // break: the `leave_page` calls of `goto` and `page_arrived`
    assert!(doc.typing.is_none() && doc.selected.is_none() && doc.connecting.is_none());
    applied(&mut w);
    save(&mut w);
    assert!(text_of_file(&w).contains("\na 10 10 text=web\n") && text_of_file(&w).ends_with("page p2\nc 10 10\n"), "{}", text_of_file(&w));
}

// spec: EXT-367, DATA-011
#[test]
fn ext_367_text_in_the_field_is_saved_when_the_tab_is_closed_the_vault_left_or_the_program_ends() {
    for how in ["close", "ask", "leave", "end", "save"] {
        let _clock = HeldClock::new();
        let mut w = plan_world(&format!("diagram-edit-field-{how}"), SaveOut::Good);
        type_into_a(&mut w);
        assert!(tab(&w).dirty(), "{how}: the text counts");
        let file = w.vault.join("Plan.boxes");
        match how {
            "close" => close(&mut w),
            // break: `tab.apply_typed()` in `ask_diagrams_to_save`
            "ask" => w.app.ask_diagrams_to_save(),
            "leave" => assert!(!w.app.leave_ready(&crate::app::vault_close::Leave::Start)),
            "end" => assert!(w.app.keep_texts(test_dir::HANG_GUARD).is_empty()),
            // break: `tab.apply_typed()` in `save_diagram`
            _ => ask_save(&mut w),
        }
        if how == "ask" {
            w.until("asked", |w| w.app.diagram_tabs.saving().next().is_none());
        }
        w.until(how, |_| std::fs::read_to_string(&file).is_ok_and(|t| t.contains("a 10 10 text=web")));
    }
}

// spec: EXT-356
#[test]
fn ext_356_text_in_the_field_is_in_the_conflict_copy() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-field-conflict", SaveOut::Good);
    move_a(&mut w);
    type_into_a(&mut w);
    crate::fsutil::write_atomic(&w.vault.join("Plan.boxes"), THEIRS).unwrap();
    save(&mut w);
    w.until("a copy", |w| files(&w.vault).len() == 2);
    let copy = files(&w.vault).into_iter().find(|n| n != "Plan.boxes").unwrap();
    assert!(std::fs::read_to_string(w.vault.join(&copy)).unwrap().contains("text=web"), "{copy}");
    assert_eq!(on_disk(&w), THEIRS);
}

// spec: EXT-367, DATA-011
#[test]
fn ext_367_text_in_the_field_is_rescued_with_the_other_edits() {
    let mut w = unsaveable("diagram-edit-field-rescue");
    let _clock = HeldClock::new();
    type_into_a(&mut w);
    let abs = w.vault.join("Plan.boxes");
    let kept = tab(&w).doc.as_ref().unwrap().rescue(&abs);
    // break: `typed` in `rescue`
    assert!(kept.iter().any(|(_, b)| String::from_utf8_lossy(b).contains("\"text\":\"web\"")));
}

// spec: EXT-367
#[test]
fn ext_367_a_tool_clicked_while_the_field_is_open_applies_the_text_and_then_works() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-field-tool", SaveOut::Good);
    type_into_a(&mut w);
    w.click(&tr("diagram-delete-tip"));
    // break: the `typed` ask of `tools_bar` (the field's ask replaces the tool's)
    edited(&mut w, 2, "a is gone", |w| items(w) == ["b"]);
}

// spec: EXT-367
#[test]
fn ext_367_a_text_the_add_on_refuses_is_back_in_the_field() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-field-refused", SaveOut::Good);
    type_into_a(&mut w);
    w.seen.bad_edit_answer.store(true, Ordering::SeqCst);
    w.click(&tr("diagram-text-apply"));
    // break: `self.typing = would_type…` in `answered`
    w.until("back", |w| typing_of(w) == Some("web") && tab(w).doc.as_ref().is_some_and(|d| d.in_step()));
    w.hl.frames(&mut w.app, 5);
    assert_eq!((typing_of(&w), w.seen.edits.load(Ordering::SeqCst)), (Some("web"), 1), "it is not sent again by itself");
}

// spec: EXT-360, EXT-367
#[test]
fn ext_360_after_a_session_that_could_not_be_brought_back_a_later_save_tries_again() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-failed", SaveOut::Good);
    move_a(&mut w);
    w.plan.push(&[(shale_source_protocol::DIAGRAM_OPEN, Fault::Die); 4]);
    w.seen.bad_edit_answer.store(true, Ordering::SeqCst);
    apply(&mut w, "b", 1.0);
    w.until("not brought back", |w| tab(w).doc.as_ref().is_some_and(|d| d.failed_to_come_back()));
    apply(&mut w, "b", 1.0);
    // break: the `InStep::Failed` arm of `waits` (the autosave never asks again)
    assert!(!tab(&w).doc.as_ref().unwrap().waits());
    w.plan.clear();
    save(&mut w);
    w.until("written", |w| on_disk(w) != PLAN);
    assert!(text_of_file(&w).contains("b 201 10"), "{}", text_of_file(&w));
}

// spec: EXT-367
#[test]
fn ext_367_kept_changes_that_are_too_large_are_named_and_those_of_a_renamed_file_are_offered() {
    let _clock = HeldClock::new();
    let mut w = unsaveable("diagram-edit-kept");
    let (placed, unkept) = w.app.rescue_unsaved();
    assert!(unkept.is_empty());
    let json = placed.iter().find(|p| p.to_string_lossy().ends_with(".json")).expect("the edits").clone();
    w.app.diagram_tabs.forget(Path::new("Plan.boxes"));
    std::fs::rename(w.vault.join("Plan.boxes"), w.vault.join("Other.boxes")).unwrap();
    let found = super::recover::find(&w.app.recovery.root, Path::new("Other.boxes"), &w.vault.join("Other.boxes"), PLAN);
    // break: `renamed(…)` in `find`
    assert!(matches!(found, Some(super::recover::Found::Offer(_))));
    std::fs::rename(w.vault.join("Other.boxes"), w.vault.join("Plan.boxes")).unwrap();
    let mut text = std::fs::read(&json).unwrap();
    text.resize(5 << 20, b' ');
    std::fs::write(&json, text).unwrap();
    open(&mut w);
    // break: `Read::TooLarge` in `find`
    w.until("named", |w| toasts(w).contains(&json.display().to_string()));
    assert!(!w.says(&tr("diagram-recovered")));
}

// spec: EXT-367, VAULT-076
#[test]
fn ext_367_a_rename_asked_for_during_a_sync_saves_the_diagram_edits_and_then_moves() {
    let _clock = HeldClock::new();
    let mut w = plan_world("diagram-edit-rename-sync", SaveOut::Good);
    let held = w.app.sync.tree.try_hold().expect("the tree is free");
    move_a(&mut w);
    w.app.start_rename(Path::new("Plan.boxes"), "Other.boxes").expect("it waits for the sync");
    // break: `ask_diagrams_to_save` in `start_move_job` and `write_built_diagrams` in `move_wait`
    drop(held);
    w.until("moved", |w| !w.app.move_job.running());
    assert!(!w.vault.join("Plan.boxes").exists(), "{:?}", toasts(&w));
    assert_eq!(std::fs::read(w.vault.join("Other.boxes")).unwrap(), MOVED);
}

// spec: EXT-367
#[test]
fn ext_367_kept_changes_of_a_file_whose_folder_is_missing_are_offered_and_say_so() {
    let _clock = HeldClock::new();
    let mut w = unsaveable("diagram-edit-unmounted");
    let (placed, unkept) = w.app.rescue_unsaved();
    assert!(unkept.is_empty());
    let json = placed.iter().find(|p| p.to_string_lossy().ends_with(".json")).expect("the edits").clone();
    w.app.diagram_tabs.forget(Path::new("Plan.boxes"));
    let other = w.vault.join("Other.boxes");
    std::fs::rename(w.vault.join("Plan.boxes"), &other).unwrap();
    let find = |w: &W| super::recover::find(&w.app.recovery.root, Path::new("Other.boxes"), &other, PLAN);
    let Some(super::recover::Found::Offer(offer)) = find(&w) else { panic!("offered as renamed") };
    let was = offer.was.expect("the original is named");
    assert!(was.ends_with("Plan.boxes"), "{}", was.display());
    let mut saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&json).unwrap()).unwrap();
    saved["file"] = was.parent().unwrap().join("Gone").join("Plan.boxes").to_string_lossy().into_owned().into();
    std::fs::write(&json, serde_json::to_vec(&saved).unwrap()).unwrap();
    // break: `away` in `renamed`
    let Some(super::recover::Found::Offer(offer)) = find(&w) else { panic!("offered, the folder is not there") };
    assert!(offer.away && offer.was.is_some_and(|p| p.ends_with("Gone/Plan.boxes")));
}

// spec: DATA-044
#[test]
fn data_044_a_clean_unplaced_diagram_keeps_its_tab_and_is_rescued() {
    let mut w = plan_world("diagram-unplaced", SaveOut::Good);
    let rel = Path::new("Plan.boxes");
    std::fs::remove_file(w.vault.join(rel)).unwrap();
    w.app.vault.as_mut().unwrap().unplaced.insert(rel.to_path_buf());
    let i = w.app.tabbar.tabs.iter().position(|t| t.view.path() == Some(rel)).unwrap();
    // break: `!self.is_dirty_at(rel)` in `diagram_tab_closed`
    w.app.close_tab(i);
    assert!(w.app.diagram_tabs.get(rel).is_some());
    let (rescue, _) = w.app.buffers_to_rescue();
    // (the bytes alone: there are no edits to keep beside them)
    assert_eq!(rescue, [(rel.to_path_buf(), PLAN.to_vec())]);
}

/// The file of the open diagram is nowhere, as a move that was cut off leaves it.
fn lose_plan(w: &mut W) {
    std::fs::remove_file(w.vault.join("Plan.boxes")).unwrap();
    w.app.vault.as_mut().unwrap().unplaced.insert(PathBuf::from("Plan.boxes"));
}

// spec: VAULT-078
#[test]
fn vault_078_save_as_writes_a_diagram_without_edits_as_it_was_read() {
    let mut w = plan_world("diagram-save-as", SaveOut::Good);
    lose_plan(&mut w);
    let dest = w.vault.join("New");
    // break: the `BufferKind::Diagram` arm of `unplaced_content`
    w.app.save_unplaced_as(Path::new("Plan.boxes"), &dest);
    assert_eq!(std::fs::read(w.vault.join("New.boxes")).unwrap(), PLAN);
    assert!(w.app.diagram_tabs.get(Path::new("New.boxes")).is_some());
    assert!(w.app.dirty_buffers().is_empty());
}

// spec: VAULT-078
#[test]
fn vault_078_save_as_writes_the_edits_of_a_diagram_only_as_a_checked_file() {
    let mut w = plan_world("diagram-save-as-edits", SaveOut::Good);
    move_a(&mut w);
    lose_plan(&mut w);
    let dest = w.vault.join("New");
    // before the check is done the person is told why nothing is written yet
    w.app.ask_save_unplaced(&eframe::egui::Context::default(), Path::new("Plan.boxes"));
    // break: the `BufferKind::Diagram` call of `diagram_copy` in `ask_save_unplaced`
    assert!(w.app.diagram_tabs.get(Path::new("Plan.boxes")).and_then(|t| t.doc.as_ref()).is_some_and(|d| d.checking()));
    w.app.save_unplaced_as(Path::new("Plan.boxes"), &dest);
    // break: the `doc.checking()` answer of `diagram_copy`
    let checking = tr_args("diagram-checking", &[("name", "Plan.boxes"), ("button", &tr("unplaced-save-as-button"))]);
    assert!(toasts(&w).contains(&checking), "{}", toasts(&w));
    assert!(!w.vault.join("New.boxes").exists());
    w.until("the file is checked", |w| w.app.diagram_tabs.get(Path::new("Plan.boxes")).and_then(|t| t.doc.as_ref()).is_some_and(|d| d.built().is_some()));
    // break: `built.bytes` replaced by `doc.base` in `diagram_copy`
    w.app.save_unplaced_as(Path::new("Plan.boxes"), &dest);
    assert_eq!(std::fs::read(w.vault.join("New.boxes")).unwrap(), MOVED);
    // break: `doc.written` in `diagram_copy_written`
    assert!(w.app.dirty_buffers().is_empty());
}

// spec: SEC-033
#[test]
fn sec_033_an_attachment_of_a_deleted_message_stays_and_is_named_while_a_diagram_has_unsaved_changes() {
    use crate::git::{purge, TreeGuard};
    let mut w = plan_world("diagram-attachment", SaveOut::Good);
    let root = w.vault.to_path_buf();
    crate::fsutil::write_atomic(&root.join("Day.md"), b"x\n").unwrap();
    // (the attachment is still there, and what the lasting report names)
    let delete = |w: &mut W, name: &str| {
        let file = crate::media::save_bytes(TreeGuard::shared_test(), &root, name, name.as_bytes(), (2026, 11, 20)).unwrap();
        let vault = w.app.vault.as_mut().unwrap();
        let mut io = crate::app::chat_archive::app_io!(w.app, vault, Some(TreeGuard::shared_test()));
        crate::chat::archive::purge::after_deletion(&mut io, Path::new("Day.md"), "$e:x", &format!("![[{}]]", crate::vault::rel_to_string(&file))).unwrap();
        let named = purge::read_report(&purge::store_dir(&root).unwrap()).map(|r| r.remains.iter().map(|m| m.reason).collect::<Vec<_>>()).unwrap_or_default();
        (root.join(&file).exists(), named)
    };
    assert_eq!(delete(&mut w, "saved.png"), (false, vec![]), "a diagram without changes holds back nothing");
    move_a(&mut w);
    assert!(tab(&w).dirty());
    // break: the `BufferKind::Diagram` arm of `AppIo::open_files`
    assert_eq!(delete(&mut w, "unsaved.png"), (true, vec![purge::Reason::FileKept]));
}
