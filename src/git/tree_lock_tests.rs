//! The lock on the vault's tree tells a waiter when it is let go (SYNC-013, PERF-027, #1364).

use super::TreeLock;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn counter() -> (Arc<AtomicUsize>, impl FnOnce() + Send + 'static) {
    let n = Arc::new(AtomicUsize::new(0));
    let count = n.clone();
    (n, move || {
        count.fetch_add(1, Ordering::SeqCst);
    })
}

// spec: PERF-027, SYNC-013
#[test]
fn perf_027_a_wake_kept_while_the_tree_is_held_runs_once_when_it_is_let_go() {
    let lock = TreeLock::default();
    let held = lock.try_hold().unwrap();
    let (n, wake) = counter();
    assert!(lock.try_hold_or_wake(wake).is_none(), "held: nothing is taken");
    assert_eq!(n.load(Ordering::SeqCst), 0, "not called while held");
    drop(held);
    assert_eq!(n.load(Ordering::SeqCst), 1, "called by the release");
    drop(lock.try_hold().unwrap());
    assert_eq!(n.load(Ordering::SeqCst), 1, "once: the next release says nothing");
}

// spec: PERF-027, SYNC-013
#[test]
fn perf_027_a_release_before_the_asking_is_never_lost_the_tree_is_taken() {
    let lock = TreeLock::default();
    drop(lock.try_hold().unwrap());
    let (n, wake) = counter();
    let guard = lock.try_hold_or_wake(wake);
    assert!(guard.is_some(), "free: taken, and nothing is kept to be called");
    drop(guard);
    assert_eq!(n.load(Ordering::SeqCst), 0);
}

// spec: PERF-027, SYNC-013
#[test]
fn perf_027_a_later_wake_replaces_the_earlier_one() {
    let lock = TreeLock::default();
    let held = lock.try_hold().unwrap();
    let ((first, a), (second, b)) = (counter(), counter());
    assert!(lock.try_hold_or_wake(a).is_none() && lock.try_hold_or_wake(b).is_none());
    drop(held);
    assert_eq!((first.load(Ordering::SeqCst), second.load(Ordering::SeqCst)), (0, 1));
}

// spec: PERF-027, SYNC-013
#[test]
fn perf_027_the_wake_runs_after_a_panic_of_the_holder() {
    let lock = TreeLock::default();
    let (n, wake) = counter();
    let inner = lock.clone();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _held = inner.try_hold().unwrap();
        assert!(inner.try_hold_or_wake(wake).is_none());
        panic!("the holder panics");
    }));
    assert!(result.is_err());
    assert_eq!(n.load(Ordering::SeqCst), 1, "the guard is dropped while the stack unwinds, and tells");
    assert!(lock.try_hold().is_some(), "and the tree is free");
}

// spec: PERF-027, SYNC-013
#[test]
fn perf_027_the_wake_runs_with_the_mutex_free_so_it_can_take_the_tree() {
    let lock = TreeLock::default();
    let held = lock.try_hold().unwrap();
    let (took, inner) = (Arc::new(AtomicUsize::new(0)), lock.clone());
    let seen = took.clone();
    assert!(lock
        .try_hold_or_wake(move || {
            if inner.try_hold().is_some() {
                seen.fetch_add(1, Ordering::SeqCst);
            }
        })
        .is_none());
    drop(held);
    assert_eq!(took.load(Ordering::SeqCst), 1, "no deadlock, and the lock was free for the call");
}

// spec: PERF-027, SYNC-013
#[test]
fn perf_027_a_release_by_another_thread_wakes_the_waiter() {
    let lock = TreeLock::default();
    let (held_tx, held_rx) = std::sync::mpsc::channel();
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
    let other = lock.clone();
    let holder = std::thread::spawn(move || {
        let _held = other.try_hold().unwrap();
        held_tx.send(()).unwrap();
        go_rx.recv().ok();
    });
    held_rx.recv().unwrap();
    let (n, wake) = counter();
    assert!(lock.try_hold_or_wake(wake).is_none());
    go_tx.send(()).unwrap();
    holder.join().unwrap();
    assert_eq!(n.load(Ordering::SeqCst), 1);
}

// spec: SYNC-145
#[test]
fn sync_145_the_same_root_gives_the_same_lock_two_roots_two_and_an_entry_goes_when_its_last_clone_does() {
    let (a, b) = (test_dir::TestDir::new("sync-145-a"), test_dir::TestDir::new("sync-145-b"));
    let first = TreeLock::for_vault(&a);
    first.try_hold().unwrap().moved();
    // the same root, asked by somebody else: the same lock (its count of moves is shared)
    assert_eq!(TreeLock::for_vault(&a).moves(), 1, "the same lock");
    let held = first.try_hold().unwrap();
    assert!(TreeLock::for_vault(&a).try_hold().is_none(), "held for one is held for the other");
    assert!(TreeLock::for_vault(&b).try_hold().is_some(), "another root has a lock of its own");
    drop(held);
    // the last clone is gone: the entry is dropped, and the next one starts again
    drop(first);
    // the break: in `for_vault` look up the entry without `weak.strong_count() > 0` and keep a strong `Arc` in the list
    assert_eq!(TreeLock::for_vault(&a).moves(), 0, "a new lock");
}

// spec: SYNC-145
#[test]
fn sync_145_a_job_of_a_vault_that_was_closed_and_opened_again_meets_the_same_lock() {
    let root = test_dir::TestDir::new("sync-145-reopen");
    let window = TreeLock::for_vault(&root);
    let job = window.try_hold().unwrap();
    // the window closes the vault and opens it again while the job still holds: the new lock is the job's
    drop(window);
    let again = TreeLock::for_vault(&root);
    // the break: let `for_vault` make a new lock each time
    assert!(again.try_hold().is_none(), "the job still holds it");
    drop(job);
    assert!(again.try_hold().is_some());
}

// spec: SYNC-145
#[test]
fn sync_145_a_guard_covers_its_own_vault_only_and_the_lock_of_no_vault_covers_nothing() {
    let (a, b) = (test_dir::TestDir::new("sync-145-covers-a"), test_dir::TestDir::new("sync-145-covers-b"));
    let guard = TreeLock::for_vault(&a).try_hold().unwrap();
    assert!(guard.covers(&a).is_ok());
    // the break: let `covers` answer Ok for every root
    let err = guard.covers(&b).unwrap_err();
    assert!(err.to_string().contains("Nothing was written"), "{err}");
    let none = TreeLock::no_vault().try_hold().unwrap();
    assert!(none.covers(&a).is_err() && none.covers(Path::new("")).is_err());
    assert!(!TreeLock::no_vault().is_for(&a));
    assert!(TreeLock::for_vault(&a).try_hold_for(&b).is_none(), "the lock of another vault is not taken for this one");
    assert!(TreeLock::for_vault(&b).try_hold_for(&b).is_some());
}

// spec: SYNC-145
#[test]
fn sync_145_the_moves_are_counted_by_the_lock_and_seen_through_the_guard() {
    let root = test_dir::TestDir::new("sync-145-moves");
    let lock = TreeLock::for_vault(&root);
    let noted = lock.moves();
    let guard = lock.try_hold().unwrap();
    assert_eq!(guard.moves(), noted);
    // the break: take the `fetch_add` out of `moved`
    guard.moved();
    guard.moved();
    assert_eq!(guard.moves(), noted + 2);
    assert_eq!(lock.moves(), noted + 2, "a writer that noted the count before it had the lock sees that it differs");
}

// spec: SYNC-145
#[test]
fn sync_145_the_waits_of_a_caller_are_counted_and_a_free_lock_is_no_wait() {
    let lock = TreeLock::default();
    drop(lock.hold_for(Duration::from_secs(5)).unwrap());
    assert_eq!(lock.waits(), 0, "free: no wait");
    let held = lock.try_hold().unwrap();
    // the break: take the call of `count_wait` out of `hold_for`
    assert!(lock.hold_for(Duration::ZERO).is_none());
    assert_eq!(lock.waits(), 1);
    drop(held);
}
