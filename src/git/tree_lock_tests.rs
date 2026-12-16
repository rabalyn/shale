//! The lock on the vault's tree tells a waiter when it is let go (SYNC-013, PERF-027, #1364).

use super::TreeLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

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
