//! The background work of the helper (FRG-102, FRG-105, FRG-106): refreshes of stale entries and the prefetch that runs ahead of the person. At most 4 jobs run at once
//! (the host answers 8 requests at once and the foreground needs room); a job names the key it works for, a key is queued or running once, and the jobs of keys that are not
//! on screen any more are dropped before they start. In tests the executor is manual: jobs wait in the queue until the test runs them, so a test counts requests and never
//! races (DEV-130).

use std::collections::{HashSet, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The most jobs that run at once (FRG-105).
pub const MAX_IN_FLIGHT: usize = 4;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Job {
    key: String,
    run: Box<dyn FnOnce() + Send>,
}

#[derive(Default)]
struct State {
    queue: VecDeque<Job>,
    /// The keys that are queued or running.
    known: HashSet<String>,
    running: usize,
}

struct Inner {
    state: Mutex<State>,
    done: Condvar,
    limit: usize,
    threads: bool,
}

/// The queue of background jobs.
#[derive(Clone)]
pub struct Exec {
    inner: Arc<Inner>,
}

fn run_job(inner: &Inner, job: Job) {
    // a job that panics must not leave its key known for ever
    let _ = catch_unwind(AssertUnwindSafe(job.run));
    lock(&inner.state).known.remove(&job.key);
}

fn worker(inner: &Inner) {
    loop {
        let job = {
            let mut state = lock(&inner.state);
            match state.queue.pop_front() {
                Some(job) => job,
                None => {
                    state.running -= 1;
                    inner.done.notify_all();
                    return;
                }
            }
        };
        run_job(inner, job);
    }
}

impl Exec {
    /// Jobs run on threads of their own, at most `limit` at once.
    pub fn threads(limit: usize) -> Exec {
        Exec { inner: Arc::new(Inner { state: Mutex::new(State::default()), done: Condvar::new(), limit: limit.max(1), threads: true }) }
    }

    /// Jobs wait until [`Exec::run_pending`] runs them (tests).
    pub fn manual() -> Exec {
        Exec { inner: Arc::new(Inner { state: Mutex::new(State::default()), done: Condvar::new(), limit: 1, threads: false }) }
    }

    /// Queues a job for `key`; nothing is queued when the key is queued or running already. Whether it was queued.
    pub fn submit(&self, key: String, run: impl FnOnce() + Send + 'static) -> bool {
        let mut state = lock(&self.inner.state);
        if !state.known.insert(key.clone()) {
            return false;
        }
        state.queue.push_back(Job { key, run: Box::new(run) });
        if self.inner.threads && state.running < self.inner.limit {
            state.running += 1;
            drop(state);
            let inner = Arc::clone(&self.inner);
            if std::thread::Builder::new().name("forge-background".into()).spawn(move || worker(&inner)).is_err() {
                lock(&self.inner.state).running -= 1;
            }
        }
        true
    }

    /// Drops the queued jobs whose key `keep` refuses (FRG-106); the jobs that run are not stopped. How many were dropped.
    pub fn cancel_where(&self, keep: impl Fn(&str) -> bool) -> usize {
        let mut state = lock(&self.inner.state);
        let before = state.queue.len();
        let (kept, dropped): (VecDeque<Job>, VecDeque<Job>) = std::mem::take(&mut state.queue).into_iter().partition(|j| keep(&j.key));
        state.queue = kept;
        for job in &dropped {
            state.known.remove(&job.key);
        }
        before - state.queue.len()
    }

    /// Runs the queued jobs on this thread, those they queue too, until none is left (a manual executor); how many ran.
    pub fn run_pending(&self) -> usize {
        let mut ran = 0;
        loop {
            let job = lock(&self.inner.state).queue.pop_front();
            let Some(job) = job else { return ran };
            run_job(&self.inner, job);
            ran += 1;
        }
    }

    /// How many jobs are queued or running.
    pub fn pending(&self) -> usize {
        lock(&self.inner.state).known.len()
    }

    /// Waits until no job is queued or running, at most `guard` (a hang guard, never a timing). Whether it is idle.
    pub fn wait_idle(&self, guard: Duration) -> bool {
        let end = Instant::now() + guard;
        let mut state = lock(&self.inner.state);
        while !(state.queue.is_empty() && state.running == 0) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            state = self.inner.done.wait_timeout(state, left).map(|(s, _)| s).unwrap_or_else(|e| e.into_inner().0);
        }
        true
    }
}

#[cfg(test)]
#[path = "exec_tests.rs"]
mod tests;
