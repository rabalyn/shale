//! The update of the group lists while the vault is left or the program ends (PPL-057, #1431): a batch that waits or a job that runs is finished before the
//! vault goes (the leaves wait without freezing, `drop_vault_state` and the end of the program finish what is left within the tree wait), and what could not be done is
//! told by name. A test makes a batch wait by not ticking, or by holding the tree lock, which is released when the test says so (DEV-130: nothing is timed).
//! Under each test, `break:` names the line whose removal makes it fail.

use super::*;
use crate::app::group_update_tests::{swapped, MEETING, W};
use crate::app::vault_close::{Remove, LEAVE_WAIT};
use crate::app::vault_load::After;
use eframe::App as _;
use std::sync::atomic::{AtomicBool, Ordering};

/// Frames (the ticks of the window that matter here) until `done`.
fn frames_until(w: &mut W, what: &str, done: impl Fn(&ShaleApp) -> bool) {
    let ctx = egui::Context::default();
    crate::ui_test_support::poll_until(what, || {
        if done(&w.app) {
            return true;
        }
        w.app.groups_tick(&ctx);
        w.app.vault_leave_tick();
        w.app.vault_load_tick(&ctx);
        false
    });
}

/// A second vault with a note of the same relative path as the first one's `Meeting.md`, which holds a block of Team A as well.
fn other_vault(tag: &str) -> test_dir::TestDir {
    let d = test_dir::TestDir::new(&format!("group-leave-other-{tag}"));
    std::fs::write(d.join("Meeting.md"), MEETING).unwrap();
    d
}

fn root_of(w: &W) -> PathBuf {
    w.app.vault.as_ref().unwrap().root.clone()
}

fn is_open(app: &ShaleApp, dir: &Path) -> bool {
    app.vault.as_ref().is_some_and(|v| crate::known_vaults::canonical(&v.root) == crate::known_vaults::canonical(dir))
}

/// Both closed notes of the first vault hold the marker of Cara, who joined the group.
fn assert_marked(w: &W) {
    for rel in ["Meeting.md", "Plan.md"] {
        assert!(w.read(rel).contains(&w.added("Cara")), "{rel}: {}", w.read(rel));
    }
}

fn assert_not_marked(w: &W) {
    for rel in ["Meeting.md", "Plan.md"] {
        assert!(!w.read(rel).contains("Cara"), "{rel}: {}", w.read(rel));
    }
}

fn toasted(app: &ShaleApp, part: &str) -> bool {
    app.toasts.iter().any(|(t, _)| t.contains(part))
}

/// A window with Team A changed and the update of its two closed notes waiting (no tick has run).
fn waiting(tag: &str) -> W {
    let mut w = W::new(tag);
    w.quiet_edit("Adressbuch/Team A.md", swapped);
    assert_eq!(w.app.history.groups.waiting.len(), 1, "one batch waits");
    assert_not_marked(&w);
    w
}

// spec: VAULT-072, PPL-046
#[test]
fn vault_072_a_group_update_that_waits_follows_its_renamed_note() {
    let mut w = waiting("renamed");
    w.app.rename(Path::new("Meeting.md"), "Minutes").unwrap();
    frames_until(&mut w, "the group lists are updated", |app| !app.groups_pending());
    for rel in ["Minutes.md", "Plan.md"] {
        assert!(w.read(rel).contains(&w.added("Cara")), "{rel}: {}", w.read(rel));
    }
}

// spec: VAULT-072, PPL-046
#[test]
fn vault_072_no_group_update_starts_while_a_move_holds_the_files() {
    let mut w = waiting("held");
    w.app.start_rename(Path::new("Meeting.md"), "Minutes").unwrap();
    w.app.groups_tick(&egui::Context::default());
    assert_eq!(w.app.history.groups.waiting.len(), 1, "the batch stays until the files are where they will be");
    assert_not_marked(&w);
    w.app.finish_move_job();
    frames_until(&mut w, "the group lists are updated", |app| !app.groups_pending());
    for rel in ["Minutes.md", "Plan.md"] {
        assert!(w.read(rel).contains(&w.added("Cara")), "{rel}: {}", w.read(rel));
    }
}

// spec: PPL-057, VAULT-037
#[test]
fn ppl_057_a_switch_waits_for_the_update_and_the_notes_of_the_other_vault_with_the_same_path_stay_as_they_are() {
    let mut w = waiting("switch");
    let (a, other) = (root_of(&w), other_vault("switch"));
    let theirs = std::fs::read(other.join("Meeting.md")).unwrap();
    w.app.open_vault_in_background(&other, After::Nothing);
    // break: in `defer_leave` (vault_close.rs) let `leave_blocked` be `self.sync.running()` alone
    assert!(w.app.pending_leave.is_some() && !w.app.vault_load.is_loading(), "it waits for the update and loads nothing yet");
    assert_eq!(w.app.busy.info(&LEAVE_WAIT).map(|t| t.label), Some("Waiting for the group lists to be updated…".to_string()));
    assert_eq!(root_of(&w), a, "the vault stays open meanwhile");
    frames_until(&mut w, "the other vault is open", |app| is_open(app, &other));
    assert_marked(&w);
    assert_eq!(std::fs::read(other.join("Meeting.md")).unwrap(), theirs, "nothing of the first vault's update went into the other");
}

// spec: PPL-057, VAULT-036
#[test]
fn ppl_057_closing_waits_for_the_update_and_then_closes() {
    let mut w = waiting("close");
    let a = root_of(&w);
    w.app.close_vault(&a, Remove::default());
    // break: in `close_vault` use `self.prepare_vault_switch()` alone instead of `leave_ready` (the first `defer_leave` in `leave_ready`)
    assert!(w.app.vault.is_some() && w.app.pending_leave.is_some(), "it waits for the update");
    frames_until(&mut w, "the vault is closed", |app| app.vault.is_none());
    assert_marked(&w);
    assert!(w.app.pending_leave.is_none() && !w.app.history.groups.running());
}

// spec: PPL-057, VAULT-036
#[test]
fn ppl_057_back_to_the_start_screen_waits_for_the_update_and_keeps_the_vault_in_the_list() {
    let mut w = waiting("start");
    assert!(!w.app.leave_open_vault(), "it waits");
    // break: in `leave_open_vault` use `self.prepare_vault_switch()` alone instead of `leave_ready`
    assert!(w.app.vault.is_some() && w.app.pending_leave.is_some());
    frames_until(&mut w, "the vault is left", |app| app.vault.is_none());
    assert_marked(&w);
    assert!(w.app.cfg.vault.is_none());
}

// spec: PPL-057, VAULT-037
#[test]
fn ppl_057_cancel_keeps_the_vault_open_and_the_update_goes_on() {
    let mut w = waiting("cancel");
    let (a, other) = (root_of(&w), other_vault("cancel"));
    w.app.open_vault_in_background(&other, After::Nothing);
    // break: in `defer_leave` let `leave_blocked` be `self.sync.running()` alone (there is no wait to cancel)
    let id = w.app.busy.info(&LEAVE_WAIT).expect("the wait is a task").id;
    assert!(w.app.busy.cancel(id));
    w.app.vault_leave_tick();
    assert!(w.app.pending_leave.is_none() && !w.app.vault_load.is_loading());
    assert!(w.app.history.groups.running(), "the batch is still there");
    frames_until(&mut w, "the update is done", |app| !app.history.groups.running() && !app.busy.is_running(&GROUP_UPDATE));
    assert_eq!(root_of(&w), a, "still the first vault");
    assert_marked(&w);
}

// spec: PPL-057, VAULT-037
#[test]
fn ppl_057_an_update_that_takes_longer_than_the_limit_ends_the_wait_with_a_message_and_keeps_the_vault() {
    let mut w = waiting("limit");
    let (a, other) = (root_of(&w), other_vault("limit"));
    w.app.open_vault_in_background(&other, After::Nothing);
    w.app.vault_leave_step(Instant::now() + Duration::from_secs(29));
    assert!(w.app.pending_leave.is_some(), "still within the limit");
    w.app.vault_leave_step(Instant::now() + Duration::from_secs(31));
    // break: in `vault_leave_step` test `self.sync.running()` instead of `self.leave_blocked()`
    assert!(w.app.pending_leave.is_none() && !w.app.vault_load.is_loading());
    assert!(toasted(&w.app, "group lists in the notes are still being updated"), "{:?}", w.app.toasts);
    assert_eq!(root_of(&w), a);
    assert!(w.app.history.groups.running(), "the batch is kept");
}

// spec: PPL-057
#[test]
fn ppl_057_an_update_that_only_the_switch_itself_makes_is_waited_for_too() {
    let mut w = W::new("flushed");
    let (a, other) = (root_of(&w), other_vault("flushed"));
    // the group note is changed in its buffer and not saved: the flush of the switch saves it and makes the batch
    w.dirty_edit(Path::new("Adressbuch/Team A.md"), swapped);
    assert!(!w.app.history.groups.running());
    w.app.open_vault_in_background(&other, After::Nothing);
    // break: in `leave_ready` return `true` after `prepare_vault_switch` (drop the second `defer_leave`)
    assert!(w.app.pending_leave.is_some() && !w.app.vault_load.is_loading(), "the flush made an update: it is waited for");
    assert_eq!(root_of(&w), a);
    frames_until(&mut w, "the other vault is open", |app| is_open(app, &other));
    assert_marked(&w);
}

// spec: PPL-057
#[test]
fn ppl_057_dropping_the_state_of_a_vault_finishes_the_batches_that_wait_here_and_now() {
    let mut w = waiting("drop");
    w.app.drop_vault_state();
    // break: in `drop_vault_state` take out the call of `groups_finish_now`
    assert_marked(&w);
    assert!(!w.app.history.groups.running() && w.app.toasts.is_empty(), "{:?}", w.app.toasts);
}

// spec: PPL-057
#[test]
fn ppl_057_dropping_the_state_waits_for_the_job_that_runs() {
    let mut w = waiting("drop-job");
    let ctx = egui::Context::default();
    w.app.groups_tick(&ctx);
    assert!(w.app.history.groups.job.is_some(), "the job runs");
    w.app.drop_vault_state();
    // break: in `drop_vault_state` take out the call of `groups_finish_now`
    assert!(!w.app.busy.is_running(&GROUP_UPDATE), "the job was waited for");
    assert_marked(&w);
    assert!(w.app.toasts.is_empty(), "{:?}", w.app.toasts);
}

/// The notes named in the toasts of the window, all in one string.
fn told(app: &ShaleApp) -> String {
    app.toasts.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join("\n")
}

// spec: PPL-057
#[test]
fn ppl_057_a_waiting_batch_uses_only_the_time_left_until_the_leave_deadline_for_the_tree_lock() {
    let mut w = waiting("remaining-tree-wait");
    let root = root_of(&w);
    let batch = w.app.history.groups.waiting.pop_front().unwrap();

    let _clock = crate::ui_test_support::HeldClock::new();
    let deadline = scheduler::now() + Duration::from_secs(5);
    scheduler::advance(Duration::from_secs(3));
    LAST_BATCH_TREE_WAIT.set(None);

    // The tree is free. Observe the requested wait without waiting for a lock to time out.
    let left = w.app.groups_run_here(batch, Some(root.as_path()), deadline);
    // break: in `groups_run_here` call `run_batch` with `TREE_WAIT` instead of `wait`.
    assert_eq!(LAST_BATCH_TREE_WAIT.take(), Some(Duration::from_secs(2)));
    assert!(left.is_empty(), "{left:?}");
    assert_marked(&w);
}

// spec: PPL-057
#[test]
fn ppl_057_a_batch_that_cannot_get_the_tree_lock_within_the_bound_writes_nothing_and_is_named() {
    let mut w = waiting("busy-waiting");
    w.app.tree_wait = Duration::from_millis(50);
    let hold = w.app.sync.tree.try_hold().expect("the lock is free");
    w.app.drop_vault_state();
    // break: in `drop_vault_state` take out the call of `groups_finish_now`.
    assert!(w.app.history.groups.waiting.is_empty());
    let said = told(&w.app);
    assert!(said.contains("Meeting.md") && said.contains("Plan.md"), "{said}");
    drop(hold);
    w.hl.frames(&mut w.app, 3);
    assert_not_marked(&w);
}

// spec: PPL-057
#[test]
fn ppl_057_a_job_that_waits_for_the_tree_lock_past_the_bound_is_stopped_and_writes_nothing_after_the_lock_is_free() {
    let mut w = waiting("busy-job");
    w.app.tree_wait = Duration::from_millis(50);
    let hold = w.app.sync.tree.try_hold().expect("the lock is free");
    let ctx = egui::Context::default();
    w.app.groups_tick(&ctx);
    assert!(w.app.history.groups.job.is_some(), "the job runs and waits for the lock");
    w.app.drop_vault_state();
    let said = told(&w.app);
    assert!(said.contains("Meeting.md") && said.contains("Plan.md"), "the notes that are not known to be written are named: {said}");
    drop(hold);
    // the job gets the lock now: it must write nothing (break: in `groups_finish_job` take out `running.gate.stop()`, or in the `write` of `run_batch` the test of `state.stopped`)
    crate::ui_test_support::poll_until("the job has ended", || !w.app.busy.is_running(&GROUP_UPDATE));
    assert_not_marked(&w);
}

// spec: PPL-057
#[test]
fn ppl_057_the_message_names_the_first_five_notes_and_counts_the_others() {
    let more: Vec<(String, &str)> = (0..7).map(|i| (format!("Extra {i}.md"), "> [!group] [[Team A]]\n> - [[Anna]]\n")).collect();
    let more: Vec<(&str, &str)> = more.iter().map(|(n, t)| (n.as_str(), *t)).collect();
    let mut w = W::with("many", &more);
    w.quiet_edit("Adressbuch/Team A.md", swapped);
    w.app.tree_wait = Duration::from_millis(50);
    let _hold = w.app.sync.tree.try_hold().expect("the lock is free");
    w.app.drop_vault_state();
    let said = told(&w.app);
    // break: in `names` take `SHOWN` as 20
    assert!(said.contains("and 4 more"), "{said}");
    assert_eq!(said.matches(".md”").count(), 5, "{said}");
}

// spec: PPL-057
#[test]
fn ppl_057_the_end_of_the_program_finishes_a_waiting_update_before_the_history_snapshot() {
    let mut w = waiting("exit");
    let recovery = test_dir::TestDir::new("group-leave-recovery-done");
    w.app.recovery.root = recovery.to_path_buf();
    w.app.on_exit();
    // break: in `end_saves` (program_end.rs) take out the step "the group lists in closed notes"
    assert_marked(&w);
    assert!(!w.app.history.groups.running());
    assert!(crate::recovery::unseen(&recovery).is_empty(), "nothing was left undone");
}

// spec: PPL-057
#[test]
fn ppl_057_what_the_end_of_the_program_could_not_do_is_written_to_the_recovery_folder_and_nothing_is_replayed_later() {
    let mut w = waiting("exit-busy");
    let recovery = test_dir::TestDir::new("group-leave-recovery-busy");
    w.app.recovery.root = recovery.to_path_buf();
    w.app.tree_wait = Duration::from_millis(50);
    let hold = w.app.sync.tree.try_hold().expect("the lock is free");
    w.app.groups_finish_at_exit();
    // break: in `groups_finish_at_exit` take out the `recovery::rescue` call
    let text = std::fs::read_to_string(recovery.join(crate::today::today_string()).join("group-updates.txt")).expect("the text is in the recovery folder");
    let vault = root_of(&w).display().to_string();
    for part in ["Meeting.md", "Plan.md", "Team A", vault.as_str(), "by hand", "Day: 2026-12-14"] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(!crate::recovery::unseen(&recovery).is_empty(), "the next start tells about the folder");
    drop(hold);
    w.hl.frames(&mut w.app, 3);
    assert_not_marked(&w);
    assert!(!w.app.history.groups.running(), "the update is not kept for later");
}

/// The end of a session in a window of the test's own request state (never the process's), with `deadline` for all of it.
fn end_session(w: &mut W, recovery: &Path, deadline: Duration) {
    w.app.recovery.root = recovery.to_path_buf();
    w.app.program_end.source = Box::leak(Box::new(crate::session_end::State::new()));
    w.app.program_end.deadline = deadline;
    w.app.end_program(crate::app::program_end::Leave::SessionEnd);
}

// spec: PPL-057, DATA-028
#[test]
fn ppl_057_the_end_of_a_session_finishes_the_updates_and_names_in_the_recovery_folder_those_it_has_no_time_for() {
    // the lock is free and there is time (the length is only the guard against a hang)
    let mut w = waiting("session");
    let dir = test_dir::TestDir::new("group-leave-session");
    end_session(&mut w, &dir.join("recovery"), Duration::from_secs(120));
    // break: in `end_saves` (program_end.rs) take out the step "the group lists in closed notes"
    assert_marked(&w);
    assert!(crate::recovery::unseen(&dir.join("recovery")).is_empty(), "nothing was left undone");
    // a sync holds the lock and no time is left: the wait the window normally has would be the guard's
    let mut w = waiting("session-busy");
    w.app.tree_wait = Duration::from_secs(120);
    w.app.sync.tree_wait = Some(Duration::from_secs(120));
    let _hold = w.app.sync.tree.try_hold().expect("the lock is free");
    let dir = test_dir::TestDir::new("group-leave-session-busy");
    let recovery = dir.join("recovery");
    end_session(&mut w, &recovery, Duration::ZERO);
    assert!(w.app.sync.tree_wait.is_some_and(|t| t.is_zero()), "the wait was cut to the budget");
    let text = std::fs::read_to_string(recovery.join(crate::today::today_string()).join("group-updates.txt")).expect("the text is in the recovery folder");
    assert!(text.contains("Meeting.md") && text.contains("Plan.md"), "{text}");
    assert_not_marked(&w);
}

// spec: PPL-057
#[test]
fn ppl_057_a_batch_of_another_vault_is_never_run_and_is_told_like_any_that_was_not_done() {
    let mut w = waiting("foreign");
    let other = other_vault("foreign");
    let theirs = std::fs::read(other.join("Meeting.md")).unwrap();
    w.app.history.groups.waiting[0].root = other.to_path_buf();
    let ctx = egui::Context::default();
    w.app.groups_tick(&ctx);
    // break: in `groups_tick` take out the test `batch.root != open`
    assert!(w.app.history.groups.waiting.is_empty() && w.app.history.groups.job.is_none());
    assert!(!w.app.busy.is_running(&GROUP_UPDATE));
    assert_eq!(std::fs::read(other.join("Meeting.md")).unwrap(), theirs, "the other vault is untouched");
    assert_not_marked(&w);
    assert!(toasted(&w.app, "Meeting.md"), "{:?}", w.app.toasts);
}

// spec: PPL-057
#[test]
fn ppl_057_the_result_of_a_job_of_another_vault_goes_nowhere() {
    let mut w = waiting("stale");
    let ctx = egui::Context::default();
    let hold = w.app.sync.tree.try_hold().expect("the lock is free");
    w.app.groups_tick(&ctx);
    w.app.history.groups.job.as_mut().expect("the job runs").root = PathBuf::from("another-vault");
    drop(hold);
    crate::ui_test_support::poll_until("the job has ended", || {
        w.app.groups_tick(&ctx);
        w.app.history.groups.job.is_none()
    });
    // break: in `groups_collect` apply `Ok(done)` without the test of the root
    assert_eq!((w.app.history.groups.totals.read, w.app.history.groups.totals.written), (0, 0), "the result was not taken in");
}

// spec: PPL-057
#[test]
fn ppl_057_a_vault_that_has_loaded_is_not_taken_in_while_the_update_of_the_old_one_runs() {
    let mut w = W::new("loaded");
    let (a, other) = (root_of(&w), other_vault("loaded"));
    w.app.tree_wait = Duration::from_millis(100);
    // the worker wakes the window after it has sent what it read: from then on one tick would take the vault in
    let (load_ctx, arrived) = (egui::Context::default(), Arc::new(AtomicBool::new(false)));
    let seen = arrived.clone();
    load_ctx.set_request_repaint_callback(move |_| seen.store(true, Ordering::SeqCst));
    let ctx_before = w.app.ctx.replace(load_ctx);
    w.app.open_vault_in_background(&other, After::Nothing);
    w.app.ctx = ctx_before;
    assert!(w.app.vault_load.is_loading(), "nothing waits: the load starts at once");
    // an update of the old vault, which the old vault's lock keeps from running
    w.quiet_edit("Adressbuch/Team A.md", swapped);
    let hold = w.app.sync.tree.try_hold().expect("the lock is free");
    let ctx = egui::Context::default();
    w.app.groups_tick(&ctx);
    assert!(w.app.history.groups.job.is_some());
    crate::ui_test_support::poll_until("the other vault has been read", || arrived.load(Ordering::SeqCst));
    w.app.vault_load_tick(&ctx);
    // break: in `vault_load_tick` take out the test of `groups_pending`
    assert_eq!(root_of(&w), a, "the loaded vault waits");
    assert!(w.app.vault_load.is_loading());
    drop(hold);
    frames_until(&mut w, "the other vault is open", |app| is_open(app, &other));
    assert_marked(&w);
}

// spec: PPL-057, CHAT-581
#[test]
fn ppl_057_an_update_that_the_save_of_an_open_group_note_makes_when_the_other_vault_has_arrived_is_finished_first() {
    let mut w = W::new("arrived");
    let (a, other) = (root_of(&w), other_vault("arrived"));
    w.app.open_vault_in_background(&other, After::Nothing);
    assert!(w.app.vault_load.is_loading(), "nothing waits: the load starts at once");
    // the group note is changed in its buffer while the other vault is read: the save before the switch makes the batch
    w.dirty_edit(Path::new("Adressbuch/Team A.md"), swapped);
    let ctx = egui::Context::default();
    crate::ui_test_support::poll_until("the other vault has arrived", || {
        w.app.vault_load_tick(&ctx);
        w.app.history.groups.running() || is_open(&w.app, &other)
    });
    // break: in `arrival_waits_for_text` (vault_load.rs) answer `false` after the buffers were saved
    assert_eq!(root_of(&w), a, "the loaded vault waits for the update");
    assert!(w.app.vault_load.is_loading());
    frames_until(&mut w, "the other vault is open", |app| is_open(app, &other));
    assert_marked(&w);
}

// spec: PPL-046, PPL-057
#[test]
fn ppl_046_an_open_note_gets_its_markers_in_the_same_flush_that_saves_the_group_note() {
    let mut w = W::new("flush");
    w.app.open(Path::new("Meeting.md"), false);
    w.hl.frames(&mut w.app, 2);
    w.app.tree_wait = Duration::from_millis(50);
    w.dirty_edit(Path::new("Adressbuch/Team A.md"), swapped);
    // the flush holds the tree lock, which is not re-entrant: the update of the open note must not ask for it again
    let _ = w.app.flush_all();
    // break: in `groups_edit_buffer` change the buffer with `self.change_note(..)` again (it waits for the lock it is under and changes nothing)
    let buffer = w.buffer("Meeting.md");
    assert!(buffer.contains(&w.removed("Ben")) && buffer.contains(&w.added("Cara")), "{buffer}");
    assert_eq!(w.read("Meeting.md"), buffer, "saved in the same flush");
    assert!(w.app.dirty_buffers().is_empty(), "{:?}", w.app.dirty_buffers());
    assert!(!toasted(&w.app, "still changing files"), "{:?}", w.app.toasts);
}
