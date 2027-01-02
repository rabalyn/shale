//! The window's lock of the vault's files belongs to the open vault (SYNC-145): a vault that is switched to has a lock of its own, and the same
//! vault opened again meets the lock of a job that still runs.

use super::*;

fn window_on(vault: &Path) -> ShaleApp {
    ShaleApp::build(Options { screenshot: None, vault: Some(vault.to_path_buf()), view: None, keys: None }, false)
}

// spec: SYNC-145
#[test]
fn sync_145_a_vault_that_is_switched_to_has_its_own_lock_and_the_same_vault_again_has_the_lock_of_a_running_job() {
    let (a, b) = (test_dir::TestDir::new("sync-145-win-a"), test_dir::TestDir::new("sync-145-win-b"));
    let mut app = window_on(&a);
    let job_of_a = app.sync.tree.clone();
    let held = job_of_a.try_hold().expect("the lock of a is free");
    // the job of the vault that is left keeps its lock, the new vault has its own and is not held up by it
    // the break: in `finish_open_vault` leave out the line that sets `sync.tree` (the window then keeps one lock for every vault)
    app.open_vault(&b);
    assert!(app.sync.tree.try_hold().is_some(), "b has a lock of its own");
    assert!(app.calendar.tree.try_hold().is_some(), "and the calendar's is the same one");
    // a again, while the job still runs: the same lock
    app.open_vault(&a);
    assert!(app.sync.tree.try_hold().is_none(), "the job of a holds the lock of a");
    drop(held);
    assert!(app.sync.tree.try_hold().is_some());
    assert_eq!(app.sync.tree.waits_here(), 0, "the window waited for nobody");
    // leaving a vault with nothing unsaved asks the lock of the vault that is left for nothing, whoever holds it (the clone is its lock)
    assert_eq!(job_of_a.waits_here(), 0, "the leave did not wait for the lock of the vault that was left");
}
