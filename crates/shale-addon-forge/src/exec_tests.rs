// spec: FRG-105
//! The tests of the background executor (FRG-105, FRG-106): at most 4 jobs at once, a key once, queued jobs dropped for keys that are not on screen.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;

const GUARD: Duration = Duration::from_secs(60);

#[test]
fn frg_105_a_manual_executor_runs_its_jobs_when_told_and_a_key_is_queued_once() {
    let exec = Exec::manual();
    let ran = Arc::new(AtomicUsize::new(0));
    let job = |ran: &Arc<AtomicUsize>| {
        let ran = Arc::clone(ran);
        move || {
            ran.fetch_add(1, Ordering::SeqCst);
        }
    };
    assert!(exec.submit("a".into(), job(&ran)) && exec.submit("b".into(), job(&ran)));
    assert!(!exec.submit("a".into(), job(&ran)), "a key that is queued is not queued again");
    assert_eq!((exec.pending(), ran.load(Ordering::SeqCst)), (2, 0), "nothing runs by itself");
    assert_eq!(exec.run_pending(), 2);
    assert_eq!((exec.pending(), ran.load(Ordering::SeqCst)), (0, 2));
    assert!(exec.submit("a".into(), job(&ran)), "a key that ran can be queued again");
    // a job that queues another is run in the same go
    let inner = exec.clone();
    let inner_ran = Arc::clone(&ran);
    exec.submit("outer".into(), move || {
        inner.submit("inner".into(), move || {
            inner_ran.fetch_add(10, Ordering::SeqCst);
        });
    });
    assert_eq!(exec.run_pending(), 3);
    assert_eq!(ran.load(Ordering::SeqCst), 13);
}

#[test]
fn frg_106_the_queued_jobs_of_keys_that_are_not_kept_are_dropped_and_may_be_queued_again() {
    let exec = Exec::manual();
    let ran = Arc::new(AtomicUsize::new(0));
    for key in ["x/1", "x/2", "y/1", "y/2", "y/3"] {
        let ran = Arc::clone(&ran);
        exec.submit(key.into(), move || {
            ran.fetch_add(1, Ordering::SeqCst);
        });
    }
    assert_eq!(exec.cancel_where(|k| k.starts_with("x/")), 3);
    assert_eq!(exec.pending(), 2);
    assert_eq!(exec.run_pending(), 2);
    assert_eq!(ran.load(Ordering::SeqCst), 2);
    assert!(exec.submit("y/1".into(), || {}), "a dropped key is forgotten");
    assert_eq!(exec.cancel_where(|_| true), 0, "nothing to drop when everything is kept");
}

#[test]
fn frg_105_a_job_that_panics_does_not_leave_its_key_queued_for_ever() {
    let exec = Exec::manual();
    exec.submit("p".into(), || panic!("a job that fails"));
    assert_eq!(exec.run_pending(), 1);
    assert!(exec.submit("p".into(), || {}), "the key is free again");
    assert_eq!(exec.run_pending(), 1);
}

#[test]
fn frg_105_at_most_the_limit_of_jobs_run_at_once_on_threads_and_all_of_them_run() {
    let exec = Exec::threads(MAX_IN_FLIGHT);
    assert_eq!(MAX_IN_FLIGHT, 4);
    let (now, most, done) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    for i in 0..12 {
        let (now, most, done, gate) = (Arc::clone(&now), Arc::clone(&most), Arc::clone(&done), Arc::clone(&gate));
        exec.submit(format!("job{i}"), move || {
            let here = now.fetch_add(1, Ordering::SeqCst) + 1;
            most.fetch_max(here, Ordering::SeqCst);
            let (open, cv) = &*gate;
            let mut open_now = lock(open);
            while !*open_now {
                open_now = cv.wait_timeout(open_now, GUARD).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
            }
            drop(open_now);
            now.fetch_sub(1, Ordering::SeqCst);
            done.fetch_add(1, Ordering::SeqCst);
        });
    }
    // four are in the gate and the other eight wait their turn: poll until the four are there (a hang guard, not a timing)
    let end = Instant::now() + GUARD;
    while now.load(Ordering::SeqCst) < MAX_IN_FLIGHT && Instant::now() < end {
        std::thread::yield_now();
    }
    assert_eq!(now.load(Ordering::SeqCst), 4);
    assert_eq!(exec.pending(), 12);
    let (open, cv) = &*gate;
    *lock(open) = true;
    cv.notify_all();
    assert!(exec.wait_idle(GUARD));
    assert_eq!((done.load(Ordering::SeqCst), most.load(Ordering::SeqCst), exec.pending()), (12, 4, 0), "all ran, never more than four at once");
}

#[test]
fn frg_106_a_cancel_drops_the_queued_jobs_on_threads_and_not_the_one_that_runs() {
    let exec = Exec::threads(1);
    let (started, release) = (channel::<()>(), channel::<()>());
    let release_rx = Mutex::new(release.1);
    let ran = Arc::new(AtomicUsize::new(0));
    let first = started.0.clone();
    exec.submit("blocker".into(), move || {
        first.send(()).unwrap();
        let _ = lock(&release_rx).recv_timeout(GUARD);
    });
    started.1.recv_timeout(GUARD).unwrap();
    for key in ["keep/1", "drop/1", "drop/2"] {
        let ran = Arc::clone(&ran);
        exec.submit(key.into(), move || {
            ran.fetch_add(1, Ordering::SeqCst);
        });
    }
    assert_eq!(exec.cancel_where(|k| k.starts_with("keep/")), 2, "the running job is not stopped, the queued ones go");
    release.0.send(()).unwrap();
    assert!(exec.wait_idle(GUARD));
    assert_eq!(ran.load(Ordering::SeqCst), 1);
}
