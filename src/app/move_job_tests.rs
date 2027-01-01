//! The move job of the window, stage 1 (VAULT-072, #1429). The job is stopped at a gate on its thread, or given a fault there; nothing is timed
//! (DEV-130).

use super::super::idle_tests::W;
use crate::vault::move_journal::{default_base, journals};
use eframe::egui::{self, PointerButton};
use shale_fsio::fault::{self, Fault, Step};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};

const LINKER: &str = "Linker.md";
const TARGET: &str = "Target.md";

fn window(tag: &str) -> W {
    let mut w = W::new(&format!("move-job-{tag}"));
    fs::write(w.dir.join(LINKER), "see [[Target]] here\n").unwrap();
    fs::write(w.dir.join(TARGET), "the target\n").unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.app.open(Path::new(TARGET), true);
    w.quiet();
    w
}

/// Stop the job on its thread until the sender is used or dropped.
fn gate(w: &mut W) -> Sender<()> {
    let (open, shut) = channel::<()>();
    w.app.move_job.hook = Some(Box::new(move || {
        let _ = shut.recv();
    }));
    open
}

fn read(w: &W, rel: &str) -> String {
    fs::read_to_string(w.dir.join(rel)).unwrap()
}

/// The frames that start the job (it starts with the frame after the request).
fn start(w: &mut W, to: &str) {
    w.app.start_rename(Path::new(TARGET), to).unwrap();
    w.hl.frames(&mut w.app, 2);
    assert!(w.app.move_job.running());
}

fn finish(w: &mut W, open: Sender<()>) {
    open.send(()).unwrap();
    w.app.finish_move_job();
}

fn moved(w: &W) {
    assert!(!w.dir.join(TARGET).exists());
    assert_eq!(read(w, "Other.md"), "the target\n");
    assert_eq!(read(w, LINKER), "see [[Other]] here\n");
    assert!(journals(&default_base(), &w.app.vault.as_ref().unwrap().root).is_empty());
}

/// The index of the window holds what is on disk.
fn index_is_the_disk(w: &W) {
    let v = w.app.vault.as_ref().unwrap();
    let mut fresh = crate::vault::Vault::open(&v.root).unwrap();
    fresh.rescan();
    let names = |v: &crate::vault::Vault| v.files.iter().map(|f| f.rel.clone()).collect::<Vec<PathBuf>>();
    assert_eq!(names(v), names(&fresh));
    let texts = |v: &crate::vault::Vault| v.notes.iter().map(|(p, n)| (p.clone(), n.text.clone())).collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(texts(v), texts(&fresh));
}

// spec: VAULT-076
#[test]
fn vault_076_a_rename_runs_off_the_windows_thread_and_the_window_takes_it_over() {
    let mut w = window("over");
    let open = gate(&mut w);
    start(&mut w, "Other");
    // the job is at the gate: the window draws, says what runs, and nothing has moved
    w.hl.frames(&mut w.app, 3);
    assert!(w.hl.text.iter().any(|(t, _)| t == "Files are being moved"), "{:?}", w.hl.text);
    assert!(w.hl.text.iter().any(|(t, _)| t.contains("Target.md") && t.contains("Other.md")));
    assert!(w.dir.join(TARGET).exists());
    finish(&mut w, open);
    moved(&w);
    index_is_the_disk(&w);
    assert_eq!(w.app.current_path(), Some(PathBuf::from("Other.md")));
    assert!(w.app.toasts.iter().any(|(t, _)| t.starts_with("Renamed to “Other”")), "{:?}", w.app.toasts);
}

// spec: VAULT-076
#[test]
fn vault_076_unsaved_text_is_saved_before_the_job_starts() {
    let mut w = window("dirty");
    let (note, _) = w.type_into_start_note("\nunsaved-072\n");
    let open = gate(&mut w);
    start(&mut w, "Other");
    assert!(w.app.dirty_buffers().is_empty());
    assert!(fs::read_to_string(w.dir.join(&note)).unwrap().contains("unsaved-072"));
    finish(&mut w, open);
    moved(&w);
}

// spec: VAULT-076
#[test]
fn vault_076_text_that_cannot_be_saved_refuses_the_move_and_changes_nothing() {
    let mut w = window("unsavable");
    let (note, _) = w.type_into_start_note("\nunsaved-072\n");
    let disk = fs::read_to_string(w.dir.join(&note)).unwrap();
    let armed = fault::arm(Step::Write, 0, Fault::NoSpace);
    for hit in 1..64 {
        fault::also(Step::Write, hit, Fault::NoSpace);
    }
    let why = w.app.start_rename(Path::new(TARGET), "Other").unwrap_err();
    drop(armed);
    assert!(why.contains("could not be saved"), "{why}");
    assert!(!w.app.move_job.running());
    assert!(w.dir.join(TARGET).exists() && !w.dir.join("Other.md").exists());
    assert_eq!(fs::read_to_string(w.dir.join(&note)).unwrap(), disk);
    assert!(journals(&default_base(), &w.app.vault.as_ref().unwrap().root).is_empty());
}

// spec: VAULT-076
#[test]
fn vault_076_the_autosave_the_watcher_and_every_user_of_the_lock_wait_for_the_move() {
    let mut w = window("writers");
    let open = gate(&mut w);
    start(&mut w, "Other");
    // every other writer of the program takes the lock of the vault's files first (sync, add-ons, mail, chat, group lists)
    assert!(w.app.sync.tree.try_hold().is_none());
    // and on the window's thread it is refused at once, never waited for
    let waits = w.app.sync.tree.waits_here();
    assert!(w.app.hold_sync_tree().is_none());
    assert!(w.app.hold_sync_tree_following().is_none());
    assert!(w.app.try_hold_sync_tree().is_none());
    assert_eq!(w.app.sync.tree.waits_here(), waits);
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("is being moved")), "{:?}", w.app.toasts);
    // text that is unsaved after all is not saved, and a file from outside is not read in, however long the move takes
    let (note, _) = {
        let v = w.app.vault.changes();
        let doc = w.app.notes.get_mut(Path::new(TARGET)).unwrap();
        doc.text.push_str("late\n");
        doc.dirty = true;
        (PathBuf::from(TARGET), v)
    };
    fs::write(w.dir.join("Outside.md"), "from another program\n").unwrap();
    let changes = w.app.vault.changes();
    w.hl.set_frame_interval(std::time::Duration::from_secs(5));
    w.hl.frames(&mut w.app, 40);
    assert_eq!(fs::read_to_string(w.dir.join(&note)).unwrap(), "the target\n");
    assert_eq!(w.app.vault.changes(), changes);
    w.app.notes.get_mut(Path::new(TARGET)).unwrap().dirty = false;
    finish(&mut w, open);
    moved(&w);
}

// spec: VAULT-076
#[test]
fn vault_076_a_window_index_that_changed_meanwhile_is_read_again_off_the_windows_thread() {
    let mut w = window("reread");
    let open = gate(&mut w);
    start(&mut w, "Other");
    w.app.vault.count();
    finish(&mut w, open);
    assert_eq!(w.app.move_job.rereads, 1);
    moved(&w);
    index_is_the_disk(&w);
}

// spec: VAULT-076
#[test]
fn vault_076_an_index_that_keeps_changing_is_read_on_the_windows_thread_after_three_tries() {
    let mut w = window("restless");
    let open = gate(&mut w);
    start(&mut w, "Other");
    open.send(()).unwrap();
    for _ in 0..120_000 {
        if !w.app.move_job.running() {
            break;
        }
        w.app.vault.count();
        w.app.move_job_poll(0.0);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(!w.app.move_job.running());
    assert_eq!(w.app.move_job.rereads, 3);
    moved(&w);
    index_is_the_disk(&w);
}

// spec: VAULT-076
#[test]
fn vault_076_a_panic_in_the_job_gives_the_window_back_with_the_index_of_the_disk() {
    let mut w = window("panic");
    w.app.move_job.hook = Some(Box::new(|| panic!("a test panic on the job's thread")));
    w.app.rename(Path::new(TARGET), "Other").unwrap();
    assert!(!w.app.move_job.running());
    assert!(w.dir.join(TARGET).exists() && !w.dir.join("Other.md").exists());
    index_is_the_disk(&w);
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("failed")), "{:?}", w.app.toasts);
    assert!(w.app.sync.tree.try_hold().is_some());
}

/// Rename with `fault` at the `skip`-th `step` of the job's thread.
fn rename_with_fault(w: &mut W, step: Step, skip: usize, fault: fn() -> Fault) {
    w.app.move_job.hook = Some(Box::new(move || std::mem::forget(fault::arm(step, skip, fault()))));
    w.app.rename(Path::new(TARGET), "Other").unwrap();
    assert!(!w.app.move_job.running());
}

// spec: VAULT-076, VAULT-075
/// A "close now", the end of a session and a kill are all the process ending at some step of the job: whatever the step, the next start
/// leaves the move done with its links, or not begun.
#[test]
fn vault_076_a_stop_at_every_step_of_the_job_is_finished_or_undone_by_the_next_start() {
    let mut finished_later = 0;
    for step in [Step::Write, Step::Rename] {
        for skip in 0..5 {
            let mut w = window(&format!("crash-{step:?}-{skip}"));
            rename_with_fault(&mut w, step, skip, || Fault::Crash);
            index_is_the_disk(&w);
            let linker = read(&w, LINKER);
            w.app.recover_moves();
            let old = w.dir.join(TARGET).exists();
            let new = w.dir.join("Other.md").exists();
            assert!(old != new, "{step:?} {skip}: one copy");
            assert_eq!(read(&w, LINKER), if new { "see [[Other]] here\n" } else { "see [[Target]] here\n" }, "{step:?} {skip}");
            assert!(journals(&default_base(), &w.app.vault.as_ref().unwrap().root).is_empty() || old, "{step:?} {skip}");
            finished_later += usize::from(new && linker.contains("[[Target]]"));
        }
    }
    assert!(finished_later > 0, "no stop fell between the rename and the links");
}

// spec: VAULT-076
#[test]
fn vault_076_a_step_that_fails_gives_the_window_back_with_the_index_of_the_disk() {
    for step in [Step::Write, Step::Rename] {
        for skip in 0..3 {
            let mut w = window(&format!("full-{step:?}-{skip}"));
            rename_with_fault(&mut w, step, skip, || Fault::NoSpace);
            index_is_the_disk(&w);
            assert!(w.dir.join(TARGET).exists() != w.dir.join("Other.md").exists());
            assert!(w.app.sync.tree.try_hold().is_some());
        }
    }
}

// spec: VAULT-076
#[test]
fn vault_076_the_wait_for_the_lock_can_be_cancelled_and_ends_by_itself() {
    let mut w = window("wait");
    let held = w.app.sync.tree.try_hold().unwrap();
    w.app.start_rename(Path::new(TARGET), "Other").unwrap();
    w.hl.frames(&mut w.app, 2);
    assert!(w.hl.text.iter().any(|(t, _)| t.starts_with("Waiting for the sync")), "{:?}", w.hl.text);
    let cancel = w.hl.find_label(&mut w.app, "Cancel").center();
    w.hl.click(&mut w.app, cancel, PointerButton::Primary);
    assert!(!w.app.move_job.running());
    // the same wait, left to the clock: it ends after the window's wait for the lock and no sooner
    w.app.start_rename(Path::new(TARGET), "Other").unwrap();
    w.app.move_job_poll(1.0);
    w.app.move_job_poll(1.0 + crate::app::sync::TREE_WAIT.as_secs_f64() - 0.5);
    assert!(w.app.move_job.running());
    w.app.move_job_poll(1.0 + crate::app::sync::TREE_WAIT.as_secs_f64());
    assert!(!w.app.move_job.running());
    drop(held);
    assert!(w.dir.join(TARGET).exists() && !w.dir.join("Other.md").exists());
}

// spec: VAULT-076
#[test]
fn vault_076_after_the_wait_the_folder_is_read_before_the_links_are_planned() {
    let mut w = window("late-link");
    let held = w.app.sync.tree.try_hold().unwrap();
    w.app.start_rename(Path::new(TARGET), "Other").unwrap();
    // what the holder of the lock wrote, which the window has not read
    fs::write(w.dir.join("Pulled.md"), "[[Target]]\n").unwrap();
    drop(held);
    w.app.finish_move_job();
    assert_eq!(read(&w, "Pulled.md"), "[[Other]]\n");
    moved(&w);
}

// spec: VAULT-076, VAULT-074
#[test]
fn vault_076_a_close_is_held_while_the_job_runs_and_close_now_is_not_swallowed() {
    let mut w = window("close");
    let open = gate(&mut w);
    start(&mut w, "Other");
    let close = |w: &mut W| {
        let mut raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1500.0, 900.0))), time: Some(w.hl.next_time()), ..Default::default() };
        raw.viewports.entry(raw.viewport_id).or_default().events.push(egui::ViewportEvent::Close);
        let app = &mut w.app;
        let mut out = w.hl.ctx().run_ui(raw, |ui| {
            eframe::App::logic(app, ui.ctx(), &mut eframe::Frame::_new_kittest());
            app.run_frame(ui);
        });
        out.textures_delta.clear();
        out.viewport_output.into_values().flat_map(|v| v.commands).collect::<Vec<_>>()
    };
    assert!(close(&mut w).contains(&egui::ViewportCommand::CancelClose));
    w.hl.frames(&mut w.app, 2);
    assert!(w.hl.text.iter().any(|(t, _)| t == "Close now"), "{:?}", w.hl.text);
    finish(&mut w, open);
    moved(&w);
}

// spec: VAULT-076, DATA-038
#[test]
fn vault_076_the_end_of_the_program_lets_a_running_move_be_and_follows_an_ended_one() {
    let mut w = window("end");
    let open = gate(&mut w);
    start(&mut w, "Other");
    w.app.move_job_at_end();
    assert!(!w.app.move_job.running());
    assert!(w.dir.join(TARGET).exists(), "the job still waits at its gate");
    open.send(()).unwrap();
    // its lock is let go when it is done, with nobody taking the result
    crate::ui_test_support::poll_until("the job lets the lock go", || w.app.sync.tree.try_hold().is_some());
    assert!(w.dir.join("Other.md").exists());
    w.app.vault.as_mut().unwrap().rescan();
    moved(&w);
}

// spec: VAULT-076
#[test]
fn vault_076_a_drop_into_a_folder_is_a_job_too_and_a_second_move_is_refused() {
    let mut w = window("into");
    fs::create_dir_all(w.dir.join("Box")).unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    let open = gate(&mut w);
    w.app.start_move(Path::new(TARGET), Path::new("Box")).unwrap();
    w.hl.frames(&mut w.app, 2);
    assert!(w.app.start_rename(Path::new(LINKER), "Else").unwrap_err().contains("is being moved"));
    finish(&mut w, open);
    assert!(w.dir.join("Box/Target.md").exists() && !w.dir.join(TARGET).exists());
    assert!(w.dir.join(LINKER).exists());
    index_is_the_disk(&w);
}

// spec: VAULT-076
#[test]
fn vault_076_a_copy_of_pasted_files_that_runs_refuses_the_move() {
    use crate::media::paste_in::{Item, Request, To};
    let mut w = window("copying");
    let source = test_dir::TestDir::new("move-job-source");
    fs::write(source.join("data.bin"), b"data").unwrap();
    let to = To::Mail { draft: "none".to_string() };
    w.app.start_copy(Request { item: Item::Files(vec![source.join("data.bin")]), to }, crate::media::intake::Choice::Copy);
    // (no frame has collected it, so it counts as running)
    assert_eq!(w.app.drag.paste.running.len(), 1);
    assert!(w.app.start_rename(Path::new(TARGET), "Other").unwrap_err().contains("still being copied"));
    assert!(!w.app.move_job.running());
    assert_eq!(read(&w, TARGET), "the target\n");
}

/// Type into the open note that was moved and let it be saved: the text is at the new path only.
fn typed_text_goes_to_the_new_path(w: &mut W) {
    assert_eq!(w.app.current_path(), Some(PathBuf::from("Other.md")));
    type_and_save(w, "Other.md");
    assert!(read(w, "Other.md").contains("typed-after"));
    assert!(!w.dir.join(TARGET).exists());
}

fn type_and_save(w: &mut W, rel: &str) {
    let doc = w.app.notes.get_mut(Path::new(rel)).unwrap();
    doc.text.push_str("typed-after\n");
    doc.dirty = true;
    let tree = w.app.sync.tree.try_hold().unwrap();
    w.app.flush_dirty(&tree);
}

// spec: VAULT-076
#[test]
fn vault_076_a_job_that_is_lost_after_the_move_is_followed() {
    let mut w = window("lost");
    let open = gate(&mut w);
    w.app.move_job.after = Some(Box::new(|| panic!("the job is lost")));
    start(&mut w, "Other");
    finish(&mut w, open);
    index_is_the_disk(&w);
    typed_text_goes_to_the_new_path(&mut w);
}

// spec: VAULT-072, VAULT-076
#[test]
fn vault_072_the_window_keeps_the_lock_until_it_has_followed_a_lost_job() {
    let mut w = window("lost-held");
    let open = gate(&mut w);
    w.app.move_job.after = Some(Box::new(|| panic!("the job is lost")));
    start(&mut w, "Other");
    let doc = w.app.notes.get_mut(Path::new(TARGET)).unwrap();
    doc.text.push_str("unsaved-072\n");
    doc.dirty = true;
    open.send(()).unwrap();
    crate::ui_test_support::poll_until("the job is gone", || w.app.move_job.lock_holders() == 1);
    // the files have moved, the window has not followed yet: nobody may write, the window included
    assert!(w.dir.join("Other.md").exists());
    assert!(w.app.sync.tree.try_hold().is_none());
    assert!(w.app.flush_all().is_err_and(|unsaved| unsaved.busy));
    assert!(!w.dir.join(TARGET).exists());
    w.app.finish_move_job();
    assert!(w.app.flush_all().is_ok());
    assert!(read(&w, "Other.md").contains("unsaved-072"));
    assert!(!w.dir.join(TARGET).exists());
    index_is_the_disk(&w);
}

// spec: VAULT-076
#[test]
fn vault_076_a_move_that_can_not_start_its_reading_thread_is_followed_all_the_same() {
    let mut w = window("no-thread");
    let open = gate(&mut w);
    start(&mut w, "Other");
    w.app.move_job.no_thread = true;
    w.app.vault.count();
    finish(&mut w, open);
    moved(&w);
    index_is_the_disk(&w);
    typed_text_goes_to_the_new_path(&mut w);
}

// spec: VAULT-076
#[test]
fn vault_076_a_job_that_fails_gives_the_index_of_the_disk() {
    let mut w = window("failed");
    let dir = w.dir.to_path_buf();
    w.app.move_job.hook = Some(Box::new(move || {
        fs::write(dir.join("Arrived.md"), "while the job ran\n").unwrap();
        panic!("the job fails");
    }));
    start(&mut w, "Other");
    w.app.finish_move_job();
    assert!(w.dir.join(TARGET).exists());
    index_is_the_disk(&w);
}

/// A window with a third note open and unedited, which no move rewrites.
fn with_bystander(tag: &str) -> W {
    let mut w = window(tag);
    fs::write(w.dir.join("Bystander.md"), "as it was\n").unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.app.open(Path::new("Bystander.md"), true);
    w.quiet();
    w
}

/// The open note shows what somebody else wrote, and typing in it keeps that.
fn shows_the_other_text(w: &mut W) {
    assert!(w.app.notes[Path::new("Bystander.md")].text.contains("by somebody else"));
    type_and_save(w, "Bystander.md");
    let disk = read(w, "Bystander.md");
    assert!(disk.contains("by somebody else") && disk.contains("typed-after"), "{disk}");
}

const OTHERS: &str = "as it was\nby somebody else\n";

// spec: VAULT-076
#[test]
fn vault_076_an_open_note_changed_while_the_move_waited_shows_the_new_text() {
    let mut w = with_bystander("stale-wait");
    let held = w.app.sync.tree.try_hold().unwrap();
    w.app.start_rename(Path::new(TARGET), "Other").unwrap();
    fs::write(w.dir.join("Bystander.md"), OTHERS).unwrap();
    drop(held);
    w.app.finish_move_job();
    moved(&w);
    shows_the_other_text(&mut w);
}

// spec: VAULT-076
#[test]
fn vault_076_an_open_note_changed_when_the_index_changed_meanwhile_shows_the_new_text() {
    let mut w = with_bystander("stale-index");
    let open = gate(&mut w);
    start(&mut w, "Other");
    fs::write(w.dir.join("Bystander.md"), OTHERS).unwrap();
    w.app.vault.count();
    finish(&mut w, open);
    assert_eq!(w.app.move_job.rereads, 1);
    shows_the_other_text(&mut w);
}

// spec: VAULT-076
#[test]
fn vault_076_an_open_note_changed_under_a_failed_move_shows_the_new_text() {
    let mut w = with_bystander("stale-error");
    let file = w.dir.join("Bystander.md");
    w.app.move_job.hook = Some(Box::new(move || {
        fs::write(file, OTHERS).unwrap();
        panic!("the job fails");
    }));
    start(&mut w, "Other");
    w.app.finish_move_job();
    shows_the_other_text(&mut w);
}

// spec: VAULT-076
#[test]
fn vault_076_tabs_of_moved_files_are_not_reopened_after_close_now() {
    let mut w = window("close-now-tabs");
    let open = gate(&mut w);
    start(&mut w, "Other");
    w.app.move_job_at_end();
    w.app.remember_open_files();
    open.send(()).unwrap();
    crate::ui_test_support::poll_until("the job lets the lock go", || w.app.sync.tree.try_hold().is_some());
    w.app.vault.as_mut().unwrap().rescan();
    let saved = w.app.vdata.state.panes[0].clone();
    assert!(saved.tabs.iter().any(|t| t.file.as_deref() == Some(TARGET)));
    w.app.tabbar.tabs.clear();
    w.app.restore_pane_tabs(&saved, 0);
    assert!(w.app.all_tabs().all(|t| t.view.path().is_none_or(|p| p != Path::new(TARGET))));
    assert!(!w.dir.join(TARGET).exists());
    moved(&w);
}

/// A lost job with a waiting file that could not be written: the window does it while it still has the lock of the move.
// spec: PPL-067, VAULT-076
#[test]
fn ppl_067_a_lost_job_follows_the_waiting_value_under_the_hold_of_the_move() {
    use crate::people::waiting::store;
    let mut failed_in_the_job = 0;
    for skip in 0..6 {
        let mut w = window(&format!("lost-waiting-{skip}"));
        w.app.vdata.settings.people_dir = "Adressbuch".into();
        fs::create_dir_all(w.dir.join("Adressbuch")).unwrap();
        fs::write(w.dir.join("Adressbuch/Anna.md"), "---\ntype: person\n---\n").unwrap();
        w.app.vault.as_mut().unwrap().rescan();
        let kind = store::Kind::Field { value: "Bonn".into(), against: "Kiel".into() };
        let record = store::Record { note: "Adressbuch/Anna.md".into(), identities: vec![], field: "city".into(), source: "laptop".into(), day: "2026-12-01".into(), kind };
        store::add(crate::git::TreeGuard::shared_test(), &w.dir, Path::new("Adressbuch"), &record).unwrap();
        let named = |w: &W| store::read_all(&w.dir, &["Adressbuch".to_string()]).stored.remove(0).record.note;
        w.app.move_job.hook = Some(Box::new(move || std::mem::forget(fault::arm(Step::Write, skip, Fault::NoSpace))));
        w.app.move_job.after = Some(Box::new(|| panic!("the job is lost")));
        if w.app.start_rename(Path::new("Adressbuch/Anna.md"), "Anne").is_err() {
            continue;
        }
        w.app.move_job_poll(0.0);
        crate::ui_test_support::poll_until("the job is gone", || w.app.move_job.lock_holders() == 1);
        let left = named(&w) == Path::new("Adressbuch/Anna.md");
        w.app.finish_move_job();
        if !w.dir.join("Adressbuch/Anne.md").exists() {
            continue;
        }
        failed_in_the_job += usize::from(left);
        assert_eq!(named(&w), Path::new("Adressbuch/Anne.md"), "{skip}");
    }
    assert!(failed_in_the_job > 0, "no fault hit the waiting file");
}

/// [`window`] with the linking note open as well.
fn with_open_linker(tag: &str) -> W {
    let mut w = window(tag);
    w.app.open(Path::new(LINKER), true);
    w.quiet();
    w
}

fn buffer(w: &W, rel: &str) -> String {
    w.app.notes[Path::new(rel)].text.to_string()
}

fn type_into(w: &mut W, rel: &str, what: &str) {
    let doc = w.app.notes.get_mut(Path::new(rel)).unwrap();
    doc.text.push_str(what);
    doc.dirty = true;
}

fn notes_on_disk(w: &W) -> usize {
    fs::read_dir(&w.dir).unwrap().filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "md")).count()
}

// spec: VAULT-072
#[test]
fn vault_072_an_open_linking_note_is_rewritten_in_its_buffer_as_one_undo_step() {
    let mut w = with_open_linker("buffer");
    let files = notes_on_disk(&w);
    w.app.rename(Path::new(TARGET), "Other").unwrap();
    moved(&w);
    assert_eq!(buffer(&w, LINKER), "see [[Other]] here\n");
    assert_eq!(notes_on_disk(&w), files, "no copy of a conflict");
    index_is_the_disk(&w);
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("1 file")), "{:?}", w.app.toasts);
    let mut text = buffer(&w, LINKER);
    assert!(w.app.undo.of(Path::new(LINKER)).undo(&mut text).is_some());
    assert_eq!(text, "see [[Target]] here\n");
}

// spec: VAULT-072
#[test]
fn vault_072_a_link_typed_during_the_move_points_to_the_new_name() {
    let mut w = with_open_linker("typed-link");
    let open = gate(&mut w);
    start(&mut w, "Other");
    type_into(&mut w, LINKER, "and [[Target#part|there]]\n");
    finish(&mut w, open);
    let want = "see [[Other]] here\nand [[Other#part|there]]\n";
    assert_eq!(buffer(&w, LINKER), read(&w, LINKER));
    assert_eq!(crate::note_props::unstamped(&buffer(&w, LINKER)), want);
}

// spec: VAULT-072
#[test]
fn vault_072_text_typed_during_the_move_is_in_the_index_the_window_takes() {
    let mut w = window("typed-index");
    let open = gate(&mut w);
    start(&mut w, "Other");
    type_into(&mut w, TARGET, "typed-072\n");
    finish(&mut w, open);
    let v = w.app.vault.as_ref().unwrap();
    assert!(v.notes[Path::new("Other.md")].text.contains("typed-072"));
}

// spec: VAULT-072
#[test]
fn vault_072_a_lost_job_still_has_the_open_note_rewritten() {
    let mut w = with_open_linker("lost-buffer");
    let open = gate(&mut w);
    w.app.move_job.after = Some(Box::new(|| panic!("the job is lost")));
    start(&mut w, "Other");
    finish(&mut w, open);
    assert_eq!(read(&w, LINKER), "see [[Other]] here\n");
    assert_eq!(buffer(&w, LINKER), "see [[Other]] here\n");
    // the journal that was kept for this note went with its save
    assert!(journals(&default_base(), &w.app.vault.as_ref().unwrap().root).is_empty());
}

// spec: VAULT-072
#[test]
fn vault_072_an_open_note_that_cannot_be_saved_keeps_its_new_link_and_the_journal() {
    let mut w = with_open_linker("unsaved-buffer");
    let open = gate(&mut w);
    start(&mut w, "Other");
    open.send(()).unwrap();
    let armed = fault::arm(Step::Write, 0, Fault::NoSpace);
    for hit in 1..64 {
        fault::also(Step::Write, hit, Fault::NoSpace);
    }
    w.app.finish_move_job();
    drop(armed);
    assert_eq!(buffer(&w, LINKER), "see [[Other]] here\n");
    assert_eq!(read(&w, LINKER), "see [[Target]] here\n");
    assert!(w.app.notes[Path::new(LINKER)].dirty);
    assert_eq!(journals(&default_base(), &w.app.vault.as_ref().unwrap().root).len(), 1);
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("not saved yet")), "{:?}", w.app.toasts);
}

// spec: VAULT-072
#[test]
fn vault_072_an_open_note_changed_by_another_program_is_rewritten_from_its_new_text() {
    let mut w = with_open_linker("changed-buffer");
    let open = gate(&mut w);
    start(&mut w, "Other");
    fs::write(w.dir.join(LINKER), "see [[Target]] here\nby somebody else\n").unwrap();
    let files = notes_on_disk(&w);
    w.app.vault.count();
    finish(&mut w, open);
    assert_eq!(read(&w, LINKER), "see [[Other]] here\nby somebody else\n");
    assert_eq!(notes_on_disk(&w), files);
}

/// A window with the folder `V` and two open notes in it.
fn with_open_folder(tag: &str) -> W {
    let mut w = W::new(&format!("move-job-{tag}"));
    fs::create_dir_all(w.dir.join("V")).unwrap();
    fs::write(w.dir.join("V/A.md"), "a\n").unwrap();
    fs::write(w.dir.join("V/B.md"), "b\n").unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.app.open(Path::new("V/A.md"), true);
    w.app.open(Path::new("V/B.md"), true);
    w.quiet();
    w
}

/// Rename the folder `V` to `W`; the job ends with an error after `change` was done to the disk.
fn fail_after(w: &mut W, change: impl FnOnce(PathBuf) + Send + 'static) {
    let root = w.dir.to_path_buf();
    w.app.move_job.fail = true;
    w.app.move_job.after = Some(Box::new(move || change(root)));
    w.app.start_rename(Path::new("V"), "W").unwrap();
    w.hl.frames(&mut w.app, 2);
    w.app.finish_move_job();
}

fn open_paths(w: &W) -> Vec<PathBuf> {
    // (without the page a new vault opens with)
    let mut paths: Vec<PathBuf> = w.app.buffer_paths().into_iter().filter(|p| p.starts_with("V") || p.starts_with("W")).collect();
    paths.sort();
    paths
}

// spec: VAULT-072
#[test]
fn vault_072_a_move_that_reports_an_error_after_it_moved_is_followed() {
    let mut w = with_open_folder("error-after");
    fail_after(&mut w, |_| {});
    assert_eq!(open_paths(&w), [Path::new("W").join("A.md"), Path::new("W").join("B.md")]);
    assert_eq!(w.app.current_path(), Some(Path::new("W").join("B.md")));
    assert!(w.app.vault.as_ref().unwrap().unplaced.is_empty());
}

// spec: VAULT-072
#[test]
fn vault_072_a_folder_moved_in_part_is_followed_file_by_file() {
    let mut w = with_open_folder("split");
    fail_after(&mut w, |root| {
        fs::create_dir_all(root.join("V")).unwrap();
        fs::rename(root.join("W").join("B.md"), root.join("V").join("B.md")).unwrap();
    });
    assert_eq!(open_paths(&w), [Path::new("V").join("B.md"), Path::new("W").join("A.md")]);
    type_and_save(&mut w, "V/B.md");
    assert!(read(&w, "V/B.md").contains("typed"));
    assert!(!w.dir.join("W").join("B.md").exists());
}

/// The file of the open note `B` is at neither path: the buffer, at `kept`, keeps its tab and its text, and no save makes a file.
fn no_file_is_made_at(w: &mut W, kept: &str) {
    let path = PathBuf::from(kept);
    assert!(w.app.vault.as_ref().unwrap().unplaced.contains(&path), "{kept}: {:?}", w.app.vault.as_ref().unwrap().unplaced);
    assert_eq!(w.app.current_path(), Some(path.clone()), "the tab stays");
    type_into(w, kept, "kept");
    assert!(w.app.flush_all().is_err());
    assert!(w.app.notes[&path].dirty && w.app.notes[&path].text.contains("kept"));
    assert!(!w.dir.join("V").join("B.md").exists() && !w.dir.join("W").join("B.md").exists());
}

// spec: VAULT-072
#[test]
fn vault_072_no_file_is_made_for_a_buffer_nobody_can_place() {
    let mut w = with_open_folder("unplaced");
    fail_after(&mut w, |root| fs::remove_file(root.join("W").join("B.md")).unwrap());
    no_file_is_made_at(&mut w, "W/B.md");
}

// spec: VAULT-072
#[test]
fn vault_072_no_file_is_made_for_a_buffer_nobody_can_place_after_a_move_in_part() {
    let mut w = with_open_folder("unplaced-part");
    fail_after(&mut w, |root| {
        fs::create_dir_all(root.join("V")).unwrap();
        fs::remove_file(root.join("W").join("B.md")).unwrap();
    });
    no_file_is_made_at(&mut w, "V/B.md");
}

// spec: VAULT-072
#[test]
fn vault_072_the_mark_of_an_unplaced_buffer_goes_once_it_protects_nothing() {
    let mut w = with_open_folder("unplaced-back");
    fail_after(&mut w, |root| fs::remove_file(root.join("W").join("B.md")).unwrap());
    let path = Path::new("W").join("B.md");
    let marked = |w: &W| w.app.vault.as_ref().unwrap().unplaced.contains(&Path::new("W").join("B.md"));
    w.app.rescan();
    assert!(marked(&w), "no file: the mark stays");
    fs::write(w.dir.join(&path), "b\n").unwrap();
    type_into(&mut w, "W/B.md", "typed");
    w.app.rescan();
    assert!(marked(&w), "typed text that is not saved: the mark stays");
    w.app.flush_all().unwrap();
    w.app.rescan();
    assert!(!marked(&w), "the file is there and holds what the buffer holds");
}

// spec: VAULT-072
#[test]
fn vault_072_the_mark_of_a_path_without_a_buffer_goes() {
    let mut w = with_open_folder("unplaced-closed");
    fail_after(&mut w, |root| fs::remove_file(root.join("W").join("B.md")).unwrap());
    assert!(!w.app.vault.as_ref().unwrap().unplaced.is_empty());
    w.app.drop_buffers_below(Path::new("W"));
    w.app.rescan();
    assert!(w.app.vault.as_ref().unwrap().unplaced.is_empty());
}

/// Another program deletes `V/B.md`, then the folder `V` is moved to `into`, which the job refuses before it touches a file.
fn delete_outside_then_fail_to_move(w: &mut W, into: &str) {
    fs::remove_file(w.dir.join("V").join("B.md")).unwrap();
    w.app.start_move(Path::new("V"), Path::new(into)).unwrap();
    w.hl.frames(&mut w.app, 2);
    w.app.finish_move_job();
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("Moving “V” failed")), "{:?}", w.app.toasts);
    assert!(w.dir.join("V").join("A.md").exists(), "nothing was moved");
}

// spec: VAULT-072
#[test]
fn vault_072_a_note_deleted_outside_before_a_move_that_fails_is_not_marked_unplaced() {
    let mut w = with_open_folder("gone-before");
    delete_outside_then_fail_to_move(&mut w, "../outside");
    let path = Path::new("V").join("B.md");
    assert!(!w.app.vault.as_ref().unwrap().unplaced.contains(&path), "{:?}", w.app.vault.as_ref().unwrap().unplaced);
    type_into(&mut w, "V/B.md", "kept");
    w.app.flush_all().unwrap();
    assert!(read(&w, "V/B.md").contains("kept"));
}

// spec: VAULT-072
#[test]
fn vault_072_a_note_deleted_outside_is_not_given_to_the_file_that_stands_where_a_failed_move_was_to_put_it() {
    let mut w = with_open_folder("gone-taken");
    fs::create_dir_all(w.dir.join("X")).unwrap();
    let root = w.dir.to_path_buf();
    // another program makes `X/V` while the job is on its way
    w.app.move_job.hook = Some(Box::new(move || {
        fs::create_dir_all(root.join("X").join("V")).unwrap();
        fs::write(root.join("X").join("V").join("B.md"), "other\n").unwrap();
    }));
    delete_outside_then_fail_to_move(&mut w, "X");
    assert_eq!(open_paths(&w), [Path::new("V").join("A.md"), Path::new("V").join("B.md")]);
    assert_eq!(read(&w, "X/V/B.md"), "other\n");
}

// spec: VAULT-072, VAULT-073
#[test]
fn vault_072_no_scan_is_started_or_applied_while_a_move_holds_the_files() {
    let mut w = window("scan");
    let ctx = egui::Context::default();
    // a scan that began before the move: its result would bring the old names back
    w.app.rescan.due_now();
    w.app.rescan_tick(&ctx);
    assert!(w.app.rescan.in_flight());
    let open = gate(&mut w);
    start(&mut w, "Other");
    finish(&mut w, open);
    assert!(!w.app.rescan.in_flight(), "it is dropped");
    let open = gate(&mut w);
    w.app.start_rename(Path::new("Other.md"), "Third").unwrap();
    w.hl.frames(&mut w.app, 2);
    w.app.rescan.due_now();
    w.app.rescan_tick(&ctx);
    assert!(!w.app.rescan.in_flight(), "none starts");
    finish(&mut w, open);
    w.app.rescan.due_now();
    w.app.rescan_tick(&ctx);
    assert!(w.app.rescan.in_flight(), "and afterwards one does");
}

// spec: VAULT-072
#[test]
fn vault_072_a_paperless_upload_that_waits_follows_the_moved_file_and_note() {
    use crate::dms::upload_ui::{Ask, Request, Stage};
    let mut w = window("upload-follows");
    let root = w.app.vault.as_ref().unwrap().root.clone();
    let request = Request { rel: LINKER.into(), abs: root.join(LINKER), local: Some((TARGET.into(), "the link".into())) };
    w.app.dms.asks.push(Ask { request, stage: Stage::Consent { details: false } });
    w.app.rename(Path::new(TARGET), "Other").unwrap();
    w.app.rename(Path::new(LINKER), "Second").unwrap();
    let request = &w.app.dms.asks[0].request;
    assert_eq!(request.rel, PathBuf::from("Second.md"));
    assert_eq!(request.abs, root.join("Second.md"));
    assert_eq!(request.local.as_ref().unwrap().0, PathBuf::from("Other.md"));
}

fn left(w: &W) -> usize {
    journals(&default_base(), &w.app.vault.as_ref().unwrap().root).len()
}

/// The rename of [`TARGET`] with the linking note left to the window, and `between` done while the job is stopped.
fn rename_without_the_buffer(tag: &str, between: impl FnOnce(&mut W)) -> W {
    let mut w = with_open_linker(tag);
    let open = gate(&mut w);
    start(&mut w, "Other");
    between(&mut w);
    finish(&mut w, open);
    w
}

// spec: VAULT-072
#[test]
fn vault_072_a_claimed_note_that_has_no_buffer_any_more_is_rewritten_on_disk() {
    let w = rename_without_the_buffer("no-buffer", |w| {
        w.app.notes.remove(Path::new(LINKER));
    });
    assert_eq!(read(&w, LINKER), "see [[Other]] here\n");
    assert_eq!(left(&w), 0);
    index_is_the_disk(&w);
}

// spec: VAULT-072
#[test]
fn vault_072_a_claimed_note_without_a_buffer_that_cannot_be_written_keeps_the_journal() {
    let mut w = with_open_linker("no-buffer-fail");
    let open = gate(&mut w);
    start(&mut w, "Other");
    w.app.notes.remove(Path::new(LINKER));
    open.send(()).unwrap();
    let armed = fault::arm(Step::Write, 0, Fault::NoSpace);
    for hit in 1..64 {
        fault::also(Step::Write, hit, Fault::NoSpace);
    }
    w.app.finish_move_job();
    drop(armed);
    assert_eq!(read(&w, LINKER), "see [[Target]] here\n");
    assert_eq!(left(&w), 1);
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("Linker")), "{:?}", w.app.toasts);
}

// spec: VAULT-072
#[test]
fn vault_072_a_claimed_note_whose_buffer_could_not_be_read_keeps_the_journal() {
    let w = rename_without_the_buffer("unreadable-buffer", |w| {
        let doc = w.app.notes.get_mut(Path::new(LINKER)).unwrap();
        doc.text = String::new().into();
        doc.unreadable = Some("no".into());
    });
    assert_eq!(left(&w), 1);
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("Linker")), "{:?}", w.app.toasts);
}

/// The open note `W/B.md` with the typed word `kept` and no file at either place of a failed rename.
fn lost_note(tag: &str) -> W {
    let mut w = with_open_folder(tag);
    fail_after(&mut w, |root| fs::remove_file(root.join("W").join("B.md")).unwrap());
    type_into(&mut w, "W/B.md", "kept");
    assert!(w.app.flush_all().is_err());
    w
}

/// Nothing changed: the buffer is where it was, unsaved, and still refused.
fn still_unplaced(w: &W) {
    let path = Path::new("W").join("B.md");
    assert!(w.app.vault.as_ref().unwrap().unplaced.contains(&path));
    assert!(w.app.notes[&path].dirty && w.app.notes[&path].text.contains("kept"));
    assert!(!w.dir.join(&path).exists());
}

// spec: VAULT-078
#[test]
fn vault_078_save_as_writes_a_new_file_and_the_note_is_a_normal_one_from_then_on() {
    let mut w = lost_note("save-as");
    let new = Path::new("W").join("C.md");
    let text = w.app.notes[&Path::new("W").join("B.md")].text.to_string();
    let dest = w.dir.join("W").join("C");
    w.app.save_unplaced_as(&Path::new("W").join("B.md"), &dest);
    assert_eq!(read(&w, "W/C.md"), text, "the text as it is, under the name with its ending");
    assert_eq!(open_paths(&w), [Path::new("W").join("A.md"), new.clone()]);
    assert_eq!(w.app.current_path(), Some(new), "the tab follows");
    assert!(w.app.vault.as_ref().unwrap().unplaced.is_empty());
    type_into(&mut w, "W/C.md", " and more");
    w.app.flush_all().unwrap();
    assert!(read(&w, "W/C.md").contains("and more"));
    assert!(!w.dir.join("W").join("B.md").exists(), "nothing is made at the old path");
}

// spec: VAULT-078
#[test]
fn vault_078_save_as_never_writes_over_a_file() {
    let mut w = lost_note("save-as-taken");
    // (a file that came after the choice: the index does not know it)
    fs::write(w.dir.join("W").join("C.md"), "theirs\n").unwrap();
    let dest = w.dir.join("W").join("C.md");
    w.app.save_unplaced_as(&Path::new("W").join("B.md"), &dest);
    assert_eq!(read(&w, "W/C.md"), "theirs\n");
    still_unplaced(&w);
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains(&crate::i18n::tr("unplaced-save-as-taken"))), "{:?}", w.app.toasts);
}

// spec: VAULT-078
#[test]
fn vault_078_save_as_makes_nothing_at_a_place_that_is_not_one_for_a_note() {
    let mut w = lost_note("save-as-places");
    let outside = test_dir::TestDir::new("save-as-outside");
    fs::create_dir_all(w.dir.join(".trash")).unwrap();
    let inside = w.dir.join("W");
    let places = [outside.join("C.md"), w.dir.join(".trash").join("C.md"), inside.join(".C.md"), inside.join("C?.md"), inside.join("C.excalidraw.md")];
    for dest in places {
        w.app.toasts.clear();
        w.app.save_unplaced_as(&Path::new("W").join("B.md"), &dest);
        assert!(!dest.exists(), "{}", dest.display());
        assert!(!w.app.toasts.is_empty(), "{}: told why", dest.display());
        still_unplaced(&w);
    }
}

// spec: VAULT-078
#[test]
fn vault_078_the_answer_of_the_dialog_is_taken_and_cancel_changes_nothing() {
    use crate::file_picker::{Answers, Host, NoSystem};
    let mut w = lost_note("save-as-dialog");
    let path = Path::new("W").join("B.md");
    let ctx = w.app.ctx.clone().unwrap_or_default();
    // no system dialog: Shale's own picker is open and the person has not answered
    w.app.pick = Host::with_native(std::sync::Arc::new(NoSystem));
    w.app.ask_save_unplaced(&ctx, &path);
    w.hl.frames(&mut w.app, 2);
    still_unplaced(&w);
    let dest = w.dir.join("W").join("C.md");
    w.app.pick = Host::with_native(std::sync::Arc::new(Answers(vec![dest.clone()])));
    w.app.cfg.system_file_dialog = true;
    w.app.ask_save_unplaced(&ctx, &path);
    // while a sync or a save has the vault's files, the answer waits
    let tree = w.app.hold_sync_tree().expect("the tree gets free");
    crate::ui_test_support::poll_until("the answer", || {
        w.hl.frame(&mut w.app, vec![]);
        !w.app.pick.pending("unplaced-save-as:W/B.md")
    });
    w.hl.frames(&mut w.app, 2);
    assert!(!dest.exists());
    drop(tree);
    // break: `unplaced_save_answer` in `pick_tick` (no move runs, so only the usual frame takes the answer)
    // break: the kept answer in `unplaced_save_answer` (the person would have to pick again)
    crate::ui_test_support::poll_until("the new file", || {
        w.hl.frame(&mut w.app, vec![]);
        dest.exists()
    });
    assert!(read(&w, "W/C.md").contains("kept"));
}

/// The open note `W/B.md` as it was read, without a single edit, and no file at either place of a failed rename.
fn clean_lost_note(tag: &str) -> (W, test_dir::TestDir) {
    let mut w = with_open_folder(tag);
    let recovery = test_dir::TestDir::new(&format!("recovery-{tag}"));
    w.app.recovery.root = recovery.to_path_buf();
    fail_after(&mut w, |root| fs::remove_file(root.join("W").join("B.md")).unwrap());
    assert!(!w.app.notes[&Path::new("W").join("B.md")].dirty);
    (w, recovery)
}

/// The text of every file below `dir`.
fn texts_below(dir: &Path) -> Vec<String> {
    let entries = fs::read_dir(dir).into_iter().flatten().map(Result::unwrap);
    entries.flat_map(|e| if e.path().is_dir() { texts_below(&e.path()) } else { vec![fs::read_to_string(e.path()).unwrap()] }).collect()
}

// spec: DATA-044
#[test]
fn data_044_a_close_puts_a_clean_unplaced_note_into_the_recovery_folder() {
    let (mut w, recovery) = clean_lost_note("clean-close");
    assert!(w.app.keep_texts(std::time::Duration::ZERO).is_empty());
    assert_eq!(texts_below(&recovery), ["b\n"]);
}

// spec: DATA-044
#[test]
fn data_044_the_vault_is_not_switched_over_a_clean_unplaced_note() {
    let (mut w, _recovery) = clean_lost_note("clean-switch");
    assert!(!w.app.prepare_vault_switch());
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("B.md")), "{:?}", w.app.toasts);
}

/// Is `want` a line of a file or of an open note below `W`? (Whole lines, and not the page a new vault opens with: a short text is found there by chance.)
fn held_somewhere(w: &W, want: &str) -> bool {
    let open = w.app.notes.iter().filter(|(p, _)| p.starts_with("W")).map(|(_, d)| d.text.to_string());
    texts_below(&w.dir.join("W")).into_iter().chain(open).any(|t| t.lines().any(|l| l == want))
}

// spec: DATA-044
#[test]
fn data_044_a_new_note_at_the_path_of_an_unplaced_note_does_not_take_its_text_away() {
    for edited in [false, true] {
        let (mut w, _recovery) = clean_lost_note(if edited { "create-edited" } else { "create-clean" });
        if edited {
            type_into(&mut w, "W/B.md", "typed\n");
        }
        w.app.cfg.date_prefix_new_notes = false;
        let made = w.app.create_note(Path::new("W"), "B", false).unwrap();
        type_into(&mut w, &crate::vault::rel_to_string(&made), "new\n");
        let _ = w.app.flush_all();
        w.app.rescan();
        let _ = w.app.flush_all();
        for want in if edited { vec!["b", "typed", "new"] } else { vec!["b", "new"] } {
            assert!(held_somewhere(&w, want), "edited {edited}, made {made:?}: “{want}” is nowhere; {:?}", w.app.toasts);
        }
    }
}

// spec: DATA-044
#[test]
fn data_044_a_file_that_a_sync_brings_to_the_path_does_not_replace_a_clean_unplaced_note() {
    let (mut w, _recovery) = clean_lost_note("clean-sync");
    let rel = Path::new("W").join("B.md");
    fs::write(w.dir.join(&rel), "theirs\n").unwrap();
    let root = w.app.vault.as_ref().unwrap().root.clone();
    w.app.after_sync(&root, Ok(crate::gitsync::Report { changed: vec![rel], ..Default::default() }));
    let _ = w.app.flush_all();
    assert!(held_somewhere(&w, "b") && held_somewhere(&w, "theirs"), "{:?}", w.app.toasts);
}

// spec: DATA-044
#[test]
fn data_044_opening_a_file_that_came_to_the_path_does_not_replace_a_clean_unplaced_note() {
    let (mut w, _recovery) = clean_lost_note("clean-open");
    let rel = Path::new("W").join("B.md");
    fs::write(w.dir.join(&rel), "theirs\n").unwrap();
    // the index knows the file before the window has looked at its buffers
    w.app.vault.as_mut().unwrap().rescan();
    w.app.open(&rel, false);
    let _ = w.app.flush_all();
    assert!(held_somewhere(&w, "b") && held_somewhere(&w, "theirs"), "{:?}", w.app.toasts);
}

// spec: VAULT-078
#[test]
fn vault_078_the_refusal_of_a_move_or_a_vault_switch_names_the_file_and_says_save_as() {
    let (mut w, _recovery) = clean_lost_note("clean-refusal");
    let want = crate::i18n::tr_args("unplaced-unsaved", &[("name", crate::vault::rel_to_string(&Path::new("W").join("B.md")).as_str())]);
    let tree = w.app.hold_sync_tree_following().expect("the tree is free");
    // break: `unplaced_unsaved` in `save_all_for_move`
    assert_eq!(w.app.save_all_for_move(&tree), Err(want.clone()));
    drop(tree);
    // break: `unplaced_unsaved` in `prepare_vault_switch`
    assert!(!w.app.prepare_vault_switch());
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains(&want)), "{:?}", w.app.toasts);
}

// spec: DATA-044
#[test]
fn data_044_the_folder_of_a_clean_unplaced_note_is_not_moved() {
    let (mut w, _recovery) = clean_lost_note("clean-move");
    let path = Path::new("W").join("B.md");
    let started = w.app.start_rename(Path::new("W"), "Z");
    w.hl.frames(&mut w.app, 2);
    w.app.finish_move_job();
    assert!(!w.dir.join("Z").exists(), "{started:?}");
    w.app.start_trash(Path::new("W"), Vec::new());
    w.hl.frames(&mut w.app, 2);
    w.app.finish_move_job();
    assert!(w.dir.join("W").join("A.md").exists(), "{:?}", w.app.toasts);
    assert_eq!(w.app.notes[&path].text.as_str(), "b\n");
}

// spec: DATA-044
#[test]
fn data_044_a_file_that_comes_back_with_other_text_does_not_replace_a_clean_unplaced_note() {
    let (mut w, _recovery) = clean_lost_note("clean-back");
    fs::write(w.dir.join("W").join("B.md"), "theirs\n").unwrap();
    w.app.rescan();
    w.app.flush_all().unwrap();
    let texts = texts_below(&w.dir.join("W"));
    assert!(texts.iter().any(|t| t == "b\n") && texts.iter().any(|t| t == "theirs\n"), "{texts:?}");
}

// spec: DATA-044
#[test]
fn data_044_save_as_removes_the_recovery_copy_of_the_old_name() {
    let (mut w, recovery) = clean_lost_note("clean-save-as");
    assert!(w.app.keep_texts(std::time::Duration::ZERO).is_empty());
    let dest = w.dir.join("W").join("C.md");
    w.app.save_unplaced_as(&Path::new("W").join("B.md"), &dest);
    assert_eq!(read(&w, "W/C.md"), "b\n");
    assert!(texts_below(&recovery).is_empty());
    assert!(w.app.dirty_buffers().is_empty());
}

// spec: VAULT-078
#[cfg(unix)]
#[test]
fn vault_078_save_as_makes_a_file_only_the_owner_can_read() {
    use std::os::unix::fs::PermissionsExt;
    let mut w = lost_note("save-as-private");
    let dest = w.dir.join("W").join("C.md");
    w.app.save_unplaced_as(&Path::new("W").join("B.md"), &dest);
    assert_eq!(fs::metadata(dest).unwrap().permissions().mode() & 0o777, 0o600);
}

// spec: DATA-044
#[test]
fn data_044_save_as_leaves_the_copies_that_the_person_made() {
    let (mut w, recovery) = clean_lost_note("person-copy");
    let elsewhere = test_dir::TestDir::new("person-copy-elsewhere");
    // outside the recovery folder, inside the vault, and one that the person put into the recovery folder
    let copies = [elsewhere.join("B.md"), w.dir.join("W").join("copy of B.md"), recovery.join("mine.md")];
    let id = crate::app::keep_texts::buffer_id(&Path::new("W").join("B.md"));
    for copy in &copies {
        fs::write(copy, "b\n").unwrap();
        w.app.close_hold.placed.remember_copy(&id, copy.clone());
    }
    let dest = w.dir.join("W").join("C.md");
    w.app.save_unplaced_as(&Path::new("W").join("B.md"), &dest);
    assert_eq!(read(&w, "W/C.md"), "b\n");
    for copy in &copies {
        assert_eq!(fs::read_to_string(copy).unwrap(), "b\n", "{}", copy.display());
    }
}

// spec: DATA-044
#[test]
fn data_044_save_as_leaves_a_recovery_file_with_other_text() {
    let (mut w, _recovery) = clean_lost_note("other-copy");
    let path = Path::new("W").join("B.md");
    let file = w.app.place_text(&crate::app::keep_texts::buffer_id(&path), &path, b"other\n").unwrap();
    let dest = w.dir.join("W").join("C.md");
    w.app.save_unplaced_as(&path, &dest);
    assert_eq!(read(&w, "W/C.md"), "b\n");
    assert_eq!(fs::read_to_string(file).unwrap(), "other\n");
}

// spec: DATA-044
#[test]
fn data_044_a_canvas_without_a_file_blocks_nothing_and_says_that_it_is_gone() {
    let mut w = W::new("canvas-gone");
    let rel = Path::new("C.canvas");
    fs::write(w.dir.join(rel), r#"{"nodes":[{"id":"a","type":"text","text":"hi","x":0,"y":0,"width":100,"height":50}],"edges":[]}"#).unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.app.open_canvas_read_only(rel, true);
    w.quiet();
    fs::remove_file(w.dir.join(rel)).unwrap();
    w.app.vault.as_mut().unwrap().unplaced.insert(rel.to_path_buf());
    // break: `d.read_only.is_none()` in the `Drawing` arm of `unsaved`
    assert!(w.app.dirty_buffers().is_empty());
    let (rescue, problems) = w.app.buffers_to_rescue();
    assert!(rescue.is_empty() && problems.is_empty(), "{problems:?}");
    w.hl.frames(&mut w.app, 2);
    let want = crate::i18n::tr_args("unplaced-canvas-gone", &[("name", "C.canvas")]);
    assert!(w.hl.text.iter().any(|(t, _)| t.contains(&want)), "{:?}", w.hl.text);
    assert!(w.app.prepare_vault_switch(), "{:?}", w.app.toasts);
}

// spec: VAULT-080
/// Another program has a file of the folder open: nothing moves, the text typed since is saved at the old place, and the message says what to do.
#[cfg(windows)]
#[test]
fn vault_080_a_folder_with_a_file_that_another_program_has_open_stays_and_the_message_says_so() {
    let mut w = with_open_folder("held");
    let held = fs::File::open(w.dir.join("V").join("A.md")).unwrap();
    w.app.start_move(Path::new("V"), Path::new("X")).unwrap();
    w.hl.frames(&mut w.app, 2);
    w.app.finish_move_job();
    let said = |w: &W| w.app.toasts.iter().any(|(t, _)| t.contains("Moving “V” failed") && t.contains("another program has “V/A.md” open"));
    assert!(said(&w), "{:?}", w.app.toasts);
    assert!(w.dir.join("V").join("B.md").exists() && !w.dir.join("X").join("V").exists());
    type_into(&mut w, "V/B.md", "kept");
    w.app.flush_all().unwrap();
    assert!(read(&w, "V/B.md").contains("kept"));
    drop(held);
    w.app.start_move(Path::new("V"), Path::new("X")).unwrap();
    w.hl.frames(&mut w.app, 2);
    w.app.finish_move_job();
    assert!(w.dir.join("X").join("V").join("A.md").exists(), "{:?}", w.app.toasts);
}

// spec: VAULT-080
#[test]
fn vault_080_a_message_about_a_note_that_was_not_updated_names_only_a_few_that_were() {
    let changed: Vec<PathBuf> = (0..100).map(|i| PathBuf::from(format!("N{i}.md"))).collect();
    let failed = [(PathBuf::from("L.md"), "held".to_string())];
    let few = super::rewrite_problems("Renamed", &changed[..5], &failed).unwrap();
    assert!(few.contains("“N4.md”.") && !few.contains("more"), "{few}");
    let many = super::rewrite_problems("Renamed", &changed, &failed).unwrap();
    assert!(many.contains("“L.md” (held)") && many.contains("“N4.md”, and 95 more.") && !many.contains("N5.md"), "{many}");
}

// spec: VAULT-072, VAULT-076
/// The folder `V` is held in the middle of its move while the person types into its two open notes and into an open note that links in; then the
/// job ends with an error and only `A` is in the new folder. Every typed word is in the file its note has, and the next start puts the link right.
#[test]
fn vault_072_text_typed_during_a_move_that_fails_halfway_is_in_the_file_of_each_note() {
    let mut w = with_open_folder("typed-part");
    fs::write(w.dir.join(LINKER), "see [[V/A]] here\n").unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.app.open(Path::new(LINKER), true);
    w.quiet();
    let open = gate(&mut w);
    let root = w.dir.to_path_buf();
    w.app.move_job.fail = true;
    w.app.move_job.after = Some(Box::new(move || {
        fs::create_dir_all(root.join("V")).unwrap();
        fs::rename(root.join("W").join("B.md"), root.join("V").join("B.md")).unwrap();
    }));
    w.app.start_rename(Path::new("V"), "W").unwrap();
    w.hl.frames(&mut w.app, 2);
    assert!(w.app.move_job.running());
    for (rel, what) in [("V/A.md", "typed-a\n"), ("V/B.md", "typed-b\n"), (LINKER, "typed-l\n")] {
        type_into(&mut w, rel, what);
    }
    finish(&mut w, open);
    w.app.flush_all().unwrap();
    assert!(read(&w, "W/A.md").contains("typed-a") && !w.dir.join("V").join("A.md").exists());
    assert!(read(&w, "V/B.md").contains("typed-b") && !w.dir.join("W").join("B.md").exists());
    assert!(read(&w, LINKER).contains("typed-l"), "{}", read(&w, LINKER));
    // the link of the open note is left to the journal, and the next start finishes it in the text the note has by then
    let v = w.app.vault.as_mut().unwrap();
    assert_eq!(journals(&default_base(), &v.root).len(), 1);
    v.rescan();
    v.recover_moves(crate::git::TreeGuard::shared_test(), &default_base());
    v.rescan();
    let v = w.app.vault.as_ref().unwrap();
    assert_eq!(v.notes[Path::new(LINKER)].resolved, [Some(Path::new("W").join("A.md"))], "{}", read(&w, LINKER));
    assert!(read(&w, LINKER).contains("typed-l"));
}
