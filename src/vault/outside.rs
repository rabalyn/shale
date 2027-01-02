//! Versions of files that another program, or a sync, wrote and that Shale has not kept yet (DATA-047, #1875). A path is marked when a
//! buffer takes such a version; the next checked save that replaces the file keeps the bytes on disk first. The marks are a set of paths
//! and are sticky: what Shale itself writes in between does not remove one, and neither does the
//! trash, from which the file may come back. The undo history of a note keeps its mark over a restart. Nothing here reads a file or knows a view, a history or a
//! message: who marks and who tells is the window's business.

use super::Stamp;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[cfg(test)]
thread_local! {
    /// How often this test thread did the work of keeping a version, for the test that an ordinary save does none.
    pub(crate) static KEEP_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Default, Debug)]
struct State {
    marked: HashSet<PathBuf>,
    /// Kept versions that ended up in a conflict copy beside the file, as (file, copy), not told yet.
    copies: Vec<(PathBuf, PathBuf)>,
    /// What Shale wrote at a path while the folder went from under the write, so the buffer did not take it as saved (DATA-064). Kept for this run only.
    unsure: HashMap<PathBuf, Stamp>,
}

/// The marks of one vault. A clone shares them: the copy of the index that a move or trash job works on, and that the window takes over,
/// sees the marks made meanwhile.
#[derive(Clone, Default, Debug)]
pub struct OutsideVersions(Arc<Mutex<State>>);

impl OutsideVersions {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The file at `rel` holds a version Shale did not write.
    pub fn mark(&self, rel: &Path) {
        self.state().marked.insert(rel.to_path_buf());
    }

    /// A buffer of `rel` took a version of its file: the file is marked when that is another version than the buffer had.
    pub fn taken(&self, rel: &Path, was: Stamp, now: Stamp) {
        if was != now {
            self.mark(rel);
        }
    }

    pub fn is_marked(&self, rel: &Path) -> bool {
        self.state().marked.contains(rel)
    }

    /// A write of `rel` with the text `stamp` was made, but its buffer still counts it as unsaved.
    pub fn wrote_unsure(&self, rel: &Path, stamp: Stamp) {
        self.state().unsure.insert(rel.to_path_buf(), stamp);
    }

    /// Whether the text `stamp` at `rel` is such a write of Shale's own, which is no conflict.
    pub fn is_own_unsure(&self, rel: &Path, stamp: Stamp) -> bool {
        self.state().unsure.get(rel) == Some(&stamp)
    }

    /// A save of `rel` counted.
    pub fn settled(&self, rel: &Path) {
        self.state().unsure.remove(rel);
    }

    /// The version of `rel` is kept.
    pub fn kept(&self, rel: &Path) {
        self.state().marked.remove(rel);
    }

    /// Files were renamed or moved: `map` gives the new path of one that moved.
    pub fn moved(&self, map: impl Fn(&Path) -> Option<PathBuf>) {
        let mut state = self.state();
        state.marked = std::mem::take(&mut state.marked).into_iter().map(|p| map(&p).unwrap_or(p)).collect();
    }

    /// The version of `rel` was kept as `copy` beside it, which the person is to be told.
    pub fn told_later(&self, rel: &Path, copy: PathBuf) {
        self.state().copies.push((rel.to_path_buf(), copy));
    }

    /// The copies not told yet, as (file, copy).
    pub fn take_copies(&self) -> Vec<(PathBuf, PathBuf)> {
        std::mem::take(&mut self.state().copies)
    }
}
