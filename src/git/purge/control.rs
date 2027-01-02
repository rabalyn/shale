//! What a run of the purge looks at between its steps (CHAT-573): the request to stop it, and, in tests, the named points at which a test may act or stop the run as if the
//! program had ended there.
//!
//! The whole run is made on the thread of its job, so both are kept per thread: the job's [`Cancel`] is set for the time of the run ([`watch`]) and looked at between chunks of
//! blobs and between commits ([`check_cancel`]); from the recovery note on it is not looked at any more ([`unwatch`]).

use crate::busy::Cancel;
use std::cell::RefCell;

/// The error of a run that was stopped on request: nothing was changed.
pub(super) const STOPPED: &str = "the purge was stopped on request";

/// The error of a run for a set that was asked about, when the set it finds is another one (CHAT-576): nothing was changed, and the person is asked about the new set.
pub(super) const DIFFERS: &str = "the set that was asked about is not the one that is there now";

thread_local!(static CANCEL: RefCell<Option<Cancel>> = const { RefCell::new(None) });

/// The request to stop is looked at on this thread until the value is dropped or [`unwatch`] is called.
pub(super) struct Watch;

pub(super) fn watch(cancel: &Cancel) -> Watch {
    CANCEL.with(|c| *c.borrow_mut() = Some(cancel.clone()));
    Watch
}

impl Drop for Watch {
    fn drop(&mut self) {
        unwatch();
    }
}

/// From here on the run cannot be stopped (the recovery note is written).
pub(super) fn unwatch() {
    CANCEL.with(|c| *c.borrow_mut() = None);
}

/// `Err(STOPPED)` when the job was asked to stop and may still be.
pub(super) fn check_cancel() -> Result<(), String> {
    if CANCEL.with(|c| c.borrow().as_ref().is_some_and(Cancel::is_cancelled)) {
        Err(STOPPED.into())
    } else {
        Ok(())
    }
}

/// The steps of a local run that a test can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Point {
    /// the list of the blocks is made, the search has not looked at the refs yet
    Listed,
    /// the search of the history is done, nothing is built yet
    Searched,
    /// the new objects are built and the temporary refs point at them, the lock is not taken yet
    Built,
    /// the lock is held and everything is checked, the note is not written yet
    Locked,
    /// the recovery note is on the disk, no ref has moved
    NoteWritten,
    /// the refs have moved
    Moved,
    /// the index, the reflogs and the left-overs are done, the lock is still held
    Cleaned,
    /// the lock is let go, the repository is not collected yet (what is written now is newer than the cut time)
    Released,
    /// the repository was collected
    Collected,
    /// the old blobs were looked for
    Checked,
    /// the last look is done, the temporary refs and the note are still there
    Looked,
    /// a synced purge: the push went through, nothing is finished yet
    Pushed,
    /// the times of the files of the blobs are read and no other git was at work, git is not asked yet what nothing names (CHAT-590)
    Timed,
    /// git said which blobs nothing in the repository names, none of them is removed yet (CHAT-590)
    Unnamed,
}

/// Tests: the error that makes a run end as if the program had died there (nothing is cleaned up).
#[cfg(test)]
pub(crate) const CRASH: &str = "the test's crash";

#[cfg(test)]
type Hook = Box<dyn FnMut(Point) -> Result<(), String>>;

#[cfg(test)]
thread_local!(static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) });

/// Tests: `f` is called at every named point of a run on this thread, until the guard is dropped; an `Err` ends the run there.
#[cfg(test)]
pub(crate) fn on_point(f: impl FnMut(Point) -> Result<(), String> + 'static) -> HookGuard {
    HOOK.with(|h| *h.borrow_mut() = Some(Box::new(f)));
    HookGuard
}

#[cfg(test)]
pub(crate) struct HookGuard;

#[cfg(test)]
impl Drop for HookGuard {
    fn drop(&mut self) {
        HOOK.with(|h| *h.borrow_mut() = None);
    }
}

/// A named point of a run: in a test the hook may act (take the lock, write a file, stop the run).
#[cfg(test)]
pub(super) fn at(point: Point) -> Result<(), String> {
    // taken out while it runs, so that it may start a run of its own
    let Some(mut hook) = HOOK.with(|h| h.borrow_mut().take()) else { return Ok(()) };
    let r = hook(point);
    HOOK.with(|h| {
        let mut slot = h.borrow_mut();
        if slot.is_none() {
            *slot = Some(hook);
        }
    });
    r
}

#[cfg(not(test))]
pub(super) fn at(_point: Point) -> Result<(), String> {
    Ok(())
}

/// Did the test's hook end the run?
pub(super) fn crashed(e: &str) -> bool {
    #[cfg(test)]
    {
        e == CRASH
    }
    #[cfg(not(test))]
    {
        let _ = e;
        false
    }
}
