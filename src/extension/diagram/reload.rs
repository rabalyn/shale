//! When an open diagram must be opened again (#1438, EXT-364, EXT-360): the file of a diagram that is open changed on disk (another program saved it, a sync brought a new version),
//! and the tab says what to do. The decision is a pure function of two fingerprints of the file, the one the diagram was opened with and the one it has now, as the vault's
//! [`FileStamp`] makes them (modification time, size, and the inode and change time on Unix or the file index on Windows), so a change inside one tick of the clock is seen too (DATA-002).
//! Phase 2 is view only: there are no unsaved edits to lose, so a changed file is simply opened again ([`Session::reopen`](super::Session::reopen)).

use crate::vault::FileStamp;

/// What to do with an open diagram after a look at its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reload {
    /// The file is as it was opened: nothing to do.
    Keep,
    /// The file changed: read it again and open the diagram again.
    Reopen,
    /// The file cannot be looked at now (it is gone or cannot be read): keep what is open, do not open again, and let the tab say so.
    Gone,
}

/// The decision from the fingerprint the diagram was opened with (`opened`; none when it could not be taken then) and the one the file has now (`now`).
pub fn decide(opened: Option<&FileStamp>, now: Option<&FileStamp>) -> Reload {
    match (opened, now) {
        (_, None) => Reload::Gone,
        (Some(then), Some(now)) if then == now => Reload::Keep,
        _ => Reload::Reopen,
    }
}
