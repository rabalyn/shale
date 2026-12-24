//! The open notes that a move job leaves to the window (VAULT-072, #1429). A note that the window holds in a buffer is the window's: the job
//! never writes it, and the window changes its links in the buffer, with the text the buffer has then. The job says here where each link of a
//! note it left has to point.

use super::{apply_edits, moved_path, Vault};
use crate::markdown;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Where each link of one note has to point: how the note writes it, and the file it must reach.
pub(crate) type Wanted = BTreeMap<String, PathBuf>;

/// One move's claims, shared by the window and the job.
#[derive(Clone)]
pub(crate) struct Claims(Arc<Mutex<State>>);

struct State {
    from: PathBuf,
    to: PathBuf,
    is_dir: bool,
    /// the notes the window holds, by their paths before the move
    window: HashSet<PathBuf>,
    /// what the job left of those, by the same paths
    left: BTreeMap<PathBuf, Wanted>,
    /// the formula SVGs that got a new name: (where the move put it, its new name)
    renamed: HashMap<PathBuf, PathBuf>,
    /// the journal that is kept only for the notes that were left; the window removes it once it has saved them
    journal: Option<PathBuf>,
}

impl Claims {
    /// The claims of the move of `from` to `to` (`from` a folder when `is_dir`), with the notes the window holds.
    pub(crate) fn new(from: &Path, to: &Path, is_dir: bool, window: impl IntoIterator<Item = PathBuf>) -> Claims {
        Claims(Arc::new(Mutex::new(State { from: from.into(), to: to.into(), is_dir, window: window.into_iter().collect(), left: BTreeMap::new(), renamed: HashMap::new(), journal: None })))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the job may write the note that is at `now` after the move. When it may not, `wanted` is kept for the window.
    pub(crate) fn job_takes(&self, now: &Path, wanted: impl FnOnce() -> Wanted) -> bool {
        let mut s = self.state();
        let before = moved_path(now, &s.to, &s.from, s.is_dir).unwrap_or_else(|| now.to_path_buf());
        if !s.window.contains(&before) {
            return true;
        }
        s.left.entry(before).or_default().extend(wanted());
        false
    }

    /// Whether the job left a note to the window.
    pub(crate) fn any_left(&self) -> bool {
        !self.state().left.is_empty()
    }

    pub(crate) fn renamed(&self, from: &Path, to: &Path) {
        self.state().renamed.insert(from.into(), to.into());
    }

    /// Where the file at `before` is after the move.
    pub(crate) fn after(&self, before: &Path) -> PathBuf {
        let s = self.state();
        let moved = moved_path(before, &s.from, &s.to, s.is_dir).unwrap_or_else(|| before.to_path_buf());
        s.renamed.get(&moved).cloned().unwrap_or(moved)
    }

    /// The notes the window holds, by their paths before the move.
    pub(crate) fn window_notes(&self) -> Vec<PathBuf> {
        self.state().window.iter().cloned().collect()
    }

    pub(crate) fn keep_journal(&self, journal: PathBuf) {
        self.state().journal = Some(journal);
    }

    /// The journal that is there only for the notes left to the window.
    pub(crate) fn journal(&self) -> Option<PathBuf> {
        self.state().journal.clone()
    }

    /// What the job said of the note that was at `before`.
    fn said(&self, before: &Path) -> Wanted {
        self.state().left.get(before).cloned().unwrap_or_default()
    }
}

impl Vault {
    /// Where each link of `text`, the buffer of the note that is at `before`, has to point after the move. Asked of the index from before the
    /// move; what the job said of a link counts first, as the job may have read the folder again.
    pub(crate) fn links_of_open_note(&self, claims: &Claims, before: &Path, text: &str) -> Wanted {
        let said = claims.said(before);
        markdown::find_links(text)
            .iter()
            .filter_map(|l| {
                let written = markdown::written_target(text, l);
                let want = said.get(&written).cloned().or_else(|| self.resolve(&l.target, Some(before)).map(|r| claims.after(&r)))?;
                Some((written, want))
            })
            .collect()
    }

    /// `text`, the buffer of the note that is at `now`, with every link changed that would not reach the file `wanted` names for it (VAULT-016).
    /// None: nothing to change.
    pub(crate) fn rewritten_links(&self, now: &Path, text: &str, wanted: &Wanted) -> Option<String> {
        let links = markdown::find_links(text);
        let pairs = links.iter().filter_map(|l| Some((l, wanted.get(&markdown::written_target(text, l))?.as_path())));
        let edits = self.link_edits(now, text, pairs, None);
        let new = apply_edits(text, edits.into_iter().map(|(range, new, _)| (range, new)).collect());
        // a rewrite by the host is no edit of a part that an add-on, an import or the chat archive keeps a check value for (OWN-013)
        (new != text).then(|| crate::note_rules::rewritten(text, &new))
    }
}
