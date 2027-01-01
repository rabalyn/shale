//! The lock on the files of one vault (SYNC-013, SYNC-145): one lock for each vault in this process, a guard that knows its vault
//! and counts the moves (renames, moves into another folder, trash and restore) that were made while it is held.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

/// The lock on the vault's working tree. The sync holds it while git changes files; the window
/// holds it while it writes notes, so a save never lands inside a merge (SYNC-013). The guard
/// owns its handle, so a window function can keep it across `&mut self` calls.
///
/// A lock belongs to one vault ([`TreeLock::for_vault`]) or to none ([`TreeLock::no_vault`]); a clone is the same lock.
#[derive(Clone)]
pub struct TreeLock(Arc<Shared>);

/// What the clones of one [`TreeLock`] share.
struct Shared {
    state: Mutex<TreeState>,
    freed: Condvar,
    scope: Scope,
    /// How many renames, moves, trashings and restores were made under this lock (SYNC-145).
    moves: AtomicU64,
    /// How often a holder let the lock go whose hold may have changed files (DATA-040): every hold but those marked [`TreeGuard::own_save`].
    changes: AtomicU64,
    /// What a test does at the two ends of a reading ([`crate::one_state`]).
    #[cfg(test)]
    read_hook: Mutex<Option<ReadHook>>,
    /// How long a reader waits for the files in a test.
    #[cfg(test)]
    reader_wait: Mutex<Option<Duration>>,
    /// How often a caller had to wait in [`TreeLock::hold_for`] because the lock was held (the tests of the window count its waits).
    #[cfg(test)]
    waits: AtomicU64,
    /// The threads of those waits, one entry for each.
    #[cfg(test)]
    waiters: Mutex<Vec<std::thread::ThreadId>>,
    /// How often the lock was taken (the tests count the holds of one action).
    #[cfg(test)]
    takes: AtomicU64,
}

/// The two ends of a reading of the vault, for the hook of a test.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reading {
    /// The proof is noted, nothing is read yet.
    Begins,
    /// Everything is read, the proof is not yet checked.
    Ends,
}

#[cfg(test)]
type ReadHook = Box<dyn FnMut(Reading) + Send>;

/// Which files a lock stands for.
enum Scope {
    /// The vault with this root, in the stored form of the path (`known_vaults::canonical`).
    Vault(PathBuf),
    /// No vault is open: the guard covers no path.
    Nowhere,
    /// Tests that make a lock without a vault: it covers every root.
    #[cfg(test)]
    Any,
}

/// What the mutex of a [`TreeLock`] guards: whether the tree is held, and the call that a waiter left to be told when it is let go.
#[derive(Default)]
struct TreeState {
    held: bool,
    wake: Option<Box<dyn FnOnce() + Send>>,
}

/// How long a job waits for the lock at a time before it looks at whether it is still wanted.
const HOLD_STEP: Duration = Duration::from_millis(250);

/// The locks of the vaults that are in use in this process; an entry lives as long as one clone of its lock does.
static LOCKS: Mutex<Vec<(PathBuf, Weak<Shared>)>> = Mutex::new(Vec::new());

/// Releases the lock when dropped, also when the holder panics.
pub struct TreeGuard(TreeLock, AtomicBool);

#[cfg(test)]
impl Default for TreeLock {
    /// A lock for a test that has no vault: it covers every root and is not in the list of the vaults.
    fn default() -> Self {
        TreeLock::make(Scope::Any)
    }
}

impl TreeLock {
    fn make(scope: Scope) -> TreeLock {
        TreeLock(Arc::new(Shared {
            state: Mutex::new(TreeState::default()),
            freed: Condvar::new(),
            scope,
            moves: AtomicU64::new(0),
            changes: AtomicU64::new(0),
            #[cfg(test)]
            read_hook: Mutex::new(None),
            #[cfg(test)]
            reader_wait: Mutex::new(None),
            #[cfg(test)]
            waits: AtomicU64::new(0),
            #[cfg(test)]
            waiters: Mutex::new(Vec::new()),
            #[cfg(test)]
            takes: AtomicU64::new(0),
        }))
    }

    /// The lock of the vault in `root` in this process (SYNC-145): the same lock for the same root while one clone of it lives, whoever asks. `root` is the
    /// stored form of the path (`known_vaults::canonical`, what the window opened the vault with) and is compared as it is, component by component, with
    /// no look at the disk. A caller that has a typed path (the command line, another vault) works it out first.
    pub fn for_vault(root: &Path) -> TreeLock {
        let mut list = LOCKS.lock().unwrap_or_else(PoisonError::into_inner);
        list.retain(|(_, weak)| weak.strong_count() > 0);
        if let Some(shared) = list.iter().find(|(r, _)| r.as_path() == root).and_then(|(_, weak)| weak.upgrade()) {
            return TreeLock(shared);
        }
        let lock = TreeLock::make(Scope::Vault(root.to_path_buf()));
        list.push((root.to_path_buf(), Arc::downgrade(&lock.0)));
        lock
    }

    /// A lock that belongs to no vault, for the time before a vault is open: it is free, and its guard covers nothing ([`TreeGuard::covers`] refuses).
    pub fn no_vault() -> TreeLock {
        TreeLock::make(Scope::Nowhere)
    }

    /// The lock of a window or a service that has no vault yet: [`TreeLock::no_vault`].
    #[cfg(not(test))]
    pub fn unbound() -> TreeLock {
        TreeLock::no_vault()
    }

    /// The lock of a window or a service that has no vault yet. In a test it covers every root, so that a test that makes a window or a service and
    /// opens no vault keeps working; a test of the time before a vault is open uses [`TreeLock::no_vault`].
    #[cfg(test)]
    pub fn unbound() -> TreeLock {
        TreeLock::default()
    }

    /// How many moves were made under this lock so far (SYNC-145). A writer that worked a path out before it had the lock notes this, and compares it
    /// with [`TreeGuard::moves`] once it has the lock.
    pub fn moves(&self) -> u64 {
        self.0.moves.load(Ordering::SeqCst)
    }

    /// How often a call of [`TreeLock::hold_for`] found the lock held and had to wait.
    #[cfg(test)]
    pub(crate) fn waits(&self) -> u64 {
        self.0.waits.load(Ordering::SeqCst)
    }

    /// [`TreeLock::waits`] of the calling thread only: a test of the window asks whether the window waited, while a job of the window may well wait.
    #[cfg(test)]
    pub(crate) fn waits_here(&self) -> usize {
        let here = std::thread::current().id();
        self.0.waiters.lock().unwrap_or_else(PoisonError::into_inner).iter().filter(|t| **t == here).count()
    }

    /// How often the lock was taken so far.
    #[cfg(test)]
    pub(crate) fn takes(&self) -> u64 {
        self.0.takes.load(Ordering::SeqCst)
    }

    /// The lock is taken: `state` says so, and the guard is made.
    fn grant(&self, state: &mut TreeState) -> TreeGuard {
        state.held = true;
        #[cfg(test)]
        self.0.takes.fetch_add(1, Ordering::SeqCst);
        TreeGuard(self.clone(), AtomicBool::new(false))
    }

    /// How often a holder that may have changed files let the lock go (DATA-040). A reader notes it, reads without the lock and compares.
    pub fn changes(&self) -> u64 {
        self.0.changes.load(Ordering::SeqCst)
    }

    #[cfg(test)]
    pub(crate) fn on_reading(&self, hook: impl FnMut(Reading) + Send + 'static) {
        *self.0.read_hook.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(hook));
    }

    #[cfg(test)]
    pub(crate) fn reading(&self, at: Reading) {
        // taken out while it runs: the hook takes the lock itself
        let taken = self.0.read_hook.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(mut hook) = taken {
            hook(at);
            self.0.read_hook.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert(hook);
        }
    }

    #[cfg(test)]
    pub(crate) fn set_reader_wait(&self, wait: Duration) {
        *self.0.reader_wait.lock().unwrap_or_else(PoisonError::into_inner) = Some(wait);
    }

    #[cfg(test)]
    pub(crate) fn reader_wait(&self) -> Option<Duration> {
        *self.0.reader_wait.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(test)]
    fn count_wait(&self, held: bool) {
        if held {
            self.0.waits.fetch_add(1, Ordering::SeqCst);
            self.0.waiters.lock().unwrap_or_else(PoisonError::into_inner).push(std::thread::current().id());
        }
    }

    /// Whether this lock is the one of the vault in `root` (the same form of the path as in [`TreeLock::for_vault`]): a service that is handed a lock
    /// before its vault is bound keeps what it has to write until the lock is the right one.
    pub fn is_for(&self, root: &Path) -> bool {
        match &self.0.scope {
            Scope::Vault(own) => own.as_path() == root,
            Scope::Nowhere => false,
            #[cfg(test)]
            Scope::Any => true,
        }
    }

    fn state(&self) -> MutexGuard<'_, TreeState> {
        // the state is only ever flipped or replaced whole, so a poisoned mutex still holds a true answer
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The lock if it is free right now (the window never blocks on it).
    pub fn try_hold(&self) -> Option<TreeGuard> {
        let mut state = self.state();
        if state.held {
            return None;
        }
        Some(self.grant(&mut state))
    }

    /// [`TreeLock::try_hold`] for the vault in `root`: none also while this is not the lock of that vault (the caller keeps what it has to write, SYNC-145).
    pub fn try_hold_for(&self, root: &Path) -> Option<TreeGuard> {
        if !self.is_for(root) {
            return None;
        }
        self.try_hold()
    }

    /// The lock if it is free right now; if not, `wake` is kept (a later one replaces it) and called once, by the thread that
    /// lets the lock go, with the mutex free again (#1364). Taking the lock and keeping `wake` happen under one lock of the
    /// mutex, so a release between the check and the keeping is never missed: the lock is then simply taken.
    pub fn try_hold_or_wake(&self, wake: impl FnOnce() + Send + 'static) -> Option<TreeGuard> {
        let mut state = self.state();
        if state.held {
            state.wake = Some(Box::new(wake));
            return None;
        }
        Some(self.grant(&mut state))
    }

    /// Whether somebody has the lock right now: for work that can wait for a better time. It says nothing about the next moment, so what
    /// changes files still takes the lock.
    pub fn is_held(&self) -> bool {
        self.state().held
    }

    /// Whether the next release calls a wake that was kept.
    #[cfg(test)]
    pub(crate) fn wakes_on_release(&self) -> bool {
        self.state().wake.is_some()
    }

    /// Wait for the lock for at most `limit`.
    pub fn hold_for(&self, limit: Duration) -> Option<TreeGuard> {
        self.hold_for_until(limit, || false)
    }

    /// Wait for the lock for at most `limit`, and stop waiting at once when `give_up` says so (the system asked the program to end, DATA-038): the
    /// window's thread must not sit in a wait of half a minute while the work of the end is due. `give_up` is looked at every 50 ms of the wait and
    /// never when the lock is free.
    pub fn hold_for_until(&self, limit: Duration, give_up: impl Fn() -> bool) -> Option<TreeGuard> {
        const LOOK: Duration = Duration::from_millis(50);
        let end = Instant::now() + limit;
        let mut state = self.state();
        #[cfg(test)]
        self.count_wait(state.held);
        while state.held {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() || give_up() {
                return None;
            }
            state = self.0.freed.wait_timeout(state, left.min(LOOK)).unwrap_or_else(PoisonError::into_inner).0;
        }
        Some(self.grant(&mut state))
    }

    /// The lock for a background job, waited for in steps of a quarter of a second: none as soon as `stop` says that the job is not wanted any more (the vault
    /// was left), so a job never keeps a vault that was closed waiting on a held lock (SYNC-146).
    pub fn hold_in_steps(&self, stop: &AtomicBool) -> Option<TreeGuard> {
        loop {
            if stop.load(Ordering::SeqCst) {
                return None;
            }
            if let Some(guard) = self.hold_for(HOLD_STEP) {
                return Some(guard);
            }
        }
    }

    /// Wait as long as it takes (the sync job, which has no window to keep alive).
    pub fn hold(&self) -> TreeGuard {
        loop {
            if let Some(g) = self.hold_for(Duration::from_secs(3600)) {
                return g;
            }
        }
    }
}

impl TreeGuard {
    /// A guard for a test's own set-up writes: of a lock of its own, which covers every root. Only a test has it, so it is no way around the lock.
    #[cfg(test)]
    pub(crate) fn test() -> TreeGuard {
        TreeLock::default().hold()
    }

    /// [`TreeGuard::test`] for a test's implementation of a trait that hands out a reference.
    #[cfg(test)]
    pub(crate) fn shared_test() -> &'static TreeGuard {
        static GUARD: std::sync::OnceLock<TreeGuard> = std::sync::OnceLock::new();
        GUARD.get_or_init(TreeGuard::test)
    }

    /// Whether this guard is the one of the vault in `root` (the stored form of its path): an error in plain words when it is not, so a function
    /// that writes in `root` and was given the guard of another vault, or of none, writes nothing (SYNC-145). Never a panic.
    pub fn covers(&self, root: &Path) -> io::Result<()> {
        if self.0.is_for(root) {
            // the folder of the vault must still be there: a write must not make it again (DATA-050)
            return match self.0 .0.scope {
                Scope::Vault(_) => crate::vault::place::check(root),
                _ => Ok(()),
            };
        }
        Err(io::Error::other(format!("Nothing was written: the files in {} are not the ones this lock is held for.", root.display())))
    }

    /// How many moves were made under this lock so far; the count to compare with the one noted before the lock was taken.
    pub fn moves(&self) -> u64 {
        self.0.moves()
    }

    /// This hold only writes the person's own open texts, each file whole: a reader that reads meanwhile keeps what it read (DATA-040).
    pub fn own_save(&self) {
        self.1.store(true, Ordering::SeqCst);
    }

    /// Say that a rename, a move, a trashing or a restore worked: a path that was worked out before is not to be trusted any more (SYNC-145).
    pub fn moved(&self) {
        self.0 .0.moves.fetch_add(1, Ordering::SeqCst);
    }
}

impl Drop for TreeGuard {
    fn drop(&mut self) {
        let wake = {
            let mut state = self.0.state();
            // before the lock is free, so that the next holder sees it
            if !self.1.load(Ordering::SeqCst) {
                self.0 .0.changes.fetch_add(1, Ordering::SeqCst);
            }
            state.held = false;
            state.wake.take()
        };
        self.0 .0.freed.notify_all();
        // with the mutex free: the call may take the lock itself
        if let Some(wake) = wake {
            wake();
        }
    }
}
